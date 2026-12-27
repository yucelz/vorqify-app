//! A stand-in for vorqify-server that signs and hands out the list of members.
//! For tests on one computer.
//!
//! ```text
//! member_server --group FILE --key FILE --listen 127.0.0.1:9100 [--valid SECONDS]
//! ```
//!
//! The group file holds `parts`, `places` and `members`. When it changes, all members
//! get a new list at once.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::time::{sleep, timeout};
use vorqify_network::members::{
    LONGEST, ListRequest, ListedMember, MemberList, SignedList, seconds,
};
use vorqify_network::{SecretKey, load_or_create_key};

const LOOK_EVERY: Duration = Duration::from_millis(100);
const ANSWER_WITHIN: Duration = Duration::from_secs(20);
const MAX_REQUEST: usize = 10_000;

#[derive(Clone, Default, PartialEq, Deserialize)]
struct Group {
    parts: u16,
    places: u16,
    members: Vec<ListedMember>,
}

struct Server {
    key: SecretKey,
    valid: Duration,
    /// The group, and the time in ms when it changed.
    group: watch::Receiver<(Group, u64)>,
}

#[tokio::main]
async fn main() -> Result<()> {
    let (mut file, mut key, mut listen, mut valid) = (None, None, None, LONGEST);
    let words: Vec<String> = std::env::args().skip(1).collect();
    for pair in words.chunks(2) {
        match pair {
            [name, value] if name == "--group" => file = Some(PathBuf::from(value)),
            [name, value] if name == "--key" => key = Some(PathBuf::from(value)),
            [name, value] if name == "--listen" => listen = Some(value.clone()),
            [name, value] if name == "--valid" => valid = Duration::from_secs(value.parse()?),
            _ => bail!("unknown option {pair:?}"),
        }
    }
    let file = file.context("--group is missing")?;
    let (changed, group) = watch::channel((read(&file)?, now_ms()));
    let server = Arc::new(Server {
        key: load_or_create_key(&key.context("--key is missing")?)?,
        valid,
        group,
    });
    let listener = TcpListener::bind(listen.context("--listen is missing")?).await?;
    tokio::spawn(async move {
        loop {
            sleep(LOOK_EVERY).await;
            // A file that is being written makes no sense for a moment.
            if let Ok(new) = read(&file) {
                changed.send_if_modified(|(group, at)| {
                    let differs = *group != new;
                    if differs {
                        (*group, *at) = (new, now_ms());
                    }
                    differs
                });
            }
        }
    });
    loop {
        let (stream, _) = listener.accept().await?;
        let server = Arc::clone(&server);
        tokio::spawn(async move {
            let _ = timeout(ANSWER_WITHIN * 2, server.serve(stream)).await;
        });
    }
}

fn read(file: &PathBuf) -> Result<Group> {
    Ok(serde_json::from_slice(&std::fs::read(file)?)?)
}

fn now_ms() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.unwrap_or_default().as_millis() as u64
}

impl Server {
    async fn serve(&self, stream: TcpStream) -> Result<()> {
        let mut stream = BufReader::new(stream);
        let (status, body) = match self.answer(&mut stream).await {
            Ok(list) => ("200 OK", serde_json::to_string(&list)?),
            Err(error) => ("403 Forbidden", format!("{error:#}")),
        };
        let head = format!(
            "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all((head + &body).as_bytes()).await?;
        stream.shutdown().await?;
        Ok(())
    }

    async fn answer(&self, stream: &mut BufReader<TcpStream>) -> Result<SignedList> {
        let mut length = 0;
        loop {
            let mut line = String::new();
            stream.read_line(&mut line).await?;
            let line = line.trim().to_ascii_lowercase();
            if line.is_empty() {
                break;
            }
            if let Some(number) = line.strip_prefix("content-length:") {
                length = number.trim().parse()?;
            }
        }
        if length > MAX_REQUEST {
            bail!("too long");
        }
        let mut body = vec![0; length];
        stream.read_exact(&mut body).await?;
        let request: ListRequest = serde_json::from_slice(&body)?;
        request.check(SystemTime::now())?;

        // Wait until there is news, or until the last list gets old.
        let mut group = self.group.clone();
        let wait = ANSWER_WITHIN.min(self.valid / 3);
        let news = group.wait_for(|(_, changed)| *changed >= request.after);
        let _ = timeout(wait, news).await;
        let (group, _) = group.borrow().clone();
        if !group.members.iter().any(|m| m.key == request.key) {
            bail!("not a member");
        }
        let issued = seconds(SystemTime::now());
        let list = MemberList {
            number: now_ms().max(request.after + 1),
            issued,
            valid_until: issued + self.valid.as_secs(),
            parts: group.parts,
            places: group.places,
            members: group.members,
        };
        SignedList::sign(&list, &self.key)
    }
}
