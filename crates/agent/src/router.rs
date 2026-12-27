//! Runs one member's router: carries out what [`Node`] decides.

use std::collections::BTreeMap;
use std::io::Write;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use tokio::sync::mpsc::unbounded_channel;
use tokio::sync::watch;
use tokio::time::MissedTickBehavior;
use vorqify_engine::{Engine, Role};
use vorqify_network::{Conditions, Network, Peer, PublicKey, Relays, Route, Settings};
use vorqify_router::{Action, Config, Event, Member, MemberId, Node, Note, QuestionState};

const TICK: Duration = Duration::from_millis(20);

pub struct Options {
    pub group: Group,
    pub config: ThisComputer,
    pub events: Option<PathBuf>,
}

/// The group file, the same for all members. Later the server signs it (task D2).
#[derive(Deserialize)]
pub struct Group {
    pub members: Vec<GroupMember>,
    /// Questions each member can hold at once.
    pub places: u16,
    /// Use the free public relays to find each other. For tests only.
    #[serde(default)]
    pub public_relays: bool,
}

#[derive(Deserialize)]
pub struct GroupMember {
    /// A random number, in hex.
    pub id: String,
    pub part: u16,
    /// Shown by `vorqify-agent key`.
    pub key: PublicKey,
    /// Where other members can reach it, if that is known.
    #[serde(default)]
    pub addresses: Vec<SocketAddr>,
}

/// The settings of this computer.
#[derive(Deserialize)]
pub struct ThisComputer {
    pub member: String,
    /// The file with the secret key.
    pub key: PathBuf,
    /// Where other members connect, by default any free port.
    pub listen: Option<SocketAddr>,
    /// Where our engine listens.
    pub engine: SocketAddr,
    /// Where our engine finds the router, as its next part.
    pub engine_out: SocketAddr,
    /// Every connection here gets the state as JSON.
    pub status: SocketAddr,
    /// Working time for one word. Slower computers are chosen less often.
    pub work_ms: Option<f64>,
    pub upload_mbps: Option<f64>,
    /// Made-up delay for each trip to another member, for tests on one computer.
    #[serde(default)]
    pub test_delay_ms: f64,
    /// Made-up upload speed of each link. 0 means no limit.
    #[serde(default)]
    pub test_mbps: f64,
}

#[derive(Clone, Default, Serialize)]
struct Status {
    questions: Vec<QuestionState>,
    down: Vec<String>,
    /// How each other member is reached: none, relay or direct.
    routes: BTreeMap<String, Route>,
    /// The time one trip to each other member takes, in ms.
    delays: BTreeMap<String, f32>,
}

