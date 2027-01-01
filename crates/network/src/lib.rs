//! Encrypted connections between the routers of a group.
//!
//! Every computer has a secret key. Its public key is its address, and the
//! encryption proves that the other side holds the secret one. Only the keys in
//! the list of members are accepted, everybody else is turned away.
//!
//! Two computers share one connection, whoever opened it. Inside it, each link (one
//! step of one question) has its own stream, so a big message of one question does
//! not hold up another. Pings have a stream of their own that always goes first.
//!
//! [iroh](https://docs.rs/iroh) finds the way to the other computer: directly where
//! possible, and through a relay until then. A relay sees only encrypted data.

pub mod http;
mod key;
mod wire;

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use iroh::endpoint::{
    Connection, Incoming, PortmapperConfig, QuicTransportConfig, RecvStream, SendStream, presets,
};
use iroh::tls::CaTlsConfig;
use iroh::{Endpoint, EndpointAddr, RelayConfig, RelayMode, RelayUrl};
use serde::Serialize;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::{sleep, timeout};
use vorqify_router::{Control, Event, LinkId, LinkMessage, MemberId, Open};

use wire::Pace;

pub use iroh::{PublicKey, SecretKey};
pub use key::load_or_create as load_or_create_key;
pub use vorqify_messages::{members, orders, questions, signature};

/// Changes when routers of different versions cannot talk to each other.
const PROTOCOL: &[u8] = b"vorqify/router/2";
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const DIAL_EVERY: Duration = Duration::from_millis(500);
const DIAL_EVERY_LATER: Duration = Duration::from_secs(3);
/// A silent connection is closed after this long. The router notices silence
/// earlier, but gives a short interruption the chance to pass.
const IDLE_TIMEOUT: Duration = Duration::from_secs(6);
/// With more than one relay, we give up a connection through a relay after this long, and
/// call again through another one. Longer than two signs of life.
const RELAY_SILENT: Duration = Duration::from_millis(2500);
/// Data on its way to one member, in bytes. Enough for 100 Mbit/s over long distances,
/// and a new limit works soon.
const SEND_WINDOW: u64 = 2 * 1024 * 1024;
/// What the headers of one packet add, about.
const HEADERS: u64 = 42;
const KEEP_ALIVE: Duration = Duration::from_secs(1);
/// Two calls within this time were made at the same time.
const CROSSED_CALLS: Duration = Duration::from_secs(3);
/// Our half of a link was closed. The other half may take this long.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(10);
/// Links that one member can have open to us at the same time.
const MAX_LINKS: u32 = 128;
/// Names of links that others opened, see [`LinkId`].
const FROM_OUTSIDE: u64 = 1 << 63;

/// Reasons for closing a connection.
const STRANGER: u32 = 1;
const DUPLICATE: u32 = 2;
const NOT_A_MEMBER: &[u8] = b"not a member of this group";

pub struct Settings {
    pub key: SecretKey,
    /// Listen here. `None` means every address of this computer, on any free port.
    pub listen: Option<SocketAddr>,
    pub relays: Relays,
    /// Everybody else in the group.
    pub peers: BTreeMap<MemberId, Peer>,
    pub conditions: Conditions,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    pub key: PublicKey,
    /// Where it was seen. May be empty with relays.
    pub addresses: Vec<SocketAddr>,
}

/// How to find members whose address is not known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Relays {
    /// Not at all. Nothing outside the group is contacted.
    None,
    /// The free relays and the address book of iroh's makers. For tests only.
    Public,
    Own(Vec<Relay>),
}

/// Where a relay is: `https://relay.example.com`, or `https://relay.example.com:8443?udp=9000`
/// if it tells computers their public address on another UDP port than 7842.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relay {
    pub url: RelayUrl,
    /// `None` means the usual port.
    pub udp: Option<u16>,
}

impl FromStr for Relay {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let (url, udp) = match text.split_once('?') {
            None => (text, None),
            Some((url, setting)) => {
                let port = setting.strip_prefix("udp=").and_then(|p| p.parse().ok());
                let port = port.filter(|p| *p != 0);
                (url, Some(port.context("after ? comes udp= and a port")?))
            }
        };
        let url = url.parse().context("this is no web address")?;
        Ok(Self { url, udp })
    }
}

impl From<&Relay> for RelayConfig {
    fn from(relay: &Relay) -> Self {
        let mut config = Self::from(relay.url.clone());
        if let (Some(port), Some(quic)) = (relay.udp, &mut config.quic) {
            quic.port = port;
        }
        config
    }
}

