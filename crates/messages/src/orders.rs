//! What a computer that shares tells the server, and what the server answers.
//!
//! The computer sends a [`Report`] every ten seconds, and at once when its state
//! changes. Every answer is an [`Order`], usually the same one as before. A computer
//! that sends nothing for a while has left. Orders decide only what the computer
//! does for the group: its owner can stop at any time.
//!
//! Both travel as text with a signature, so that nobody can speak for another
//! computer, or for the server.

use std::net::SocketAddr;
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, bail};
use iroh_base::{PublicKey, SecretKey};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::members::seconds;
use crate::signature::{sign, verify};

/// How often a computer reports.
pub const REPORT_EVERY: Duration = Duration::from_secs(10);
/// The clocks of two computers may differ by this much.
const CLOCKS_DIFFER: Duration = Duration::from_secs(120);
/// What we sign.
const REPORT: &str = "vorqify report 1";
const ORDER: &str = "vorqify order 1";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub key: PublicKey,
    /// Seconds since 1970.
    pub time: u64,
    pub state: State,
    /// The version of the agent.
    pub version: String,
    /// Missing until it is checked.
    pub computer: Option<Computer>,
    /// Where other members can reach it, if it knows.
    pub addresses: Vec<SocketAddr>,
    /// What the last order said, for a server that has just restarted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holds: Option<Holds>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holds {
    /// The fingerprint of the model's description.
    pub model: String,
    pub part: u16,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    #[default]
    Checking,
    /// The speed test.
    Testing,
    /// The server has nothing for this computer now.
    Waiting,
    Downloading,
    /// From here on, it must be in the list of members.
    Loading,
    Ready,
    /// Its owner uses it, or has pressed *Pause*. It keeps its files and its order.
    Paused,
    /// Something is wrong. It tries again by itself.
    Problem,
    /// It has left the group.
    Off,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Computer {
    /// Which build of the engine it needs, like `linux-x86_64-cuda12`.
    pub system: String,
    /// The name of the card, or nothing if it computes on the processor.
    pub gpu: Option<String>,
    /// Free memory on the card before we use it, in bytes.
    pub free_memory: u64,
    pub free_disk: u64,
    pub speed: Option<Speed>,
}

/// The result of the speed test, in tokens per second.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Speed {
    pub reading: f64,
    pub writing: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    /// The computer that this order is for.
    pub to: PublicKey,
    /// Seconds since 1970.
    pub time: u64,
    pub task: Task,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Task {
    /// Nothing now. The reason is shown to the owner.
    Wait { reason: String },
    /// Test the speed with this small model.
    Test { model: Description },
    /// Hold one part of a model for the group.
    Hold {
        /// The name of the computer in the list of members, a random number in hex.
        member: String,
        part: u16,
        model: Description,
    },
}

/// Where to get the signed description of a model, see `crates/model`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Description {
    pub url: String,
    /// The fingerprint of the description, in hex. It is also the name of the group's
    /// model in the list of members.
    pub sha256: String,
}

/// A message as it travels. The text is signed exactly as it is here.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Signed {
    pub(crate) text: String,
    pub(crate) signature: String,
}

impl Signed {
    pub(crate) fn new(key: &SecretKey, purpose: &str, content: &impl Serialize) -> Result<Self> {
        let text = serde_json::to_string(content)?;
        let signature = sign(key, purpose, &text);
        Ok(Self { text, signature })
    }

    pub(crate) fn read<T: DeserializeOwned>(&self) -> Result<T> {
        serde_json::from_str(&self.text).context("the message is damaged")
    }
}

impl Report {
    pub fn sign(&self, key: &SecretKey) -> Result<Signed> {
        Signed::new(key, REPORT, self)
    }

    /// The report, if the computer that it names has written it a moment ago.
    pub fn open(signed: &Signed, now: SystemTime) -> Result<Self> {
        let report: Self = signed.read()?;
        verify(&report.key, REPORT, &signed.text, &signed.signature)?;
        check_time(report.time, now)?;
        Ok(report)
    }
}

impl Order {
    pub fn sign(&self, server: &SecretKey) -> Result<Signed> {
        Signed::new(server, ORDER, self)
    }

    /// The order, if the server has written it for us a moment ago.
    pub fn open(
        signed: &Signed,
        server: &PublicKey,
        me: &PublicKey,
        now: SystemTime,
    ) -> Result<Self> {
        verify(server, ORDER, &signed.text, &signed.signature)
            .context("the order is not from our server")?;
        let order: Self = signed.read()?;
        if order.to != *me {
            bail!("the order is for another computer");
        }
        check_time(order.time, now)?;
        Ok(order)
    }
}

pub(crate) fn check_time(time: u64, now: SystemTime) -> Result<()> {
    if seconds(now).abs_diff(time) > CLOCKS_DIFFER.as_secs() {
        bail!("the message is too old, or a clock is wrong");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::UNIX_EPOCH;

    use super::*;

    const NOW: u64 = 1_800_000_000;

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    #[test]
    fn a_report_speaks_only_for_its_own_computer() {
        let (me, other) = (SecretKey::generate(), SecretKey::generate());
        let mut report = Report {
            key: me.public(),
            time: NOW,
            state: State::Ready,
            version: "1".into(),
            computer: None,
            addresses: Vec::new(),
            holds: None,
        };
        let signed = report.sign(&me).unwrap();
        assert_eq!(Report::open(&signed, at(NOW + 60)).unwrap(), report);
        assert!(Report::open(&signed, at(NOW + 121)).is_err());
        report.key = other.public();
        assert!(Report::open(&report.sign(&me).unwrap(), at(NOW)).is_err());
    }

    #[test]
    fn an_order_counts_only_from_the_server_and_for_us() {
        let (server, me, other) = (
            SecretKey::generate(),
            SecretKey::generate(),
            SecretKey::generate(),
        );
        let task = Task::Wait {
            reason: "full".into(),
        };
        let order = Order {
            to: me.public(),
            time: NOW,
            task,
        };
        let open = |signed: &Signed, me: &SecretKey, now| {
            Order::open(signed, &server.public(), &me.public(), at(now))
        };
        let signed = order.sign(&server).unwrap();
        assert_eq!(open(&signed, &me, NOW).unwrap(), order);
        assert!(open(&signed, &other, NOW).is_err());
        assert!(open(&signed, &me, NOW + 121).is_err());
        assert!(open(&order.sign(&other).unwrap(), &me, NOW).is_err());
        let mut changed = signed;
        changed.text = changed.text.replace("full", "fall");
        assert!(open(&changed, &me, NOW).is_err());
    }
}
