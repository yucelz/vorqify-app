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
use vorqify_router::{Action, Config, Event, Member, MemberId, Node, Note, QuestionState};

use crate::local_net::{Conditions, LocalNet};

const TICK: Duration = Duration::from_millis(20);

pub struct Options {
    pub group: Group,
    pub member: MemberId,
    pub events: Option<PathBuf>,
}

/// The group file.
#[derive(Deserialize)]
pub struct Group {
    pub members: Vec<GroupMember>,
    /// Questions each member can hold at once.
    pub places: u16,
    /// Made-up delay for each trip between two members.
    pub delay_ms: f64,
    /// Made-up upload speed of each connection. 0 means no limit.
    pub mbps: f64,
}

#[derive(Deserialize)]
pub struct GroupMember {
    pub id: String,
    pub part: u16,
    /// Where other routers find this one.
    pub router: SocketAddr,
    /// Where the engine listens.
    pub engine: SocketAddr,
    /// Where the engine finds the router, as its next part.
    pub engine_out: SocketAddr,
    /// Every connection here gets the state as JSON.
    pub status: SocketAddr,
}

#[derive(Clone, Default, Serialize)]
struct Status {
    questions: Vec<QuestionState>,
    down: Vec<String>,
}

pub async fn run(options: Options) -> Result<()> {
    let Options {
        group,
        member: me,
        events,
    } = options;
    let mut members = Vec::new();
    let mut addresses = BTreeMap::new();
    let mut mine = None;
    for member in &group.members {
        let id: MemberId = member
            .id
            .parse()
            .context("a member id is not a hex number")?;
        for address in [
            member.router,
            member.engine,
            member.engine_out,
            member.status,
        ] {
            if !address.ip().is_loopback() {
                bail!("{address} is not on this computer, and there is no encryption yet");
            }
        }
        members.push(Member {
            id,
            part: member.part,
        });
        addresses.insert(id, member.router);
        if id == me {
            mine = Some(member);
        }
    }
    let mine = mine.context("this member is not in the group")?;
    let last_part = members.iter().map(|m| m.part).max().unwrap_or(0);
    let role = match mine.part {
        0 => Role::First,
        part if part == last_part => Role::Last,
        _ => Role::Middle,
    };

    let mut config = Config::new(me, members);
    config.places = group.places;
    if group.mbps > 0.0 {
        config.upload_mbps = group.mbps;
    }
    let (ping_every, ping_timeout) = (config.ping_every, config.ping_timeout);
    let mut node = Node::new(config).context("this member is not in the group")?;

    let (sender, mut inbox) = unbounded_channel();
    let conditions = Conditions {
        delay: Duration::from_secs_f64(group.delay_ms / 1000.0),
        mbps: group.mbps,
    };
    let mut net = LocalNet::start(me, addresses, conditions, sender.clone()).await?;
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
    loop {
        let event = tokio::select! {
            _ = clock.tick() => Event::Tick,
            event = inbox.recv() => event.context("the network stopped")?,
        };
        let ticked = matches!(event, Event::Tick);
        for action in node.handle(started.elapsed(), event) {
            match action {
                Action::Control { to, message } => net.control(to, message),
                Action::OpenLink { link, to, open } => net.open(link, to, open),
                Action::Send { link, message } => net.send(link, message),
                Action::CloseLink(link) => net.close(link),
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
            status.send_replace(Status {
                questions: node.questions(),
                down,
            });
        }
    }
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
