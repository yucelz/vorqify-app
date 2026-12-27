//! Describes a model in parts and signs the description. For the makers of vorqify.
//!
//! ```text
//! skippy plan-split --model-path model.gguf --output-dir plan ...
//! prepare_model --file model.gguf --plan plan --name NAME --engine 0.80.18 \
//!     --url https://... --key FILE --out model.json
//! ```

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result, bail};
use vorqify_model::{SignedModel, prepare};
use vorqify_network::load_or_create_key;

fn main() -> Result<()> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let mut options = BTreeMap::new();
    for pair in words.chunks(2) {
        match pair {
            [name, value] => options.insert(name.as_str(), value.as_str()),
            _ => bail!("{pair:?} has no value"),
        };
    }
    let get = |name: &str| {
        let value = options.get(name).copied();
        value.with_context(|| format!("{name} is missing"))
    };
    let model = prepare(
        Path::new(get("--file")?),
        Path::new(get("--plan")?),
        get("--name")?,
        get("--engine")?,
        get("--url")?.parse()?,
    )?;
    let key = load_or_create_key(Path::new(get("--key")?))?;
    let signed = serde_json::to_vec(&SignedModel::sign(&model, &key)?)?;
    std::fs::write(get("--out")?, &signed)?;
    let mb = |bytes: u64| bytes as f64 / 1e6;
    println!(
        "{:.1} MB in {} pieces, described in {:.1} MB",
        mb(model.size),
        model.pieces.len(),
        mb(signed.len() as u64)
    );
    for (number, part) in model.parts.iter().enumerate() {
        println!("part {number}: {:.1} MB", mb(model.part_size(part)));
    }
    println!("signed by {}", key.public());
    Ok(())
}
