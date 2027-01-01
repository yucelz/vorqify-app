//! What a router knows about the other members: who works, how far away they
//! are, and how busy they are.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use crate::node::{Config, Member};
use crate::path::Candidate;
use crate::{Control, MemberId};

/// Used until a delay was measured.
const UNKNOWN_DELAY_MS: f64 = 100.0;
/// Added to each trip that takes the way through a relay. Relays are slow for a lot of
/// data, and they are for finding each other, so any direct way is better.
const RELAY_COSTS_MS: f64 = 100.0;
/// Our own choices count as load until the other side's next report.
const CHOICE_COUNTS_FOR: Duration = Duration::from_secs(1);
const MAX_COOLDOWN_DOUBLINGS: u32 = 5;

struct Peer {
    part: u16,
    up: bool,
    engine_ok: bool,
    heard: Duration,
    running: u16,
    upload_mbps: f64,
    work_ms: f64,
    /// Measured by us, one trip.
    delay_ms: Option<f64>,
    /// Measured by them, with what a relay costs.
    delays: BTreeMap<MemberId, f64>,
    failures: u32,
    /// Not chosen before this time, unless there is nobody else.
    avoid_until: Duration,
}

pub(crate) struct Peers {
    me: MemberId,
    peers: BTreeMap<MemberId, Peer>,
    choices: Vec<(Duration, MemberId)>,
    /// We reach these only through a relay.
    relayed: BTreeSet<MemberId>,
    places: u16,
    cooldown: Duration,
    silence: Duration,
}

impl Peer {
    fn new(part: u16, config: &Config) -> Self {
        Self {
            part,
            up: false,
            engine_ok: false,
            heard: Duration::ZERO,
            running: 0,
            upload_mbps: config.upload_mbps,
            work_ms: config.work_ms,
            delay_ms: None,
            delays: BTreeMap::new(),
            failures: 0,
            avoid_until: Duration::ZERO,
        }
    }
}

impl Peers {
    pub fn new(config: &Config) -> Self {
        let mut peers = Self {
            me: config.me,
            peers: BTreeMap::new(),
            choices: Vec::new(),
            relayed: BTreeSet::new(),
            places: config.places,
            cooldown: config.cooldown,
            silence: config.ping_every + config.ping_timeout,
        };
        peers.set(config);
        peers
    }

    /// Take over the list of members. Returns those that are no longer in it, and
    /// if they were up. What we know about the others stays.
    pub fn set(&mut self, config: &Config) -> Vec<(MemberId, bool)> {
        let part_of = |id: MemberId| config.members.iter().find(|m| m.id == id).map(|m| m.part);
        let mut gone = Vec::new();
        self.peers.retain(|id, peer| {
            let stays = part_of(*id) == Some(peer.part);
            if !stays {
                gone.push((*id, peer.up));
            }
            stays
        });
        for Member { id, part } in &config.members {
            if *id != self.me {
                let new = || Peer::new(*part, config);
                self.peers.entry(*id).or_insert_with(new);
            }
        }
        gone
    }

