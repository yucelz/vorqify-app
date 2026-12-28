//! Questions in a simulated group while computers disappear and come back.
//!
//! The first tests repeat those of the Python router (`prototype/test_router.py`).
//! The last ones make random trouble in thousands of groups:
//!
//! ```text
//! VORQIFY_SIMULATIONS=100000 cargo test --release -p vorqify-router --test simulation
//! ```

mod world;

use world::{MS, Outcome, SECOND, Script, Trouble, World};

use vorqify_router::{Action, Close, Event, LinkId, LinkMessage, MemberId, Note, Open, QuestionId};

const PARTS: usize = 5;
const COPIES: usize = 3;
/// The routers know each other by then.
const READY: u64 = SECOND;

fn script(leader: usize, words: usize) -> Script {
    Script {
        leader,
        start: READY,
        input: vec![11, 12, 13],
        words,
    }
}

/// Ask `questions`, make trouble in the middle, and check every answer.
fn check(questions: usize, trouble: impl FnOnce(&mut World)) -> World {
    let mut world = World::new(5, PARTS, COPIES, |_| {});
    for q in 0..questions {
        world.ask(script(q % COPIES, 60));
    }
    world.run_until(READY + 3 * SECOND);
    assert!(
        world.words(0) > 5 && world.words(0) < 50,
        "{} words",
        world.words(0)
    );
    trouble(&mut world);
    world.run_until(300 * SECOND);
    for q in 0..questions {
        world.check_answer(q).unwrap();
    }
    world.check_idle().unwrap();
    world
}

fn now(world: &mut World, trouble: Trouble) {
    world.trouble(world.now, trouble);
}

#[test]
fn no_failure() {
    let world = check(1, |_| {});
    assert!(
        !world
            .notes
            .iter()
            .any(|(_, _, n)| matches!(n, Note::Lost { .. }))
    );
}

#[test]
fn questions_spread_over_copies() {
    let mut world = World::new(5, PARTS, COPIES, |_| {});
    world.set_all_delays(20 * MS);
    for q in 0..6 {
        let start = READY + q * SECOND;
        world.ask(Script {
            start,
            ..script(q as usize % COPIES, 100)
        });
    }
    world.run_until_idle(300 * SECOND);
    for q in 0..6 {
        world.check_answer(q).unwrap();
    }
    assert_eq!(world.max_running, 2);
}

#[test]
fn any_part_killed() {
    for part in 1..PARTS {
        let world = check(1, |w| {
            let lost = w.path(0)[part];
            now(w, Trouble::Kill(lost));
        });
        assert!(
            world.pause(0) < SECOND,
            "part {part}: {} ms",
            world.pause(0) / MS
        );
    }
}

#[test]
fn any_engine_killed() {
    for part in 1..PARTS {
        check(1, |w| {
            let lost = w.path(0)[part];
            now(w, Trouble::KillEngine(lost));
        });
    }
}

#[test]
fn power_loss_is_noticed_in_time() {
    for part in 1..PARTS {
        let world = check(1, |w| {
            let lost = w.path(0)[part];
            now(w, Trouble::PowerLoss(lost));
        });
        assert!(
            world.pause(0) < 3 * SECOND,
            "part {part}: {} ms",
            world.pause(0) / MS
        );
    }
}

#[test]
fn only_the_lost_copy_is_replaced() {
    check(3, |w| {
        let before = w.paths();
        let lost = before[0][2];
        now(w, Trouble::Kill(lost));
        w.run_until(w.now + SECOND);
        for (old, new) in before.iter().zip(w.paths()) {
            for (part, (a, b)) in old.iter().zip(&new).enumerate() {
                assert_eq!(a != b, *a == lost, "part {part}: {before:?}");
            }
        }
    });
}

#[test]
fn a_frozen_copy_and_its_late_output() {
    for part in 1..PARTS {
        check(1, |w| {
            let frozen = w.path(0)[part];
            now(w, Trouble::Freeze(frozen));
            w.run_until(w.now + 3 * SECOND);
            assert_ne!(w.path(0)[part], frozen);
            now(w, Trouble::Repair(frozen)); // it still wants to send
        });
    }
}

