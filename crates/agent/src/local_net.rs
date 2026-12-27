//! Connections between routers on ONE computer, for tests.
//!
//! There is no encryption, and everybody is believed, so the router refuses all
//! addresses outside this computer. `crates/network` will replace this module
//! (task D1). A delay and an upload speed can be made up, to feel like the
//! internet.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::tcp::OwnedWriteHalf;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::{Instant, sleep, sleep_until, timeout};
use vorqify_router::{Control, Event, LinkId, LinkMessage, MemberId, Open};

/// The engine's largest message, and some room for our own numbers.
const MAX_MESSAGE: usize = 65 * 1024 * 1024;
const HELLO_TIMEOUT: Duration = Duration::from_secs(10);
const RECONNECT_AFTER: Duration = Duration::from_millis(500);
/// Names of links that others opened, see [`LinkId`].
const FROM_OUTSIDE: u64 = 1 << 63;

#[derive(Clone, Copy)]
pub struct Conditions {
    /// For each trip.
    pub delay: Duration,
    /// Upload speed of each connection. 0 means no limit.
    pub mbps: f64,
}

/// The first message on every connection.
#[derive(Serialize, Deserialize)]
struct Hello {
    from: MemberId,
    /// `None` for the connection that carries [`Control`] messages.
    open: Option<Open>,
}

pub struct LocalNet {
    me: MemberId,
    addresses: BTreeMap<MemberId, SocketAddr>,
    conditions: Conditions,
    events: UnboundedSender<Event>,
    controls: BTreeMap<MemberId, UnboundedSender<Control>>,
    links: BTreeMap<LinkId, UnboundedSender<LinkMessage>>,
    /// Links that others opened, on their way to the main loop.
    arrived: UnboundedReceiver<(LinkId, UnboundedSender<LinkMessage>)>,
}

impl LocalNet {
    pub async fn start(
        me: MemberId,
        addresses: BTreeMap<MemberId, SocketAddr>,
        conditions: Conditions,
        events: UnboundedSender<Event>,
    ) -> Result<Self> {
        let address = addresses.get(&me).context("no address for this member")?;
        let listener = TcpListener::bind(address)
            .await
            .context("cannot open the router's port")?;
        let (arrive, arrived) = unbounded_channel();
        tokio::spawn(accept(listener, conditions, events.clone(), arrive));
        let mut controls = BTreeMap::new();
        for (&member, &address) in addresses.iter().filter(|(id, _)| **id != me) {
            let (sender, receiver) = unbounded_channel();
            controls.insert(member, sender);
            let events = events.clone();
            tokio::spawn(keep_control(
                me, member, address, conditions, receiver, events,
            ));
        }
        Ok(Self {
            me,
            addresses,
            conditions,
            events,
            controls,
            links: BTreeMap::new(),
            arrived,
        })
    }

    pub fn control(&self, to: MemberId, message: Control) {
        if let Some(control) = self.controls.get(&to) {
            let _ = control.send(message);
        }
    }

    pub fn open(&mut self, link: LinkId, to: MemberId, open: Open) {
        let Some(&address) = self.addresses.get(&to) else {
            return;
        };
        let (sender, messages) = unbounded_channel();
        self.links.insert(link, sender);
        let (conditions, events) = (self.conditions, self.events.clone());
        let hello = Hello {
            from: self.me,
            open: Some(open),
        };
        tokio::spawn(async move {
            let _ = open_link(link, address, conditions, &hello, messages, &events).await;
            let _ = events.send(Event::LinkClosed(link));
        });
    }

    pub fn send(&mut self, link: LinkId, message: LinkMessage) {
        self.collect_arrived();
        if let Some(sender) = self.links.get(&link) {
            let _ = sender.send(message);
        }
    }

    /// Close after everything was sent.
    pub fn close(&mut self, link: LinkId) {
        self.collect_arrived();
        self.links.remove(&link);
    }

    fn collect_arrived(&mut self) {
        while let Ok((link, sender)) = self.arrived.try_recv() {
            self.links.insert(link, sender);
        }
    }
}

// ---- connections we open

async fn open_link(
    link: LinkId,
    address: SocketAddr,
    conditions: Conditions,
    hello: &Hello,
    messages: UnboundedReceiver<LinkMessage>,
    events: &UnboundedSender<Event>,
) -> Result<()> {
    sleep(conditions.delay * 2).await; // greeting each other takes a round trip
    let stream = TcpStream::connect(address).await?;
    stream.set_nodelay(true)?;
    let (reading, writing) = stream.into_split();
    let first = encode(hello)?;
    tokio::spawn(write(writing, conditions, Some(first), messages));
    read_link(link, BufReader::new(reading), events).await
}