    pub fn ids(&self) -> impl Iterator<Item = MemberId> + '_ {
        self.peers.keys().copied()
    }

    pub fn part(&self, member: MemberId) -> Option<u16> {
        self.peers.get(&member).map(|p| p.part)
    }

    /// Also true for computers that are not members.
    pub fn is_down(&self, member: MemberId) -> bool {
        let works = |p: &Peer| p.up && p.engine_ok;
        member != self.me && !self.peers.get(&member).is_some_and(works)
    }

    /// Members that cannot be used now.
    pub fn down(&self) -> Vec<MemberId> {
        let down = |p: &Peer| !p.up || !p.engine_ok;
        self.peers
            .iter()
            .filter(|(_, p)| down(p))
            .map(|(id, _)| *id)
            .collect()
    }

    pub fn delays(&self) -> Vec<(MemberId, f32)> {
        let known = |(id, p): (&MemberId, &Peer)| Some((*id, p.delay_ms? as f32));
        self.peers.iter().filter_map(known).collect()
    }

    pub fn set_relayed(&mut self, members: BTreeSet<MemberId>) {
        self.relayed = members;
    }

    /// The time for one trip, and more for one through a relay.
    fn cost(&self, member: MemberId) -> Option<f64> {
        let relay = self.relayed.contains(&member);
        let more = if relay { RELAY_COSTS_MS } else { 0.0 };
        Some(self.peers.get(&member)?.delay_ms? + more)
    }

    /// The costs of the trips to all others, for the others.
    pub fn costs(&self) -> Vec<(MemberId, f32)> {
        let known = |id: &MemberId| Some((*id, self.cost(*id)? as f32));
        self.peers.keys().filter_map(known).collect()
    }

    /// Learn from a message. Returns true if the member just became usable or
    /// unusable.
    pub fn heard(&mut self, now: Duration, from: MemberId, message: &Control) -> bool {
        let Some(peer) = self.peers.get_mut(&from) else {
            return false;
        };
        let before = peer.up && peer.engine_ok;
        peer.up = true;
        peer.heard = now;
        match message {
            Control::Ping { .. } | Control::Release { .. } => {}
            Control::Pong {
                sent_ms,
                engine_ok,
                running,
            } => {
                let trip = (now.as_millis() as u64).saturating_sub(*sent_ms) as f64 / 2.0;
                let smooth = |old: f64| old * 0.8 + trip * 0.2;
                peer.delay_ms = Some(peer.delay_ms.map_or(trip, smooth));
                peer.engine_ok = *engine_ok;
                peer.running = *running;
            }
            Control::Status {
                engine_ok,
                running,
                upload_mbps,
                work_ms,
                delays,
            } => {
                peer.engine_ok = *engine_ok;
                peer.running = *running;
                // Never trust a number that would break the search.
                let positive = |x: f32| x.is_finite() && x > 0.0;
                if positive(*upload_mbps) {
                    peer.upload_mbps = f64::from(*upload_mbps);
                }
                if positive(*work_ms) {
                    peer.work_ms = f64::from(*work_ms);
                }
                let good = delays.iter().filter(|d| d.1.is_finite() && d.1 >= 0.0);
                peer.delays = good.map(|(id, ms)| (*id, f64::from(*ms))).collect();
            }
        }
        before != (peer.up && peer.engine_ok)
    }

    /// Returns true if the member was up until now.
    pub fn lost(&mut self, member: MemberId) -> bool {
        let peer = self.peers.get_mut(&member);
        peer.is_some_and(|p| std::mem::replace(&mut p.up, false))
    }

    /// Members that were silent for too long.
    pub fn silent(&self, now: Duration) -> Vec<MemberId> {
        let silent = |p: &Peer| p.up && now.saturating_sub(p.heard) > self.silence;
        self.peers
            .iter()
            .filter(|(_, p)| silent(p))
            .map(|(id, _)| *id)
            .collect()
    }

    /// We were asleep ourselves, so silence says nothing about the others.
    pub fn restart_clocks(&mut self, now: Duration) {
        for peer in self.peers.values_mut() {
            peer.heard = now;
        }
    }

    pub fn failed(&mut self, now: Duration, member: MemberId) {
        if let Some(peer) = self.peers.get_mut(&member) {
            let doublings = peer.failures.min(MAX_COOLDOWN_DOUBLINGS);
            peer.avoid_until = now + self.cooldown * 2u32.pow(doublings);
            peer.failures += 1;
        }
    }

    /// The member carried a question to its end.
    pub fn succeeded(&mut self, member: MemberId) {
        if let Some(peer) = self.peers.get_mut(&member) {
            peer.failures = 0;
            peer.avoid_until = Duration::ZERO;
        }
    }

    pub fn chosen(&mut self, now: Duration, member: MemberId) {
        self.choices
            .retain(|(at, _)| now.saturating_sub(*at) < CHOICE_COUNTS_FOR);
        self.choices.push((now, member));
    }

    /// The members that can take `part` now. Members that failed lately are left
    /// out unless `desperate`.
    pub fn candidates(&self, now: Duration, part: u16, desperate: bool) -> Vec<Candidate> {
        let mut found: Vec<Candidate> = self
            .peers
            .iter()
            .filter(|(_, p)| p.part == part && p.up && p.engine_ok)
            .filter(|(_, p)| desperate || p.avoid_until <= now)
            .filter(|(id, _)| self.load(now, **id) < self.places)
            .map(|(id, _)| self.candidate(now, *id))
            .collect();
        if found.is_empty() && desperate {
            // The load can be out of date. The member itself will refuse if full.
            let usable = |(_, p): &(&MemberId, &Peer)| p.part == part && p.up && p.engine_ok;
            let all = self.peers.iter().filter(usable);
            found = all.map(|(id, _)| self.candidate(now, *id)).collect();
        }
        found
    }

    pub fn candidate(&self, now: Duration, member: MemberId) -> Candidate {
        let load = f64::from(self.load(now, member));
        match self.peers.get(&member) {
            Some(p) => Candidate {
                member,
                upload_mbps: p.upload_mbps,
                busy_ms: p.work_ms * (load + 1.0),
            },
            // Ourselves, the same on every path we compare.
            None => Candidate {
                member,
                upload_mbps: f64::MAX,
                busy_ms: 0.0,
            },
        }
    }

    fn load(&self, now: Duration, member: MemberId) -> u16 {
        let recent = |(at, id): &&(Duration, MemberId)| {
            *id == member && now.saturating_sub(*at) < CHOICE_COUNTS_FOR
        };
        let chosen = self.choices.iter().filter(recent).count() as u16;
        self.peers
            .get(&member)
            .map_or(0, |p| p.running)
            .saturating_add(chosen)
    }

    /// What one trip costs, measured by either side.
    pub fn delay(&self, a: MemberId, b: MemberId) -> f64 {
        let measured = |from: MemberId, to: MemberId| {
            if from == self.me {
                self.cost(to)
            } else {
                self.peers.get(&from)?.delays.get(&to).copied()
            }
        };
        measured(a, b)
            .or_else(|| measured(b, a))
            .unwrap_or(UNKNOWN_DELAY_MS)
    }
}