#[test]
fn two_neighbours_killed_together() {
    check(1, |w| {
        let path = w.path(0);
        now(w, Trouble::Kill(path[2]));
        now(w, Trouble::Kill(path[3]));
    });
}

#[test]
fn all_parts_but_the_first_killed_together() {
    check(1, |w| {
        for lost in w.path(0).split_off(1) {
            now(w, Trouble::Kill(lost));
        }
    });
}

#[test]
fn three_killed_in_a_row() {
    check(1, |w| {
        for part in 1..=3 {
            let lost = w.path(0)[part];
            now(w, Trouble::Kill(lost));
            w.run_until(w.now + 300 * MS);
        }
    });
}

#[test]
fn all_copies_of_a_part_gone_for_a_while() {
    for part in [2, PARTS - 1] {
        check(1, |w| {
            for copy in 0..COPIES {
                now(w, Trouble::Kill(part * COPIES + copy));
            }
            w.trouble(w.now + 5 * SECOND, Trouble::Repair(part * COPIES + 1));
        });
    }
}

/// The server takes a member off the list while it works on a question.
#[test]
fn a_removed_member_is_replaced() {
    for part in 1..PARTS {
        let mut removed = 0;
        let world = check(6, |w| {
            removed = w.path(0)[part];
            now(w, Trouble::Remove(removed));
        });
        let used_later = world.notes.iter().any(|(at, _, note)| {
            let id = MemberId(removed as u128 + 1).to_string();
            let used = match note {
                Note::Replaced { member, .. } => *member == id,
                Note::Path { path, .. } => path.contains(&id),
                _ => false,
            };
            used && *at > READY + 6 * SECOND // everybody has the new list by then
        });
        assert!(!used_later);
    }
}

/// Nobody notices when a computer leaves politely.
#[test]
fn a_leaving_member_finishes_its_questions() {
    for part in 1..PARTS {
        let mut world = World::new(5, PARTS, COPIES, |_| {});
        for q in 0..3 {
            world.ask(script(q, 60));
        }
        world.run_until(READY + 3 * SECOND);
        let leaving = world.path(0)[part];
        now(&mut world, Trouble::Leave(leaving));
        for q in 0..6 {
            let start = world.now + SECOND + q * 200 * MS;
            world.ask(Script {
                start,
                ..script(q as usize % COPIES, 60)
            });
        }
        world.run_until(world.now + SECOND / 2);
        let before = world.questions(leaving);
        assert!(before > 0);
        while !world.is_idle(leaving) {
            assert!(world.questions(leaving) <= before, "it took a new one");
            assert!(world.now < 60 * SECOND);
            world.run_until(world.now + 50 * MS);
        }
        now(&mut world, Trouble::Kill(leaving));
        world.run_until(300 * SECOND);
        for q in 0..9 {
            world.check_answer(q).unwrap();
        }
        let lost = |(_, _, note): &&(u64, usize, Note)| matches!(note, Note::Lost { .. });
        assert_eq!(world.notes.iter().find(lost), None, "part {part}");
        world.check_idle().unwrap();
    }
}

/// The owner needs the internet: new questions take the other copies.
#[test]
fn a_spare_member_helps_only_if_nobody_else_can() {
    for (spare, alone) in [(false, false), (true, false), (true, true)] {
        let mut world = World::new(5, PARTS, COPIES, |_| {});
        world.set_all_delays(20 * MS);
        world.run_until(READY);
        let member = 2 * COPIES;
        if spare {
            world.inject(member, Event::Spare(true));
        }
        if alone {
            now(&mut world, Trouble::Kill(member + 1));
            now(&mut world, Trouble::Kill(member + 2));
        }
        for q in 0..COPIES as u64 {
            let start = READY + (q + 1) * SECOND;
            world.ask(Script {
                start,
                ..script(q as usize, 100)
            });
        }
        world.run_until(READY + (COPIES as u64 + 1) * SECOND);
        let used = world.paths().iter().any(|path| path.contains(&member));
        assert_eq!(used, !spare || alone);
        world.run_until_idle(300 * SECOND);
        for q in 0..COPIES {
            world.check_answer(q).unwrap();
        }
    }
}