/// Made-up delay and speed, for tests on one computer.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Conditions {
    /// For each trip.
    pub delay: Duration,
    /// Upload speed of each link. 0 means no limit.
    pub mbps: f64,
}

/// The way data takes to another member now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Route {
    None,
    Relay,
    Direct,
}

/// The connection to one member.
struct Line {
    member: MemberId,
    key: PublicKey,
    /// Where to call. Can change while we are connected.
    address: Mutex<EndpointAddr>,
    /// When both sides call at the same time, the call of the lower key counts.
    we_go_first: bool,
    current: Mutex<Option<Current>>,
    /// The member has left the group. Never set back.
    removed: AtomicBool,
}

struct Current {
    connection: Connection,
    since: Instant,
    first_choice: bool,
    control: UnboundedSender<Control>,
}

struct Shared {
    lines: RwLock<BTreeMap<MemberId, Arc<Line>>>,
    conditions: Conditions,
    pace: Pace,
    /// Bytes on connections that have ended.
    sent_before: AtomicU64,
    events: UnboundedSender<Event>,
    arrive: UnboundedSender<(LinkId, UnboundedSender<LinkMessage>)>,
    arrived: AtomicU64,
}

pub struct Network {
    endpoint: Endpoint,
    relays: Relays,
    shared: Arc<Shared>,
    links: BTreeMap<LinkId, UnboundedSender<LinkMessage>>,
    /// Links that others opened, on their way to the main loop.
    arrived: UnboundedReceiver<(LinkId, UnboundedSender<LinkMessage>)>,
}

impl Network {
    pub async fn start(settings: Settings, events: UnboundedSender<Event>) -> Result<Self> {
        let Settings {
            key,
            listen,
            relays,
            peers,
            conditions,
        } = settings;
        let endpoint = bind(key, listen, &relays).await?;

        let (arrive, arrived) = unbounded_channel();
        let shared = Arc::new(Shared {
            lines: RwLock::default(),
            conditions,
            pace: Pace::default(),
            sent_before: AtomicU64::new(0),
            events,
            arrive,
            arrived: AtomicU64::new(0),
        });
        tokio::spawn(accept(endpoint.clone(), Arc::clone(&shared)));
        let network = Self {
            endpoint,
            relays,
            shared,
            links: BTreeMap::new(),
            arrived,
        };
        network.set_peers(peers);
        Ok(network)
    }

    /// Replace the list of members. Connections to those who stay are kept, all
    /// others are closed at once, without [`Event::PeerLost`].
    pub fn set_peers(&self, peers: BTreeMap<MemberId, Peer>) {
        let mut lines = self.shared.lines_mut();
        lines.retain(|member, line| {
            let peer = peers.get(member).filter(|peer| peer.key == line.key);
            match peer {
                Some(peer) => *line.address() = self.address(peer),
                None => line.remove(),
            }
            peer.is_some()
        });
        for (member, peer) in peers {
            if lines.contains_key(&member) {
                continue;
            }
            let line = Arc::new(Line {
                member,
                key: peer.key,
                address: Mutex::new(self.address(&peer)),
                we_go_first: self.endpoint.id().as_bytes() < peer.key.as_bytes(),
                current: Mutex::new(None),
                removed: AtomicBool::new(false),
            });
            lines.insert(member, Arc::clone(&line));
            let shared = Arc::clone(&self.shared);
            let anywhere = self.relays != Relays::None;
            tokio::spawn(keep_calling(self.endpoint.clone(), shared, line, anywhere));
        }
    }

    fn address(&self, peer: &Peer) -> EndpointAddr {
        let mut address = EndpointAddr::new(peer.key);
        for ip in &peer.addresses {
            address = address.with_ip_addr(*ip);
        }
        if let Relays::Own(relays) = &self.relays {
            for relay in relays {
                address = address.with_relay_url(relay.url.clone());
            }
        }
        address
    }

    /// Use these relays from now on. Works only if it started with relays of our own.
    /// Call [`set_peers`](Self::set_peers) after it.
    pub async fn set_relays(&mut self, new: Vec<Relay>) -> Result<()> {
        let Relays::Own(old) = &mut self.relays else {
            bail!("this network has no relays of its own");
        };
        for relay in &new {
            if !old.contains(relay) {
                let config = Arc::new(relay.into());
                self.endpoint.insert_relay(relay.url.clone(), config).await;
            }
        }
        for relay in &*old {
            if !new.iter().any(|r| r.url == relay.url) {
                self.endpoint.remove_relay(&relay.url).await;
            }
        }
        *old = new;
        Ok(())
    }

