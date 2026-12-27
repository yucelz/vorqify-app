//! What routers say to each other.

use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// A random number that stands for one computer in the group.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct MemberId(pub u128);

impl fmt::Display for MemberId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:x}", self.0)
    }
}

impl fmt::Debug for MemberId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl std::str::FromStr for MemberId {
    type Err = std::num::ParseIntError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        u128::from_str_radix(text, 16).map(Self)
    }
}

/// One question. The leader's engine picks the two numbers, so the leader is part
/// of the name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct QuestionId {
    pub leader: MemberId,
    pub request: u64,
    pub session: u64,
    /// Counted by the leader's router, in case the engine uses its numbers again.
    pub round: u64,
}

/// One whole message of the engine. The router never looks inside.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frame {
    #[serde(with = "bytes")]
    pub data: Arc<[u8]>,
    /// The engine's "stop" message, which ends the question.
    pub stop: bool,
}

impl fmt::Debug for Frame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Frame({} bytes{})",
            self.data.len(),
            if self.stop { ", stop" } else { "" }
        )
    }
}

/// The first message on a link: the sender wants to be the one before the
/// receiver on the path of this question.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Open {
    pub question: QuestionId,
    /// The part the receiver has to be: 0 is the leader, for the way back.
    pub part: u16,
    /// The members on the path, as far as the sender knows.
    pub path: Vec<MemberId>,
    /// How often each part after the first was chosen, up to the receiver.
    /// Compared from left to right, and the highest wins. So a computer that was
    /// replaced can never take a question back when it wakes up.
    pub version: Vec<u32>,
    /// Nobody after the sender has seen this question yet.
    pub initial: bool,
    /// The sender already has this many replies.
    pub replies: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum LinkMessage {
    /// Answer to [`Open`]: send from message number `have`. `path` holds the
    /// members after the one that answers.
    Accept {
        have: u64,
        path: Vec<MemberId>,
    },
    Refuse(Refusal),
    /// From a part to the next one. Messages are counted from 0.
    Data {
        number: u64,
        frame: Frame,
    },
    /// From a part to the one before.
    Reply {
        number: u64,
        frame: Frame,
    },
    /// The members after the sender have changed.
    Path(Vec<MemberId>),
    Close(Close),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Refusal {
    /// No free place, or not ready to take this question now.
    Busy,
    /// The engine here does not work.
    EngineDown,
    /// Somebody with a higher version has taken over.
    Stale,
    /// The question has ended.
    Gone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Close {
    /// The question has ended for everybody.
    Over,
    /// The sender believes that the leader is gone. It can be wrong, so the question
    /// may come back.
    Abandoned,
    /// The sender leaves the path. Somebody else has to take its place.
    Leaving,
    /// The same, because its engine failed on this question.
    EngineFailed,
    /// Somebody else has taken the place of the receiver.
    Replaced,
}

/// Messages between two members that belong to no link.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Control {
    Ping {
        sent_ms: u64,
    },
    Pong {
        sent_ms: u64,
        engine_ok: bool,
        running: u16,
    },
    /// Sent every few seconds, and at once when the engine fails or returns.
    Status {
        engine_ok: bool,
        running: u16,
        upload_mbps: f32,
        /// Working time for one word.
        work_ms: f32,
        /// Measured time for one trip to other members, in milliseconds.
        delays: Vec<(MemberId, f32)>,
    },
    /// The same as [`Close::Over`] or [`Close::Abandoned`], for members without a
    /// link to the sender.
    Release {
        question: QuestionId,
        version: Vec<u32>,
        over: bool,
    },
}

/// Copies the data in one piece instead of byte by byte.
mod bytes {
    use std::fmt;
    use std::sync::Arc;

    use serde::de::{Deserializer, Error, SeqAccess, Visitor};
    use serde::ser::Serializer;

    pub fn serialize<S: Serializer>(data: &Arc<[u8]>, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_bytes(data)
    }

    pub fn deserialize<'a, D: Deserializer<'a>>(from: D) -> Result<Arc<[u8]>, D::Error> {
        struct Bytes;
        impl<'a> Visitor<'a> for Bytes {
            type Value = Arc<[u8]>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("bytes")
            }

            fn visit_bytes<E: Error>(self, data: &[u8]) -> Result<Self::Value, E> {
                Ok(data.into())
            }

            fn visit_seq<A: SeqAccess<'a>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut data = Vec::new();
                while let Some(byte) = seq.next_element()? {
                    data.push(byte);
                }
                Ok(data.into())
            }
        }
        from.deserialize_bytes(Bytes)
    }
}
