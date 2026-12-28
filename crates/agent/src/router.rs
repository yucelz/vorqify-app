//! Runs one member's router: carries out what [`Node`] decides.

use std::collections::{BTreeMap, BTreeSet};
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
use tokio::time::{MissedTickBehavior, timeout};
use vorqify_engine::{Engine, Role};
use vorqify_network::members::{LONGEST, ListedMember, MemberList, seconds};
use vorqify_network::{Conditions, Network, Peer, PublicKey, Relay, Relays, Route, Settings};
use vorqify_router::{Action, Config, Event, Member, MemberId, Node, QuestionState};

use crate::internet::{self, Internet};
use crate::saved::SavedData;
use crate::server::{self, Server};

const TICK: Duration = Duration::from_millis(20);
const GOODBYE: Duration = Duration::from_secs(1);

pub struct Options {
    /// Without it, the list of members comes from the server.
    pub group: Option<Group>,
    pub config: ThisComputer,
    pub events: Option<PathBuf>,
    /// Hears the state many times a second.
    pub status: watch::Sender<Status>,
    /// The member that new questions go through, if it can take them.
    pub through: watch::Receiver<Option<String>>,
    /// When it becomes true, the router takes no new questions. It goes on until `stop`.
    pub leave: watch::Receiver<bool>,
    /// Slow down when the owner needs the internet.
    pub owner_first: bool,
}

/// The group file, the same for all members. It is not signed and never changes, so
/// it is only for tests between your own computers.
#[derive(Deserialize)]
pub struct Group {
    pub members: Vec<ListedMember>,
    /// Questions each member can hold at once.
    pub places: u16,
    /// Use the free public relays to find each other.
    #[serde(default)]
    pub public_relays: bool,
    /// Or use our own, written as in the setting RELAYS of vorqify-server.
    #[serde(default)]
    pub relays: Vec<String>,
}

/// The settings of this computer.
#[derive(Deserialize)]
pub struct ThisComputer {
    pub member: String,
    /// The file with the secret key.
    pub key: PathBuf,
    /// A folder for the data of running questions. Everything in it is encrypted.
    pub saved_data: PathBuf,
    /// Who signs the list of members, and where to get it.
    pub server: Option<Server>,
    /// Where other members connect, by default any free port.
    pub listen: Option<SocketAddr>,
    /// The internet address with a port that leads to `listen`, if somebody opened one.
    #[serde(default)]
    pub public: Option<SocketAddr>,
    /// Where our engine listens.
    pub engine: SocketAddr,
    /// Where our engine finds the router, as its next part.
    pub engine_out: SocketAddr,
    /// Every connection here gets the state as JSON.
    pub status: Option<SocketAddr>,
    /// The model that this computer holds, see [`MemberList::model`]. Other members
    /// with another model would make nonsense of our answers.
    pub model: Option<String>,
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
pub struct Status {
    pub questions: Vec<QuestionState>,
    /// Not even the end of a question is still on its way.
    pub idle: bool,
    /// We reach a computer for each other part of the model.
    pub complete: bool,
    /// The owner needs the internet, so the router sends slowly.
    pub slowed: bool,
    pub down: Vec<String>,
    /// How each other member is reached: none, relay or direct.
    pub routes: BTreeMap<String, Route>,
    /// The time one trip to each other member takes, in ms.
    pub delays: BTreeMap<String, f32>,
    /// The number of the last list from the server.
    pub list: u64,
    /// Where other members can reach us. Never shown to anybody.
    #[serde(skip)]
    pub addresses: Vec<SocketAddr>,
}

/// Who is in the group now.
struct Membership {
    me: MemberId,
    key: PublicKey,
    part: u16,
    /// 0 for the group file, which has no number.
    number: u64,
    /// Checked with two clocks: one can be set back, the other can stand still
    /// while the computer sleeps.
    ends: Option<(u64, Instant)>,
}

impl Membership {
    /// The other members and their addresses, if we are one of them.
    fn read(&self, listed: Vec<ListedMember>) -> Result<(Vec<Member>, BTreeMap<MemberId, Peer>)> {
        let (mut members, mut peers) = (Vec::new(), BTreeMap::new());
        let mut found = false;
        for ListedMember {
            id,
            part,
            key,
            addresses,
        } in listed
        {
            let id: MemberId = id.parse().context("a member id is not a hex number")?;
            members.push(Member { id, part });
            if id != self.me {
                peers.insert(id, Peer { key, addresses });
            } else if key != self.key {
                bail!("the group expects another key for this computer");
            } else if part != self.part {
                bail!("the group expects another part from this computer");
            } else {
                found = true;
            }
        }
        if !found {
            bail!("this computer is not in the group");
        }
        Ok((members, peers))
    }

