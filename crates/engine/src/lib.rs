//! Connects the router to the Skippy engine on the same computer.
//!
//! Skippy's parts normally talk to each other directly. We tell every engine that
//! its neighbours are at a port of its own router, so all messages pass through
//! here:
//!
//! ```text
//!                 port of the engine         port of the router
//!   router  ---- Forward ------->  engine  ---- Forward ------->  router
//!           <--- Back -----------          <--- Back -----------
//! ```
//!
//! The engine that holds the first part works the other way around: it opens a
//! connection to the router for a question, and the router opens one to it to
//! bring the words back.
//!
//! Messages are read whole and checked by Skippy's own code, but passed on
//! unchanged. Each connection has a thread, because that code waits for its data.

mod wire;

use std::collections::BTreeMap;
use std::io::{self, BufReader, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use vorqify_router::{Event, Frame, Lane, QuestionId, RunId};

/// An engine that takes no data for this long is stuck. As long as the server waits for the first
/// word, because a slow card may first read the long questions of others.
const WRITE_TIMEOUT: Duration = Duration::from_secs(180);
/// Names of runs that the engine starts, see [`RunId`].
const FROM_ENGINE: u64 = 1 << 63;

/// What this engine holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    First,
    Middle,
    Last,
}

#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub role: Role,
    /// Where the engine listens.
    pub engine: SocketAddr,
    /// Where the engine finds "the next part". For the last part, this is where
    /// it brings the words.
    pub out: SocketAddr,
    pub probe_every: Duration,
    /// An engine that does not greet us in this time is frozen.
    pub probe_timeout: Duration,
}

type Report = dyn Fn(Event) + Send + Sync;

/// One question in the engine.
struct Run {
    /// The engine's own numbers for the question.
    numbers: (u64, u64),
    /// Messages for the engine's port. Dropping it ends the connection.
    forward: Option<Sender<Frame>>,
    back: Back,
    /// To cut the connections when the engine is stuck.
    sockets: Vec<TcpStream>,
    stopped: bool,
}

/// Replies for the engine.
enum Back {
    /// The engine has not opened its connection yet.
    Early(Vec<Frame>),
    Open(Sender<Frame>),
}

struct Shared {
    config: Config,
    report: Box<Report>,
    runs: Mutex<BTreeMap<RunId, Run>>,
    started: AtomicU64,
    closing: AtomicBool,
}

/// The connection to one engine. It stops when this is dropped.
pub struct Engine {
    shared: Arc<Shared>,
}

impl Engine {
    /// Open the port for the engine and start checking it. `report` is called from
    /// several threads and must not wait.
    pub fn start(
        config: Config,
        report: impl Fn(Event) + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let listener = TcpListener::bind(config.out)?;
        let shared = Arc::new(Shared {
            config,
            report: Box::new(report),
            runs: Mutex::default(),
            started: AtomicU64::new(0),
            closing: AtomicBool::new(false),
        });
        let accept = Arc::clone(&shared);
        spawn("engine-accept", move || accept.accept(&listener))?;
        let probe = Arc::clone(&shared);
        spawn("engine-probe", move || probe.probe())?;
        Ok(Self { shared })
    }

    /// Get ready to give a question to the engine (not for the first part).
    pub fn start_run(&self, run: RunId, question: QuestionId) {
        let numbers = (question.request, question.session);
        let new = Run {
            numbers,
            forward: None,
            back: Back::Early(Vec::new()),
            sockets: Vec::new(),
            stopped: false,
        };
        self.shared.runs().insert(run, new);
        self.shared.open_forward(run);
    }

    pub fn send(&self, run: RunId, lane: Lane, frame: Frame) {
        let mut runs = self.shared.runs();
        let Some(state) = runs.get_mut(&run) else {
            return;
        };
        state.stopped |= lane == Lane::Forward && frame.stop;
        match (lane, &mut state.back) {
            (Lane::Forward, _) => {
                if state.forward.is_none() {
                    // the first word: open the way back to the first part
                    drop(runs);
                    self.shared.open_forward(run);
                    runs = self.shared.runs();
                }
                if let Some(forward) = runs.get(&run).and_then(|r| r.forward.as_ref()) {
                    let _ = forward.send(frame); // a closed connection is reported by its reader
                }
            }
            (Lane::Back, Back::Early(early)) => early.push(frame),
            (Lane::Back, Back::Open(back)) => {
                let _ = back.send(frame);
            }
        }
    }

