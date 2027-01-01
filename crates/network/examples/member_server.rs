//! A stand-in for vorqify-server that signs and hands out the list of members, and
//! gives new computers a part. For tests on one computer.
//!
//! ```text
//! member_server --group FILE --key FILE --listen 127.0.0.1:9100 [--valid SECONDS]
//!     [--model FILE URL] [--speed-test FILE URL] [--relay URL]
//! ```
//!
//! The group file holds `parts`, `places` and `members`. When it changes, all members
//! get a new list at once. `--model` is the signed description of the group's model,
//! and where computers can get it. Then computers that report themselves join the
//! group: each gets the part with the fewest copies that fits on its card. They have
//! to pass the speed test first, if there is one. With `--relay`, the list holds no
//! addresses of members, so they have to meet at the relay.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::time::{sleep, timeout};
use vorqify_network::members::{
    LONGEST, ListRequest, ListedMember, MemberList, SignedList, seconds,
};
use vorqify_network::orders::{Description, Order, REPORT_EVERY, Report, Signed, State, Task};
use vorqify_network::{PublicKey, SecretKey, load_or_create_key};

const LOOK_EVERY: Duration = Duration::from_millis(100);
const ANSWER_WITHIN: Duration = Duration::from_secs(20);
/// A computer that sends no report for this long has left.
const GONE_AFTER: Duration = REPORT_EVERY.saturating_mul(3);
const MAX_REQUEST: usize = 10_000;

#[derive(Clone, Default, PartialEq, Deserialize)]
struct Group {
    parts: u16,
    places: u16,
    members: Vec<ListedMember>,
}

struct Model {
    description: Description,
    /// The memory that each part needs.
    memory: Vec<u64>,
}

/// A computer that has joined by itself.
struct Joined {
    id: String,
    part: u16,
    state: State,
    addresses: Vec<SocketAddr>,
    seen: Instant,
}

struct Server {
    key: SecretKey,
    valid: Duration,
    model: Option<Model>,
    speed_test: Option<Description>,
    relays: Vec<String>,
    /// The members from the file.
    file: Mutex<Group>,
    joined: Mutex<BTreeMap<PublicKey, Joined>>,
    /// Everybody, and the time in ms when it changed.
    group: watch::Sender<(Group, u64)>,
}

