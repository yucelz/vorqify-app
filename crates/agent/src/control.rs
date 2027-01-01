//! How the VS Code extension, the tray icon and the command line watch and stop the
//! running agent.
//!
//! The agent listens on a private socket in its folder, `agent.sock`, which only its
//! owner can open. Whoever connects gets the state as one line of JSON, and a new
//! line each time it changes. They can send these lines:
//!
//! ```text
//! {"do":"stop"}                    stop sharing. The connection closes when the memory
//!                                  of the card is free and the agent ends
//! {"do":"leave"}                   the same, but finish the running answers first, for up to
//!                                  a minute. For updates
//! {"do":"pause"}  {"do":"resume"}  the agent stays, but the card is free
//! {"do":"mode","mode":"idle"}      share when nobody uses this computer (normal)
//! {"do":"mode","mode":"always"}    share always. Remembered, like "idle"
//! ```
//!
//! Nothing here is secret, but internet addresses of other members are left out on
//! purpose.

use std::path::{Path, PathBuf};

#[cfg(unix)]
use anyhow::Context;
use anyhow::Result;
#[cfg(not(unix))]
use anyhow::bail;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use vorqify_network::orders::{Computer, State};

use crate::owner::{Choice, Mode, Pause};

/// What the owner sees.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Shown {
    pub version: &'static str,
    pub state: State,
    /// More about the state, for people. Often empty.
    pub message: String,
    pub mode: Mode,
    /// The system keeps this program away from the owner's files. If not, we must not
    /// say that vorqify cannot open them.
    pub locked: bool,
    /// Why it does not share now, if the state is `paused`.
    pub pause: Option<Pause>,
    pub computer: Option<Computer>,
    pub model: Option<Holding>,
    /// While it downloads.
    pub download: Option<Progress>,
    /// Questions that this computer works on now.
    pub questions: usize,
    /// Other members of the group that we are connected to.
    pub connected: usize,
    /// The owner needs the internet, for example for a video call. So this computer
    /// sends slowly, and answers only if no other copy can.
    pub slowed: bool,
    /// If we hold the first part, its engine answers questions at this address, only
    /// on this computer.
    pub answers_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Holding {
    pub name: String,
    /// Counted from 1, for people.
    pub part: usize,
    pub parts: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Progress {
    pub done_mb: u64,
    pub total_mb: u64,
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
enum Wish {
    Stop,
    Leave,
    Pause,
    Resume,
    Mode { mode: Mode },
}

/// What the owner can decide.
#[derive(Clone)]
pub struct Wishes {
    pub folder: PathBuf,
    pub stop: watch::Sender<bool>,
    pub leave: watch::Sender<bool>,
    pub choice: watch::Sender<Choice>,
}

impl Wishes {
    fn follow(&self, wish: &Wish) -> Result<()> {
        match wish {
            Wish::Stop => {
                self.stop.send_replace(true);
            }
            Wish::Leave => {
                self.leave.send_replace(true);
            }
            Wish::Pause => self.choice.send_modify(|c| c.paused = true),
            Wish::Resume => self.choice.send_modify(|c| c.paused = false),
            Wish::Mode { mode } => {
                self.choice.send_modify(|c| c.mode = *mode);
                self.choice.borrow().save(&self.folder)?;
            }
        }
        Ok(())
    }
}

fn socket(folder: &Path) -> PathBuf {
    folder.join("agent.sock")
}

#[cfg(unix)]
mod unix {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::{UnixListener, UnixStream};

    use super::*;

    /// Serve everybody who connects. The caller must be the only agent in this folder.
    pub fn serve(shown: watch::Receiver<Shown>, wishes: Wishes) -> Result<()> {
        let path = socket(&wishes.folder);
        let _ = std::fs::remove_file(&path); // from an agent that crashed
        let listener =
            UnixListener::bind(&path).with_context(|| format!("cannot open {}", path.display()))?;
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(talk(stream, shown.clone(), wishes.clone()));
            }
        });
        Ok(())
    }

    async fn talk(
        stream: UnixStream,
        mut shown: watch::Receiver<Shown>,
        wishes: Wishes,
    ) -> Result<()> {
        let (reader, mut writer) = stream.into_split();
        tokio::spawn(async move {
            let mut lines = BufReader::new(reader).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let wish = serde_json::from_str(&line).map_err(anyhow::Error::from);
                if let Err(error) = wish.and_then(|wish| wishes.follow(&wish)) {
                    eprintln!("Cannot do {line:?}: {error:#}");
                }
            }
        });
        loop {
            let mut line = serde_json::to_vec(&*shown.borrow_and_update())?;
            line.push(b'\n');
            writer.write_all(&line).await?;
            shown.changed().await?;
        }
    }

    async fn connect(folder: &Path) -> Result<UnixStream> {
        let stream = UnixStream::connect(socket(folder)).await;
        stream.context("vorqify is not sharing now")
    }

    /// The state now, as one line of JSON.
    pub async fn status(folder: &Path) -> Result<String> {
        let mut lines = BufReader::new(connect(folder).await?).lines();
        let line = lines.next_line().await?;
        line.context("the agent has just stopped")
    }

    /// Send a wish, and wait until the agent has heard it.
    pub async fn wish(folder: &Path, wish: &str) -> Result<()> {
        let mut stream = connect(folder).await?;
        stream.write_all(format!("{wish}\n").as_bytes()).await?;
        stream.shutdown().await?;
        Ok(())
    }

    /// Send a wish that ends the agent, and wait until it has ended.
    pub async fn end(folder: &Path, wish: &str) -> Result<()> {
        let mut stream = connect(folder).await?;
        stream.write_all(format!("{wish}\n").as_bytes()).await?;
        let mut lines = BufReader::new(stream).lines();
        while let Ok(Some(_)) = lines.next_line().await {}
        Ok(())
    }
}

#[cfg(unix)]
pub use unix::{end, serve, status, wish};

/// Windows will get a named pipe, with the same lines.
#[cfg(not(unix))]
mod later {
    use super::*;

    pub fn serve(_: watch::Receiver<Shown>, _: Wishes) -> Result<()> {
        bail!("sharing does not work on this system yet")
    }

    pub async fn status(_: &Path) -> Result<String> {
        bail!("sharing does not work on this system yet")
    }

    pub async fn wish(_: &Path, _: &str) -> Result<()> {
        bail!("sharing does not work on this system yet")
    }

    pub async fn end(_: &Path, _: &str) -> Result<()> {
        bail!("sharing does not work on this system yet")
    }
}

#[cfg(not(unix))]
pub use later::{end, serve, status, wish};
