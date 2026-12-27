//! The list of members that the server signs, and how a computer asks for it.
//!
//! The encryption between two routers only proves which key the other side holds.
//! The list says which keys belong to the group. It is valid for a short time, so
//! that a removed member is refused even if we cannot reach the server.

use std::net::SocketAddr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use iroh::{PublicKey, SecretKey, Signature};
use serde::{Deserialize, Serialize};

/// No list is accepted for longer than this, whatever the server says.
pub const LONGEST: Duration = Duration::from_secs(600);
/// The clocks of two computers may differ by this much.
const CLOCKS_DIFFER: Duration = Duration::from_secs(120);
/// Signatures for one purpose must be useless for any other.
const LIST: &str = "vorqify member list 1\n";
const REQUEST: &str = "vorqify member list request 1\n";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberList {
    /// Higher in every new list.
    pub number: u64,
    /// Seconds since 1970.
    pub issued: u64,
    pub valid_until: u64,
    /// How many parts the model has.
    pub parts: u16,
    /// Questions each member can hold at once.
    pub places: u16,
    pub members: Vec<ListedMember>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListedMember {
    /// A random number, in hex.
    pub id: String,
    pub part: u16,
    /// Shown by `vorqify-agent key`.
    pub key: PublicKey,
    /// Where other members can reach it, if that is known.
    #[serde(default)]
    pub addresses: Vec<SocketAddr>,
}

/// A list as it travels. The text is signed exactly as it is written here.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SignedList {
    list: String,
    signature: String,
}

impl SignedList {
    pub fn sign(list: &MemberList, server: &SecretKey) -> Result<Self> {
        let list = serde_json::to_string(list)?;
        let signature = sign(server, LIST, &list);
        Ok(Self { list, signature })
    }

    /// The list, if the server has signed it and it is valid now.
    pub fn open(&self, server: &PublicKey, now: SystemTime) -> Result<MemberList> {
        verify(server, LIST, &self.list, &self.signature)
            .context("the list is not from our server")?;
        let list: MemberList = serde_json::from_str(&self.list)?;
        if list.issued.saturating_add(LONGEST.as_secs()) < list.valid_until {
            bail!("the list is valid for too long");
        }
        let now = seconds(now);
        if now.saturating_add(CLOCKS_DIFFER.as_secs()) < list.issued {
            bail!("the list comes from the future, please check the clock of this computer");
        }
        if now >= list.valid_until {
            bail!("the list is too old, or the clock of this computer is wrong");
        }
        Ok(list)
    }
}

/// Lists hold internet addresses, so the server gives them only to members.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ListRequest {
    pub key: PublicKey,
    /// Seconds since 1970.
    pub time: u64,
    /// The number of the last list, or 0. The server may wait with its answer until
    /// the members change, but not for longer than about 20 seconds.
    pub after: u64,
    signature: String,
}

impl ListRequest {
    pub fn new(key: &SecretKey, after: u64, now: SystemTime) -> Self {
        let time = seconds(now);
        Self {
            key: key.public(),
            time,
            after,
            signature: sign(key, REQUEST, &format!("{time} {after}")),
        }
    }

    /// Was it written by the owner of the key, a moment ago?
    pub fn check(&self, now: SystemTime) -> Result<()> {
        let text = format!("{} {}", self.time, self.after);
        verify(&self.key, REQUEST, &text, &self.signature)?;
        if seconds(now).abs_diff(self.time) > CLOCKS_DIFFER.as_secs() {
            bail!("the request is too old, or a clock is wrong");
        }
        Ok(())
    }
}

/// Seconds since 1970.
pub fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn sign(key: &SecretKey, purpose: &str, text: &str) -> String {
    let signature = key.sign(format!("{purpose}{text}").as_bytes());
    signature
        .to_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn verify(key: &PublicKey, purpose: &str, text: &str, signature: &str) -> Result<()> {
    let signature = from_hex(signature).context("the signature is damaged")?;
    key.verify(format!("{purpose}{text}").as_bytes(), &signature)
        .context("the signature is wrong")
}

fn from_hex(text: &str) -> Option<Signature> {
    if text.len() != 2 * Signature::LENGTH || !text.is_ascii() {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(text.get(2 * i..2 * i + 2)?, 16).ok();
    let bytes: Vec<u8> = (0..Signature::LENGTH).map(byte).collect::<Option<_>>()?;
    Signature::try_from(bytes.as_slice()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    fn list() -> MemberList {
        MemberList {
            number: 7,
            issued: NOW,
            valid_until: NOW + 600,
            parts: 2,
            places: 6,
            members: vec![ListedMember {
                id: "1".into(),
                part: 0,
                key: SecretKey::generate().public(),
                addresses: vec!["127.0.0.1:1".parse().unwrap()],
            }],
        }
    }

    #[test]
    fn a_list_is_valid_for_ten_minutes() {
        let server = SecretKey::generate();
        let signed = SignedList::sign(&list(), &server).unwrap();
        let open = |time| signed.open(&server.public(), at(time));
        assert_eq!(open(NOW).unwrap().number, 7);
        assert!(open(NOW + 599).is_ok());
        assert!(open(NOW + 600).is_err());
        assert!(open(NOW - 100).is_ok()); // our clock is a bit late
        assert!(open(NOW - 200).is_err());
    }

    #[test]
    fn nobody_else_can_make_or_change_a_list() {
        let (server, other) = (SecretKey::generate(), SecretKey::generate());
        let open = |signed: &SignedList| signed.open(&server.public(), at(NOW));
        assert!(open(&SignedList::sign(&list(), &other).unwrap()).is_err());

        let good = SignedList::sign(&list(), &server).unwrap();
        let mut changed = good.clone();
        changed.list = changed.list.replace("\"part\":0", "\"part\":1");
        assert_ne!(changed.list, good.list);
        assert!(open(&changed).is_err());
        for signature in ["", "zz", &"é".repeat(64), &"0".repeat(128)] {
            let mut broken = good.clone();
            broken.signature = signature.into();
            assert!(open(&broken).is_err());
        }
        // a signature for another purpose
        let request = ListRequest::new(&server, 0, at(NOW));
        let mixed = SignedList {
            list: format!("{NOW} 0"),
            signature: request.signature,
        };
        assert!(open(&mixed).is_err());
    }

    #[test]
    fn even_the_server_cannot_make_a_list_that_lasts() {
        let server = SecretKey::generate();
        let mut long = list();
        long.valid_until += 1;
        let signed = SignedList::sign(&long, &server).unwrap();
        assert!(signed.open(&server.public(), at(NOW)).is_err());
    }

    #[test]
    fn a_request_proves_who_asks() {
        let key = SecretKey::generate();
        let request = ListRequest::new(&key, 5, at(NOW));
        assert!(request.check(at(NOW + 60)).is_ok());
        assert!(request.check(at(NOW + 121)).is_err());
        let mut stolen = request.clone();
        stolen.key = SecretKey::generate().public();
        assert!(stolen.check(at(NOW)).is_err());
        let mut changed = request;
        changed.after = 6;
        assert!(changed.check(at(NOW)).is_err());
    }
}