    /// Tell the engine, in the name of the next part, that "stop" has arrived.
    pub fn confirm_stop(&self, run: RunId) {
        self.send(run, Lane::Back, wire::ack());
    }

    /// Close the question's connections, after what was sent has arrived.
    pub fn end_run(&self, run: RunId) {
        self.shared.end(run, false);
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shared.closing.store(true, Ordering::Relaxed);
        let runs: Vec<RunId> = self.shared.runs().keys().copied().collect();
        for run in runs {
            self.shared.end(run, true);
        }
        // Wake the thread that waits for connections, so that it can stop.
        let _ = TcpStream::connect_timeout(&self.shared.config.out, Duration::from_millis(200));
    }
}

impl Shared {
    fn runs(&self) -> MutexGuard<'_, BTreeMap<RunId, Run>> {
        self.runs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn report(&self, event: Event) {
        (self.report)(event);
    }

    fn end(&self, run: RunId, now: bool) {
        let Some(run) = self.runs().remove(&run) else {
            return;
        };
        // The first engine uses its connection again after a "stop".
        let broken = self.config.role == Role::First && !run.stopped;
        if now || broken {
            for socket in &run.sockets {
                let _ = socket.shutdown(Shutdown::Both);
            }
        }
        // Dropping the senders lets the writers finish and close.
    }

    // ---- from the router to the engine's port

    fn open_forward(self: &Arc<Self>, run: RunId) {
        let (sender, receiver) = channel();
        if let Some(state) = self.runs().get_mut(&run) {
            state.forward = Some(sender);
        }
        let shared = Arc::clone(self);
        let started = spawn("engine-forward", move || {
            let _ = shared.forward(run, &receiver);
            shared.forward_closed(run);
        });
        if started.is_err() {
            self.forward_closed(run);
        }
    }

    fn forward_closed(&self, run: RunId) {
        self.report(match self.config.role {
            Role::First => Event::WordsClosed(run),
            Role::Middle | Role::Last => Event::RunEnded(run),
        });
    }

    /// Open the connection, start its writer, and read until it closes.
    fn forward(self: &Arc<Self>, run: RunId, receiver: &Receiver<Frame>) -> io::Result<()> {
        let mut stream = self.connect()?;
        let numbers = {
            let mut runs = self.runs();
            let Some(state) = runs.get_mut(&run) else {
                return Ok(());
            };
            state.sockets.push(stream.try_clone()?);
            state.numbers
        };
        if self.config.role == Role::First {
            stream.write_all(&wire::open_way_back(numbers)?)?;
        }
        let reading = stream.try_clone()?;
        thread::scope(|scope| {
            scope.spawn(|| {
                let mut reader = BufReader::with_capacity(1 << 16, reading);
                // The first engine never answers on this connection.
                while let Ok(frame) = wire::read_reply(&mut reader) {
                    self.report(Event::FromEngine {
                        run,
                        lane: Lane::Back,
                        frame,
                    });
                }
                // Wake the writer, which may be waiting for the next message.
                if let Some(state) = self.runs().get_mut(&run) {
                    state.forward = None;
                }
            });
            write_all(&mut stream, receiver)
        })
    }