/// On a quiet network, all copies are about as good, so they take turns.
#[test]
fn equal_copies_take_turns() {
    let mut world = World::new(5, PARTS, COPIES, |_| {});
    world.set_all_delays(20 * MS);
    let mut paths = std::collections::BTreeSet::new();
    for q in 0..10 {
        world.run_until(world.now.max(READY) + SECOND);
        world.ask(Script {
            start: world.now,
            ..script(0, 10)
        });
        world.run_until(world.now + 300 * MS);
        paths.extend(world.paths());
        world.run_until_idle(300 * SECOND);
        world.check_answer(q).unwrap();
    }
    assert!(paths.len() > 5, "{paths:?}");
}

/// Computers that reach each other only through a relay do not work next to each other.
#[test]
fn a_direct_way_is_better_than_a_relay() {
    let mut world = World::new(5, PARTS, COPIES, |_| {});
    world.set_all_delays(20 * MS);
    world.run_until(READY);
    // Between part 2 and 3, only copies with the same number reach each other directly.
    let id = |part, copy| MemberId((part * COPIES + copy) as u128 + 1);
    for copy in 0..COPIES {
        for (part, other) in [(1, 2), (2, 1)] {
            let relayed = (0..COPIES).filter(|c| *c != copy).map(|c| id(other, c));
            world.inject(part * COPIES + copy, Event::Relayed(relayed.collect()));
        }
    }
    world.run_until(world.now + 4 * SECOND); // until everybody has heard of it
    for q in 0..10 {
        world.run_until(world.now + SECOND);
        world.ask(Script {
            start: world.now,
            ..script(0, 10)
        });
        world.run_until(world.now + 300 * MS);
        let path = world.path(0);
        assert_eq!(path[1] % COPIES, path[2] % COPIES, "{path:?}");
        world.run_until_idle(300 * SECOND);
        world.check_answer(q).unwrap();
    }
}

/// The first part reaches nobody. Another copy of it can go on with the question.
#[test]
fn a_leader_that_is_alone_gives_up_soon() {
    let mut world = World::new(5, PARTS, COPIES, |_| {});
    world.ask(script(0, 60));
    world.run_until(READY + 3 * SECOND);
    for other in 1..PARTS * COPIES {
        now(&mut world, Trouble::PowerLoss(other));
    }
    world.run_until(world.now + 2 * SECOND);
    assert_eq!(*world.outcome(0), Outcome::Running);
    world.run_until(world.now + 5 * SECOND);
    assert_eq!(*world.outcome(0), Outcome::Broken);
}

#[test]
fn a_new_member_helps() {
    check(3, |w| {
        for copy in 0..COPIES {
            now(w, Trouble::Remove(2 * COPIES + copy));
        }
        w.trouble(w.now + 10 * SECOND, Trouble::Repair(2 * COPIES + 1));
    });
}

#[test]
fn all_copies_gone_for_good() {
    let mut world = World::new(5, PARTS, COPIES, |_| {});
    world.ask(script(0, 60));
    world.run_until(READY + 3 * SECOND);
    for copy in 0..COPIES {
        now(&mut world, Trouble::Kill(2 * COPIES + copy));
    }
    world.run_until(READY + 50 * SECOND);
    assert_eq!(*world.outcome(0), Outcome::Running);
    world.run_until(READY + 70 * SECOND);
    assert_eq!(*world.outcome(0), Outcome::Broken); // and the user gets a clear message
    world.run_until(300 * SECOND);
    world.check_idle().unwrap();
}

/// The question ends quickly on all computers, and nobody else is blamed.
#[test]
fn first_part_lost() {
    for trouble in [
        Trouble::Kill(0),
        Trouble::PowerLoss(0),
        Trouble::KillEngine(0),
    ] {
        let mut world = World::new(5, PARTS, COPIES, |_| {});
        world.ask(script(0, 60));
        world.run_until(READY + 3 * SECOND);
        now(&mut world, trouble);
        world.run_until(world.now + 100 * SECOND);
        for (_, _, note) in &world.notes {
            if let Note::MemberDown { member } = note {
                assert_eq!(member, "1");
            }
        }
        now(&mut world, Trouble::Repair(0));
        world.run_until(world.now + SECOND);
        world.check_idle().unwrap();
    }
}

