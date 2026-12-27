//! The background program that shares a member's GPU.
//!
//! So far it runs the router.

mod router;
mod saved;
mod server;

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use vorqify_model::SignedModel;

const USAGE: &str = "\
Usage: vorqify-agent router --config FILE [--group FILE] [--events FILE]
       vorqify-agent download --model FILE --maker KEY --part NUMBER --to FILE
       vorqify-agent key FILE

router  Runs the router of this computer.
  --config FILE   the settings of this computer, with the server that says who is
                  in the group
  --group FILE    only for tests: the members of the group, without a server
  --events FILE   add one JSON line to this file for everything worth knowing
  Both files are described in crates/agent/src/router.rs.

download  Gets one part of a model, or what is missing of it, and checks it.
  --model FILE    the signed description of the model
  --maker KEY     the public key that must have signed it
  --part NUMBER   counted from 0
  --to FILE       the model file. Everything outside this part stays empty.

key     Shows the public key of this computer. Makes a new secret key in FILE if
        there is none. The secret key must never leave this computer.";

fn main() -> Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match words[..] {
        ["key", file] => {
            println!(
                "{}",
                vorqify_network::load_or_create_key(Path::new(file))?.public()
            );
            Ok(())
        }
        [
            "download",
            "--model",
            model,
            "--maker",
            maker,
            "--part",
            part,
            "--to",
            file,
        ] => {
            let model: SignedModel = serde_json::from_slice(&std::fs::read(model)?)?;
            let model = model.open(&maker.parse()?)?;
            let part = part.parse()?;
            let work = vorqify_model::download(&model, part, Path::new(file), show_progress());
            tokio::runtime::Runtime::new()?.block_on(work)
        }
        ["router", ref options @ ..] => {
            let options = parse(options)?;
            tokio::runtime::Runtime::new()?.block_on(router::run(options))
        }
        _ => bail!("{USAGE}"),
    }
}

/// A line for every percent.
fn show_progress() -> impl FnMut(u64, u64) {
    let mut shown = None;
    move |done, total| {
        let percent = done * 100 / total.max(1);
        if shown.replace(percent) != Some(percent) {
            println!("{percent}% of {} MB", total / 1_000_000);
        }
    }
}

fn parse(words: &[&str]) -> Result<router::Options> {
    let (mut group, mut config, mut events) = (None, None, None);
    for pair in words.chunks(2) {
        match *pair {
            ["--group", file] => group = Some(file),
            ["--config", file] => config = Some(file),
            ["--events", file] => events = Some(PathBuf::from(file)),
            _ => bail!("{USAGE}"),
        }
    }
    let Some(config) = config else {
        bail!("{USAGE}")
    };
    Ok(router::Options {
        group: match group {
            Some(file) => Some(serde_json::from_slice(&std::fs::read(file)?)?),
            None => None,
        },
        config: serde_json::from_slice(&std::fs::read(config)?)?,
        events,
    })
}