    /// Say goodbye to everybody.
    pub async fn close(&self) {
        self.endpoint.close().await;
    }

    pub fn control(&self, to: MemberId, message: Control) {
        if let Some(line) = self.shared.line(to)
            && let Some(current) = &*line.current()
        {
            let _ = current.control.send(message);
        }
    }

    pub fn open(&mut self, link: LinkId, to: MemberId, open: Open) {
        let line = self.shared.line(to);
        let connection = line.and_then(|l| Some(l.current().as_ref()?.connection.clone()));
        let Some(connection) = connection else {
            let _ = self.shared.events.send(Event::LinkClosed(link));
            return;
        };
        let (sender, messages) = unbounded_channel();
        self.links.insert(link, sender);
        let shared = Arc::clone(&self.shared);
        tokio::spawn(async move {
            let _ = async {
                let (writing, reading) = connection.open_bi().await?;
                let first = wire::encode(&open)?;
                serve_link(link, writing, reading, Some(first), messages, &shared).await
            }
            .await;
            let _ = shared.events.send(Event::LinkClosed(link));
        });
    }

    pub fn send(&mut self, link: LinkId, message: LinkMessage) {
        self.collect_arrived();
        if let Some(sender) = self.links.get(&link) {
            let _ = sender.send(message);
        }
    }

    /// Close after everything was sent.
    pub fn close_link(&mut self, link: LinkId) {
        self.collect_arrived();
        self.links.remove(&link);
    }

    /// The internet sends everything for this address to our port. A computer at home finds
    /// its address by itself, but in a data center only the administrator may know it.
    pub async fn reachable_at(&self, address: SocketAddr) {
        self.endpoint.add_external_addr(address).await;
    }

    /// Where other members can reach this computer, as far as it knows.
    pub fn addresses(&self) -> Vec<SocketAddr> {
        self.endpoint.addr().ip_addrs().copied().collect()
    }

    pub fn routes(&self) -> Vec<(MemberId, Route)> {
        let lines = self.shared.lines();
        lines.values().map(|l| (l.member, l.route())).collect()
    }

    /// How fast all links together may send, in Mbit/s. `None` means no limit.
    pub fn limit(&self, mbps: Option<f64>) {
        self.shared.pace.limit(mbps);
    }

    /// About how many bytes this computer has sent to other members.
    pub fn sent(&self) -> u64 {
        let on_line = |line: &Arc<Line>| {
            let current = line.current();
            current.as_ref().map_or(0, |c| sent_on(&c.connection))
        };
        let now: u64 = self.shared.lines().values().map(on_line).sum();
        now + self.shared.sent_before.load(Ordering::Relaxed)
    }

    fn collect_arrived(&mut self) {
        while let Ok((link, sender)) = self.arrived.try_recv() {
            self.links.insert(link, sender);
        }
    }
}

/// Without this, the tasks in the background would go on, and fight for connections
/// with the next network that uses the same key.
impl Drop for Network {
    fn drop(&mut self) {
        let endpoint = self.endpoint.clone();
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move { endpoint.close().await });
        }
    }
}

impl Shared {
    fn lines(&self) -> RwLockReadGuard<'_, BTreeMap<MemberId, Arc<Line>>> {
        self.lines.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn lines_mut(&self) -> RwLockWriteGuard<'_, BTreeMap<MemberId, Arc<Line>>> {
        self.lines.write().unwrap_or_else(PoisonError::into_inner)
    }

    fn line(&self, member: MemberId) -> Option<Arc<Line>> {
        self.lines().get(&member).cloned()
    }
}

impl Line {
    fn remove(&self) {
        let mut current = self.current();
        self.removed.store(true, Ordering::Relaxed);
        if let Some(old) = current.take() {
            old.connection.close(STRANGER.into(), NOT_A_MEMBER);
        }
    }

    /// Whoever listens to this connection then says that it is lost.
    fn close(&self, reason: &[u8]) {
        if let Some(current) = &*self.current() {
            current.connection.close(0u32.into(), reason);
        }
    }

    fn is_removed(&self) -> bool {
        self.removed.load(Ordering::Relaxed)
    }

    fn current(&self) -> MutexGuard<'_, Option<Current>> {
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn address(&self) -> MutexGuard<'_, EndpointAddr> {
        self.address.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_connected(&self) -> bool {
        self.current()
            .as_ref()
            .is_some_and(|c| c.connection.close_reason().is_none())
    }