/// A question that breaks every engine must not break the whole group.
#[test]
fn a_harmful_question_is_given_up() {
    let mut world = World::new(5, PARTS, COPIES, |c| c.max_engine_failures = 2);
    world.poison = Some(666);
    let bad = Script {
        leader: 0,
        start: READY,
        input: vec![1, 666],
        words: 5,
    };
    world.ask(bad);
    world.ask(script(1, 60));
    world.run_until(300 * SECOND);
    assert_eq!(*world.outcome(0), Outcome::Broken);
    world.check_answer(1).unwrap();
    world.check_idle().unwrap();
}

/// Members outside the path cannot take over or end a question.
#[test]
fn wrong_messages_are_refused() {
    let mut world = World::new(5, PARTS, COPIES, |_| {});
    world.ask(script(0, 60));
    world.run_until(READY + 2 * SECOND);
    let path = world.path(0);
    let ids: Vec<MemberId> = path.iter().map(|i| MemberId(*i as u128 + 1)).collect();
    let victim = path[2];
    let stranger = (3..6).find(|c| *c != path[1]).unwrap();
    let question = QuestionId {
        leader: ids[0],
        request: 0,
        session: 1,
        round: 1,
    };
    let open = |path: Vec<MemberId>, part, version| Open {
        question,
        part,
        path,
        version,
        initial: false,
        replies: 0,
    };
    let mut other = ids.clone();
    other[1] = MemberId(stranger as u128 + 1);
    let attempts = [
        (stranger, open(ids.clone(), 2, vec![9, 9])), // not on its own path
        (path[1], open(ids.clone(), 2, vec![1, 1])),  // an old version
        (path[1], open(ids.clone(), 3, vec![9, 9, 9])), // a part we do not hold
        (path[1], open(ids[..3].to_vec(), 2, vec![9, 9])), // a path that is too short
        (stranger, open(other.clone(), 2, vec![0, 9])), // replaced long ago
    ];
    for (n, (from, open)) in attempts.into_iter().enumerate() {
        let from = MemberId(from as u128 + 1);
        let link = LinkId(1 << 63 | 1 << 40 | n as u64);
        let actions = world.inject(victim, Event::LinkOpened { link, from, open });
        assert!(matches!(
            actions[0],
            Action::Send {
                message: LinkMessage::Refuse(_),
                ..
            }
        ));
        for message in world::bad_messages() {
            let none = world.inject(victim, Event::LinkMessage { link, message });
            assert!(none.is_empty());
        }
    }
    let from = MemberId(stranger as u128 + 1);
    let release = vorqify_router::Control::Release {
        question,
        version: vec![9, 9],
        over: true,
    };
    world.inject(
        victim,
        Event::Control {
            from,
            message: release,
        },
    );
    world.inject(
        0,
        Event::Control {
            from,
            message: world::bad_status(),
        },
    );
    world.run_until(300 * SECOND);
    world.check_answer(0).unwrap();
}

/// Data for messages that were never sent only breaks that one link.
#[test]
fn a_gap_restarts_the_step() {
    let mut world = World::new(5, PARTS, COPIES, |_| {});
    world.ask(script(0, 60));
    world.run_until(READY + 2 * SECOND);
    let victim = world.path(0)[1];
    let link = LinkId(1 << 63 | 1 << 40);
    let path = world
        .path(0)
        .iter()
        .map(|i| MemberId(*i as u128 + 1))
        .collect();
    let question = QuestionId {
        leader: MemberId(1),
        request: 0,
        session: 1,
        round: 1,
    };
    let open = Open {
        question,
        part: 1,
        path,
        version: vec![1],
        initial: true,
        replies: 0,
    };
    let actions = world.inject(
        victim,
        Event::LinkOpened {
            link,
            from: MemberId(1),
            open,
        },
    );
    let refused = LinkMessage::Refuse(vorqify_router::Refusal::Stale);
    assert_eq!(
        actions[0],
        Action::Send {
            link,
            message: refused
        }
    );
    assert_ne!(
        LinkMessage::Close(Close::Over),
        LinkMessage::Close(Close::Leaving)
    );
}

