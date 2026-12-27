//! The background program that shares a member's GPU.
//!
//! So far it runs the router, with a group that is written down in a file.

mod router;

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

const USAGE: &str = "\
Usage: vorqify-agent router --group FILE --config FILE [--events FILE]
       vorqify-agent key FILE

router  Runs the router of this computer.
  --group FILE    the members of the group, the same file for everybody
  --config FILE   the settings of this computer
  --events FILE   add one JSON line to this file for everything worth knowing
  Both files are described in crates/agent/src/router.rs.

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
        ["router", ref options @ ..] => {
            let options = parse(options)?;
            tokio::runtime::Runtime::new()?.block_on(router::run(options))
        }
        _ => bail!("{USAGE}"),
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
    let (Some(group), Some(config)) = (group, config) else {
        bail!("{USAGE}")
    };
    Ok(router::Options {
        group: serde_json::from_slice(&std::fs::read(group)?)?,
        config: serde_json::from_slice(&std::fs::read(config)?)?,
        events,
    })
}