    fn route(&self) -> Route {
        let current = self.current();
        let Some(current) = &*current else {
            return Route::None;
        };
        if current.connection.close_reason().is_some() {
            return Route::None;
        }
        let direct = current
            .connection
            .paths()
            .iter()
            .any(|p| p.is_selected() && p.is_ip());
        if direct { Route::Direct } else { Route::Relay }
    }
}

fn sent_on(connection: &Connection) -> u64 {
    let sent = connection.stats().udp_tx;
    sent.bytes + sent.datagrams * HEADERS
}

async fn bind(key: SecretKey, listen: Option<SocketAddr>, relays: &Relays) -> Result<Endpoint> {
    let transport = QuicTransportConfig::builder()
        .max_idle_timeout(Some(IDLE_TIMEOUT.try_into()?))
        .keep_alive_interval(KEEP_ALIVE)
        .send_window(SEND_WINDOW)
        .max_concurrent_bidi_streams(MAX_LINKS.into())
        .build();
    let mut builder = match relays {
        Relays::None => Endpoint::builder(presets::Minimal)
            .relay_mode(RelayMode::Disabled)
            .portmapper_config(PortmapperConfig::Disabled),
        Relays::Public => Endpoint::builder(presets::N0),
        Relays::Own(relays) => {
            let relays = relays.iter().map(RelayConfig::from).collect();
            Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Custom(relays))
        }
    };
    builder = builder
        // The same as for our own requests to web servers.
        .ca_tls_config(CaTlsConfig::system())
        .secret_key(key)
        .alpns(vec![PROTOCOL.to_vec()])
        .transport_config(transport);
    if let Some(address) = listen {
        builder = builder.clear_ip_transports().bind_addr(address)?;
    }
    builder
        .bind()
        .await
        .context("cannot open the port for other members")
}

// ---- connections

async fn accept(endpoint: Endpoint, shared: Arc<Shared>) {
    while let Some(incoming) = endpoint.accept().await {
        let shared = Arc::clone(&shared);
        tokio::spawn(async move {
            let _ = admit(incoming, &shared).await;
        });
    }
}

async fn admit(incoming: Incoming, shared: &Arc<Shared>) -> Result<()> {
    let connection = timeout(HANDSHAKE_TIMEOUT, async { incoming.await }).await??;
    // The handshake has proved that the caller holds this key.
    let key = connection.remote_id();
    let line = shared.lines().values().find(|l| l.key == key).cloned();
    let Some(line) = line else {
        connection.close(STRANGER.into(), NOT_A_MEMBER);
        bail!("a stranger");
    };
    use_connection(shared, &line, connection, false);
    Ok(())
}

/// Call a member whenever there is no connection. Without any address there is
/// nobody to call, except if we can look `anywhere`. But they can call us.
async fn keep_calling(endpoint: Endpoint, shared: Arc<Shared>, line: Arc<Line>, anywhere: bool) {
    if !line.we_go_first {
        sleep(DIAL_EVERY * 2).await; // most of the time, they call first
    }
    let mut failures = 0;
    let mut heard = Heard::default();
    while !endpoint.is_closed() && !line.is_removed() {
        let address = line.address().clone();
        if address.relay_urls().count() > 1 && heard.silent_relay(&line) {
            // A new call would take the same way as long as this connection exists.
            line.close(b"the relay is silent");
        }
        if line.is_connected() || address.is_empty() && !anywhere {
            failures = 0;
        } else {
            let call = endpoint.connect(address, PROTOCOL);
            match timeout(HANDSHAKE_TIMEOUT, call).await {
                Ok(Ok(connection)) => use_connection(&shared, &line, connection, true),
                _ => failures += 1,
            }
        }
        sleep(if failures > 10 {
            DIAL_EVERY_LATER
        } else {
            DIAL_EVERY
        })
        .await;
    }
}

/// When we last heard something on the connection to a member.
#[derive(Default)]
struct Heard(Option<(usize, u64, Instant)>);

impl Heard {
    /// Is the member connected through a relay, and silent for too long?
    fn silent_relay(&mut self, line: &Line) -> bool {
        let now = line.current().as_ref().map(|c| {
            let bytes = c.connection.stats().udp_rx.bytes;
            (c.connection.stable_id(), bytes)
        });
        let Some((id, bytes)) = now else {
            return false;
        };
        let since = match self.0 {
            Some((old, before, since)) if (old, before) == (id, bytes) => since,
            _ => Instant::now(),
        };
        self.0 = Some((id, bytes, since));
        since.elapsed() > RELAY_SILENT && line.route() == Route::Relay
    }
}

