//! Real connections between routers, on this computer.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use iroh_relay::server::{Access, AccessControl, ClientRequest};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio::time::{Instant, sleep, timeout};
use vorqify_network::{Conditions, Network, Peer, Relay, Relays, Route, SecretKey, Settings};
use vorqify_router::{Control, Event, Frame, LinkId, LinkMessage, MemberId, Open, QuestionId};

const ALICE: MemberId = MemberId(1);
const BOB: MemberId = MemberId(2);
const STRANGER: MemberId = MemberId(3);

struct Router {
    net: Network,
    events: UnboundedReceiver<Event>,
}

/// A free port. Another program could take it in between, but that is unlikely.
fn address() -> SocketAddr {
    std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
}

fn peer((id, key, address): &(MemberId, &SecretKey, Option<SocketAddr>)) -> (MemberId, Peer) {
    let peer = Peer {
        key: key.public(),
        addresses: address.iter().copied().collect(),
    };
    (*id, peer)
}

async fn start(
    key: &SecretKey,
    listen: SocketAddr,
    relays: Relays,
    peers: &[(MemberId, &SecretKey, Option<SocketAddr>)],
) -> Router {
    let (sender, events) = unbounded_channel();
    let settings = Settings {
        key: key.clone(),
        listen: Some(listen),
        relays,
        peers: peers.iter().map(peer).collect::<BTreeMap<_, _>>(),
        conditions: Conditions::default(),
    };
    Router {
        net: Network::start(settings, sender).await.unwrap(),
        events,
    }
}

impl Router {
    async fn next(&mut self) -> Event {
        timeout(Duration::from_secs(10), self.events.recv())
            .await
            .unwrap()
            .unwrap()
    }

    /// Send pings until one comes back from the other side's own pings.
    async fn wait_for_ping(&mut self, other: &Router, to: MemberId) -> MemberId {
        let ping = Control::Ping { sent_ms: 0 };
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            other.net.control(to, ping.clone());
            if let Ok(Some(event)) = timeout(Duration::from_millis(50), self.events.recv()).await
                && let Event::Control { from, .. } = event
            {
                return from;
            }
        }
        panic!("no ping arrived");
    }
}

/// Two routers that know each other's key and address.
async fn pair() -> (Router, Router) {
    let (a, b) = (SecretKey::generate(), SecretKey::generate());
    let (at_a, at_b) = (address(), address());
    let alice = start(&a, at_a, Relays::None, &[(BOB, &b, Some(at_b))]).await;
    let bob = start(&b, at_b, Relays::None, &[(ALICE, &a, Some(at_a))]).await;
    settle(alice, bob).await
}

async fn settle(mut alice: Router, mut bob: Router) -> (Router, Router) {
    assert_eq!(bob.wait_for_ping(&alice, BOB).await, ALICE);
    assert_eq!(alice.wait_for_ping(&bob, ALICE).await, BOB);
    // Both may have called at the same time. Wait until one connection is left.
    sleep(Duration::from_secs(2)).await;
    while alice.events.try_recv().is_ok() || bob.events.try_recv().is_ok() {}
    (alice, bob)
}

fn open() -> Open {
    Open {
        question: QuestionId {
            leader: ALICE,
            request: 1,
            session: 1,
            round: 1,
        },
        part: 1,
        path: vec![ALICE, BOB],
        version: vec![1],
        initial: true,
        replies: 0,
    }
}

fn data(number: u64, size: usize) -> LinkMessage {
    let bytes: Vec<u8> = (0..size).map(|i| (i as u64 * 31 + number) as u8).collect();
    LinkMessage::Data {
        number,
        frame: Frame {
            data: bytes.into(),
            stop: false,
        },
    }
}

/// With a limit, all links together stay below it, and a short message does not wait
/// for a long one.
#[tokio::test]
async fn a_limit_counts_for_all_links() {
    let (mut alice, mut bob) = pair().await;
    alice.net.limit(Some(8.0)); // 1 MB a second
    let before = alice.net.sent();
    let start = Instant::now();
    for link in 1..=3 {
        alice.net.open(LinkId(link), BOB, open());
    }
    alice.net.send(LinkId(1), data(0, 1_000_000));
    alice.net.send(LinkId(2), data(0, 1_000_000));
    sleep(Duration::from_millis(200)).await;
    alice.net.send(LinkId(3), data(0, 1000));
    let mut arrived = Vec::new();
    while arrived.len() < 3 {
        if let Event::LinkMessage { message, .. } = bob.next().await {
            let LinkMessage::Data { frame, .. } = message else {
                panic!("{message:?}");
            };
            arrived.push((frame.data.load().unwrap().len(), start.elapsed()));
        }
    }
    let (first, last) = (arrived[0], arrived[2]);
    assert!(
        first.0 == 1000 && first.1 < Duration::from_millis(600),
        "{arrived:?}"
    );
    assert!(last.1 > Duration::from_millis(1700), "{arrived:?}");
    assert!(last.1 < Duration::from_millis(3000), "{arrived:?}");
    let sent = alice.net.sent() - before;
    assert!((2_000_000..2_300_000).contains(&sent), "{sent}");
}