/// Random groups, questions and trouble. Every part keeps losing copies, also
/// all of them for some seconds. Every answer must be right to the last word.
fn random_group(seed: u64) -> (u64, Result<(), String>) {
    let mut random = fastrand::Rng::with_seed(seed);
    let (parts, copies) = (random.usize(2..=7), random.usize(1..=4));
    let mut world = World::new(seed, parts, copies, |c| {
        c.max_engine_failures = u32::MAX;
        c.alone_for = c.search_for; // nobody moves the question to another leader here
    });
    let questions = random.usize(1..=6);
    let leaders = random.usize(1..=copies);
    for _ in 0..questions {
        let input = (0..random.usize(1..6)).map(|_| random.u64(..)).collect();
        world.ask(Script {
            leader: random.usize(..leaders),
            start: READY + random.u64(0..5 * SECOND),
            input,
            words: random.usize(1..80),
        });
    }
    let troubles = random.u64(1..=12);
    let mut lost = 0;
    for _ in 0..troubles {
        // the first part has its own test
        let victim = random.usize(copies..parts * copies);
        let at = READY + random.u64(0..20 * SECOND);
        let trouble = match random.u8(0..7) {
            0 => Trouble::Kill(victim),
            1 => Trouble::PowerLoss(victim),
            2 => Trouble::KillEngine(victim),
            3 => Trouble::Freeze(victim),
            4 => Trouble::Remove(victim),
            5 => Trouble::Leave(victim),
            _ => Trouble::BreakLinks(random.usize(..parts * copies)),
        };
        lost += u64::from(!matches!(trouble, Trouble::BreakLinks(_)));
        if world.show {
            println!("{:>8} ms  {trouble:?} (numbers from 0)", at / MS);
        }
        world.trouble(at, trouble.clone());
        // nobody starts a computer again within two seconds
        let shortest = if matches!(trouble, Trouble::PowerLoss(_)) {
            2 * SECOND
        } else {
            100 * MS
        };
        let repaired = at + random.u64(shortest..10 * SECOND);
        if matches!(trouble, Trouble::Leave(_)) {
            // sometimes before its questions are finished
            world.trouble(random.u64(at..repaired), Trouble::Kill(victim));
        }
        world.trouble(repaired, Trouble::Repair(victim));
    }
    world.run_until(READY + 31 * SECOND); // all trouble is over
    world.run_until_idle(400 * SECOND);
    let result = (0..questions).try_for_each(|q| world.check_answer(q));
    (lost, result.and_then(|()| world.check_idle()))
}

#[test]
fn thousands_of_random_losses() {
    let count = std::env::var("VORQIFY_SIMULATIONS")
        .ok()
        .and_then(|n| n.parse().ok());
    let first = std::env::var("VORQIFY_SEED")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    let count: u64 = count.unwrap_or(2000);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get() as u64);
    let results = std::thread::scope(|scope| {
        let work = |thread| {
            move || {
                (first..first + count)
                    .filter(|seed| seed % threads == thread)
                    .map(|seed| {
                        let result = std::panic::catch_unwind(|| random_group(seed));
                        (seed, result.unwrap_or((0, Err("panic".into()))))
                    })
                    .collect::<Vec<_>>()
            }
        };
        let running: Vec<_> = (0..threads).map(|t| scope.spawn(work(t))).collect();
        running
            .into_iter()
            .flat_map(|r| r.join().unwrap())
            .collect::<Vec<_>>()
    });
    let lost: u64 = results.iter().map(|(_, (lost, _))| lost).sum();
    let mut failed: Vec<_> = results
        .iter()
        .filter_map(|(s, (_, r))| Some((s, r.as_ref().err()?)))
        .collect();
    failed.sort();
    println!(
        "{count} groups, {lost} lost computers, {} failures",
        failed.len()
    );
    assert!(failed.is_empty(), "{:#?}", &failed[..failed.len().min(10)]);
    assert!(count < 1000 || lost > count);
}
