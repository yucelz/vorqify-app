//! Answers like the desktop of Ubuntu when the agent asks how long nobody has used the
//! computer. For tests.
//!
//! ```text
//! stand_in_desktop FILE      the file holds the time in ms
//! ```

use anyhow::{Context, Result};
use zbus::fdo;

struct IdleMonitor(String);

#[zbus::interface(name = "org.gnome.Mutter.IdleMonitor")]
impl IdleMonitor {
    fn get_idletime(&self) -> fdo::Result<u64> {
        let text = std::fs::read_to_string(&self.0);
        let time = text.ok().and_then(|text| text.trim().parse().ok());
        time.ok_or_else(|| fdo::Error::Failed("no time".into()))
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let file = std::env::args().nth(1).context("which file?")?;
    let _connection = zbus::connection::Builder::session()
        .name("org.gnome.Mutter.IdleMonitor")
        .serve_at("/org/gnome/Mutter/IdleMonitor/Core", IdleMonitor(file))
        .build()
        .await?;
    std::future::pending().await
}
