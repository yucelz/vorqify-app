//! A made-up group of computers, with its own clock, network and engines.
//!
//! The stand-in engine does simple sums. Like a real model part, its output
//! depends on everything it was sent before, so a wrong, missing or repeated
//! message changes the answer. Everything follows from one random seed, so every
//! failure can be repeated.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, VecDeque};
use std::time::Duration;

use vorqify_router::{
    Action, Close, Config, Control, Event, Frame, Lane, LinkId, LinkMessage, Member, MemberId,
    Node, Note, Open, RunId,
};

pub const MS: u64 = 1000; // the clock counts microseconds
pub const SECOND: u64 = 1000 * MS;
const FROM_OUTSIDE: u64 = 1 << 63;

const READ: u8 = 1; // a piece of the input: has a reply, gives no word
const WORD: u8 = 2; // gives a word, has no reply
const STOP: u8 = 3; // has a reply

fn mix(a: u64, b: u64) -> u64 {
    let x = (a ^ b.rotate_left(29)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    x ^ (x >> 31)
}

fn frame(kind: u8, value: u64) -> Frame {
    let mut data = vec![kind];
    data.extend(value.to_le_bytes());
    Frame {
        data: data.into(),
        stop: kind == STOP,
    }
}

fn open_frame(frame: &Frame) -> (u8, u64) {
    let data = frame.data.load().unwrap();
    (data[0], u64::from_le_bytes(data[1..9].try_into().unwrap()))
}

/// What a question is, and its right answer.
#[derive(Clone, Debug)]
pub struct Script {
    pub leader: usize,
    pub start: u64,
    pub input: Vec<u64>,
    pub words: usize,
}

impl Script {
    /// The words and the replies, worked out without any network.
    fn answer(&self, parts: usize) -> (Vec<u64>, Vec<u64>) {
        let mut states = vec![0; parts];
        let (mut words, mut replies) = (Vec::new(), Vec::new());
        let mut through = |mut value: u64| {
            for state in &mut states[1..] {
                *state = mix(*state, value);
                value = mix(*state, 1);
            }
            let reply = states[1..]
                .iter()
                .rev()
                .fold(7, |below, state| mix(*state, below));
            (value, reply)
        };
        for value in &self.input {
            replies.push(through(*value).1);
        }
        let mut last = 0;
        for _ in 0..self.words {
            last = through(last).0;
            words.push(last);
        }
        (words, replies)
    }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub enum Outcome {
    #[default]
    Running,
    Done,
    /// The leader's engine saw a broken connection.
    Broken,
}

#[derive(Default)]
struct Asked {
    words: Vec<u64>,
    replies: Vec<u64>,
    outcome: Outcome,
    times: Vec<u64>,
}

/// One question in one engine.
#[derive(Default)]
struct Run {
    state: u64,
    /// States that wait for the reply of the next part.
    waiting: VecDeque<(u8, u64)>,
    /// Replies that came before the engine looks for them, during a replay.
    early: VecDeque<u64>,
    /// "Stop" goes on only when nothing is waiting, as in the real engine.
    held_stop: Option<Frame>,
    script: Option<usize>,
    free_at: u64,
}

struct Computer {
    node: Node,
    part: usize,
    on: bool,
    frozen: bool,
    engine_on: bool,
    /// Changes with every start, so that old events are dropped.
    life: u64,
    waiting: Vec<What>,
    runs: BTreeMap<RunId, Run>,
}

#[derive(Clone, Debug)]
pub enum Trouble {
    /// The program ends: every connection closes.
    Kill(usize),
    /// The plug is pulled: nobody is told.
    PowerLoss(usize),
    KillEngine(usize),
    Freeze(usize),
    BreakLinks(usize),
    /// It wants to finish its questions, and then stop.
    Leave(usize),
    /// The server takes it off the list of members.
    Remove(usize),
    /// Everything works again, and it is back on the list.
    Repair(usize),
}

#[derive(Clone, Debug)]
enum What {
    Tick,
    /// Look if the engine works.
    Probe,
    Node(Event),
    /// The newest list of members arrives.
    List,
    /// A message on a link, by its position in `World::links`.
    OnLink {
        link: usize,
        to_opener: bool,
        message: Option<LinkMessage>,
    },
    Arrives {
        link: usize,
        open: Open,
    },
    Trouble(Trouble),
    Ask(usize),
}

struct Entry {
    computer: usize,
    life: u64,
    what: What,
}

struct Link {
    /// (computer, its own name for the link, its life when the link opened)
    ends: [(usize, LinkId, u64); 2],
    open: bool,
    free_at: [u64; 2],
}

pub struct World {
    pub now: u64,
    pub random: fastrand::Rng,
    computers: Vec<Computer>,
    parts: usize,
    /// The list of the server.
    members: Vec<Member>,
    delays: Vec<Vec<u64>>,
    queue: BinaryHeap<Reverse<(u64, u64)>>,
    entries: BTreeMap<u64, Entry>,
    count: u64,
    links: Vec<Link>,
    names: BTreeMap<(usize, LinkId), usize>,
    asked: Vec<Asked>,
    pub scripts: Vec<Script>,
    pub notes: Vec<(u64, usize, Note)>,
    /// This input value ends every engine that reads it.
    pub poison: Option<u64>,
    pub max_running: usize,
    /// Print what happens. Set VORQIFY_SHOW for this.
    pub show: bool,
}

impl World {
    pub fn new(seed: u64, parts: usize, copies: usize, change: impl Fn(&mut Config)) -> Self {
        let mut random = fastrand::Rng::with_seed(seed);
        let total = parts * copies;
        let member = |i: usize| Member {
            id: MemberId(i as u128 + 1),
            part: (i / copies) as u16,
        };
        let members: Vec<Member> = (0..total).map(member).collect();
        let mut delays = vec![vec![0; total]; total];
        for a in 0..total {
            for b in 0..a {
                delays[a][b] = random.u64(MS..60 * MS);
                delays[b][a] = delays[a][b];
            }
        }
        let computers = (0..total).map(|i| {
            let mut config = Config::new(members[i].id, members.clone());
            change(&mut config);
            Computer {
                node: Node::new(config).unwrap(),
                part: i / copies,
                on: true,
                frozen: false,
                engine_on: true,
                life: 0,
                waiting: Vec::new(),
                runs: BTreeMap::new(),
            }
        });
        let mut world = Self {
            now: 0,
            random,
            computers: computers.collect(),
            parts,
            members,
            delays,
            queue: BinaryHeap::new(),
            entries: BTreeMap::new(),
            count: 0,
            links: Vec::new(),
            names: BTreeMap::new(),
            asked: Vec::new(),
            scripts: Vec::new(),
            notes: Vec::new(),
            poison: None,
            max_running: 0,
            show: std::env::var_os("VORQIFY_SHOW").is_some(),
        };
        for i in 0..total {
            world.later(0, i, What::Probe);
            let at = world.random.u64(0..20 * MS);
            world.later(at, i, What::Tick);
        }
        world
    }

    pub fn ask(&mut self, script: Script) -> usize {
        let number = self.scripts.len();
        self.push(script.start, script.leader, 0, What::Ask(number));
        self.scripts.push(script);
        self.asked.push(Asked::default());
        number
    }

    pub fn trouble(&mut self, at: u64, trouble: Trouble) {
        self.push(at, usize::MAX, 0, What::Trouble(trouble));
    }

    pub fn run_until(&mut self, end: u64) {
        while let Some(Reverse((at, number))) = self.queue.peek().copied() {
            if at > end {
                break;
            }
            self.queue.pop();
            self.now = at;
            let entry = self.entries.remove(&number).unwrap();
            self.happen(entry);
        }
        self.now = end;
    }

    /// Run until every question has ended and nothing is left of it.
    pub fn run_until_idle(&mut self, limit: u64) {
        let running = |w: &Self| w.asked.iter().any(|a| a.outcome == Outcome::Running);
        while self.now < limit && (running(self) || self.check_idle().is_err()) {
            self.run_until(self.now + 5 * SECOND);
        }
    }

    pub fn set_all_delays(&mut self, delay: u64) {
        self.delays.iter_mut().flatten().for_each(|d| *d = delay);
    }

    pub fn outcome(&self, question: usize) -> &Outcome {
        &self.asked[question].outcome
    }

    pub fn words(&self, question: usize) -> usize {
        self.asked[question].words.len()
    }

    /// The longest wait between two words.
    pub fn pause(&self, question: usize) -> u64 {
        let times = &self.asked[question].times;
        times.windows(2).map(|w| w[1] - w[0]).max().unwrap_or(0)
    }

    pub fn check_answer(&self, question: usize) -> Result<(), String> {
        let (asked, script) = (&self.asked[question], &self.scripts[question]);
        let (words, replies) = script.answer(self.parts);
        if asked.outcome != Outcome::Done {
            let count = asked.words.len();
            return Err(format!(
                "question {question} is {:?} at word {count}",
                asked.outcome
            ));
        }
        if asked.words != words || asked.replies != replies {
            return Err(format!("question {question} has a different answer"));
        }
        Ok(())
    }

    pub fn check_idle(&self) -> Result<(), String> {
        for (i, computer) in self.computers.iter().enumerate().filter(|(_, c)| c.on) {
            if !computer.node.is_idle() || !computer.runs.is_empty() {
                let left = computer.node.questions();
                return Err(format!("computer {i} still holds {left:?}"));
            }
        }
        Ok(())
    }

    pub fn is_idle(&self, computer: usize) -> bool {
        self.computers[computer].node.is_idle()
    }

    /// How many questions this computer works on.
    pub fn questions(&self, computer: usize) -> usize {
        self.computers[computer].node.questions().len()
    }

    /// The path of the first running question, seen by its leader.
    pub fn path(&self, leader: usize) -> Vec<usize> {
        let questions = self.computers[leader].node.questions();
        let to_index = |id: &String| usize::from_str_radix(id, 16).unwrap() - 1;
        questions[0].path.iter().map(to_index).collect()
    }

    pub fn paths(&self) -> Vec<Vec<usize>> {
        let leaders = 0..self.computers.iter().filter(|c| c.part == 0).count();
        let busy = leaders.filter(|l| !self.computers[*l].node.questions().is_empty());
        busy.map(|l| self.path(l)).collect()
    }

    // ---- the clock

    fn push(&mut self, at: u64, computer: usize, life: u64, what: What) {
        self.count += 1;
        self.queue.push(Reverse((at, self.count)));
        self.entries.insert(
            self.count,
            Entry {
                computer,
                life,
                what,
            },
        );
    }

    fn later(&mut self, wait: u64, computer: usize, what: What) {
        self.push(
            self.now + wait,
            computer,
            self.computers[computer].life,
            what,
        );
    }

    fn happen(&mut self, entry: Entry) {
        if let What::Trouble(trouble) = entry.what {
            self.make_trouble(&trouble);
            return;
        }
        let i = entry.computer;
        let computer = &mut self.computers[i];
        let always = matches!(entry.what, What::Ask(_));
        if !computer.on || (computer.life != entry.life && !always) {
            return;
        }
        if computer.frozen {
            computer.waiting.push(entry.what);
            return;
        }
        match entry.what {
            What::Tick => {
                self.event(i, Event::Tick);
                self.later(50 * MS, i, What::Tick);
            }
            What::Probe => {
                let works = self.computers[i].engine_on;
                self.event(i, Event::EngineHealth(works));
            }
            What::Node(event) => self.event(i, event),
            What::List => self.take_list(i),
            What::Arrives { link, open } => {
                if self.links[link].open {
                    let [(opener, ..), (_, name, _)] = self.links[link].ends;
                    let from = MemberId(opener as u128 + 1);
                    self.event(
                        i,
                        Event::LinkOpened {
                            link: name,
                            from,
                            open,
                        },
                    );
                }
            }
            What::OnLink {
                link,
                to_opener,
                message,
            } => {
                let (_, name, _) = self.links[link].ends[usize::from(!to_opener)];
                if !self.names.contains_key(&(i, name)) {
                    return; // we have closed it already
                }
                match message {
                    Some(message) => self.event(
                        i,
                        Event::LinkMessage {
                            link: name,
                            message,
                        },
                    ),
                    None => {
                        self.names.remove(&(i, name));
                        self.event(i, Event::LinkClosed(name));
                    }
                }
            }
            What::Ask(question) => self.start_question(i, question),
            What::Trouble(_) => {}
        }
    }

    fn event(&mut self, i: usize, event: Event) {
        let now = Duration::from_micros(self.now);
        let actions = self.computers[i].node.handle(now, event);
        let running = self.computers[i].node.questions().len();
        self.max_running = self.max_running.max(running);
        for action in actions {
            self.act(i, action);
        }
    }

    fn act(&mut self, i: usize, action: Action) {
        match action {
            Action::Control { to, message } => {
                let to = to.0 as usize - 1;
                if self.computers[to].on && self.connected(i, to) {
                    let from = MemberId(i as u128 + 1);
                    let wait = self.delays[i][to];
                    self.later(wait, to, What::Node(Event::Control { from, message }));
                }
            }
            Action::OpenLink { link, to, open } => {
                let to = to.0 as usize - 1;
                let number = self.links.len();
                let there = LinkId(FROM_OUTSIDE | number as u64);
                let lives = [self.computers[i].life, self.computers[to].life];
                self.links.push(Link {
                    ends: [(i, link, lives[0]), (to, there, lives[1])],
                    open: true,
                    free_at: [0, 0],
                });
                self.names.insert((i, link), number);
                self.names.insert((to, there), number);
                let round_trip = 2 * self.delays[i][to];
                if self.computers[to].on && self.connected(i, to) {
                    let at = self.now + round_trip + self.delays[i][to];
                    self.links[number].free_at[1] = at;
                    self.push(at, to, lives[1], What::Arrives { link: number, open });
                } else {
                    let what = What::OnLink {
                        link: number,
                        to_opener: true,
                        message: None,
                    };
                    self.later(round_trip, i, what);
                }
            }
            Action::Send { link, message } => self.send(i, link, Some(message)),
            Action::CloseLink(link) => {
                self.send(i, link, None);
                self.names.remove(&(i, link));
            }
            Action::StartRun { run, .. } => {
                self.computers[i].runs.insert(run, Run::default());
            }
            Action::ToEngine { run, lane, frame } => self.engine(i, run, lane, &frame),
            Action::ConfirmStop(run) => self.engine(i, run, Lane::Back, &frame(STOP, 0)),
            Action::EndRun(run) => {
                if let Some(Run {
                    script: Some(question),
                    ..
                }) = self.computers[i].runs.remove(&run)
                {
                    let asked = &mut self.asked[question];
                    if asked.outcome == Outcome::Running {
                        asked.outcome = Outcome::Broken;
                    }
                }
            }
            Action::Note(note) => {
                if self.show {
                    println!("{:>8} ms  {:x}: {note:?}", self.now / MS, i + 1);
                }
                self.notes.push((self.now, i, note));
            }
        }
    }

    /// Send on a link, in order. `None` closes it.
    fn send(&mut self, i: usize, name: LinkId, message: Option<LinkMessage>) {
        let Some(&number) = self.names.get(&(i, name)) else {
            return;
        };
        let side = usize::from(self.links[number].ends[0].0 != i);
        let (other, _, life) = self.links[number].ends[1 - side];
        let wait = self.delays[i][other] + self.random.u64(0..3 * MS);
        let link = &mut self.links[number];
        if !link.open {
            return;
        }
        let at = (self.now + wait).max(link.free_at[1 - side]);
        link.free_at[1 - side] = at;
        self.push(
            at,
            other,
            life,
            What::OnLink {
                link: number,
                to_opener: side == 1,
                message,
            },
        );
    }

    /// Break all links of a computer, or those to one other, and tell the ends that
    /// still work.
    fn break_links(&mut self, i: usize, to: Option<usize>, tell: bool) {
        for number in 0..self.links.len() {
            let ends = self.links[number].ends;
            let has = |computer| ends.iter().any(|e| e.0 == computer);
            if !self.links[number].open || !has(i) || !to.is_none_or(has) {
                continue;
            }
            self.links[number].open = false;
            for (side, (computer, _, life)) in ends.into_iter().enumerate() {
                if tell {
                    let what = What::OnLink {
                        link: number,
                        to_opener: side == 0,
                        message: None,
                    };
                    let wait = self.delays[ends[0].0][ends[1].0];
                    self.push(self.now + wait, computer, life, what);
                }
            }
        }
    }

    // ---- trouble

    fn make_trouble(&mut self, trouble: &Trouble) {
        match *trouble {
            Trouble::Kill(i) => self.turn_off(i, true),
            Trouble::PowerLoss(i) => self.turn_off(i, false),
            Trouble::KillEngine(i) => {
                if self.computers[i].on {
                    self.stop_engine(i);
                    let wait = self.random.u64(0..500 * MS);
                    self.later(wait, i, What::Probe);
                }
            }
            Trouble::Leave(i) => self.later(0, i, What::Node(Event::Leave)),
            Trouble::Freeze(i) => self.computers[i].frozen = true,
            Trouble::BreakLinks(i) => {
                self.break_links(i, None, true);
                for other in 0..self.computers.len() {
                    if other != i {
                        let lost = Event::PeerLost(MemberId(i as u128 + 1));
                        self.later(MS, other, What::Node(lost));
                    }
                }
            }
            Trouble::Remove(i) => {
                self.members.retain(|m| m.id.0 != i as u128 + 1);
                self.send_lists();
            }
            Trouble::Repair(i) => {
                self.repair(i);
                let id = MemberId(i as u128 + 1);
                if !self.members.iter().any(|m| m.id == id) {
                    let part = self.computers[i].part as u16;
                    self.members.push(Member { id, part });
                    self.send_lists();
                }
            }
        }
    }

    // ---- the list of members

    /// It reaches everybody at another moment.
    fn send_lists(&mut self) {
        for i in 0..self.computers.len() {
            let wait = self.random.u64(MS..3 * SECOND);
            self.later(wait, i, What::List);
        }
    }

    fn take_list(&mut self, i: usize) {
        let list = self.members.clone();
        if !list.iter().any(|m| m.id.0 == i as u128 + 1) {
            return; // the server says nothing to strangers
        }
        for other in 0..self.computers.len() {
            let id = MemberId(other as u128 + 1);
            if self.knows(i, other) && !list.iter().any(|m| m.id == id) {
                self.break_links(i, Some(other), true);
                let lost = Event::PeerLost(MemberId(i as u128 + 1));
                self.later(self.delays[i][other], other, What::Node(lost));
            }
        }
        self.event(i, Event::Members(list));
    }

    fn knows(&self, i: usize, other: usize) -> bool {
        let members = &self.computers[i].node.config().members;
        members.iter().any(|m| m.id.0 == other as u128 + 1)
    }

    /// Both must have the other one on their list.
    fn connected(&self, a: usize, b: usize) -> bool {
        self.knows(a, b) && self.knows(b, a)
    }

    fn stop_engine(&mut self, i: usize) {
        self.computers[i].engine_on = false;
        for (run, state) in std::mem::take(&mut self.computers[i].runs) {
            if let Some(question) = state.script {
                self.asked[question].outcome = Outcome::Broken;
            }
            self.later(MS, i, What::Node(Event::RunEnded(run)));
        }
    }

    fn turn_off(&mut self, i: usize, tell: bool) {
        if !self.computers[i].on {
            return;
        }
        self.stop_engine(i);
        self.break_links(i, None, tell);
        let computer = &mut self.computers[i];
        computer.on = false;
        computer.frozen = false;
        computer.life += 1;
        computer.waiting.clear();
        if tell {
            for other in 0..self.computers.len() {
                if other != i && self.computers[other].on {
                    let lost = Event::PeerLost(MemberId(i as u128 + 1));
                    self.later(self.delays[i][other], other, What::Node(lost));
                }
            }
        }
    }

    fn repair(&mut self, i: usize) {
        if !self.computers[i].on {
            let config = self.computers[i].node.config().clone();
            self.computers[i].node = Node::new(config).unwrap();
            self.computers[i].on = true;
            self.later(0, i, What::Tick);
            self.later(MS, i, What::List);
        }
        if !self.computers[i].engine_on {
            self.computers[i].engine_on = true;
            self.later(500 * MS, i, What::Probe);
        }
        if self.computers[i].frozen {
            self.computers[i].frozen = false;
            for what in std::mem::take(&mut self.computers[i].waiting) {
                self.later(0, i, what);
            }
        }
    }

    // ---- the stand-in engine

    fn start_question(&mut self, i: usize, question: usize) {
        if !self.computers[i].engine_on {
            self.asked[question].outcome = Outcome::Broken;
            return;
        }
        let run = RunId(FROM_OUTSIDE | question as u64);
        let new = Run {
            script: Some(question),
            ..Run::default()
        };
        self.computers[i].runs.insert(run, new);
        let request = question as u64;
        self.event(
            i,
            Event::QuestionStarted {
                run,
                request,
                session: 1,
            },
        );
        for value in self.scripts[question].input.clone() {
            self.engine_says(i, run, Lane::Forward, frame(READ, value));
        }
    }

    fn engine_says(&mut self, i: usize, run: RunId, lane: Lane, frame: Frame) {
        let work = self.random.u64(100..4 * MS);
        let now = self.now;
        let Some(state) = self.computers[i].runs.get_mut(&run) else {
            return;
        };
        state.free_at = state.free_at.max(now) + work;
        let wait = state.free_at - now;
        self.later(wait, i, What::Node(Event::FromEngine { run, lane, frame }));
    }

    fn engine(&mut self, i: usize, run: RunId, lane: Lane, received: &Frame) {
        if !self.computers[i].engine_on {
            self.later(MS, i, What::Node(Event::RunEnded(run)));
            return;
        }
        if !self.computers[i].runs.contains_key(&run) {
            return;
        }
        let (kind, value) = open_frame(received);
        if self.poison == Some(value) && self.computers[i].part > 0 {
            self.computers[i].runs.remove(&run);
            self.later(MS, i, What::Node(Event::RunEnded(run)));
            return;
        }
        let last = self.computers[i].part == self.parts - 1;
        let state = self.computers[i].runs.get_mut(&run).unwrap();
        if let Some(question) = state.script {
            self.first_part_engine(i, run, question, lane, kind, value);
            return;
        }
        let mut say = Vec::new();
        if lane == Lane::Back {
            state.early.push_back(value);
        } else if kind == STOP && !state.waiting.is_empty() {
            state.held_stop = Some(received.clone());
        } else {
            if kind != STOP {
                state.state = mix(state.state, value);
            }
            let out = mix(state.state, 1);
            match (last, kind) {
                (true, WORD) => say.push((Lane::Forward, frame(WORD, out))),
                (true, _) => say.push((Lane::Back, frame(kind, mix(state.state, 7)))),
                (false, _) => {
                    say.push((Lane::Forward, frame(kind, out)));
                    if kind != WORD {
                        state.waiting.push_back((kind, state.state));
                    }
                }
            }
        }
        while !state.waiting.is_empty() && !state.early.is_empty() {
            let (kind, below) = state.waiting.pop_front().unwrap();
            let value = state.early.pop_front().unwrap();
            say.push((Lane::Back, frame(kind, mix(below, value))));
            if state.waiting.is_empty()
                && let Some(stop) = state.held_stop.take()
            {
                state.waiting.push_back((STOP, state.state));
                say.push((Lane::Forward, stop));
            }
        }
        for (lane, frame) in say {
            self.engine_says(i, run, lane, frame);
        }
    }

    fn first_part_engine(
        &mut self,
        i: usize,
        run: RunId,
        question: usize,
        lane: Lane,
        kind: u8,
        value: u64,
    ) {
        let (asked, script) = (&mut self.asked[question], &self.scripts[question]);
        let next = match (lane, kind) {
            (Lane::Back, STOP) => {
                asked.outcome = Outcome::Done;
                return;
            }
            (Lane::Back, _) => {
                asked.replies.push(value);
                if asked.replies.len() < script.input.len() {
                    return;
                }
                frame(WORD, 0)
            }
            (Lane::Forward, _) => {
                asked.words.push(value);
                asked.times.push(self.now);
                if asked.words.len() == script.words {
                    frame(STOP, 0)
                } else {
                    frame(WORD, value)
                }
            }
        };
        self.engine_says(i, run, Lane::Forward, next);
    }

    /// Act like a member that does not follow the rules.
    pub fn inject(&mut self, i: usize, event: Event) -> Vec<Action> {
        self.computers[i]
            .node
            .handle(Duration::from_micros(self.now), event)
    }
}

/// Messages a stranger might send, for the tests that check they are refused.
pub fn bad_messages() -> Vec<LinkMessage> {
    vec![
        LinkMessage::Accept {
            have: u64::MAX,
            path: vec![MemberId(0); 9],
        },
        LinkMessage::Data {
            number: 5,
            frame: frame(READ, 1),
        },
        LinkMessage::Reply {
            number: u64::MAX,
            frame: frame(READ, 1),
        },
        LinkMessage::Path(vec![MemberId(9); 3]),
        LinkMessage::Close(Close::Replaced),
    ]
}

pub fn bad_status() -> Control {
    Control::Status {
        engine_ok: true,
        running: u16::MAX,
        upload_mbps: f32::NAN,
        work_ms: -1.0,
        delays: vec![(MemberId(1), f32::NAN), (MemberId(2), -5.0)],
    }
}
