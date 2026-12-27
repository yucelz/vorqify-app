//! Downloads one part of a model.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use reqwest::StatusCode;
use reqwest::header::{CONTENT_RANGE, RANGE};
use reqwest::redirect::Policy;
use tokio::time::sleep;
use vorqify_network::http;

use crate::{Piece, SplitModel, fingerprint};

/// Try again after this time, then twice as long, and so on.
const FIRST_RETRY: Duration = Duration::from_millis(500);
const LAST_RETRY: Duration = Duration::from_secs(30);
/// Give up after this many tries in a row that brought nothing.
const TRIES: u32 = 8;
/// A server that sends nothing for this long is gone.
const SILENCE: Duration = Duration::from_secs(30);
const MAX_REDIRECTS: usize = 5;

enum Problem {
    /// It can be better in a moment.
    ForNow(anyhow::Error),
    ForGood(anyhow::Error),
}

/// Bring `file` to the state where it has everything that this part needs, and
/// check all of it. Pieces that are there already are not downloaded again, so this
/// continues after a break, and repairs a damaged file.
///
/// `progress` hears how many bytes are there, and how many are needed.
pub async fn download(
    model: &SplitModel,
    part: usize,
    file: &Path,
    mut progress: impl FnMut(u64, u64),
) -> Result<()> {
    let part = model.part(part)?;
    let total = model.part_size(part);
    let mut output = open(file, model.size)
        .with_context(|| format!("cannot write the model to {}", file.display()))?;

    let mut done = 0;
    let mut missing: Vec<&Piece> = Vec::new();
    for piece in part.pieces.iter().map(|i| &model.pieces[*i]) {
        if is_there(&mut output, piece)? {
            done += u64::from(piece.size);
            progress(done, total);
        } else {
            missing.push(piece);
        }
        tokio::task::yield_now().await;
    }
    missing.reverse(); // the next one is at the end

    let (mut tries, mut retry) = (0, FIRST_RETRY);
    while !missing.is_empty() {
        let before = missing.len();
        let result = fetch(model, &mut output, &mut missing, |bytes| {
            done += bytes;
            progress(done, total);
        })
        .await;
        if missing.len() < before {
            (tries, retry) = (0, FIRST_RETRY);
        }
        match result {
            Ok(()) => {}
            Err(Problem::ForGood(error)) => return Err(error),
            Err(Problem::ForNow(error)) => {
                tries += 1;
                if tries == TRIES {
                    return Err(error.context("the download does not work"));
                }
                sleep(retry).await;
                retry = (retry * 2).min(LAST_RETRY);
            }
        }
    }
    output.sync_all()?;
    Ok(())
}

/// The whole size at once, but empty places take no space on the disk.
fn open(path: &Path, size: u64) -> Result<File> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    let file = options.open(path)?;
    if file.metadata()?.len() != size {
        file.set_len(size)?;
    }
    Ok(file)
}

fn is_there(file: &mut File, piece: &Piece) -> Result<bool> {
    let mut bytes = vec![0; piece.size as usize];
    file.seek(SeekFrom::Start(piece.start))?;
    file.read_exact(&mut bytes)?;
    Ok(fingerprint(&bytes) == piece.sha256)
}

/// Ask for all missing pieces that follow each other, and take those that are right
/// off the list.
async fn fetch(
    model: &SplitModel,
    file: &mut File,
    missing: &mut Vec<&Piece>,
    mut progress: impl FnMut(u64),
) -> Result<(), Problem> {
    let Some(first) = missing.last().copied() else {
        return Ok(());
    };
    let mut end = first.start;
    let row = missing.iter().rev().take_while(|piece| {
        let follows = piece.start == end;
        end += if follows { piece.size.into() } else { 0 };
        follows
    });
    let count = row.count();

    let url = &model.url;
    let safe_places = Policy::custom(|attempt| {
        if attempt.previous().len() > MAX_REDIRECTS || !http::is_safe(attempt.url()) {
            attempt.error("the server sends us to a wrong place")
        } else {
            attempt.follow()
        }
    });
    let mut answer = http::client(url)
        .and_then(|c| Ok(c.redirect(safe_places).read_timeout(SILENCE).build()?))
        .map_err(Problem::ForGood)?
        .get(url.clone())
        .header(RANGE, format!("bytes={}-{}", first.start, end - 1))
        .send()
        .await
        .map_err(|e| Problem::ForNow(e.into()))?;
    let status = answer.status();
    if status != StatusCode::PARTIAL_CONTENT {
        let error = anyhow!("the server answers {status} to a request for a piece of {url}");
        let later = [StatusCode::REQUEST_TIMEOUT, StatusCode::TOO_MANY_REQUESTS];
        return Err(if status.is_server_error() || later.contains(&status) {
            Problem::ForNow(error)
        } else {
            Problem::ForGood(error)
        });
    }
    let expected = format!("bytes {}-{}/{}", first.start, end - 1, model.size);
    let range = answer.headers().get(CONTENT_RANGE);
    if range.is_none_or(|r| r.as_bytes() != expected.as_bytes()) {
        let error = anyhow!("{url} is not the file that this model was made from");
        return Err(Problem::ForGood(error));
    }

    let mut bytes: Vec<u8> = Vec::new();
    for _ in 0..count {
        let Some(piece) = missing.last().copied() else {
            break;
        };
        let size = piece.size as usize;
        while bytes.len() < size {
            match answer.chunk().await {
                Ok(Some(more)) => bytes.extend_from_slice(&more),
                Ok(None) => return Err(Problem::ForNow(anyhow!("the server stopped too early"))),
                Err(error) => return Err(Problem::ForNow(error.into())),
            }
        }
        if fingerprint(&bytes[..size]) != piece.sha256 {
            let error = anyhow!("{url} has changed since this model was made from it");
            return Err(Problem::ForGood(error));
        }
        write(file, piece, &bytes[..size]).map_err(Problem::ForGood)?;
        bytes.drain(..size);
        missing.pop();
        progress(piece.size.into());
    }
    Ok(())
}

fn write(file: &mut File, piece: &Piece, bytes: &[u8]) -> Result<()> {
    let mut write = || {
        file.seek(SeekFrom::Start(piece.start))?;
        file.write_all(bytes)
    };
    write().context("cannot write the model to the disk")
}