    fn connect(&self) -> io::Result<TcpStream> {
        let limit = self.config.probe_timeout;
        let mut stream = TcpStream::connect_timeout(&self.config.engine, limit)?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(limit))?;
        wire::read_ready(&mut stream)?;
        stream.set_read_timeout(None)?;
        stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
        Ok(stream)
    }

    // ---- from the engine

    fn accept(self: &Arc<Self>, listener: &TcpListener) {
        for stream in listener.incoming() {
            if self.closing.load(Ordering::Relaxed) {
                return;
            }
            let Ok(stream) = stream else { continue };
            let shared = Arc::clone(self);
            let _ = spawn("engine-out", move || {
                let mut run = None;
                let _ = shared.serve(&stream, &mut run);
                let _ = stream.shutdown(Shutdown::Both);
                // After "stop" the engine closes this connection, and still
                // confirms on the other one.
                let running = |run: &RunId| shared.runs().get(run).is_some_and(|r| !r.stopped);
                if let Some(run) = run.filter(running) {
                    shared.report(Event::RunEnded(run));
                }
            });
        }
    }

    /// Read one connection of the engine until it closes. `current` is the
    /// question it belongs to now.
    fn serve(self: &Arc<Self>, stream: &TcpStream, current: &mut Option<RunId>) -> io::Result<()> {
        stream.set_nodelay(true)?;
        stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
        wire::send_ready(stream)?;
        let mut reader = BufReader::with_capacity(1 << 16, stream);
        let (replies, receiver) = channel();
        let mut writing = stream.try_clone()?;
        spawn("engine-back", move || {
            let _ = write_all(&mut writing, &receiver);
        })?;

        if self.config.role == Role::Last {
            let numbers = wire::read_way_back(&mut reader)?;
            let run = self.find(numbers, stream, &replies)?;
            *current = Some(run);
            drop(replies); // the engine expects nothing on this connection
            loop {
                let frame = wire::read_reply(&mut reader)?;
                self.report(Event::FromEngine {
                    run,
                    lane: Lane::Forward,
                    frame,
                });
            }
        }
        loop {
            let (numbers, frame) = wire::read_message(&mut reader)?;
            let run = match *current {
                Some(run) => run,
                None if self.config.role == Role::First => {
                    self.new_question(numbers, stream, &replies)?
                }
                None => self.find(numbers, stream, &replies)?,
            };
            // The first engine asks its next question on the same connection.
            let last = frame.stop && self.config.role == Role::First;
            *current = (!last).then_some(run);
            if last && let Some(state) = self.runs().get_mut(&run) {
                state.stopped = true;
            }
            self.report(Event::FromEngine {
                run,
                lane: Lane::Forward,
                frame,
            });
        }
    }

    /// The first engine starts a question.
    fn new_question(
        &self,
        numbers: (u64, u64),
        stream: &TcpStream,
        replies: &Sender<Frame>,
    ) -> io::Result<RunId> {
        let run = RunId(FROM_ENGINE | self.started.fetch_add(1, Ordering::Relaxed));
        let state = Run {
            numbers,
            forward: None,
            back: Back::Open(replies.clone()),
            sockets: vec![stream.try_clone()?],
            stopped: false,
        };
        self.runs().insert(run, state);
        let (request, session) = numbers;
        self.report(Event::QuestionStarted {
            run,
            request,
            session,
        });
        Ok(run)
    }

    /// Find the question that a new connection belongs to.
    fn find(
        &self,
        numbers: (u64, u64),
        stream: &TcpStream,
        replies: &Sender<Frame>,
    ) -> io::Result<RunId> {
        let mut runs = self.runs();
        let mut newest_first = runs.iter_mut().rev();
        let (run, state) = newest_first
            .find(|(_, r)| r.numbers == numbers)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "unknown question"))?;
        state.sockets.push(stream.try_clone()?);
        let back = Back::Open(replies.clone());
        if let Back::Early(early) = std::mem::replace(&mut state.back, back) {
            for frame in early {
                let _ = replies.send(frame);
            }
        }
        Ok(*run)
    }

    // ---- is the engine alive?

    fn probe(&self) {
        let mut before = None;
        while !self.closing.load(Ordering::Relaxed) {
            let works = self.connect().is_ok();
            if before != Some(works) {
                before = Some(works);
                self.report(Event::EngineHealth(works));
                if !works {
                    // A frozen engine would keep these threads waiting.
                    let runs = self.runs();
                    for socket in runs.values().flat_map(|r| &r.sockets) {
                        let _ = socket.shutdown(Shutdown::Both);
                    }
                }
            }
            thread::sleep(self.config.probe_every);
        }
    }
}

/// Write until every sender is gone, then close.
fn write_all(stream: &mut TcpStream, receiver: &Receiver<Frame>) -> io::Result<()> {
    let result = receiver
        .iter()
        .try_for_each(|frame| stream.write_all(&frame.data.load()?));
    let _ = stream.shutdown(Shutdown::Both);
    result
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> io::Result<()> {
    thread::Builder::new()
        .name(name.into())
        .spawn(work)
        .map(drop)
}
