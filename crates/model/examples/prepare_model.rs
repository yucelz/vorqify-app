//! Describes a model in parts and signs the description. For the makers of vorqify.
//!
//! ```text
//! skippy plan-split --model-path model.gguf --output-dir plan ...
//! prepare_model --file model.gguf --url https://... --name NAME --plan plan \
//!     --extra-memory-mb 700 --key FILE --out model.json \
//!     --engine 0.80.18 --build linux-x86_64-cuda12 engine.tar.gz https://...
//! ```
//!
//! Without `--plan`, the whole model is one part. `--build` can be repeated.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result, bail};
use vorqify_model::{Engine, SignedModel, prepare, publish};
use vorqify_network::load_or_create_key;

fn main() -> Result<()> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let mut words = words.iter().map(String::as_str);
    let mut options = BTreeMap::new();
    let mut builds = BTreeMap::new();
    while let Some(name) = words.next() {
        let mut next = || words.next().with_context(|| format!("{name} has no value"));
        if name == "--build" {
            let (system, file, url) = (next()?, next()?, next()?);
            let build = publish(Path::new(file), url.parse()?)?;
            builds.insert(system.to_owned(), build);
        } else if options.insert(name, next()?).is_some() {
            bail!("{name} is there twice");
        }
    }
    let get = |name: &str| {
        let value = options.get(name).copied();
        value.with_context(|| format!("{name} is missing"))
    };
    let extra_memory: u64 = get("--extra-memory-mb")?.parse()?;
    let model = prepare(
        Path::new(get("--file")?),
        options.get("--plan").map(Path::new),
        get("--name")?,
        get("--url")?.parse()?,
        extra_memory * 1_000_000,
        Engine {
            version: get("--engine")?.into(),
            builds,
        },
    )?;
    let key = load_or_create_key(Path::new(get("--key")?))?;
    let signed = serde_json::to_vec(&SignedModel::sign(&model, &key)?)?;
    std::fs::write(get("--out")?, &signed)?;
    let mb = |bytes: u64| bytes as f64 / 1e6;
    println!(
        "{:.1} MB in {} pieces, described in {:.1} MB",
        mb(model.file.size),
        model.file.pieces.len(),
        mb(signed.len() as u64)
    );
    for (number, part) in model.parts.iter().enumerate() {
        let size = model.file.size_of(&part.pieces);
        println!(
            "part {number}: {:.1} MB, {:.1} MB on the card",
            mb(size),
            mb(part.memory)
        );
    }
    println!("signed by {}", key.public());
    Ok(())
}
