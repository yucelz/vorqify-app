//! How the VS Code extension, the tray icon and the command line watch and stop the
//! running agent.
//!
//! The agent listens on a private socket in its folder, `agent.sock`, which only its
//! owner can open. Whoever connects gets the state as one line of JSON, and a new
//! line each time it changes. A line `{"do":"stop"}` stops sharing. The connection
//! closes when the graphics memory is free and the agent ends.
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

/// What the owner sees.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Shown {
    pub version: &'static str,
    pub state: State,
    /// More about the state, for people. Often empty.
    pub message: String,
    pub computer: Option<Computer>,
    pub model: Option<Holding>,
    /// While it downloads.
    pub download: Option<Progress>,
    /// Questions that this computer works on now.
    pub questions: usize,
    /// Other members of the group that we are connected to.
    pub connected: usize,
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
    pub fn serve(
        folder: &Path,
        shown: watch::Receiver<Shown>,
        stop: watch::Sender<bool>,
    ) -> Result<()> {
        let path = socket(folder);
        let _ = std::fs::remove_file(&path); // from an agent that crashed
        let listener =
            UnixListener::bind(&path).with_context(|| format!("cannot open {}", path.display()))?;
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(talk(stream, shown.clone(), stop.clone()));
            }
        });
        Ok(())
    }

    async fn talk(
        stream: UnixStream,
        mut shown: watch::Receiver<Shown>,
        stop: watch::Sender<bool>,
    ) -> Result<()> {
        let (reader, mut writer) = stream.into_split();
        tokio::spawn(async move {
            let mut lines = BufReader::new(reader).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Ok(Wish::Stop) = serde_json::from_str(&line) {
                    stop.send_replace(true);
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

    /// Stop the agent, and wait until it has ended.
    pub async fn stop(folder: &Path) -> Result<()> {
        let mut stream = connect(folder).await?;
        stream.write_all(b"{\"do\":\"stop\"}\n").await?;
        let mut lines = BufReader::new(stream).lines();
        while let Ok(Some(_)) = lines.next_line().await {}
        Ok(())
    }
}

#[cfg(unix)]
pub use unix::{serve, status, stop};

/// Windows will get a named pipe, with the same lines.
#[cfg(not(unix))]
mod later {
    use super::*;

    pub fn serve(_: &Path, _: watch::Receiver<Shown>, _: watch::Sender<bool>) -> Result<()> {
        bail!("sharing does not work on this system yet")
    }

    pub async fn status(_: &Path) -> Result<String> {
        bail!("sharing does not work on this system yet")
    }

    pub async fn stop(_: &Path) -> Result<()> {
        bail!("sharing does not work on this system yet")
    }
}

#[cfg(not(unix))]
pub use later::{serve, status, stop};