#[tokio::main]
async fn main() -> Result<()> {
    let (mut file, mut key, mut listen, mut valid) = (None, None, None, LONGEST);
    let (mut model, mut speed_test, mut relays) = (None, None, Vec::new());
    let mut words = std::env::args().skip(1);
    while let Some(name) = words.next() {
        let mut next = || {
            words
                .next()
                .with_context(|| format!("{name} needs a value"))
        };
        match name.as_str() {
            "--group" => file = Some(PathBuf::from(next()?)),
            "--key" => key = Some(PathBuf::from(next()?)),
            "--listen" => listen = Some(next()?),
            "--valid" => valid = Duration::from_secs(next()?.parse()?),
            "--relay" => relays.push(next()?),
            "--model" => model = Some(describe(&next()?, next()?)?),
            "--speed-test" => speed_test = Some(describe(&next()?, next()?)?.description),
            _ => bail!("unknown option {name}"),
        }
    }
    let file = file.context("--group is missing")?;
    let group = read(&file)?;
    let server = Arc::new(Server {
        key: load_or_create_key(&key.context("--key is missing")?)?,
        valid,
        model,
        speed_test,
        relays,
        group: watch::Sender::new((group.clone(), now_ms())),
        file: Mutex::new(group),
        joined: Mutex::default(),
    });
    let listener = TcpListener::bind(listen.context("--listen is missing")?).await?;
    let looker = Arc::clone(&server);
    tokio::spawn(async move {
        loop {
            sleep(LOOK_EVERY).await;
            // A file that is being written makes no sense for a moment.
            if let Ok(new) = read(&file) {
                *lock(&looker.file) = new;
            }
            lock(&looker.joined).retain(|_, j| j.seen.elapsed() < GONE_AFTER);
            looker.update();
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

/// Reads only what this server needs, and trusts the file.
fn describe(file: &str, url: String) -> Result<Model> {
    let data = std::fs::read(file)?;
    let signed: Value = serde_json::from_slice(&data)?;
    let model: Value = serde_json::from_str(signed["model"].as_str().context("no model")?)?;
    let parts = model["parts"].as_array().context("no parts")?;
    let hash = ring::digest::digest(&ring::digest::SHA256, &data);
    Ok(Model {
        description: Description {
            url,
            sha256: hash.as_ref().iter().map(|b| format!("{b:02x}")).collect(),
        },
        memory: parts
            .iter()
            .map(|p| p["memory"].as_u64().unwrap_or(0))
            .collect(),
    })
}

fn now_ms() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.unwrap_or_default().as_millis() as u64
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Server {
    async fn serve(&self, stream: TcpStream) -> Result<()> {
        let mut stream = BufReader::new(stream);
        let (status, body) = match self.answer(&mut stream).await {
            Ok(answer) => ("200 OK", answer),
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

    async fn answer(&self, stream: &mut BufReader<TcpStream>) -> Result<String> {
        let mut first = String::new();
        stream.read_line(&mut first).await?;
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
        if first.contains(" /report ") {
            let report = Report::open(&serde_json::from_slice(&body)?, SystemTime::now())?;
            Ok(serde_json::to_string(&self.order(report)?)?)
        } else {
            let list = self.list(&serde_json::from_slice(&body)?).await?;
            Ok(serde_json::to_string(&list)?)
        }
    }

    async fn list(&self, request: &ListRequest) -> Result<SignedList> {
        request.check(SystemTime::now())?;

        // Wait until there is news, or until the last list gets old.
        let mut group = self.group.subscribe();
        let wait = ANSWER_WITHIN.min(self.valid / 3);
        let news = group.wait_for(|(_, changed)| *changed >= request.after);
        let _ = timeout(wait, news).await;
        let (group, _) = group.borrow().clone();
        if !group.members.iter().any(|m| m.key == request.key) {
            bail!("not a member");
        }
        let mut members = group.members;
        if !self.relays.is_empty() {
            members.iter_mut().for_each(|m| m.addresses.clear());
        }
        let issued = seconds(SystemTime::now());
        let list = MemberList {
            number: now_ms().max(request.after + 1),
            issued,
            valid_until: issued + self.valid.as_secs(),
            parts: group.parts,
            places: group.places,
            members,
            model: self
                .model
                .as_ref()
                .map(|m| m.description.sha256.clone())
                .unwrap_or_default(),
            relays: self.relays.clone(),
        };
        SignedList::sign(&list, &self.key)
    }

    /// Tell everybody if the members have changed.
    fn update(&self) {
        let mut new = lock(&self.file).clone();
        for (key, joined) in &*lock(&self.joined) {
            if matches!(joined.state, State::Loading | State::Ready) {
                new.members.push(ListedMember {
                    id: joined.id.clone(),
                    part: joined.part,
                    key: *key,
                    addresses: joined.addresses.clone(),
                });
            }
        }
        self.group.send_if_modified(|(group, at)| {
            let differs = *group != new;
            if differs {
                (*group, *at) = (new, now_ms());
            }
            differs
        });
    }

    fn order(&self, report: Report) -> Result<Signed> {
        let key = report.key;
        let task = self.task(report);
        self.update();
        let order = Order {
            to: key,
            time: seconds(SystemTime::now()),
            task,
        };
        order.sign(&self.key)
    }

    fn task(&self, report: Report) -> Task {
        let wait = |reason: &str| Task::Wait {
            reason: reason.into(),
        };
        let mut joined = lock(&self.joined);
        if report.state == State::Off {
            joined.remove(&report.key);
            return wait("goodbye");
        }
        let (Some(model), Some(computer)) = (&self.model, report.computer) else {
            return wait("nothing to do yet");
        };
        let fits = |p: &usize| computer.gpu.is_none() || model.memory[*p] <= computer.free_memory;
        if !joined.contains_key(&report.key) && !(0..model.memory.len()).any(|p| fits(&p)) {
            return wait("the card has too little free memory");
        }
        if let (Some(model), None) = (&self.speed_test, computer.speed) {
            return Task::Test {
                model: model.clone(),
            };
        }
        if !joined.contains_key(&report.key) {
            // The part with the fewest copies that fits.
            let mut copies = vec![0; model.memory.len()];
            let file = lock(&self.file);
            let parts = file.members.iter().map(|m| m.part);
            for part in parts.chain(joined.values().map(|j| j.part)) {
                if let Some(count) = copies.get_mut(usize::from(part)) {
                    *count += 1;
                }
            }
            let Some(part) = (0..copies.len()).filter(fits).min_by_key(|p| copies[*p]) else {
                return wait("the card has too little free memory");
            };
            let random = SecretKey::generate().to_bytes();
            let id = random[..8].iter().map(|b| format!("{b:02x}")).collect();
            joined.insert(
                report.key,
                Joined {
                    id,
                    part: part as u16,
                    state: report.state,
                    addresses: Vec::new(),
                    seen: Instant::now(),
                },
            );
        }
        let Some(me) = joined.get_mut(&report.key) else {
            return wait("nothing to do yet");
        };
        me.state = report.state;
        me.addresses = report.addresses;
        me.seen = Instant::now();
        Task::Hold {
            member: me.id.clone(),
            part: me.part,
            model: model.description.clone(),
        }
    }
}