#[tokio::test]
async fn a_link_carries_messages_both_ways_and_closes() {
    let (mut alice, mut bob) = pair().await;
    let link = LinkId(1);
    alice.net.open(link, BOB, open());
    // the last one is about as big as the engine allows
    let sizes = [0, 1, 70_000, 60 * 1024 * 1024];
    for (number, size) in sizes.into_iter().enumerate() {
        alice.net.send(link, data(number as u64, size));
    }

    let Event::LinkOpened {
        link: there,
        from,
        open: received,
    } = bob.next().await
    else {
        panic!("no link")
    };
    assert_eq!((from, received), (ALICE, open()));
    let accept = LinkMessage::Accept {
        have: 3,
        path: vec![],
    };
    bob.net.send(there, accept.clone());
    for (number, size) in sizes.into_iter().enumerate() {
        let Event::LinkMessage { link, message } = bob.next().await else {
            panic!("no message")
        };
        assert_eq!(link, there);
        assert!(
            message == data(number as u64, size),
            "message {number} has changed"
        );
    }
    let answer = alice.next().await;
    assert!(matches!(answer, Event::LinkMessage { message, .. } if message == accept));

    alice.net.close_link(link);
    assert!(matches!(bob.next().await, Event::LinkClosed(l) if l == there));
    bob.net.close_link(there);
    assert!(matches!(alice.next().await, Event::LinkClosed(l) if l == link));
    assert_eq!(alice.net.routes(), [(BOB, Route::Direct)]);
}

/// The stranger knows everything about Bob, but Bob does not know the stranger.
#[tokio::test]
async fn a_stranger_is_refused() {
    let (a, b, c) = (
        SecretKey::generate(),
        SecretKey::generate(),
        SecretKey::generate(),
    );
    let at_b = address();
    let mut bob = start(&b, at_b, Relays::None, &[(ALICE, &a, None)]).await;
    let mut stranger = start(&c, address(), Relays::None, &[(BOB, &b, Some(at_b))]).await;
    for number in 0..30 {
        stranger.net.control(BOB, Control::Ping { sent_ms: 0 });
        stranger.net.open(LinkId(number), BOB, open());
        sleep(Duration::from_millis(100)).await;
    }
    assert!(
        bob.events.try_recv().is_err(),
        "Bob heard something from a stranger"
    );
    assert_eq!(stranger.net.routes(), [(BOB, Route::None)]);
    while let Ok(event) = stranger.events.try_recv() {
        assert!(matches!(event, Event::LinkClosed(_) | Event::PeerLost(_)));
    }

    // Alice is still welcome.
    let alice = start(&a, address(), Relays::None, &[(BOB, &b, Some(at_b))]).await;
    assert_eq!(bob.wait_for_ping(&alice, BOB).await, ALICE);
}

/// The list of members changes while everything runs.
#[tokio::test]
async fn members_join_and_leave() {
    let [a, b, c] = [(); 3].map(|()| SecretKey::generate());
    let (at_a, at_b) = (address(), address());
    let alice = start(&a, at_a, Relays::None, &[(BOB, &b, Some(at_b))]).await;
    let bob = start(&b, at_b, Relays::None, &[(ALICE, &a, Some(at_a))]).await;
    let (mut alice, mut bob) = settle(alice, bob).await;
    alice.net.open(LinkId(1), BOB, open());
    assert!(matches!(bob.next().await, Event::LinkOpened { .. }));

    // Bob leaves. He still thinks that he is a member, and keeps trying.
    let list = |peers: &[(MemberId, &SecretKey, Option<SocketAddr>)]| {
        peers.iter().map(peer).collect::<BTreeMap<_, _>>()
    };
    alice.net.set_peers(BTreeMap::new());
    assert!(matches!(alice.next().await, Event::LinkClosed(LinkId(1))));
    for _ in 0..30 {
        bob.net.control(ALICE, Control::Ping { sent_ms: 0 });
        sleep(Duration::from_millis(100)).await;
    }
    assert!(alice.events.try_recv().is_err());
    assert_eq!(alice.net.routes(), []);
    assert_eq!(bob.net.routes(), [(ALICE, Route::None)]);

    // Another one joins, and then Bob comes back.
    let at_c = address();
    let carol = start(&c, at_c, Relays::None, &[(ALICE, &a, Some(at_a))]).await;
    let new = [(STRANGER, &c, Some(at_c)), (BOB, &b, Some(at_b))];
    alice.net.set_peers(list(&new[..1]));
    assert_eq!(alice.wait_for_ping(&carol, ALICE).await, STRANGER);
    alice.net.set_peers(list(&new));
    while alice.wait_for_ping(&bob, ALICE).await != BOB {}

    // Carol's connection stays, even when her address changes.
    sleep(Duration::from_secs(2)).await;
    while alice.events.try_recv().is_ok() {}
    alice
        .net
        .set_peers(list(&[(STRANGER, &c, Some(address()))]));
    sleep(Duration::from_secs(1)).await;
    let lost = std::iter::from_fn(|| alice.events.try_recv().ok())
        .any(|event| matches!(event, Event::PeerLost(_)));
    assert!(!lost);
    assert_eq!(alice.net.routes(), [(STRANGER, Route::Direct)]);
}