    fn has_ended(&self) -> bool {
        let over =
            |(time, instant)| seconds(SystemTime::now()) >= time || Instant::now() >= instant;
        self.ends.is_some_and(over)
    }

    fn renew(&mut self, list: &MemberList) {
        self.number = list.number;
        self.ends = Some((list.valid_until, Instant::now() + LONGEST));
    }
}

/// Work until `stop` is ready.
pub async fn run(options: Options, stop: impl Future<Output = ()>) -> Result<()> {
    let mut stop = std::pin::pin!(stop);
    let Options {
        group,
        config: mine,
        events,
        status,
        through,
        mut leave,
        owner_first,
    } = options;
    let me: MemberId = mine
        .member
        .parse()
        .context("the member id is not a hex number")?;
    let key = vorqify_network::load_or_create_key(&mine.key)?;
    // Only encrypted connections may leave this computer.
    for address in [mine.engine, mine.engine_out]
        .into_iter()
        .chain(mine.status)
    {
        if !address.ip().is_loopback() {
            bail!("{address} must be on this computer, because it has no protection");
        }
    }

    let mut saved = SavedData::new(&mine.saved_data)?;

    // Who is in the group?
    let (lists_in, mut lists) = unbounded_channel();
    let public_relays = group.as_ref().is_some_and(|g| g.public_relays);
    let first = match (group, mine.server) {
        (Some(group), None) => MemberList {
            number: 0,
            issued: 0,
            valid_until: 0,
            parts: group.members.iter().map(|m| m.part + 1).max().unwrap_or(0),
            places: group.places,
            members: group.members,
            model: String::new(),
            relays: group.relays,
        },
        (None, Some(server)) => {
            tokio::spawn(server::follow(server, key.clone(), lists_in.clone()));
            tokio::select! {
                () = &mut stop => return Ok(()),
                list = lists.recv() => list.context("no list of members")?,
            }
        }
        _ => bail!("the members come either from a group file or from a server"),
    };
    if mine.model.as_ref().is_some_and(|m| *m != first.model) {
        bail!("the group runs another model");
    }
    let my_part = first
        .members
        .iter()
        .find(|m| m.key == key.public())
        .context("this computer is not in the group")?
        .part;
    let mut group = Membership {
        me,
        key: key.public(),
        part: my_part,
        number: 0,
        ends: None,
    };
    if first.number > 0 {
        group.renew(&first);
    }
    let mut relays = first.relays;
    let (members, peers) = group.read(first.members)?;
    let last_part = first.parts.saturating_sub(1);
    let role = match my_part {
        0 => Role::First,
        part if part == last_part => Role::Last,
        _ => Role::Middle,
    };

    let mut config = Config::new(me, members);
    config.parts = first.parts;
    config.places = first.places;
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
        relays: if public_relays {
            Relays::Public
        } else if relays.is_empty() {
            Relays::None
        } else {
            Relays::Own(read_relays(&relays)?)
        },
        peers,
        conditions: Conditions {
            delay: Duration::from_secs_f64(mine.test_delay_ms / 1000.0),
            mbps: mine.test_mbps,
        },
    };
    let mut net = Network::start(settings, sender.clone()).await?;
    if let Some(address) = mine.public {
        net.reachable_at(address).await;
    }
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
    if let Some(address) = mine.status {
        let listener = TcpListener::bind(address)
            .await
            .context("cannot open the status port")?;
        tokio::spawn(serve_status(listener, status.subscribe()));
    }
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
    let (mut internet, mut slowed) = (Internet::default(), false);
    let mut look = tokio::time::interval(internet::LOOK_EVERY);
    look.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut leaving = false;
    let mut known_routes = BTreeMap::new();
    let mut known_relayed = BTreeSet::new();
    let mut clock = tokio::time::interval(TICK);
    clock.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        let mut event = tokio::select! {
            () = &mut stop => {
                // So that nobody has to wait for us. Those who are gone do not answer.
                let _ = timeout(GOODBYE, net.close()).await;
                return Ok(());
            }
            Ok(_) = leave.wait_for(|leave| *leave), if !leaving => {
                leaving = true;
                Event::Leave
            }
            _ = look.tick(), if owner_first => {
                let needed = internet.look(started.elapsed(), net.sent());
                if needed == slowed {
                    continue;
                }
                slowed = needed;
                eprintln!("The owner {} the internet", if needed { "needs" } else { "no longer needs" });
                net.limit(needed.then_some(internet::SLOW_MBPS));
                Event::Spare(needed)
            }
            Some(list) = lists.recv() => {
                if (list.parts, list.places, &list.model) != (first.parts, first.places, &first.model) {
                    bail!("the group has changed, please start again");
                }
                if list.relays != relays {
                    if list.relays.is_empty() || relays.is_empty() {
                        bail!("the relays have changed, please start again");
                    }
                    net.set_relays(read_relays(&list.relays)?).await?;
                    relays.clone_from(&list.relays);
                }
                group.renew(&list);
                let (members, peers) = group.read(list.members)?;
                net.set_peers(peers);
                Event::Members(members)
            }
            _ = clock.tick() => {
                if group.has_ended() {
                    // Without a valid list we know nobody.
                    eprintln!("The list of members is no longer valid");
                    group.ends = None;
                    net.set_peers(BTreeMap::new());
                    Event::Members(vec![Member { id: me, part: my_part }])
                } else {
                    let relayed = |(id, route)| (route == Route::Relay).then_some(id);
                    let now: BTreeSet<_> = net.routes().into_iter().filter_map(relayed).collect();
                    if now == known_relayed {
                        Event::Tick
                    } else {
                        known_relayed.clone_from(&now);
                        Event::Relayed(now)
                    }
                }
            }
            event = inbox.recv() => event.context("the network stopped")?,
        };
        saved.save(&mut event);
        let ticked = matches!(event, Event::Tick);
        let wanted = through.borrow().as_ref().and_then(|id| id.parse().ok());
        node.go_through(wanted);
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
            saved.clean_up();
            let down = node.down().iter().map(ToString::to_string).collect();
            let routes: BTreeMap<_, _> = net.routes().into_iter().collect();
            if let Some(log) = &mut log
                && routes != known_routes
            {
                for (member, route) in &routes {
                    if known_routes.get(member) != Some(route) {
                        let (event, member) = ("route", member.to_string());
                        write_note(
                            log,
                            me,
                            &RouteNote {
                                event,
                                member,
                                route,
                            },
                        )?;
                    }
                }
                known_routes.clone_from(&routes);
            }
            let routes = routes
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
                idle: node.is_idle(),
                complete: node.is_complete(),
                slowed,
                down,
                routes,
                delays,
                list: group.number,
                addresses: net.addresses(),
            });
        }
    }
}

fn read_relays(addresses: &[String]) -> Result<Vec<Relay>> {
    let read = |address: &String| {
        address
            .parse::<Relay>()
            .context("a relay's address makes no sense")
    };
    addresses.iter().map(read).collect()
}

/// Somebody wants the program to end.
pub async fn stop_signal() {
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

/// How another member is reached now. No internet address, only relay or direct.
#[derive(Serialize)]
struct RouteNote<'a> {
    event: &'static str,
    member: String,
    route: &'a Route,
}

fn write_note(log: &mut std::fs::File, me: MemberId, note: &impl Serialize) -> Result<()> {
    #[derive(Serialize)]
    struct Line<'a, N: Serialize> {
        time: f64,
        at: String,
        #[serde(flatten)]
        note: &'a N,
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
