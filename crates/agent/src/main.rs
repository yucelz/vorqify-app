//! The background program that shares a member's GPU.
//!
//! `share` is the whole of it. The other commands are for tests, or for its own use.

mod computer;
mod control;
mod engine;
mod files;
mod internet;
mod lock;
mod owner;
mod questions;
mod router;
mod saved;
mod server;
mod share;
#[cfg(target_os = "linux")]
mod tray;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use tokio::sync::watch;
use vorqify_model::SignedModel;

use crate::owner::{IDLE_AFTER, Mode};

const USAGE: &str = "\
Usage: vorqify-agent share --server URL --server-key KEY --maker-key KEY
                           [--data FOLDER] [--key FILE] [--listen ADDRESS]
                           [--public ADDRESS]
                           [--mode idle|always] [--idle-after SECONDS]
                           [--forgotten-after SECONDS]
                           [--processor yes] [--events FILE]
       vorqify-agent status [--data FOLDER]
       vorqify-agent stop|leave [--data FOLDER]
       vorqify-agent pause|resume|idle|always [--data FOLDER]
       vorqify-agent router --config FILE [--group FILE] [--events FILE]
       vorqify-agent download --model FILE --maker-key KEY --part NUMBER --to FILE
       vorqify-agent key FILE

share   Shares this computer's graphics card, until it is stopped: checks the
        computer, gets one part of a model from the server, and joins the group.
  --server URL       the address of vorqify-server
  --server-key KEY   the public key that signs its messages
  --maker-key KEY    the public key that signs the models
  --data FOLDER      where everything is kept, by default ~/.local/share/vorqify
  --key FILE         the secret key of this computer, by default FOLDER/key
  --listen ADDRESS   where other members connect, by default any free port
  --public ADDRESS   the internet address and port that lead to --listen, if a port is
                     open for us. Members reach us directly then
  --mode MODE        `idle` shares when nobody uses this computer, `always` shares
                     always. Without it, the last choice counts, at first `idle`
  --idle-after SECONDS  how long nobody must have used it, by default 300
  --forgotten-after SECONDS  stop when VS Code was not open for so long, by default
                     7 days. Counts only if the extension has started us
  --processor yes    only for tests: use the processor instead of a graphics card
  --events FILE      only for tests: add one JSON line for everything the router does

status  Shows what the sharing agent is doing, as JSON.

stop    Stops it, and waits until the memory of the graphics card is free.

leave   The same, but finishes the running answers first, for up to a minute.

pause, resume, idle, always  Tell the sharing agent to pause or go on, or change the
        choice when it shares.

router  Runs only the router of this computer.
  --config FILE   the settings of this computer, with the server that says who is
                  in the group
  --group FILE    only for tests: the members of the group, without a server
  --events FILE   add one JSON line to this file for everything worth knowing
  Both files are described in crates/agent/src/router.rs.

download  Gets one part of a model, or what is missing of it, and checks it.
  --model FILE     the signed description of the model
  --maker-key KEY  the public key that must have signed it
  --part NUMBER    counted from 0
  --to FILE        the model file. Everything outside this part stays empty.

key     Shows the public key of this computer. Makes a new secret key in FILE if
        there is none. The secret key must never leave this computer.";

/// For developers: VORQIFY_LOG=iroh::net_report=debug tells more about connections. This
/// can show internet addresses, so it is off, and nobody should publish the result.
fn log_more() {
    if let Ok(filter) = std::env::var("VORQIFY_LOG") {
        let _ = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_ansi(false)
            .with_writer(std::io::stderr)
            .try_init();
    }
}

fn main() -> Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let [command, words @ ..] = &words[..] else {
        bail!("{USAGE}")
    };
    if command != &"guard" && command != &"locked" {
        log_more();
    }
    match (*command, words) {
        ("guard", words) => return engine::guard(words),
        ("locked", [guard, words @ ..]) => return engine::locked(guard, words),
        ("key", [file]) => {
            let key = vorqify_network::load_or_create_key(Path::new(file))?;
            println!("{}", key.public());
            return Ok(());
        }
        _ => {}
    }
    let mut options = Options::read(words)?;
    if *command == "share" {
        let mut sharing = options.sharing()?;
        share::lock_in(&mut sharing)?;
        return tokio::runtime::Runtime::new()?.block_on(share::run(sharing));
    }
    let work = async {
        match *command {
            "status" => {
                println!("{}", control::status(&options.folder()?).await?);
                Ok(())
            }
            "stop" | "leave" => {
                let wish = format!("{{\"do\":\"{command}\"}}");
                control::end(&options.folder()?, &wish).await
            }
            "pause" | "resume" => {
                let wish = format!("{{\"do\":\"{command}\"}}");
                control::wish(&options.folder()?, &wish).await
            }
            "idle" | "always" => {
                let wish = format!("{{\"do\":\"mode\",\"mode\":\"{command}\"}}");
                control::wish(&options.folder()?, &wish).await
            }
            "router" => router::run(options.router()?, router::stop_signal()).await,
            "download" => {
                let model: SignedModel = read_json(options.need("--model")?)?;
                let model = model.open(&options.need("--maker-key")?.parse()?)?;
                let part = model.part(options.need("--part")?.parse()?)?;
                let to = Path::new(options.need("--to")?);
                options.nothing_left()?;
                vorqify_model::download(&model.file, &part.pieces, to, show_progress()).await
            }
            _ => bail!("{USAGE}"),
        }
    };
    tokio::runtime::Runtime::new()?.block_on(work)
}

