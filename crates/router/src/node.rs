//! One member's router.
//!
//! The path of a question is a ring: the leader, the other parts in order, and
//! from the last part back to the leader. Every router looks after the step from
//! itself to the next member. It keeps a copy of everything it sent on that step,
//! so when the next member disappears it can send all of it to another copy of
//! the same part. The members after that one ignore what they already have.
//!
//! ```text
//!           Data                Data                Data (the words)
//!  leader  ------>  part 1     ------>  part 2     ------>  leader
//!          <------             <------
//!           Reply               Reply
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Duration;

use serde::Serialize;

use crate::path::{self, Work};
use crate::peers::Peers;
use crate::{Close, Control, Frame, LinkMessage, MemberId, Open, QuestionId, Refusal};

/// Time since the router started.
type Time = Duration;

/// How often to look for a copy when there is none.
const SEARCH_EVERY: Duration = Duration::from_millis(100);
/// A member that said "busy" is not asked again for this long.
const BUSY_FOR: Duration = Duration::from_secs(1);
/// A question we dropped is not taken back at once, so that the engine can close
/// its old connections first.
const REST_AFTER_DROP: Duration = Duration::from_secs(1);
const REMEMBER_ENDED: Duration = Duration::from_secs(180);
/// A finished question stays this long, so that the last replies can arrive.
const LINGER: Duration = Duration::from_secs(2);
/// The leader's engine wants no more words, but did not say "stop".
const STOP_TIMEOUT: Duration = Duration::from_secs(30);

/// Paths that take at most this much longer than the best one are as good.
const AS_GOOD: f64 = 0.15;

/// A connection between two routers for one step of one question.
/// The node counts up from 0. The caller names links opened by others, and sets
/// the top bit in those names. The same goes for [`RunId`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LinkId(pub u64);

/// One question in our own engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RunId(pub u64);

/// The two directions between the router and its engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lane {
    /// Towards the last part. For the leader's engine, also the words coming back.
    Forward,
    /// Replies, towards the first part.
    Back,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub id: MemberId,
    pub part: u16,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub me: MemberId,
    /// Everybody in the group, ourselves included.
    pub members: Vec<Member>,
    /// How many parts the model has.
    pub parts: u16,
    /// Questions we can hold at once.
    pub places: u16,
    pub upload_mbps: f64,
    pub work_ms: f64,
    /// How many words we expect in an answer, for the choice of the path.
    pub expected_words: f64,
    pub ping_every: Duration,
    pub ping_timeout: Duration,
    pub status_every: Duration,
    /// How long to look for a copy when all are gone.
    pub search_for: Duration,
    /// The same for a leader that reaches nobody at all. It is probably cut off itself,
    /// and another leader can go on with the question.
    pub alone_for: Duration,
    /// How long to wait for somebody to replace the member before us.
    pub wait_for_previous: Duration,
    /// The same for the leader, which nobody replaces.
    pub wait_for_leader: Duration,
    /// How long a new link may take to be accepted.
    pub accept_timeout: Duration,
    /// How long a member that failed is avoided. Doubles each time.
    pub cooldown: Duration,
    /// Give up after this many engines failed on one question.
    pub max_engine_failures: u32,
}