fn use_connection(shared: &Arc<Shared>, line: &Arc<Line>, connection: Connection, we_called: bool) {
    let first_choice = we_called == line.we_go_first;
    let (control, messages) = unbounded_channel();
    let mut current = line.current();
    if line.is_removed() {
        connection.close(STRANGER.into(), NOT_A_MEMBER);
        return;
    }
    if let Some(old) = &*current {
        let alive = old.connection.close_reason().is_none();
        // Later, a new call means that they have lost the old connection, for example
        // because their program crashed and started again.
        let same_time = old.since.elapsed() < CROSSED_CALLS;
        if alive && same_time && old.first_choice && !first_choice {
            connection.close(DUPLICATE.into(), b"already connected");
            return;
        }
        old.connection
            .close(DUPLICATE.into(), b"replaced by a new connection");
    }
    *current = Some(Current {
        connection: connection.clone(),
        since: Instant::now(),
        first_choice,
        control,
    });
    drop(current);

    let (shared, line) = (Arc::clone(shared), Arc::clone(line));
    tokio::spawn(async move {
        let (id, member) = (connection.stable_id(), line.member);
        let _ = tokio::select! {
            result = send_control(&connection, messages, shared.conditions) => result,
            result = receive_control(&connection, member, &shared) => result,
            result = receive_links(&connection, member, &shared) => result,
        };
        connection.close(0u32.into(), b"");
        shared
            .sent_before
            .fetch_add(sent_on(&connection), Ordering::Relaxed);
        let mut current = line.current();
        let is_ours = |c: &Current| c.connection.stable_id() == id;
        if current.as_ref().is_some_and(is_ours) {
            *current = None;
            drop(current);
            let _ = shared.events.send(Event::PeerLost(member));
        }
    });
}

// ---- streams

async fn send_control(
    connection: &Connection,
    messages: UnboundedReceiver<Control>,
    conditions: Conditions,
) -> Result<()> {
    let writing = connection.open_uni().await?;
    writing.set_priority(1)?;
    let conditions = Conditions {
        mbps: 0.0,
        ..conditions
    };
    // Pings must not wait for anything.
    wire::write(writing, &Pace::default(), conditions, None, messages).await
}

async fn receive_control(connection: &Connection, from: MemberId, shared: &Shared) -> Result<()> {
    let mut reading = connection.accept_uni().await?;
    loop {
        let message = wire::read(&mut reading, wire::MAX_SMALL).await?;
        shared.events.send(Event::Control { from, message })?;
    }
}

async fn receive_links(
    connection: &Connection,
    from: MemberId,
    shared: &Arc<Shared>,
) -> Result<()> {
    loop {
        let (writing, mut reading) = connection.accept_bi().await?;
        let shared = Arc::clone(shared);
        tokio::spawn(async move {
            let link = LinkId(FROM_OUTSIDE | shared.arrived.fetch_add(1, Ordering::Relaxed));
            let first = wire::read(&mut reading, wire::MAX_SMALL);
            let Ok(Ok(open)) = timeout(HANDSHAKE_TIMEOUT, first).await else {
                return;
            };
            let (sender, messages) = unbounded_channel();
            // The main loop must know the sender before it hears of the link.
            let _ = shared.arrive.send((link, sender));
            let _ = shared.events.send(Event::LinkOpened { link, from, open });
            let _ = serve_link(link, writing, reading, None, messages, &shared).await;
            let _ = shared.events.send(Event::LinkClosed(link));
        });
    }
}

/// Carry the messages of one link, until both sides have closed it.
async fn serve_link(
    link: LinkId,
    writing: SendStream,
    mut reading: RecvStream,
    first: Option<Vec<u8>>,
    messages: UnboundedReceiver<LinkMessage>,
    shared: &Shared,
) -> Result<()> {
    let write = async {
        wire::write(writing, &shared.pace, shared.conditions, first, messages).await?;
        sleep(CLOSE_TIMEOUT).await;
        bail!("the other side did not close the link")
    };
    let read = async {
        loop {
            let message = wire::read(&mut reading, wire::MAX_MESSAGE).await?;
            shared.events.send(Event::LinkMessage { link, message })?;
        }
    };
    tokio::select! {
        result = write => result,
        result = read => result,
    }
}
