//! Choosing the best path through the parts of the model.
//!
//! ```text
//! time for one word   = every trip + every computer's waiting and working time
//! time to read input  = input size / slowest upload on the path
//! score               = time to read input + expected words x time for one word
//! ```
//!
//! The lowest score wins. For a fixed slowest upload this is a shortest path
//! search, part by part, so the search is repeated for each upload speed in the
//! group, leaving out slower computers each time.

use crate::MemberId;

/// A computer that could hold one part of the path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate {
    pub member: MemberId,
    /// Upload speed, in megabits a second.
    pub upload_mbps: f64,
    /// Expected waiting and working time for one word, in milliseconds.
    pub busy_ms: f64,
}

/// What we expect of the question.
#[derive(Clone, Copy, Debug)]
pub struct Work {
    /// Data sent between two parts to read the input.
    pub input_bytes: f64,
    pub words: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Path {
    pub members: Vec<MemberId>,
    /// Milliseconds.
    pub score: f64,
}

/// The best path, or `None` if a part has no candidate.
///
/// `parts` holds the candidates of each part in order. The first part normally
/// has one, the leader. `delay` is the time for one trip in milliseconds.
pub fn best(
    parts: &[Vec<Candidate>],
    delay: &dyn Fn(MemberId, MemberId) -> f64,
    work: Work,
) -> Option<Path> {
    let (first, rest) = parts.split_first()?;
    first
        .iter()
        .filter_map(|leader| best_from(leader, rest, delay, work))
        .min_by(|a, b| a.score.total_cmp(&b.score))
}

/// The best path for one leader. `rest` holds the parts after the first.
fn best_from(
    leader: &Candidate,
    rest: &[Vec<Candidate>],
    delay: &dyn Fn(MemberId, MemberId) -> f64,
    work: Work,
) -> Option<Path> {
    // The last part sends only words, so its upload speed does not count.
    let senders = &rest[..rest.len().saturating_sub(1)];
    let mut speeds: Vec<f64> = senders
        .iter()
        .flatten()
        .map(|c| c.upload_mbps.min(leader.upload_mbps))
        .chain([leader.upload_mbps])
        .collect();
    speeds.sort_by(f64::total_cmp);
    speeds.dedup();

    speeds
        .into_iter()
        .filter_map(|slowest| {
            let (members, word_ms) = shortest(leader, rest, delay, slowest)?;
            // megabits a second = kilobits a millisecond
            let read_ms = work.input_bytes * 8.0 / 1000.0 / slowest;
            let score = read_ms + work.words * word_ms;
            Some(Path { members, score })
        })
        .min_by(|a, b| a.score.total_cmp(&b.score))
}

/// The path with the shortest time for one word, among computers that upload at
/// `slowest` or faster.
fn shortest(
    leader: &Candidate,
    rest: &[Vec<Candidate>],
    delay: &dyn Fn(MemberId, MemberId) -> f64,
    slowest: f64,
) -> Option<(Vec<MemberId>, f64)> {
    struct Step {
        member: MemberId,
        time: f64,
        /// Index in the step before.
        from: usize,
    }
    let mut steps = vec![vec![Step {
        member: leader.member,
        time: leader.busy_ms,
        from: 0,
    }]];
    for (i, candidates) in rest.iter().enumerate() {
        let is_last = i + 1 == rest.len();
        let before = &steps[i];
        let step: Vec<Step> = candidates
            .iter()
            .filter(|c| is_last || c.upload_mbps >= slowest)
            .filter_map(|c| {
                let (from, time) = before
                    .iter()
                    .map(|b| b.time + delay(b.member, c.member))
                    .enumerate()
                    .min_by(|a, b| a.1.total_cmp(&b.1))?;
                Some(Step {
                    member: c.member,
                    time: time + c.busy_ms,
                    from,
                })
            })
            .collect();
        steps.push(step);
    }
    let (mut at, time) = steps
        .last()?
        .iter()
        .map(|s| {
            s.time
                + if rest.is_empty() {
                    0.0
                } else {
                    delay(s.member, leader.member)
                }
        })
        .enumerate()
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    let mut members = Vec::with_capacity(steps.len());
    for step in steps.iter().rev() {
        members.push(step[at].member);
        at = step[at].from;
    }
    members.reverse();
    Some((members, time))
}