fn read_json<T: serde::de::DeserializeOwned>(file: &str) -> Result<T> {
    let data = std::fs::read(file).with_context(|| format!("cannot read {file}"))?;
    serde_json::from_slice(&data).with_context(|| format!("{file} makes no sense"))
}

/// The options that nobody has taken yet.
struct Options<'a>(BTreeMap<&'a str, &'a str>);

impl<'a> Options<'a> {
    fn read(words: &[&'a str]) -> Result<Self> {
        let mut options = BTreeMap::new();
        for pair in words.chunks(2) {
            match *pair {
                [name, value] if name.starts_with("--") => options.insert(name, value),
                _ => bail!("{USAGE}"),
            };
        }
        Ok(Self(options))
    }

    fn take(&mut self, name: &str) -> Option<&'a str> {
        self.0.remove(name)
    }

    fn need(&mut self, name: &str) -> Result<&'a str> {
        let value = self.take(name);
        value.with_context(|| format!("{name} is missing\n\n{USAGE}"))
    }

    fn nothing_left(&self) -> Result<()> {
        match self.0.keys().next() {
            Some(name) => bail!("unknown option {name}\n\n{USAGE}"),
            None => Ok(()),
        }
    }

    fn folder(&mut self) -> Result<PathBuf> {
        let folder = match self.take("--data") {
            Some(folder) => folder.into(),
            None => default_folder().context("--data is missing")?,
        };
        self.nothing_left()?;
        Ok(folder)
    }

    fn sharing(&mut self) -> Result<share::Sharing> {
        let mut server: reqwest::Url = self.need("--server")?.parse()?;
        if !server.path().ends_with('/') {
            server.set_path(&format!("{}/", server.path()));
        }
        Ok(share::Sharing {
            server,
            server_key: self.need("--server-key")?.parse()?,
            maker_key: self.need("--maker-key")?.parse()?,
            key: self.take("--key").map(PathBuf::from),
            listen: self.take("--listen").map(str::parse).transpose()?,
            public: self.take("--public").map(str::parse).transpose()?,
            events: self.take("--events").map(PathBuf::from),
            mode: match self.take("--mode") {
                None => None,
                Some("idle") => Some(Mode::Idle),
                Some("always") => Some(Mode::Always),
                Some(other) => bail!("the mode is `idle` or `always`, not {other}"),
            },
            idle_after: match self.take("--idle-after") {
                None => IDLE_AFTER,
                Some(seconds) => Duration::from_secs(seconds.parse()?),
            },
            forgotten_after: match self.take("--forgotten-after") {
                None => share::FORGOTTEN_AFTER,
                Some(seconds) => Duration::from_secs(seconds.parse()?),
            },
            locked: false,
            processor: self.take("--processor") == Some("yes"),
            folder: self.folder()?,
        })
    }

    fn router(&mut self) -> Result<router::Options> {
        let options = router::Options {
            group: self.take("--group").map(read_json).transpose()?,
            config: read_json(self.need("--config")?)?,
            events: self.take("--events").map(PathBuf::from),
            status: watch::Sender::default(),
            through: watch::channel(None).1,
            leave: watch::channel(false).1,
            owner_first: false, // it only runs in tests
        };
        self.nothing_left()?;
        Ok(options)
    }
}

/// `~/.local/share/vorqify` on Linux.
fn default_folder() -> Option<PathBuf> {
    let from = |name| std::env::var_os(name).map(PathBuf::from);
    let data = if cfg!(windows) {
        from("LOCALAPPDATA")
    } else {
        from("XDG_DATA_HOME").or_else(|| Some(from("HOME")?.join(".local/share")))
    };
    Some(data?.join("vorqify"))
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