impl Config {
    pub fn new(me: MemberId, members: Vec<Member>) -> Self {
        let seconds = Duration::from_secs;
        Self {
            me,
            parts: members.iter().map(|m| m.part + 1).max().unwrap_or(0),
            members,
            places: 6,
            upload_mbps: 20.0,
            work_ms: 10.0,
            expected_words: 300.0,
            ping_every: Duration::from_millis(500),
            ping_timeout: seconds(1),
            status_every: seconds(3),
            search_for: seconds(60),
            alone_for: seconds(3),
            wait_for_previous: seconds(90),
            wait_for_leader: seconds(5),
            accept_timeout: seconds(5),
            cooldown: seconds(15),
            max_engine_failures: 5,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Event {
    /// Time has passed. Expected at least every 50 milliseconds.
    Tick,
    Control {
        from: MemberId,
        message: Control,
    },
    /// The connection for control messages broke.
    PeerLost(MemberId),
    LinkOpened {
        link: LinkId,
        from: MemberId,
        open: Open,
    },
    LinkMessage {
        link: LinkId,
        message: LinkMessage,
    },
    /// The link broke, or could not be opened.
    LinkClosed(LinkId),
    /// Our engine holds the first part, and starts a question.
    QuestionStarted {
        run: RunId,
        request: u64,
        session: u64,
    },
    FromEngine {
        run: RunId,
        lane: Lane,
        frame: Frame,
    },
    /// The leader's engine takes no more words.
    WordsClosed(RunId),
    /// The engine closed its side of this question.
    RunEnded(RunId),
    /// The engine as a whole answers, or not.
    EngineHealth(bool),
    /// This computer wants to stop soon: finish what is running, and take nothing new.
    Leave,
    /// The owner needs this computer for something else. We help only if nobody else
    /// can.
    Spare(bool),
    /// All members that we reach only through a relay.
    Relayed(BTreeSet<MemberId>),
    /// A new list of members. Our own part never changes.
    Members(Vec<Member>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Control {
        to: MemberId,
        message: Control,
    },
    OpenLink {
        link: LinkId,
        to: MemberId,
        open: Open,
    },
    Send {
        link: LinkId,
        message: LinkMessage,
    },
    /// Close after everything was sent.
    CloseLink(LinkId),
    /// Get ready to give this question to our engine.
    StartRun {
        run: RunId,
        question: QuestionId,
    },
    ToEngine {
        run: RunId,
        lane: Lane,
        frame: Frame,
    },
    /// Tell our engine, in the name of the next part, that "stop" has arrived.
    ConfirmStop(RunId),
    EndRun(RunId),
    Note(Note),
}

/// Something worth writing to the log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Note {
    MemberUp {
        member: String,
    },
    MemberDown {
        member: String,
    },
    /// The leader chose a path.
    Path {
        question: u64,
        path: Vec<String>,
    },
    /// A member of the path is gone.
    Lost {
        question: u64,
        part: u16,
        member: String,
        why: String,
    },
    /// Everything was sent to another copy.
    Replaced {
        question: u64,
        part: u16,
        member: String,
        messages: usize,
    },
    Ended {
        question: u64,
        how: String,
    },
}

/// One running question, for status pages and tests.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct QuestionState {
    pub request: u64,
    pub part: u16,
    pub path: Vec<String>,
}

/// The step from the member before us.
#[derive(Debug)]
struct Previous {
    link: Option<LinkId>,
    /// Since when nobody is there.
    missing_since: Option<Time>,
    version: Vec<u32>,
    /// Messages we have received and given to our engine.
    have: u64,
    /// Every reply of our engine.
    replies: Vec<Frame>,
    /// The engine's "stop" has arrived.
    stopped: bool,
}

/// The step to the member after us.
#[derive(Debug)]
struct Next {
    link: Option<NextLink>,
    /// Everything our engine has sent to it.
    sent: Vec<Frame>,
    /// Replies we have received and given to our engine.
    replies: u64,
    /// How often we have chosen somebody.
    attempt: u32,
    /// Since when the step is broken.
    broken_since: Option<Time>,
    search_at: Option<Time>,
    busy: Vec<(MemberId, Time)>,
    engine_failures: u32,
    /// Our engine has sent "stop". It does so after all other replies arrived.
    stopped: bool,
    /// The "stop" was confirmed, by the next member or by us.
    confirmed: bool,
}

#[derive(Debug)]
struct NextLink {
    id: LinkId,
    member: MemberId,
    opened: Time,
    accepted: bool,
    /// The next message to send. `None` until the other side said what it has.
    position: Option<u64>,
}

#[derive(Debug)]
struct Question {
    run: RunId,
    /// May be empty at the leader until the first message.
    path: Vec<MemberId>,
    /// Nobody after us has seen this question.
    initial: bool,
    previous: Previous,
    next: Next,
    finish_at: Option<Time>,
    words_closed_at: Option<Time>,
}

/// How a question ends here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    /// Answered, or given up by everybody.
    Over,
    /// The leader seems to be gone. If it is not, it will ask again.
    Abandoned,
    /// We leave the path, and the question goes on without us.
    Leave,
    /// The same, because our engine failed.
    EngineFailed,
}

pub struct Node {
    config: Config,
    part: u16,
    last_part: u16,
    peers: Peers,
    engine_ok: bool,
    leaving: bool,
    spare: bool,
    through: Option<MemberId>,
    questions: BTreeMap<QuestionId, Question>,
    runs: BTreeMap<RunId, QuestionId>,
    links: BTreeMap<LinkId, QuestionId>,
    /// Questions that left us: until when, and if they are over for everybody.
    past: BTreeMap<QuestionId, (Time, bool)>,
    ids: u64,
    now: Time,
    ticked: Time,
    ping_at: Time,
    status_at: Time,
    actions: Vec<Action>,
}

impl Node {
    /// `None` if we are not in the list of members.
    pub fn new(config: Config) -> Option<Self> {
        let part = config.members.iter().find(|m| m.id == config.me)?.part;
        let last_part = config.parts.checked_sub(1)?;
        Some(Self {
            peers: Peers::new(&config),
            config,
            part,
            last_part,
            engine_ok: false,
            leaving: false,
            spare: false,
            through: None,
            questions: BTreeMap::new(),
            runs: BTreeMap::new(),
            links: BTreeMap::new(),
            past: BTreeMap::new(),
            ids: 0,
            now: Time::ZERO,
            ticked: Time::ZERO,
            ping_at: Time::ZERO,
            status_at: Time::ZERO,
            actions: Vec::new(),
        })
    }

