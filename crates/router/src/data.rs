//! The content of a message, in memory or somewhere else.

use std::borrow::Cow;
use std::fmt;
use std::io;
use std::sync::Arc;

use serde::de::{Deserialize, Deserializer, SeqAccess, Visitor};
use serde::ser::{Error as _, Serialize, Serializer};

/// A piece of data that is kept outside of memory, for example in a file.
pub trait Stored: Send + Sync {
    /// The number of bytes that `load` returns.
    fn size(&self) -> usize;
    fn load(&self) -> io::Result<Vec<u8>>;
}

/// Copies share the same data. The router only passes it on, so it does not matter
/// where the data is until somebody sends it.
#[derive(Clone)]
pub struct Data(Place);

#[derive(Clone)]
enum Place {
    Memory(Arc<[u8]>),
    Stored(Arc<dyn Stored>),
}

impl Data {
    pub fn stored(piece: impl Stored + 'static) -> Self {
        Self(Place::Stored(Arc::new(piece)))
    }

    pub fn is_stored(&self) -> bool {
        matches!(self.0, Place::Stored(_))
    }

    pub fn len(&self) -> usize {
        match &self.0 {
            Place::Memory(bytes) => bytes.len(),
            Place::Stored(piece) => piece.size(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn load(&self) -> io::Result<Cow<'_, [u8]>> {
        match &self.0 {
            Place::Memory(bytes) => Ok(Cow::Borrowed(bytes)),
            Place::Stored(piece) => piece.load().map(Cow::Owned),
        }
    }
}

impl From<Vec<u8>> for Data {
    fn from(bytes: Vec<u8>) -> Self {
        Self(Place::Memory(bytes.into()))
    }
}

/// Data that cannot be loaded is equal to nothing.
impl PartialEq for Data {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && matches!((self.load(), other.load()), (Ok(a), Ok(b)) if a == b)
    }
}

impl fmt::Debug for Data {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} bytes", self.len())
    }
}

/// Loads the data, in one piece instead of byte by byte.
impl Serialize for Data {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_bytes(&self.load().map_err(S::Error::custom)?)
    }
}

impl<'a> Deserialize<'a> for Data {
    fn deserialize<D: Deserializer<'a>>(from: D) -> Result<Self, D::Error> {
        struct Bytes;
        impl<'a> Visitor<'a> for Bytes {
            type Value = Data;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("bytes")
            }

            fn visit_bytes<E: serde::de::Error>(self, data: &[u8]) -> Result<Data, E> {
                Ok(data.to_vec().into())
            }

            fn visit_seq<A: SeqAccess<'a>>(self, mut seq: A) -> Result<Data, A::Error> {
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
