//! The connection to the engine, with a stand-in engine that speaks Skippy's
//! message format. The real engine is used by `prototype/failure_tests.py`.

use std::io::Write;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use skippy_protocol::binary::{
    StageStateHeader, StageWireMessage, WireMessageKind, read_stage_message, recv_ready,
    recv_reply, send_ready, send_reply_ack, write_stage_message,
};
use vorqify_engine::{Config, Engine, Role};
use vorqify_router::{Event, Frame, Lane, MemberId, QuestionId, RunId};

const RUN: RunId = RunId(1);
const QUESTION: QuestionId = QuestionId {
    leader: MemberId(1),
    request: 70,
    session: 7,
    round: 1,
};

fn message(kind: WireMessageKind, request_id: u64) -> Vec<u8> {
    let message = StageWireMessage {
        kind,
        pos_start: 0,
        token_count: 0,
        state: StageStateHeader::new(kind),
        request_id,
        session_id: 7,
        sampling: None,
        chat_sampling_metadata: None,
        tokens: Vec::new(),
        positions: Vec::new(),
        activation: Vec::new(),
        readout_tokens: Vec::new(),
        raw_bytes: Vec::new(),
        trace_context: None,
    };
    let mut data = Vec::new();
    write_stage_message(&mut data, &message).unwrap();
    data
}

fn stop() -> Frame {
    Frame {
        data: message(WireMessageKind::Stop, QUESTION.request).into(),
        stop: true,
    }
}

fn free_address() -> SocketAddr {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
}

/// An engine port, our side connected to it, and what our side reports.
fn start(role: Role) -> (TcpListener, Engine, SocketAddr, Receiver<Event>) {
    let port = TcpListener::bind("127.0.0.1:0").unwrap();
    let out = free_address();
    let (sender, events) = channel();
    let config = Config {
        role,
        engine: port.local_addr().unwrap(),
        out,
        // only one check during a test, answered by `greet`
        probe_every: Duration::from_secs(3600),
        probe_timeout: Duration::from_secs(2),
    };
    let engine = Engine::start(config, move |event| drop(sender.send(event))).unwrap();
    drop(greet(&port));
    assert!(matches!(next(&events), Event::EngineHealth(true)));
    (port, engine, out, events)
}

fn greet(port: &TcpListener) -> TcpStream {
    let (stream, _) = port.accept().unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    send_ready(&stream).unwrap();
    stream
}

fn connect_out(out: SocketAddr) -> TcpStream {
    let stream = TcpStream::connect(out).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    recv_ready(&stream).unwrap();
    stream
}

fn next(events: &Receiver<Event>) -> Event {
    events.recv_timeout(Duration::from_secs(5)).unwrap()
}

#[test]
fn a_middle_part_passes_everything_on_unchanged() {
    let (port, engine, out, events) = start(Role::Middle);
    engine.start_run(RUN, QUESTION);
    let mut inside = greet(&port);

    // a reply that arrives before the engine is ready for it is kept
    engine.confirm_stop(RUN);
    engine.send(RUN, Lane::Forward, stop());
    assert_eq!(
        read_stage_message(&mut inside, 0).unwrap().kind,
        WireMessageKind::Stop
    );

    let mut outside = connect_out(out);
    outside.write_all(&stop().data.load().unwrap()).unwrap();
    match next(&events) {
        Event::FromEngine {
            run: RUN,
            lane: Lane::Forward,
            frame,
        } => assert_eq!(frame, stop()),
        other => panic!("{other:?}"),
    }
    recv_reply(&mut outside).unwrap();

    send_reply_ack(&inside).unwrap();
    assert!(matches!(
        next(&events),
        Event::FromEngine {
            lane: Lane::Back,
            ..
        }
    ));
    drop(inside);
    assert!(matches!(next(&events), Event::RunEnded(RUN)));
}

#[test]
fn the_last_part_brings_words() {
    let (port, engine, out, events) = start(Role::Last);
    engine.start_run(RUN, QUESTION);
    let inside = greet(&port);
    let mut outside = connect_out(out);
    outside
        .write_all(&message(
            WireMessageKind::PredictionReturnOpen,
            QUESTION.request,
        ))
        .unwrap();
    send_reply_ack(&outside).unwrap();
    assert!(matches!(
        next(&events),
        Event::FromEngine {
            run: RUN,
            lane: Lane::Forward,
            ..
        }
    ));
    drop(inside); // the engine died
    assert!(matches!(next(&events), Event::RunEnded(RUN)));
}

#[test]
fn the_first_part_asks_twice_on_one_connection() {
    let (port, engine, out, events) = start(Role::First);
    let mut outside = connect_out(out);
    for number in [70, 71] {
        outside
            .write_all(&message(WireMessageKind::Stop, number))
            .unwrap();
        let Event::QuestionStarted {
            run,
            request,
            session: 7,
        } = next(&events)
        else {
            panic!()
        };
        assert_eq!(request, number);
        assert!(matches!(
            next(&events),
            Event::FromEngine {
                frame: Frame { stop: true, .. },
                ..
            }
        ));

        // words come back on a connection that names the question
        engine.send(run, Lane::Forward, a_reply());
        let mut inside = greet(&port);
        let open = read_stage_message(&mut inside, 0).unwrap();
        assert_eq!(open.kind, WireMessageKind::PredictionReturnOpen);
        assert_eq!(open.request_id, number);
        recv_reply(&mut inside).unwrap();

        engine.confirm_stop(run);
        recv_reply(&mut outside).unwrap();
        engine.end_run(run);
        assert!(matches!(next(&events), Event::WordsClosed(_)));
    }
    drop(outside);
}

fn a_reply() -> Frame {
    let mut data = Vec::new();
    send_reply_ack(&mut data).unwrap();
    Frame {
        data: data.into(),
        stop: false,
    }
}

#[test]
fn a_stranger_on_the_port_changes_nothing() {
    let (_port, _engine, out, events) = start(Role::Middle);
    let mut outside = connect_out(out);
    outside.write_all(&[0xff; 200]).unwrap();
    let mut other = connect_out(out);
    other
        .write_all(&message(WireMessageKind::Stop, 999))
        .unwrap(); // unknown question
    assert!(recv_reply(&mut outside).is_err());
    assert!(recv_reply(&mut other).is_err());
    assert!(events.try_recv().is_err());
}
