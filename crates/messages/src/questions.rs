//! How a computer with the first part gets questions, and sends the answers back.
//!
//! The computer always asks the server, so its owner does not have to open anything
//! in the router at home. One [`Fetch`] waits at the server until there is a question.
//! Then the computer sends an [`Update`] with the new words, and the next one as soon
//! as the server has got it, with all the words that came in the meantime. Without new
//! words it sends an empty one every half second. So both sides soon notice when the other
//! one is gone, and the server gives the question to another computer.

use std::time::{Duration, SystemTime};

use anyhow::{Result, bail};
use iroh_base::{PublicKey, SecretKey};
use serde::{Deserialize, Serialize};

use crate::orders::{Signed, check_time};
use crate::signature::verify;

/// How often a computer sends an update without new words.
pub const UPDATE_EVERY: Duration = Duration::from_millis(500);
/// After this long without an update, the computer is gone.
pub const SILENT_AFTER: Duration = Duration::from_millis(2500);
/// More text than this does not fit into one update, in bytes.
pub const MOST_TEXT: usize = 8 * 1024;
/// What we sign.
const FETCH: &str = "vorqify fetch question 1";
const UPDATE: &str = "vorqify answer 1";

/// "Give me a question." The server answers with a [`Question`], or with nothing after
/// about 10 seconds. It gives a computer no more questions than its engine can hold.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fetch {
    pub key: PublicKey,
    /// Seconds since 1970.
    pub time: u64,
}

/// It does not say who asks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Question {
    /// A new random name each time that a computer gets a question.
    pub id: String,
    /// The text to continue. If another computer has started the answer, its words
    /// are at the end.
    pub prompt: String,
    pub max_tokens: u32,
    pub temperature: f32,
    /// The ID of a computer that should work on it, if possible. The server uses it to
    /// see whether a computer that nobody needed today really works.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub through: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Update {
    pub key: PublicKey,
    /// Seconds since 1970.
    pub time: u64,
    pub question: String,
    /// 0, 1, 2, and so on. If an update may be lost on the way, the computer sends it
    /// again with the same number, and the server takes it only once.
    pub number: u32,
    /// The new words.
    pub text: String,
    /// How many tokens they are.
    pub tokens: u32,
    /// How many tokens of the question it has read, once it knows. Only in one update.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub read: u32,
    /// The IDs of the computers that worked on these words, one for each part, with this
    /// one first. Empty if it does not know.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<String>,
    pub state: Progress,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde wants it so")]
fn is_zero(number: &u32) -> bool {
    *number == 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Progress {
    Working,
    /// The model has said everything.
    Finished,
    /// It has reached `max_tokens`.
    Full,
    /// The engine does not take this question, for example because it is too long.
    Refused,
    /// This computer cannot go on, but another one may.
    Lost,
}

/// The server's answer to an update.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reply {
    /// If not, nobody waits for this answer any more.
    pub go_on: bool,
}

impl Fetch {
    pub fn sign(&self, key: &SecretKey) -> Result<Signed> {
        Signed::new(key, FETCH, self)
    }

    /// The request, if the computer that it names has written it a moment ago.
    pub fn open(signed: &Signed, now: SystemTime) -> Result<Self> {
        let fetch: Self = signed.read()?;
        verify(&fetch.key, FETCH, &signed.text, &signed.signature)?;
        check_time(fetch.time, now)?;
        Ok(fetch)
    }
}

impl Update {
    pub fn sign(&self, key: &SecretKey) -> Result<Signed> {
        Signed::new(key, UPDATE, self)
    }

    /// The update, if the computer that it names has written it a moment ago.
    pub fn open(signed: &Signed, now: SystemTime) -> Result<Self> {
        let update: Self = signed.read()?;
        verify(&update.key, UPDATE, &signed.text, &signed.signature)?;
        check_time(update.time, now)?;
        if update.text.len() > MOST_TEXT {
            bail!("the update is too long");
        }
        Ok(update)
    }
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
    fn nobody_can_answer_for_another_computer() {
        let (me, other) = (SecretKey::generate(), SecretKey::generate());
        let mut update = Update {
            key: me.public(),
            time: NOW,
            question: "1".into(),
            number: 0,
            text: "Hello".into(),
            tokens: 1,
            read: 0,
            path: Vec::new(),
            state: Progress::Working,
        };
        let signed = update.sign(&me).unwrap();
        assert_eq!(Update::open(&signed, at(NOW + 60)).unwrap(), update);
        assert!(Update::open(&signed, at(NOW + 121)).is_err());
        assert!(Update::open(&update.sign(&other).unwrap(), at(NOW)).is_err());
        update.text = "x".repeat(MOST_TEXT + 1);
        assert!(Update::open(&update.sign(&me).unwrap(), at(NOW)).is_err());
    }

    #[test]
    fn a_fetch_is_signed_and_new() {
        let (me, other) = (SecretKey::generate(), SecretKey::generate());
        let fetch = Fetch {
            key: me.public(),
            time: NOW,
        };
        let signed = fetch.sign(&me).unwrap();
        assert_eq!(Fetch::open(&signed, at(NOW)).unwrap(), fetch);
        assert!(Fetch::open(&signed, at(NOW + 121)).is_err());
        assert!(Fetch::open(&fetch.sign(&other).unwrap(), at(NOW)).is_err());
        // A signature for another purpose.
        assert!(Update::open(&signed, at(NOW)).is_err());
    }
}
