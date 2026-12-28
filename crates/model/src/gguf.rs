//! Finds the tensors (the tables of numbers) in a GGUF model file.

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;

use anyhow::{Context, Result, bail};

const ALIGNMENT: &[u8] = b"general.alignment";
const ARCHITECTURE: &[u8] = b"general.architecture";
const MAX_TEXT: u64 = 64 * 1024 * 1024;
const TEXT: u32 = 8;
const LIST: u32 = 9;

pub struct Layout {
    pub architecture: Option<String>,
    /// The description of the model, before the first tensor.
    pub header: Range<u64>,
    /// Without a gap between them.
    pub tensors: BTreeMap<String, Range<u64>>,
}

pub fn layout(file: impl Read + Seek, size: u64) -> Result<Layout> {
    let mut file = Reader(file);
    if &file.bytes::<4>()? != b"GGUF" {
        bail!("this is not a GGUF file");
    }
    let version = file.u32()?;
    if !(2..=3).contains(&version) {
        bail!("GGUF version {version} is unknown");
    }
    let (tensors, settings) = (file.u64()?, file.u64()?);
    let mut alignment = 32;
    let mut architecture = None;
    for _ in 0..settings {
        let name = file.text()?;
        let kind = file.u32()?;
        if name == ALIGNMENT && kind == 4 {
            alignment = u64::from(file.u32()?);
        } else if name == ARCHITECTURE && kind == TEXT {
            architecture = Some(String::from_utf8(file.text()?)?);
        } else {
            file.skip(kind)?;
        }
    }
    let mut starts = Vec::new();
    for _ in 0..tensors {
        let name = String::from_utf8(file.text()?)?;
        let dimensions = file.u32()?;
        // the dimensions with 8 bytes each, and the number format with 4
        file.forward(u64::from(dimensions) * 8 + 4)?;
        starts.push((file.u64()?, name));
    }
    let data = file.0.stream_position()?.next_multiple_of(alignment.max(1));
    starts.sort();
    let mut ends: Vec<u64> = starts.iter().skip(1).map(|(start, _)| *start).collect();
    ends.push(size.checked_sub(data).context("the file is cut off")?);
    let mut found = BTreeMap::new();
    for ((start, name), end) in starts.into_iter().zip(ends) {
        if start >= end {
            bail!("the tensor {name} has no place of its own");
        }
        found.insert(name, data + start..data + end);
    }
    Ok(Layout {
        architecture,
        header: 0..data,
        tensors: found,
    })
}

struct Reader<R>(R);

impl<R: Read + Seek> Reader<R> {
    fn bytes<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut bytes = [0; N];
        self.0.read_exact(&mut bytes)?;
        Ok(bytes)
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.bytes()?))
    }

    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.bytes()?))
    }

    fn text(&mut self) -> Result<Vec<u8>> {
        let size = self.u64()?;
        if size > MAX_TEXT {
            bail!("the file is damaged");
        }
        let mut bytes = vec![0; size as usize];
        self.0.read_exact(&mut bytes)?;
        Ok(bytes)
    }

    fn forward(&mut self, bytes: u64) -> Result<()> {
        self.0.seek(SeekFrom::Current(i64::try_from(bytes)?))?;
        Ok(())
    }

    /// Pass over a setting.
    fn skip(&mut self, kind: u32) -> Result<()> {
        if kind == TEXT {
            self.text()?;
        } else if kind == LIST {
            let (kind, count) = (self.u32()?, self.u64()?);
            if kind == TEXT {
                for _ in 0..count {
                    self.text()?;
                }
            } else {
                let bytes = number_size(kind)?.checked_mul(count);
                self.forward(bytes.context("the file is damaged")?)?;
            }
        } else {
            self.forward(number_size(kind)?)?;
        }
        Ok(())
    }
}

fn number_size(kind: u32) -> Result<u64> {
    Ok(match kind {
        0 | 1 | 7 => 1,
        2 | 3 => 2,
        4..=6 => 4,
        10..=12 => 8,
        _ => bail!("the file has a setting of the unknown kind {kind}"),
    })
}