    /// New questions of our engine go through this member, if it can take them.
    pub fn go_through(&mut self, member: Option<MemberId>) {
        self.through = member;
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Members that cannot be used now.
    pub fn down(&self) -> Vec<MemberId> {
        self.peers.down()
    }

    /// Whether we reach a member for each other part.
    pub fn is_complete(&self) -> bool {
        let reached = |part| {
            let mut ids = self.peers.ids();
            ids.any(|m| self.peers.part(m) == Some(part) && !self.peers.is_down(m))
        };
        (0..=self.last_part).all(|part| part == self.part || reached(part))
    }

    /// How many ms one trip to each other member takes, as far as we know.
    pub fn delays(&self) -> Vec<(MemberId, f32)> {
        self.peers.delays()
    }

    /// Our part of every running question.
    pub fn questions(&self) -> Vec<QuestionState> {
        let state = |(id, q): (&QuestionId, &Question)| QuestionState {
            request: id.request,
            part: self.part,
            path: q.path.iter().map(ToString::to_string).collect(),
        };
        let running = self.questions.iter().filter(|(_, q)| q.finish_at.is_none());
        running.map(state).collect()
    }

    /// True when nothing is left of any question.
    pub fn is_idle(&self) -> bool {
        self.questions.is_empty() && self.runs.is_empty() && self.links.is_empty()
    }

    pub fn handle(&mut self, now: Time, event: Event) -> Vec<Action> {
        self.now = self.now.max(now);
        match event {
            Event::Tick => self.tick(),
            Event::Control { from, message } => self.control(from, message),
            Event::PeerLost(member) => self.member_down(member),
            Event::LinkOpened { link, from, open } => self.link_opened(link, from, open),
            Event::LinkMessage { link, message } => self.link_message(link, message),
            Event::LinkClosed(link) => self.link_closed(link),
            Event::QuestionStarted {
                run,
                request,
                session,
            } => {
                self.question_started(run, request, session);
            }
            Event::FromEngine { run, lane, frame } => self.engine_said(run, lane, frame),
            Event::WordsClosed(run) => {
                let now = self.now;
                if let Some(q) = self
                    .runs
                    .get(&run)
                    .and_then(|id| self.questions.get_mut(id))
                {
                    q.words_closed_at = Some(now);
                }
            }
            Event::RunEnded(run) => self.run_ended(run),
            Event::EngineHealth(ok) => self.engine_health(ok),
            Event::Leave => {
                self.leaving = true;
                self.send_status();
            }
            Event::Spare(spare) => {
                self.spare = spare;
                self.send_status();
            }
            Event::Relayed(members) => {
                self.peers.set_relayed(members);
                self.send_status();
            }
            Event::Members(members) => self.members_changed(members),
        }
        std::mem::take(&mut self.actions)
    }

    // ---- helpers

    /// We are a leader and reach nobody, and there is another leader.
    fn is_cut_off(&self) -> bool {
        let another = |m: &Member| m.part == 0 && m.id != self.config.me;
        self.is_leader()
            && self.config.members.iter().any(another)
            && self.peers.ids().all(|m| self.peers.is_down(m))
    }

    fn act(&mut self, action: Action) {
        self.actions.push(action);
    }

    fn note(&mut self, note: Note) {
        self.act(Action::Note(note));
    }

    fn send(&mut self, link: LinkId, message: LinkMessage) {
        self.act(Action::Send { link, message });
    }

    fn next_id(&mut self) -> u64 {
        self.ids += 1;
        self.ids
    }

    fn is_leader(&self) -> bool {
        self.part == 0
    }

    /// The part after ours. After the last part comes the leader.
    fn next_part(&self) -> u16 {
        if self.part == self.last_part {
            0
        } else {
            self.part + 1
        }
    }

    /// What the others hear. They choose a full computer only if there is no other.
    fn places_taken(&self) -> u16 {
        if self.leaving || self.spare {
            self.config.places
        } else {
            self.running()
        }
    }

    fn running(&self) -> u16 {
        let running = self.questions.values().filter(|q| q.finish_at.is_none());
        u16::try_from(running.count()).unwrap_or(u16::MAX)
    }

    // ---- time

    fn tick(&mut self) {
        // Our own computer was asleep or frozen.
        if self.now.saturating_sub(self.ticked) > self.config.ping_timeout / 2 {
            self.peers.restart_clocks(self.now);
        }
        self.ticked = self.now;
        for member in self.peers.silent(self.now) {
            self.member_down(member);
        }
        if self.now >= self.ping_at {
            self.ping_at = self.now + self.config.ping_every;
            let message = Control::Ping {
                sent_ms: self.now.as_millis() as u64,
            };
            for to in self.peers.ids().collect::<Vec<_>>() {
                self.act(Action::Control {
                    to,
                    message: message.clone(),
                });
            }
        }
        if self.now >= self.status_at {
            self.send_status();
        }
        let now = self.now;
        self.past.retain(|_, (until, _)| *until > now);
        for id in self.questions.keys().copied().collect::<Vec<_>>() {
            self.tick_question(id);
        }
    }

    fn tick_question(&mut self, id: QuestionId) {
        let now = self.now;
        let since = |t: Option<Time>| t.map_or(Time::ZERO, |t| now.saturating_sub(t));
        let Some(q) = self.questions.get(&id) else {
            return;
        };
        let wait_for_previous = match self.part {
            1 => self.config.wait_for_leader,
            _ => self.config.wait_for_previous,
        };
        if q.finish_at.is_some_and(|at| at <= now)
            || since(q.words_closed_at) > STOP_TIMEOUT
            || since(q.next.broken_since) > self.config.search_for
            || since(q.next.broken_since) > self.config.alone_for && self.is_cut_off()
        {
            self.end(id, End::Over);
            return;
        }
        if since(q.previous.missing_since) > wait_for_previous {
            // If the leader works, we were replaced and the question goes on.
            let over = self.peers.is_down(id.leader);
            self.end(id, if over { End::Abandoned } else { End::Leave });
            return;
        }
        if let Some(link) = &q.next.link {
            if !link.accepted && now.saturating_sub(link.opened) > self.config.accept_timeout {
                self.next_lost(id, "no answer", true);
            }
        } else if q.next.search_at.is_some_and(|at| at <= now) {
            self.open_next(id, true);
        }
    }

    fn send_status(&mut self) {
        self.status_at = self.now + self.config.status_every;
        let message = Control::Status {
            engine_ok: self.engine_ok,
            running: self.places_taken(),
            upload_mbps: self.config.upload_mbps as f32,
            work_ms: self.config.work_ms as f32,
            delays: self.peers.costs(),
        };
        for to in self.peers.ids().collect::<Vec<_>>() {
            self.act(Action::Control {
                to,
                message: message.clone(),
            });
        }
    }

    // ---- other members

    /// Members that are no longer in the list are gone for good. Questions that
    /// used them go on with others.
    fn members_changed(&mut self, members: Vec<Member>) {
        self.config.members = members;
        let gone = self.peers.set(&self.config);
        for (member, was_up) in &gone {
            if *was_up {
                self.note(Note::MemberDown {
                    member: member.to_string(),
                });
            }
        }
        for (member, _) in gone {
            self.leave_member(member, "no longer a member");
        }
    }

    fn control(&mut self, from: MemberId, message: Control) {
        if self.peers.part(from).is_none() {
            return;
        }
        if self.peers.heard(self.now, from, &message) {
            let member = from.to_string();
            if self.peers.down().contains(&from) {
                self.note(Note::MemberDown { member });
                self.leave_member(from, "engine down");
            } else {
                self.note(Note::MemberUp { member });
            }
        }
        match message {
            Control::Ping { sent_ms } => {
                let (engine_ok, running) = (self.engine_ok, self.places_taken());
                let message = Control::Pong {
                    sent_ms,
                    engine_ok,
                    running,
                };
                self.act(Action::Control { to: from, message });
            }
            Control::Release {
                question,
                version,
                over,
            } => {
                let release = self.questions.get(&question).is_some_and(|q| {
                    // Only if nobody has taken the place of the sender's branch.
                    let ours = &q.previous.version;
                    let shared = version.len().min(ours.len());
                    q.path.contains(&from)
                        && !self.is_leader()
                        && version[..shared] >= ours[..shared]
                });
                if release {
                    self.end(question, if over { End::Over } else { End::Abandoned });
                }
            }
            Control::Pong { .. } | Control::Status { .. } => {}
        }
    }

    fn member_down(&mut self, member: MemberId) {
        if self.peers.lost(member) {
            self.note(Note::MemberDown {
                member: member.to_string(),
            });
            self.leave_member(member, "no sign of life");
        }
    }

    /// Replace a member on every path where it comes after us. Where it comes
    /// before us, wait for its replacement.
    fn leave_member(&mut self, member: MemberId, why: &str) {
        let before = usize::from(if self.is_leader() {
            self.last_part
        } else {
            self.part - 1
        });
        let follows = |q: &Question| q.path.get(before) == Some(&member);
        let waiting: Vec<QuestionId> = self
            .questions
            .iter()
            .filter(|(_, q)| follows(q))
            .map(|(id, _)| *id)
            .collect();
        for id in waiting {
            self.previous_lost(id);
        }
        let uses = |q: &Question| q.next.link.as_ref().is_some_and(|l| l.member == member);
        let lost: Vec<QuestionId> = self
            .questions
            .iter()
            .filter(|(_, q)| uses(q))
            .map(|(id, _)| *id)
            .collect();
        for id in lost {
            self.next_lost(id, why, true);
        }
    }

    // ---- our engine

    fn engine_health(&mut self, ok: bool) {
        if self.engine_ok == ok {
            return;
        }
        self.engine_ok = ok;
        if !ok {
            for id in self.questions.keys().copied().collect::<Vec<_>>() {
                self.end(
                    id,
                    if self.is_leader() {
                        End::Over
                    } else {
                        End::Leave
                    },
                );
            }
        }
        self.send_status();
    }

    fn question_started(&mut self, run: RunId, request: u64, session: u64) {
        let round = self.next_id();
        let id = QuestionId {
            leader: self.config.me,
            request,
            session,
            round,
        };
        if !self.is_leader() || self.last_part == 0 {
            self.act(Action::EndRun(run));
            return;
        }
        self.add_question(id, run, Vec::new(), Vec::new(), true);
    }

    fn add_question(
        &mut self,
        id: QuestionId,
        run: RunId,
        path: Vec<MemberId>,
        version: Vec<u32>,
        initial: bool,
    ) {
        self.runs.insert(run, id);
        let question = Question {
            run,
            path,
            initial,
            previous: Previous {
                link: None,
                missing_since: None,
                version,
                have: 0,
                replies: Vec::new(),
                stopped: false,
            },
            next: Next {
                link: None,
                sent: Vec::new(),
                replies: 0,
                attempt: 0,
                broken_since: None,
                search_at: None,
                busy: Vec::new(),
                engine_failures: 0,
                stopped: false,
                confirmed: false,
            },
            finish_at: None,
            words_closed_at: None,
        };
        self.questions.insert(id, question);
    }

    fn engine_said(&mut self, run: RunId, lane: Lane, frame: Frame) {
        let Some(&id) = self.runs.get(&run) else {
            return;
        };
        let now = self.now;
        let Some(q) = self.questions.get_mut(&id) else {
            return;
        };
        match lane {
            Lane::Forward => {
                q.next.stopped |= frame.stop;
                q.next.sent.push(frame);
                if q.next.link.is_some() {
                    self.send_waiting(id);
                } else if q.next.search_at.is_none() {
                    self.open_next(id, false);
                }
            }
            Lane::Back => {
                let number = q.previous.replies.len() as u64;
                q.previous.replies.push(frame.clone());
                if q.previous.stopped {
                    q.finish_at = Some(now + LINGER);
                    q.next.sent = Vec::new();
                }
                if let Some(link) = q.previous.link {
                    self.send(link, LinkMessage::Reply { number, frame });
                }
            }
        }
    }

    fn run_ended(&mut self, run: RunId) {
        let Some(&id) = self.runs.get(&run) else {
            return;
        };
        let Some(q) = self.questions.get(&id) else {
            return;
        };
        if q.finish_at.is_some() {
            return; // the last replies may still be on their way
        }
        let leader = self.is_leader();
        self.end(id, if leader { End::Over } else { End::EngineFailed });
    }

    // ---- links

    fn link_opened(&mut self, link: LinkId, from: MemberId, open: Open) {
        if let Err(refusal) = self.check_open(from, &open) {
            self.send(link, LinkMessage::Refuse(refusal));
            self.act(Action::CloseLink(link));
            return;
        }
        let id = open.question;
        if !self.questions.contains_key(&id) {
            let run = RunId(self.next_id());
            self.add_question(
                id,
                run,
                open.path.clone(),
                open.version.clone(),
                open.initial,
            );
            self.act(Action::StartRun { run, question: id });
        }
        let Some(q) = self.questions.get_mut(&id) else {
            return;
        };
        let before = q.path.len().min(usize::from(self.part));
        q.path[..before].copy_from_slice(&open.path[..before]);
        q.previous.version = open.version;
        q.previous.missing_since = None;
        let old = q.previous.link.replace(link);
        self.links.insert(link, id);
        let after = usize::from(self.part) + 1;
        let accept = LinkMessage::Accept {
            have: q.previous.have,
            path: q.path.get(after..).unwrap_or_default().to_vec(),
        };
        let have = usize::try_from(open.replies).unwrap_or(usize::MAX);
        let replies: Vec<Frame> = q.previous.replies.iter().skip(have).cloned().collect();
        if let Some(old) = old {
            self.links.remove(&old);
            self.send(old, LinkMessage::Close(Close::Replaced));
            self.act(Action::CloseLink(old));
        }
        self.send(link, accept);
        for (frame, number) in replies.into_iter().zip(open.replies..) {
            self.send(link, LinkMessage::Reply { number, frame });
        }
    }

    /// False if we know that the member holds another part. Lists of members do not
    /// change at the same moment everywhere, so we may not know the member.
    fn may_hold(&self, member: MemberId, part: u16) -> bool {
        match member == self.config.me {
            true => part == self.part,
            false => self.peers.part(member).is_none_or(|p| p == part),
        }
    }

    fn check_open(&self, from: MemberId, open: &Open) -> Result<(), Refusal> {
        let me = usize::from(self.part);
        let parts = usize::from(self.last_part) + 1;
        let before = if me == 0 { parts - 1 } else { me - 1 };
        let valid = open.part == self.part
            && open.path.len() == parts
            && open
                .path
                .iter()
                .zip(0..)
                .all(|(m, part)| self.may_hold(*m, part))
            && open.path[me] == self.config.me
            && open.path[before] == from
            && open.path[0] == open.question.leader
            && open.version.len() == before + 1;
        if !valid {
            return Err(Refusal::Gone);
        }
        let known = |m: MemberId| m == self.config.me || self.peers.part(m).is_some();
        if !known(from) || !known(open.question.leader) {
            return Err(Refusal::Busy); // our list of members may be older than theirs
        }
        if let Some(q) = self.questions.get(&open.question) {
            return if open.version > q.previous.version {
                Ok(())
            } else {
                Err(Refusal::Stale)
            };
        }
        if self.is_leader() || self.past.get(&open.question).is_some_and(|(_, over)| *over) {
            return Err(Refusal::Gone);
        }
        if !self.engine_ok {
            return Err(Refusal::EngineDown);
        }
        let full = self.leaving || self.running() >= self.config.places;
        if full || self.past.contains_key(&open.question) {
            return Err(Refusal::Busy);
        }
        Ok(())
    }

    fn link_message(&mut self, link: LinkId, message: LinkMessage) {
        let Some(&id) = self.links.get(&link) else {
            return;
        };
        let Some(q) = self.questions.get(&id) else {
            return;
        };
        if q.previous.link == Some(link) {
            self.previous_said(id, message);
        } else {
            self.next_said(id, message);
        }
    }

    fn previous_said(&mut self, id: QuestionId, message: LinkMessage) {
        let leader = self.is_leader();
        let Some(q) = self.questions.get_mut(&id) else {
            return;
        };
        let run = q.run;
        match message {
            LinkMessage::Data { number, frame } if number == q.previous.have => {
                q.previous.have += 1;
                q.previous.stopped |= frame.stop;
                self.act(Action::ToEngine {
                    run,
                    lane: Lane::Forward,
                    frame,
                });
            }
            LinkMessage::Data { number, .. } if number < q.previous.have => {}
            // The leader decides by itself when its question is over. The last part
            // may have been replaced without knowing it.
            LinkMessage::Close(_) if leader => self.previous_lost(id),
            LinkMessage::Close(Close::Over) => self.end(id, End::Over),
            LinkMessage::Close(Close::Abandoned) => self.end(id, End::Abandoned),
            LinkMessage::Close(Close::Replaced) => self.end(id, End::Leave),
            LinkMessage::Close(Close::Leaving | Close::EngineFailed) => self.previous_lost(id),
            // Something is missing or makes no sense. Start this step again.
            _ => self.previous_lost(id),
        }
    }

    fn next_said(&mut self, id: QuestionId, message: LinkMessage) {
        let now = self.now;
        let tail_at = usize::from(self.part) + 2;
        let Some(q) = self.questions.get_mut(&id) else {
            return;
        };
        let Some(link) = &mut q.next.link else { return };
        let member = link.member;
        match message {
            LinkMessage::Accept { have, path } => {
                link.accepted = true;
                link.position.get_or_insert(have);
                q.next.broken_since = None;
                let changed = self.replace_tail(id, tail_at, &path);
                self.send_waiting(id);
                if changed {
                    self.report_path(id);
                }
            }
            LinkMessage::Path(path) => {
                if self.replace_tail(id, tail_at, &path) {
                    self.report_path(id);
                }
            }
            LinkMessage::Reply { number, frame } if number == q.next.replies => {
                q.next.replies += 1;
                q.next.confirmed |= q.next.stopped;
                let (run, stopped) = (q.run, q.next.stopped);
                self.act(Action::ToEngine {
                    run,
                    lane: Lane::Back,
                    frame,
                });
                if stopped && self.is_leader() {
                    self.peers.succeeded(member);
                    self.end(id, End::Over);
                }
            }
            LinkMessage::Reply { number, .. } if number < q.next.replies => {}
            LinkMessage::Refuse(Refusal::Busy) => {
                q.next.busy.push((member, now + BUSY_FOR));
                self.next_lost(id, "busy", false);
            }
            LinkMessage::Refuse(Refusal::EngineDown) => self.next_lost(id, "engine down", true),
            LinkMessage::Refuse(Refusal::Stale) | LinkMessage::Close(Close::Replaced) => {
                self.end(id, End::Leave);
            }
            LinkMessage::Refuse(Refusal::Gone) | LinkMessage::Close(Close::Over) => {
                if q.next.stopped && !q.next.confirmed {
                    self.next_lost(id, "ended", false);
                } else {
                    self.end(id, End::Over);
                }
            }
            LinkMessage::Close(Close::EngineFailed) => {
                q.next.engine_failures += 1;
                if q.next.engine_failures >= self.config.max_engine_failures {
                    self.end(id, End::Over);
                } else {
                    self.next_lost(id, "engine failed", true);
                }
            }
            LinkMessage::Close(Close::Leaving | Close::Abandoned) => {
                self.next_lost(id, "left", true);
            }
            _ => self.next_lost(id, "wrong message", true),
        }
    }

    fn link_closed(&mut self, link: LinkId) {
        let Some(&id) = self.links.get(&link) else {
            return;
        };
        let Some(q) = self.questions.get(&id) else {
            return;
        };
        if q.previous.link == Some(link) {
            self.previous_lost(id);
        } else {
            self.next_lost(id, "closed", true);
        }
    }

    fn previous_lost(&mut self, id: QuestionId) {
        let now = self.now;
        let leader = self.is_leader();
        let Some(q) = self.questions.get_mut(&id) else {
            return;
        };
        let Some(link) = q.previous.link.take() else {
            return;
        };
        if !leader {
            // the leader has its own ways to notice
            q.previous.missing_since = Some(now);
        }
        self.links.remove(&link);
        self.act(Action::CloseLink(link));
    }

    // ---- the next member

    /// Replace the members from position `at`. Returns true if they changed.
    fn replace_tail(&mut self, id: QuestionId, at: usize, tail: &[MemberId]) -> bool {
        let right = tail
            .iter()
            .zip((0..).skip(at))
            .all(|(m, part)| self.may_hold(*m, part));
        let Some(q) = self.questions.get_mut(&id) else {
            return false;
        };
        if !right || q.path.len() != at + tail.len() || q.path[at..] == *tail {
            return false;
        }
        q.path[at..].copy_from_slice(tail);
        true
    }

    /// Tell the member before us who comes after us now.
    fn report_path(&mut self, id: QuestionId) {
        if self.is_leader() {
            return;
        }
        let Some(q) = self.questions.get(&id) else {
            return;
        };
        let tail = q.path[usize::from(self.part) + 1..].to_vec();
        if let Some(link) = q.previous.link {
            self.send(link, LinkMessage::Path(tail));
        }
    }

    fn next_lost(&mut self, id: QuestionId, why: &str, blame: bool) {
        let (now, next_part) = (self.now, self.next_part());
        let Some(q) = self.questions.get_mut(&id) else {
            return;
        };
        let Some(link) = q.next.link.take() else {
            return;
        };
        q.next.broken_since.get_or_insert(now);
        self.links.remove(&link.id);
        self.send(link.id, LinkMessage::Close(Close::Replaced));
        self.act(Action::CloseLink(link.id));
        self.note(Note::Lost {
            question: id.request,
            part: next_part,
            member: link.member.to_string(),
            why: why.into(),
        });
        if blame {
            self.peers.failed(now, link.member);
        }
        self.open_next(id, false);
    }

    /// Choose the next member and send it everything. `desperate` also tries
    /// members that failed a moment ago.
    fn open_next(&mut self, id: QuestionId, desperate: bool) {
        let (now, me, part, next_part) = (self.now, self.config.me, self.part, self.next_part());
        let Some(q) = self.questions.get_mut(&id) else {
            return;
        };
        if q.next.stopped && q.next.broken_since.is_some() {
            // The answer is complete. Nobody needs to rebuild the conversation.
            if !std::mem::replace(&mut q.next.confirmed, true) && part != self.last_part {
                self.actions.push(Action::ConfirmStop(q.run));
            }
            self.release_tail(id, true);
            if self.is_leader() {
                self.end(id, End::Over);
            } else if let Some(q) = self.questions.get_mut(&id) {
                q.next.search_at = None; // our engine confirms next
            }
            return;
        }
        if part > 0 && q.previous.link.is_none() {
            // Perhaps we were replaced ourselves. Then the members after us belong
            // to somebody else now.
            q.next.broken_since.get_or_insert(now);
            q.next.search_at = Some(now + SEARCH_EVERY);
            return;
        }
        let first_time = q.path.is_empty();
        let chosen = if next_part == 0 {
            Some(q.path.clone())
        } else {
            self.choose(id, desperate)
        };
        let link = LinkId(self.next_id());
        let leader_down = self.peers.is_down(id.leader);
        let Some(q) = self.questions.get_mut(&id) else {
            return;
        };
        let Some(path) = chosen else {
            q.next.broken_since.get_or_insert(now);
            q.next.search_at = Some(now + SEARCH_EVERY);
            return;
        };
        // The leader is the only choice, so there is no hurry to try again.
        if next_part == 0 && (leader_down || q.next.broken_since.is_some() && !desperate) {
            q.next.broken_since.get_or_insert(now);
            q.next.search_at = Some(now + SEARCH_EVERY);
            return;
        }
        let member = path[usize::from(next_part)];
        let same_member = q.path.get(usize::from(next_part)) == Some(&member);
        q.path = path.clone();
        q.next.search_at = None;
        q.next.attempt += 1;
        let mut version = q.previous.version.clone();
        if part == 0 {
            version.clear(); // the version of the way back says nothing here
        }
        version.push(q.next.attempt);
        // Somebody new has nothing yet, so there is no need to wait for its answer.
        let is_new = q.initial && q.next.attempt == 1 || !same_member;
        q.next.link = Some(NextLink {
            id: link,
            member,
            opened: now,
            accepted: false,
            position: is_new.then_some(0),
        });
        let open = Open {
            question: id,
            part: next_part,
            path: path.clone(),
            version,
            initial: q.initial && q.next.attempt == 1,
            replies: q.next.replies,
        };
        let (attempt, messages) = (q.next.attempt, q.next.sent.len());
        self.links.insert(link, id);
        self.peers.chosen(now, member);
        self.act(Action::OpenLink {
            link,
            to: member,
            open,
        });
        if first_time {
            let path = path.iter().map(ToString::to_string).collect();
            self.note(Note::Path {
                question: id.request,
                path,
            });
        } else if attempt > 1 {
            self.note(Note::Replaced {
                question: id.request,
                part: next_part,
                member: member.to_string(),
                messages,
            });
        }
        debug_assert!(member != me);
        self.send_waiting(id);
        if !same_member && !first_time {
            self.report_path(id);
        }
    }

    /// The path with a working next member, or `None`.
    fn choose(&self, id: QuestionId, desperate: bool) -> Option<Vec<MemberId>> {
        let q = self.questions.get(&id)?;
        let now = self.now;
        let next = self.next_part();
        let first_choice = q.next.attempt == 0 && !q.path.is_empty();
        if first_choice && !self.peers.is_down(q.path[usize::from(next)]) {
            return Some(q.path.clone()); // chosen by the leader
        }
        let busy = |m: MemberId| q.next.busy.iter().any(|(b, until)| *b == m && *until > now);
        let mut parts = vec![vec![self.peers.candidate(now, self.config.me)]];
        for part in 1..=self.last_part {
            let index = usize::from(part);
            // Only the next part is replaced. The others keep their data.
            if !q.path.is_empty() && part != next {
                parts.push(vec![self.peers.candidate(now, q.path[index])]);
                continue;
            }
            let mut found = self.peers.candidates(now, part, desperate);
            if part == next {
                found.retain(|c| !busy(c.member));
            }
            if q.path.is_empty()
                && let Some(wanted) = found.iter().find(|c| Some(c.member) == self.through)
            {
                found = vec![*wanted];
            }
            if found.is_empty() && part != next {
                // It may be back by the time it is needed.
                let ids = self
                    .peers
                    .ids()
                    .filter(|m| self.peers.part(*m) == Some(part));
                found = ids.map(|m| self.peers.candidate(now, m)).collect();
            }
            parts.push(found);
        }
        if !q.path.is_empty() {
            parts[0] = vec![self.peers.candidate(now, q.path[0])];
        }
        let input: usize = q.next.sent.iter().map(|f| f.data.len()).sum();
        let work = Work {
            input_bytes: input as f64,
            words: self.config.expected_words,
        };
        // Each question sees each member a little slower than it is, always the same way.
        // So the work spreads over all members that are about as good as the best.
        let slower = |m: MemberId| 1.0 + AS_GOOD * chance(id, m);
        for c in parts.iter_mut().flatten() {
            c.busy_ms *= slower(c.member);
            c.upload_mbps /= slower(c.member);
        }
        let delay = |a, b| self.peers.delay(a, b) * slower(b);
        path::best(&parts, &delay, work).map(|p| p.members)
    }

    /// Send what the next member does not have yet.
    fn send_waiting(&mut self, id: QuestionId) {
        let Some(q) = self.questions.get_mut(&id) else {
            return;
        };
        let Some(NextLink {
            id: link,
            position: Some(position),
            ..
        }) = &mut q.next.link
        else {
            return;
        };
        let link = *link;
        while let Some(frame) = usize::try_from(*position)
            .ok()
            .and_then(|p| q.next.sent.get(p))
        {
            let message = LinkMessage::Data {
                number: *position,
                frame: frame.clone(),
            };
            self.actions.push(Action::Send { link, message });
            *position += 1;
        }
    }

    // ---- the end

    /// Tell the members after a broken step that the question is over.
    fn release_tail(&mut self, id: QuestionId, over: bool) {
        let Some(q) = self.questions.get(&id) else {
            return;
        };
        let mut version = q.previous.version.clone();
        if self.is_leader() {
            version = vec![q.next.attempt];
        }
        let after_next = usize::from(self.part) + 1;
        let tail = q.path.get(after_next..).unwrap_or_default().to_vec();
        for to in tail {
            let message = Control::Release {
                question: id,
                version: version.clone(),
                over,
            };
            self.act(Action::Control { to, message });
        }
    }

    fn end(&mut self, id: QuestionId, how: End) {
        if matches!(how, End::Over | End::Abandoned)
            && self
                .questions
                .get(&id)
                .is_some_and(|q| q.next.link.is_none())
        {
            self.release_tail(id, how == End::Over);
        }
        let Some(q) = self.questions.remove(&id) else {
            return;
        };
        let over = how == End::Over;
        let keep = if over {
            REMEMBER_ENDED
        } else {
            REST_AFTER_DROP
        };
        self.past.insert(id, (self.now + keep, over));
        let close = match how {
            End::Over => Close::Over,
            End::Abandoned => Close::Abandoned,
            End::Leave => Close::Leaving,
            End::EngineFailed => Close::EngineFailed,
        };
        let next = q.next.link.map(|l| l.id);
        for link in q.previous.link.into_iter().chain(next) {
            self.links.remove(&link);
            self.send(link, LinkMessage::Close(close));
            self.act(Action::CloseLink(link));
        }
        self.runs.remove(&q.run);
        self.act(Action::EndRun(q.run));
        self.note(Note::Ended {
            question: id.request,
            how: format!("{how:?}"),
        });
    }
}

/// A number from 0 to 1 for a question and a member, that looks random.
fn chance(question: QuestionId, member: MemberId) -> f64 {
    let mut hasher = DefaultHasher::new();
    (question, member).hash(&mut hasher);
    hasher.finish() as f64 / u64::MAX as f64
}
