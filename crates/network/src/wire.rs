//! Messages on a stream: the size in 4 bytes, then the message.

use std::time::Duration;

use anyhow::{Result, bail};
use iroh::endpoint::SendStream;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio::time::{Instant, sleep, sleep_until};

use crate::Conditions;

/// The engine's largest message, and some room for our own numbers.
pub const MAX_MESSAGE: usize = 65 * 1024 * 1024;
/// For everything that carries no data of a question.
pub const MAX_SMALL: usize = 64 * 1024;

pub async fn read<T: DeserializeOwned>(
    reading: &mut (impl AsyncRead + Unpin),
    limit: usize,
) -> Result<T> {
    let size = reading.read_u32_le().await? as usize;
    if size > limit {
        bail!("a message of {size} bytes is too long");
    }
    // Only take memory for data that really comes.
    let mut data = Vec::with_capacity(size.min(MAX_SMALL));
    reading.take(size as u64).read_to_end(&mut data).await?;
    if data.len() < size {
        bail!("the message was cut off");
    }
    Ok(postcard::from_bytes(&data)?)
}

pub fn encode(message: &impl Serialize) -> Result<Vec<u8>> {
    let mut data = postcard::to_extend(message, vec![0; 4])?;
    let size = u32::try_from(data.len() - 4)?;
    data[..4].copy_from_slice(&size.to_le_bytes());
    Ok(data)
}

/// Write in order until the sender is dropped. Each message is only put together
/// when the one before is on its way, so a slow connection needs no memory.
pub async fn write<T: Serialize>(
    mut writing: SendStream,
    conditions: Conditions,
    first: Option<Vec<u8>>,
    mut messages: UnboundedReceiver<T>,
) -> Result<()> {
    let first = first.unwrap_or_default();
    if conditions == Conditions::default() {
        writing.write_all(&first).await?;
        while let Some(message) = messages.recv().await {
            writing.write_all(&encode(&message)?).await?;
        }
    } else {
        write_slowly(&mut writing, conditions, &first, messages).await?;
    }
    writing.finish()?;
    // Dropping the stream now would be fine, but wait until it has arrived.
    let _ = writing.stopped().await;
    Ok(())
}

/// The same, with the made-up delay and speed.
async fn write_slowly<T: Serialize>(
    writing: &mut SendStream,
    conditions: Conditions,
    first: &[u8],
    mut messages: UnboundedReceiver<T>,
) -> Result<()> {
    let (queue, mut due) = unbounded_channel::<(Instant, T)>();
    let pace = async move {
        let mut free_at = Instant::now();
        while let Some(message) = messages.recv().await {
            let sending = if conditions.mbps > 0.0 {
                encode(&message)?.len() as f64 * 8.0 / (conditions.mbps * 1e6)
            } else {
                0.0
            };
            free_at = free_at.max(Instant::now()) + Duration::from_secs_f64(sending);
            if queue.send((free_at + conditions.delay, message)).is_err() {
                break; // the other half has the error
            }
        }
        anyhow::Ok(())
    };
    let send = async move {
        sleep(conditions.delay).await;
        writing.write_all(first).await?;
        while let Some((at, message)) = due.recv().await {
            sleep_until(at).await;
            writing.write_all(&encode(&message)?).await?;
        }
        sleep(conditions.delay).await;
        anyhow::Ok(())
    };
    tokio::try_join!(pace, send)?;
    Ok(())
}
