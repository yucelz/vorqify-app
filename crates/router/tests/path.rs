//! The path search, compared with trying every path.

use std::collections::HashMap;

use vorqify_router::MemberId;
use vorqify_router::path::{Candidate, Path, Work, best};

type Delays = HashMap<(MemberId, MemberId), f64>;

fn candidate(id: u128, upload_mbps: f64, busy_ms: f64) -> Candidate {
    Candidate {
        member: MemberId(id),
        upload_mbps,
        busy_ms,
    }
}

/// The score, straight from the formula in the architecture document.
fn score(path: &[Candidate], delays: &Delays, work: Work) -> f64 {
    let ring = path.iter().zip(path.iter().cycle().skip(1));
    let trips: f64 = ring.map(|(a, b)| delays[&(a.member, b.member)]).sum();
    let busy: f64 = path.iter().map(|c| c.busy_ms).sum();
    let senders = &path[..path.len() - 1];
    let slowest = senders
        .iter()
        .map(|c| c.upload_mbps)
        .fold(f64::MAX, f64::min);
    work.input_bytes * 8.0 / 1000.0 / slowest + work.words * (trips + busy)
}

fn try_all(parts: &[Vec<Candidate>], delays: &Delays, work: Work) -> f64 {
    let mut paths = vec![Vec::new()];
    for part in parts {
        let longer = |path: &Vec<Candidate>| {
            part.iter()
                .map(|c| [path.clone(), vec![*c]].concat())
                .collect::<Vec<_>>()
        };
        paths = paths.iter().flat_map(longer).collect();
    }
    paths
        .iter()
        .map(|p| score(p, delays, work))
        .fold(f64::MAX, f64::min)
}

fn search(parts: &[Vec<Candidate>], delays: &Delays, work: Work) -> Option<Path> {
    best(parts, &|a, b| delays[&(a, b)], work)
}

#[test]
fn finds_the_best_path_in_every_simulated_group() {
    let mut random = fastrand::Rng::with_seed(1);
    for group in 0..3000 {
        let mut next = 0;
        let parts: Vec<Vec<Candidate>> = (0..random.usize(2..=5))
            .map(|part| {
                let copies = if part == 0 { 1 } else { random.usize(1..=4) };
                (0..copies)
                    .map(|_| {
                        next += 1;
                        let upload = [5.0, 10.0, 20.0, 40.0, 100.0, 500.0][random.usize(0..6)];
                        candidate(next, upload, random.f64() * 60.0)
                    })
                    .collect()
            })
            .collect();
        let everyone: Vec<Candidate> = parts.concat();
        let mut delays = Delays::new();
        for a in &everyone {
            for b in &everyone {
                delays.insert((a.member, b.member), random.f64() * 80.0);
            }
        }
        // from almost no input to a very long one
        let work = Work {
            input_bytes: 10f64.powf(random.f64() * 6.0 + 2.0),
            words: random.f64() * 500.0 + 1.0,
        };

        let found = search(&parts, &delays, work).unwrap();
        let expected = try_all(&parts, &delays, work);
        assert!(
            (found.score - expected).abs() < 1e-6 * expected,
            "group {group}"
        );
        let members: Vec<Candidate> = found
            .members
            .iter()
            .zip(&parts)
            .map(|(id, part)| *part.iter().find(|c| c.member == *id).unwrap())
            .collect();
        assert!((score(&members, &delays, work) - expected).abs() < 1e-6 * expected);
    }
}

/// The example in section 5.2 of the architecture document.
#[test]
fn a_busy_neighbour_loses() {
    let [a, b, c, d, e] = [1, 2, 3, 4, 5].map(MemberId);
    let mut delays = Delays::new();
    for (from, to, ms) in [
        (a, b, 10.0),
        (a, c, 25.0),
        (b, d, 10.0),
        (b, e, 30.0),
        (c, d, 15.0),
        (c, e, 10.0),
        (d, a, 20.0),
        (e, a, 12.0),
    ] {
        delays.insert((from, to), ms);
    }
    let parts = [
        vec![candidate(1, 20.0, 0.0)],
        vec![candidate(2, 20.0, 30.0), candidate(3, 20.0, 5.0)],
        vec![candidate(4, 20.0, 5.0), candidate(5, 20.0, 5.0)],
    ];
    let work = Work {
        input_bytes: 0.0,
        words: 1.0,
    };
    let path = search(&parts, &delays, work).unwrap();
    assert_eq!(path.members, [a, c, e]);
    assert!((path.score - 57.0).abs() < 1e-9);
}

#[test]
fn a_part_without_copies_has_no_path() {
    let parts = [vec![candidate(1, 20.0, 0.0)], vec![]];
    let work = Work {
        input_bytes: 0.0,
        words: 1.0,
    };
    assert_eq!(best(&parts, &|_, _| 1.0, work), None);
}

/// 60 computers, the size of a big group.
#[test]
fn a_big_group_is_quick() {
    let mut random = fastrand::Rng::with_seed(2);
    let parts: Vec<Vec<Candidate>> = (0..20u128)
        .map(|part| {
            let mut copy = |c| candidate(part * 3 + c, random.f64() * 100.0 + 1.0, 5.0);
            if part == 0 {
                vec![copy(0)]
            } else {
                (0..3).map(copy).collect()
            }
        })
        .collect();
    let started = std::time::Instant::now();
    let work = Work {
        input_bytes: 1e7,
        words: 300.0,
    };
    assert!(best(&parts, &|a, b| (a.0 ^ b.0) as f64, work).is_some());
    assert!(
        started.elapsed().as_millis() < 100,
        "{:?}",
        started.elapsed()
    );
}
