//! A relay where members meet, without encryption of its own. For tests on one computer.
//!
//! ```text
//! relay 127.0.0.1:9211
//! ```

use std::net::SocketAddr;

use anyhow::{Context, Result};
use iroh_relay::server::{RelayConfig, Server, ServerConfig};

#[tokio::main]
async fn main() -> Result<()> {
    let address = std::env::args().nth(1).context("where to listen?")?;
    let mut config = ServerConfig::default();
    config.relay = Some(RelayConfig::new(address.parse::<SocketAddr>()?));
    let _relay = Server::spawn(config).await?;
    std::future::pending().await
}