/// Somebody at Bob's address who does not have Bob's key.
#[tokio::test]
async fn an_impostor_is_not_trusted() {
    let (a, b, c) = (
        SecretKey::generate(),
        SecretKey::generate(),
        SecretKey::generate(),
    );
    let (at_a, at_b) = (address(), address());
    let _impostor = start(&c, at_b, Relays::None, &[(ALICE, &a, Some(at_a))]).await;
    let mut alice = start(&a, at_a, Relays::None, &[(BOB, &b, Some(at_b))]).await;
    sleep(Duration::from_secs(3)).await;
    assert!(alice.events.try_recv().is_err());
    assert_eq!(alice.net.routes(), [(BOB, Route::None)]);
}

/// Only one of the two can be called, like a computer behind a home router.
#[tokio::test]
async fn one_known_address_is_enough() {
    let (a, b) = (SecretKey::generate(), SecretKey::generate());
    let at_a = address();
    let alice = start(&a, at_a, Relays::None, &[(BOB, &b, None)]).await;
    let bob = start(&b, address(), Relays::None, &[(ALICE, &a, Some(at_a))]).await;
    let (mut alice, bob) = settle(alice, bob).await;
    // and still both can open links
    let mut bob = bob;
    alice.net.open(LinkId(1), BOB, open());
    assert!(matches!(
        bob.next().await,
        Event::LinkOpened { from: ALICE, .. }
    ));
    bob.net.open(LinkId(1), ALICE, open());
    assert!(matches!(
        alice.next().await,
        Event::LinkOpened { from: BOB, .. }
    ));
}

#[tokio::test]
async fn a_restarted_computer_is_found_again() {
    let (a, b) = (SecretKey::generate(), SecretKey::generate());
    let (at_a, at_b) = (address(), address());
    let alice = start(&a, at_a, Relays::None, &[(BOB, &b, Some(at_b))]).await;
    let bob = start(&b, at_b, Relays::None, &[(ALICE, &a, Some(at_a))]).await;
    let (mut alice, mut bob) = settle(alice, bob).await;
    alice.net.open(LinkId(1), BOB, open());
    assert!(matches!(bob.next().await, Event::LinkOpened { .. }));

    bob.net.close().await;
    drop(bob);
    let mut lost = [alice.next().await, alice.next().await].map(|e| format!("{e:?}"));
    lost.sort();
    assert_eq!(lost, ["LinkClosed(LinkId(1))", "PeerLost(2)"]);

    let bob = start(&b, address(), Relays::None, &[(ALICE, &a, Some(at_a))]).await;
    assert_eq!(alice.wait_for_ping(&bob, ALICE).await, BOB);
}

/// Without a connection, a link fails at once instead of waiting.
#[tokio::test]
async fn a_link_to_nobody_closes() {
    let (a, b) = (SecretKey::generate(), SecretKey::generate());
    let mut alice = start(&a, address(), Relays::None, &[(BOB, &b, None)]).await;
    for to in [BOB, STRANGER] {
        alice.net.open(LinkId(5), to, open());
        assert!(matches!(alice.next().await, Event::LinkClosed(LinkId(5))));
    }
}

async fn relay() -> (iroh_relay::server::Server, Relay) {
    let mut config = iroh_relay::server::ServerConfig::default();
    config.relay = Some(iroh_relay::server::RelayConfig::new(([127, 0, 0, 1], 0)));
    let relay = iroh_relay::server::Server::spawn(config).await.unwrap();
    let url = format!("http://{}", relay.http_addr().unwrap());
    (relay, url.parse().unwrap())
}

/// Lets nobody in until it is open.
#[derive(Clone, Debug, Default)]
struct Door {
    open: Arc<AtomicBool>,
    refused: Arc<AtomicUsize>,
}

