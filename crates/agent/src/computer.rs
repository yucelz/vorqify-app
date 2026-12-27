//! What this computer has: its card, free memory and disk space.

use std::path::Path;

use anyhow::{Context, Result, bail};
use tokio::process::Command;
use vorqify_network::orders::Computer;

use crate::engine::Device;

/// Which builds of the engine we use.
const CARD: &str = "cuda12";
const PROCESSOR: &str = "cpu";

/// `processor`: compute without a card, which is only for tests.
pub async fn check(processor: bool, folder: &Path) -> Result<(Computer, Device)> {
    let system = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    let free_disk = fs4::available_space(folder).context("cannot see the free disk space")?;
    let (kind, gpu, free_memory, device) = if processor {
        (PROCESSOR, None, 0, Device::Processor)
    } else {
        let card = best_card(&ask_driver().await?)?;
        (CARD, Some(card.name), card.free, Device::Card(card.id))
    };
    let computer = Computer {
        system: format!("{system}-{kind}"),
        gpu,
        free_memory,
        free_disk,
        speed: None,
    };
    Ok((computer, device))
}

async fn ask_driver() -> Result<String> {
    let output = Command::new("nvidia-smi")
        .args([
            "--query-gpu=uuid,memory.free,name",
            "--format=csv,noheader,nounits",
        ])
        .output()
        .await
        .context("no NVIDIA card with a driver was found")?;
    if !output.status.success() {
        bail!("the NVIDIA driver does not answer");
    }
    Ok(String::from_utf8_lossy(&output.stdout).into())
}

/// Does one of our engines work on this card? Yes, if the driver cannot tell.
pub async fn is_on_card(id: &str) -> bool {
    let output = Command::new("nvidia-smi")
        .args(["--query-compute-apps=pid", "--format=csv,noheader"])
        .args(["-i", id])
        .output()
        .await;
    let Ok(output) = output else { return true };
    let programs = String::from_utf8_lossy(&output.stdout);
    let mut programs = programs.lines().filter_map(|line| line.trim().parse().ok());
    !output.status.success() || programs.any(crate::owner::is_ours)
}

#[derive(Debug, PartialEq)]
struct Card {
    id: String,
    name: String,
    /// In bytes.
    free: u64,
}

/// The one with the most free memory.
fn best_card(list: &str) -> Result<Card> {
    let read = |line: &str| {
        let mut fields = line.splitn(3, ',').map(str::trim);
        Some(Card {
            id: fields.next()?.into(),
            free: fields.next()?.parse::<u64>().ok()? * 1024 * 1024,
            name: fields.next()?.into(),
        })
    };
    let cards = list.lines().filter_map(read);
    cards
        .max_by_key(|card| card.free)
        .context("no NVIDIA card was found")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_with_the_most_free_memory_is_used() {
        let list = "GPU-1, 512, NVIDIA GeForce GTX 1660 Ti\n\
                    GPU-2, 20000, NVIDIA GeForce RTX 3090\n\
                    GPU-3, [N/A], Something else\n";
        let card = Card {
            id: "GPU-2".into(),
            name: "NVIDIA GeForce RTX 3090".into(),
            free: 20_000 * 1024 * 1024,
        };
        assert_eq!(best_card(list).unwrap(), card);
        assert!(best_card("No devices were found\n").is_err());
    }
}
