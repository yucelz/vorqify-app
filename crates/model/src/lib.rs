//! A model in parts, so that a computer downloads only its own part.
//!
//! We do not publish new files. A part is a list of pieces of the original model
//! file, and web servers can send single pieces. The computer writes them to the
//! same places in a file of its own. The rest of that file stays empty and takes no
//! space on the disk. The engine reads only its own part, so it does not notice.
//!
//! The description of a split model has the fingerprint of every piece, and is
//! signed by the makers of vorqify. Neither the web server nor vorqify-server can
//! change a model.

mod download;
mod gguf;
mod prepare;

use std::collections::BTreeMap;

use anyhow::{Context, Result, bail};
use reqwest::Url;
use ring::digest::{SHA256, digest};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use vorqify_network::signature::{sign, verify};
use vorqify_network::{PublicKey, SecretKey};

pub use download::download;
pub use prepare::{prepare, publish};

/// What we sign.
const MODEL: &str = "vorqify split model 1";
/// A piece is checked as a whole, so it has to fit into memory.
const MAX_PIECE: u32 = 8 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SplitModel {
    pub name: String,
    /// The family of the model, like `qwen3` or `muse-glimmer`. vorqify-server uses it to write questions in the right
    /// format. Older descriptions don't have it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub architecture: Option<String>,
    pub file: Published,
    pub parts: Vec<Part>,
    /// Everybody in a group must run the same engine, so it belongs to the model.
    pub engine: Engine,
}

/// A file on a web server that can send single pieces of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Published {
    pub url: Url,
    pub size: u64,
    /// In the order of the file. What nobody needs is left out.
    pub pieces: Vec<Piece>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Piece {
    pub start: u64,
    pub size: u32,
    /// The fingerprint, in hex.
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    /// Positions in the list of pieces.
    pub pieces: Vec<usize>,
    /// The memory it needs on the card, in bytes.
    pub memory: u64,
    /// The engine's settings for this part, without the path of the model. Empty for
    /// a model that is not split.
    pub engine_settings: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Engine {
    pub version: String,
    /// The packed engine for each kind of computer, like `linux-x86_64-cuda12`.
    pub builds: BTreeMap<String, Published>,
}

/// The description as it is published. The text is signed exactly as it is here.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SignedModel {
    model: String,
    signature: String,
}

impl SignedModel {
    pub fn sign(model: &SplitModel, maker: &SecretKey) -> Result<Self> {
        model.check()?;
        let model = serde_json::to_string(model)?;
        let signature = sign(maker, MODEL, &model);
        Ok(Self { model, signature })
    }

    /// The model, if its maker has signed it.
    pub fn open(&self, maker: &PublicKey) -> Result<SplitModel> {
        verify(maker, MODEL, &self.model, &self.signature)
            .context("this model does not come from us")?;
        let model: SplitModel = serde_json::from_str(&self.model)?;
        model.check()?;
        Ok(model)
    }
}

impl SplitModel {
    pub fn part(&self, number: usize) -> Result<&Part> {
        let count = self.parts.len();
        self.parts
            .get(number)
            .with_context(|| format!("part {number} does not exist, there are {count} parts"))
    }

    fn check(&self) -> Result<()> {
        self.file.check().context("the model makes no sense")?;
        for build in self.engine.builds.values() {
            build.check().context("the engine makes no sense")?;
        }
        let exists = |i: &usize| *i < self.file.pieces.len();
        let in_order = |p: &Part| p.pieces.is_sorted_by(|a, b| a < b);
        let good = |p: &Part| p.pieces.iter().all(exists) && in_order(p);
        if !self.parts.iter().all(good) {
            bail!("the parts of the model make no sense");
        }
        Ok(())
    }
}

impl Published {
    /// The bytes of these pieces.
    pub fn size_of(&self, pieces: &[usize]) -> u64 {
        let sizes = pieces.iter().map(|i| u64::from(self.pieces[*i].size));
        sizes.sum()
    }

    pub fn all_pieces(&self) -> Vec<usize> {
        (0..self.pieces.len()).collect()
    }

    fn check(&self) -> Result<()> {
        let mut end = 0;
        for piece in &self.pieces {
            if piece.start < end || piece.size == 0 || piece.size > MAX_PIECE {
                bail!("the pieces overlap, or have a wrong size");
            }
            end = piece.start.saturating_add(piece.size.into());
        }
        if end > self.size {
            bail!("the pieces are longer than the file");
        }
        Ok(())
    }
}

/// The SHA-256 fingerprint, in hex.
pub fn fingerprint(bytes: &[u8]) -> String {
    let hash = digest(&SHA256, bytes);
    hash.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}