impl AccessControl for Door {
    async fn on_connect(&self, _: &ClientRequest) -> Access {
        if self.open.load(Ordering::Relaxed) {
            return Access::Allow;
        }
        self.refused.fetch_add(1, Ordering::Relaxed);
        Access::Deny { reason: None }
    }
}

/// The relay refuses both, for example until their computers are allowed again. They
/// try again by themselves.
#[tokio::test]
async fn a_refused_computer_can_come_back() {
    let door = Door::default();
    let mut settings = iroh_relay::server::RelayConfig::new(([127, 0, 0, 1], 0));
    settings.access = Arc::new(door.clone());
    let mut config = iroh_relay::server::ServerConfig::default();
    config.relay = Some(settings);
    let relay = iroh_relay::server::Server::spawn(config).await.unwrap();
    let url = format!("http://{}", relay.http_addr().unwrap());
    let relays = Relays::Own(vec![url.parse().unwrap()]);
    let (a, b) = (SecretKey::generate(), SecretKey::generate());
    let alice = start(&a, address(), relays.clone(), &[(BOB, &b, None)]).await;
    let bob = start(&b, address(), relays, &[(ALICE, &a, None)]).await;
    sleep(Duration::from_secs(3)).await;
    assert_eq!(alice.net.routes(), [(BOB, Route::None)]);
    assert!(door.refused.load(Ordering::Relaxed) >= 2);
    door.open.store(true, Ordering::Relaxed);
    settle(alice, bob).await;
}

/// The first relay is gone, and the server tells everybody about another one.
#[tokio::test]
async fn members_change_to_another_relay() {
    let (old, old_url) = relay().await;
    old.shutdown().await.unwrap();
    let relays = Relays::Own(vec![old_url]);
    let (a, b) = (SecretKey::generate(), SecretKey::generate());
    let mut alice = start(&a, address(), relays.clone(), &[(BOB, &b, None)]).await;
    let mut bob = start(&b, address(), relays, &[(ALICE, &a, None)]).await;
    sleep(Duration::from_secs(1)).await;
    let (_new, new_url) = relay().await;
    for (router, other) in [(&mut alice, (BOB, &b, None)), (&mut bob, (ALICE, &a, None))] {
        router.net.set_relays(vec![new_url.clone()]).await.unwrap();
        router.net.set_peers([peer(&other)].into());
    }
    settle(alice, bob).await;
}

/// Neither side knows an address. They meet at our own relay.
#[tokio::test]
async fn members_find_each_other_through_a_relay() {
    let (_relay, url) = relay().await;
    let relays = Relays::Own(vec![url]);
    let (a, b) = (SecretKey::generate(), SecretKey::generate());
    let alice = start(&a, address(), relays.clone(), &[(BOB, &b, None)]).await;
    let bob = start(&b, address(), relays, &[(ALICE, &a, None)]).await;
    let (mut alice, mut bob) = settle(alice, bob).await;
    alice.net.open(LinkId(1), BOB, open());
    alice.net.send(LinkId(1), data(0, 1_000_000));
    assert!(matches!(bob.next().await, Event::LinkOpened { .. }));
    assert!(
        matches!(bob.next().await, Event::LinkMessage { message, .. } if message == data(0, 1_000_000))
    );
    assert_ne!(alice.net.routes(), [(BOB, Route::None)]);
}

#[test]
fn a_relay_can_tell_addresses_on_any_port() {
    let read = |text: &str| text.parse::<Relay>();
    let usual = read("https://relay.example.com").unwrap();
    assert_eq!(usual.udp, None);
    let other = read("https://relay.example.com:8443?udp=9000").unwrap();
    assert_eq!(other.udp, Some(9000));
    assert_eq!(
        other.url,
        read("https://relay.example.com:8443/").unwrap().url
    );
    for wrong in [
        "?udp=1",
        "https://a.example?udp=0",
        "https://a.example?udp=70000",
        "https://a.example?tcp=1",
    ] {
        assert!(read(wrong).is_err(), "{wrong}");
    }
}

#[test]
fn the_secret_key_is_kept_and_protected() {
    let folder = std::env::temp_dir().join(format!("vorqify-key-{}", std::process::id()));
    let path = folder.join("new/key");
    let key = vorqify_network::load_or_create_key(&path).unwrap();
    let again = vorqify_network::load_or_create_key(&path).unwrap();
    assert_eq!(key.to_bytes(), again.to_bytes());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |m| std::fs::set_permissions(&path, PermissionsExt::from_mode(m)).unwrap();
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        mode(0o644);
        assert!(vorqify_network::load_or_create_key(&path).is_err());
        mode(0o600);
    }
    std::fs::write(&path, b"short").unwrap();
    assert!(vorqify_network::load_or_create_key(&path).is_err());
    std::fs::remove_dir_all(folder).unwrap();
}