/// Keep a connection for control messages to one member.
async fn keep_control(
    me: MemberId,
    member: MemberId,
    address: SocketAddr,
    conditions: Conditions,
    mut messages: UnboundedReceiver<Control>,
    events: UnboundedSender<Event>,
) {
    let conditions = Conditions {
        mbps: 0.0,
        ..conditions
    };
    while !messages.is_closed() {
        if let Ok(stream) = TcpStream::connect(address).await {
            let _ = stream.set_nodelay(true);
            let (mut reading, writing) = stream.into_split();
            let (sender, receiver) = unbounded_channel();
            let first = encode(&Hello {
                from: me,
                open: None,
            })
            .ok();
            tokio::spawn(write(writing, conditions, first, receiver));
            let mut byte = [0];
            loop {
                tokio::select! {
                    message = messages.recv() => match message {
                        Some(message) => { let _ = sender.send(message); }
                        None => return,
                    },
                    // The other side never writes here, so this means "closed".
                    _ = reading.read(&mut byte) => break,
                }
            }
            let _ = events.send(Event::PeerLost(member));
        }
        sleep(RECONNECT_AFTER).await;
        while messages.try_recv().is_ok() {} // too old to be useful
    }
}

// ---- connections others open

async fn accept(
    listener: TcpListener,
    conditions: Conditions,
    events: UnboundedSender<Event>,
    arrive: UnboundedSender<(LinkId, UnboundedSender<LinkMessage>)>,
) {
    let count = Arc::new(AtomicU64::new(0));
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            sleep(RECONNECT_AFTER).await;
            continue;
        };
        let link = LinkId(FROM_OUTSIDE | count.fetch_add(1, Ordering::Relaxed));
        let (events, arrive) = (events.clone(), arrive.clone());
        tokio::spawn(async move {
            let _ = serve(stream, link, conditions, &events, &arrive).await;
        });
    }
}

async fn serve(
    stream: TcpStream,
    link: LinkId,
    conditions: Conditions,
    events: &UnboundedSender<Event>,
    arrive: &UnboundedSender<(LinkId, UnboundedSender<LinkMessage>)>,
) -> Result<()> {
    stream.set_nodelay(true)?;
    let (reading, writing) = stream.into_split();
    let mut reading = BufReader::new(reading);
    let Hello { from, open } = timeout(HELLO_TIMEOUT, read(&mut reading)).await??;
    let Some(open) = open else {
        loop {
            let message = read(&mut reading).await?;
            events.send(Event::Control { from, message })?;
        }
    };
    let (sender, messages) = unbounded_channel();
    // The main loop must know the sender before it hears of the link.
    arrive.send((link, sender))?;
    events.send(Event::LinkOpened { link, from, open })?;
    tokio::spawn(write(writing, conditions, None, messages));
    let result = read_link(link, reading, events).await;
    events.send(Event::LinkClosed(link))?;
    result
}

// ---- messages

async fn read_link(
    link: LinkId,
    mut reading: impl AsyncRead + Unpin,
    events: &UnboundedSender<Event>,
) -> Result<()> {
    loop {
        let message = read(&mut reading).await?;
        events.send(Event::LinkMessage { link, message })?;
    }
}

async fn read<T: DeserializeOwned>(reading: &mut (impl AsyncRead + Unpin)) -> Result<T> {
    let size = reading.read_u32_le().await? as usize;
    if size > MAX_MESSAGE {
        bail!("a message of {size} bytes is too long");
    }
    let mut data = vec![0; size];
    reading.read_exact(&mut data).await?;
    Ok(postcard::from_bytes(&data)?)
}

fn encode(message: &impl Serialize) -> Result<Vec<u8>> {
    let mut data = postcard::to_extend(message, vec![0; 4])?;
    let size = u32::try_from(data.len() - 4)?;
    data[..4].copy_from_slice(&size.to_le_bytes());
    Ok(data)
}

/// Write in order, with the made-up delay and speed, until the sender is dropped.
async fn write<T: Serialize + Send + 'static>(
    mut writing: OwnedWriteHalf,
    conditions: Conditions,
    first: Option<Vec<u8>>,
    mut messages: UnboundedReceiver<T>,
) {
    let (queue, mut due) = unbounded_channel::<(Instant, Vec<u8>)>();
    let pace = async move {
        let mut free_at = Instant::now();
        let mut push = |data: Vec<u8>| {
            let bits = data.len() as f64 * 8.0;
            let sending = if conditions.mbps > 0.0 {
                bits / (conditions.mbps * 1e6)
            } else {
                0.0
            };
            free_at = free_at.max(Instant::now()) + Duration::from_secs_f64(sending);
            queue.send((free_at + conditions.delay, data)).is_ok()
        };
        if let Some(first) = first {
            push(first);
        }
        while let Some(message) = messages.recv().await {
            let Ok(data) = encode(&message) else { return };
            if !push(data) {
                return;
            }
        }
    };
    let send = async move {
        while let Some((at, data)) = due.recv().await {
            sleep_until(at).await;
            if writing.write_all(&data).await.is_err() {
                return;
            }
        }
        sleep(conditions.delay).await;
        let _ = writing.shutdown().await;
    };
    tokio::join!(pace, send);
}
