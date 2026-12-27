//! Notices when the owner needs the internet, for example in a video call.
//!
//! What matters is the upload: at home it is the narrow side, and only the router uses
//! much of it while this computer shares. The system counts everything that leaves the
//! computer. What we did not send ourselves is from the owner. We see only how much,
//! never what or where to.

use std::time::Duration;

/// Look this often.
pub const LOOK_EVERY: Duration = Duration::from_secs(1);
/// The router may send this much while the owner needs the internet, in Mbit/s. A
/// running answer needs less than 2, only long questions become slower.
pub const SLOW_MBPS: f64 = 2.0;
/// A call with a picture sends more than this, in Mbit/s. Programs in the background
/// send less.
const NEEDED: f64 = 0.5;
/// We know what we sent only roughly.
const UNSURE: f64 = 0.15;
/// How much one look counts. A single web page or message changes little.
const WEIGHT: f64 = 0.3;
/// Calls can be silent for a moment.
const GOES_ON_FOR: Duration = Duration::from_secs(30);

#[derive(Default)]
pub struct Internet {
    /// When we looked, what the computer had sent, and how much of it was ours.
    last: Option<(Duration, u64, u64)>,
    /// What the owner sends, in Mbit/s.
    owner: f64,
    needed_until: Option<Duration>,
}

impl Internet {
    /// Look again. Returns whether the owner needs the internet now. `ours` is what
    /// the router has sent so far.
    pub fn look(&mut self, now: Duration, ours: u64) -> bool {
        match sent() {
            Some(all) => self.learn(now, all, ours),
            None => false,
        }
    }

    fn learn(&mut self, now: Duration, all: u64, ours: u64) -> bool {
        let last = self.last.replace((now, all, ours));
        if let Some((before, all_before, ours_before)) = last
            && now > before
        {
            let mbps = |bytes: u64| bytes as f64 * 8.0 / 1e6 / (now - before).as_secs_f64();
            // The numbers start again when a network goes away.
            let all = mbps(all.saturating_sub(all_before));
            let ours = mbps(ours.saturating_sub(ours_before));
            self.owner += WEIGHT * ((all - ours).max(0.0) - self.owner);
            if self.owner > NEEDED && self.owner > ours * UNSURE {
                self.needed_until = Some(now + GOES_ON_FOR);
            }
        }
        self.needed_until.is_some_and(|until| now < until)
    }
}

/// Bytes that left this computer since it started.
#[cfg(target_os = "linux")]
fn sent() -> Option<u64> {
    most_sent(&std::fs::read_to_string("/proc/net/dev").ok()?)
}

#[cfg(not(target_os = "linux"))]
fn sent() -> Option<u64> {
    None
}

/// The connection that sent the most. Not the sum: with a VPN or Docker, the same data
/// passes several of them.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn most_sent(table: &str) -> Option<u64> {
    let line = |line: &str| {
        let (name, numbers) = line.split_once(':')?;
        let sent = numbers.split_whitespace().nth(8)?.parse().ok()?;
        (name.trim() != "lo").then_some(sent)
    };
    table.lines().filter_map(line).max()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "\
Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo: 9999999    737    0    0    0     0          0         0  9999999     737    0    0    0     0       0          0
enp3s0:  315305     377    0    0    0     0          0         0   598128     395    0    0    0     0       0          0
  tun0:  215305     377    0    0    0     0          0         0   498128     395    0    0    0     0       0          0
";

    #[test]
    fn reads_the_table_of_the_system() {
        assert_eq!(most_sent(TABLE), Some(598_128));
        assert_eq!(most_sent("nonsense"), None);
    }

    /// Seconds until the owner's need was noticed, if they and we send so many Mbit/s.
    fn noticed(owner: f64, ours: f64) -> Option<u64> {
        let mut internet = Internet::default();
        let bytes = |mbps: f64, second: u64| (mbps * second as f64 * 1e6 / 8.0) as u64;
        (0..60).find(|&second| {
            let now = Duration::from_secs(second);
            // The headers of our packets are not counted exactly.
            let all = bytes(owner + ours * 1.05, second);
            internet.learn(now, all, bytes(ours, second))
        })
    }

    #[test]
    fn notices_a_call_but_not_our_own_work() {
        assert_eq!(noticed(0.1, 0.0), None);
        assert_eq!(noticed(0.1, 50.0), None);
        assert!(noticed(1.0, 0.0).unwrap() <= 3);
        assert!(noticed(2.5, 10.0).unwrap() <= 5);
    }

    #[test]
    fn one_message_is_not_a_call_and_a_call_ends() {
        let mut internet = Internet::default();
        let at = Duration::from_secs;
        assert!(!internet.learn(at(0), 0, 0));
        assert!(!internet.learn(at(1), 150_000, 0)); // 1.2 Mbit, once
        assert!(!internet.learn(at(2), 150_000, 0));
        let mut all = 150_000;
        for second in 3..10 {
            all += 300_000;
            internet.learn(at(second), all, 0);
        }
        let quiet: Vec<bool> = (10..60)
            .map(|second| internet.learn(at(second), all, 0))
            .collect();
        assert!(quiet[..29].iter().all(|needed| *needed));
        assert!(quiet[35..].iter().all(|needed| !needed));
        // another network starts to count from zero
        assert!(!internet.learn(at(60), 0, 0));
    }
}