pub async fn run(options: Options) -> Result<()> {
    let Options {
        group,
        config: mine,
        events,
    } = options;
    let me: MemberId = mine
        .member
        .parse()
        .context("the member id is not a hex number")?;
    let key = vorqify_network::load_or_create_key(&mine.key)?;
    // Only encrypted connections may leave this computer.
    for address in [mine.engine, mine.engine_out, mine.status] {
        if !address.ip().is_loopback() {
            bail!("{address} must be on this computer, because it has no protection");
        }
    }

    let mut members = Vec::new();
    let mut peers = BTreeMap::new();
    for member in group.members {
        let id: MemberId = member
            .id
            .parse()
            .context("a member id is not a hex number")?;
        members.push(Member {
            id,
            part: member.part,
        });
        if id != me {
            peers.insert(
                id,
                Peer {
                    key: member.key,
                    addresses: member.addresses,
                },
            );
        } else if member.key != key.public() {
            bail!("the group expects another key for this computer");
        }
    }
    let my_part = members
        .iter()
        .find(|m| m.id == me)
        .context("we are not in the group")?
        .part;
    let last_part = members.iter().map(|m| m.part).max().unwrap_or(0);
    let role = match my_part {
        0 => Role::First,
        part if part == last_part => Role::Last,
        _ => Role::Middle,
    };

    let mut config = Config::new(me, members);
    config.places = group.places;
    config.work_ms = mine.work_ms.unwrap_or(config.work_ms);
    if mine.test_mbps > 0.0 {
        config.upload_mbps = mine.test_mbps;
    }
    config.upload_mbps = mine.upload_mbps.unwrap_or(config.upload_mbps);
    let (ping_every, ping_timeout) = (config.ping_every, config.ping_timeout);
    let mut node = Node::new(config).context("we are not in the group")?;

    let (sender, mut inbox) = unbounded_channel();
    let settings = Settings {
        key,
        listen: mine.listen,
        relays: if group.public_relays {
            Relays::Public
        } else {
            Relays::None
        },
        peers,
        conditions: Conditions {
            delay: Duration::from_secs_f64(mine.test_delay_ms / 1000.0),
            mbps: mine.test_mbps,
        },
    };
    let mut net = Network::start(settings, sender.clone()).await?;
    let engine = Engine::start(
        vorqify_engine::Config {
            role,
            engine: mine.engine,
            out: mine.engine_out,
            probe_every: ping_every,
            probe_timeout: ping_timeout,
        },
        move |event| {
            let _ = sender.send(event); // fails only when the program ends
        },
    )
    .context("cannot open the port for the engine")?;
    let (status, watch) = watch::channel(Status::default());
    let listener = TcpListener::bind(mine.status)
        .await
        .context("cannot open the status port")?;
    tokio::spawn(serve_status(listener, watch));
    let mut log = match events {
        Some(path) => Some(
            std::fs::File::options()
                .create(true)
                .append(true)
                .open(path)?,
        ),
        None => None,
    };

    let started = Instant::now();
    let mut clock = tokio::time::interval(TICK);
    clock.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut stop = std::pin::pin!(stop_signal());
    loop {
        let event = tokio::select! {
            () = &mut stop => {
                net.close().await; // so that nobody has to wait for us
                return Ok(());
            }
            _ = clock.tick() => Event::Tick,
            event = inbox.recv() => event.context("the network stopped")?,
        };
        let ticked = matches!(event, Event::Tick);
        for action in node.handle(started.elapsed(), event) {
            match action {
                Action::Control { to, message } => net.control(to, message),
                Action::OpenLink { link, to, open } => net.open(link, to, open),
                Action::Send { link, message } => net.send(link, message),
                Action::CloseLink(link) => net.close_link(link),
                Action::StartRun { run, question } => engine.start_run(run, question),
                Action::ToEngine { run, lane, frame } => engine.send(run, lane, frame),
                Action::ConfirmStop(run) => engine.confirm_stop(run),
                Action::EndRun(run) => engine.end_run(run),
                Action::Note(note) => {
                    if let Some(log) = &mut log {
                        write_note(log, me, &note)?;
                    }
                }
            }
        }
        if ticked {
            let down = node.down().iter().map(ToString::to_string).collect();
            let routes = net
                .routes()
                .into_iter()
                .map(|(id, r)| (id.to_string(), r))
                .collect();
            let delays = node
                .delays()
                .into_iter()
                .map(|(id, d)| (id.to_string(), d))
                .collect();
            status.send_replace(Status {
                questions: node.questions(),
                down,
                routes,
                delays,
            });
        }
    }
}

/// Somebody wants the program to end.
async fn stop_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut terminate) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = terminate.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

fn write_note(log: &mut std::fs::File, me: MemberId, note: &Note) -> Result<()> {
    #[derive(Serialize)]
    struct Line<'a> {
        time: f64,
        at: String,
        #[serde(flatten)]
        note: &'a Note,
    }
    let time = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs_f64();
    let mut line = serde_json::to_vec(&Line {
        time,
        at: me.to_string(),
        note,
    })?;
    line.push(b'\n');
    log.write_all(&line)?; // in one piece, because several routers can share the file
    Ok(())
}

async fn serve_status(listener: TcpListener, status: watch::Receiver<Status>) {
    loop {
        let Ok((mut stream, _)) = listener.accept().await else {
            continue;
        };
        let state = serde_json::to_vec(&*status.borrow()).unwrap_or_default();
        let _ = stream.write_all(&state).await;
    }
}
