//! Locks this program, and everything it starts, away from the owner's files.
//!
//! On Linux with [Landlock](https://landlock.io): a program gives up access to all
//! files except those it names, for ever, and without administrator rights. We do this
//! before we talk to anybody. The engine gets a second, smaller lock: it sees only
//! itself and its part of the model, not our secret key, and it can open connections
//! only to our router. A filter for system calls closes the other ways out: packets
//! without a connection, other kinds of connections, the owner's key ring, and the
//! desktop, which would start programs for it that are not locked.
//!
//! What this does not stop: a program can still learn that a file exists if it knows
//! the path. And the agent itself has to talk to the desktop, to ask whether somebody
//! uses the computer.

use std::path::PathBuf;

use anyhow::Result;

/// Programs, libraries and settings of the system, without anything personal.
const SYSTEM: [&str; 9] = [
    "/usr", "/bin", "/sbin", "/lib", "/lib64", "/etc", "/sys", "/proc", "/opt",
];
/// Where the system keeps the addresses of its name servers, and the driver its socket.
const RUNNING: [&str; 3] = [
    "/run/systemd/resolve",
    "/run/resolvconf",
    "/run/nvidia-persistenced",
];
/// The graphics card, and a few devices that hold nothing.
const DEVICES: [&str; 7] = ["nvidia", "null", "zero", "full", "random", "urandom", "tty"];

/// What a program may use besides the system and the graphics card.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Allowed {
    /// Files and folders to read. Programs in them may be started.
    pub read: Vec<PathBuf>,
    /// Folders to read, change, and start programs from.
    pub change: Vec<PathBuf>,
    /// Restrict connections to these. `None` leaves the network open.
    pub ports: Option<Ports>,
    /// Any kind of connection. Only for `tests/join/card.sh`, to find out what a new
    /// driver needs.
    pub any_socket: bool,
    /// Not the memory that programs share. Only for `tests/join/card.sh`, to find out
    /// whether the driver can do without it.
    pub no_shared_memory: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ports {
    pub listen: Vec<u16>,
    pub connect: Vec<u16>,
}

impl Allowed {
    /// As options for the guard.
    pub fn to_words(&self) -> Vec<String> {
        let path = |name: &str, p: &PathBuf| [name.to_owned(), p.display().to_string()];
        let port = |name: &str, p: &u16| [name.to_owned(), p.to_string()];
        let mut words: Vec<[String; 2]> = Vec::new();
        words.extend(self.read.iter().map(|p| path("--read", p)));
        words.extend(self.change.iter().map(|p| path("--change", p)));
        if let Some(ports) = &self.ports {
            words.extend(ports.listen.iter().map(|p| port("--listen", p)));
            words.extend(ports.connect.iter().map(|p| port("--connect", p)));
        }
        words.into_iter().flatten().collect()
    }

    /// Takes the options off, and returns the rest.
    pub fn from_words<'a>(mut words: &'a [&'a str]) -> Result<(Self, &'a [&'a str])> {
        let mut allowed = Self::default();
        let mut ports = Ports::default();
        while let [name, value, rest @ ..] = words {
            match *name {
                "--read" => allowed.read.push(value.into()),
                "--change" => allowed.change.push(value.into()),
                "--listen" => ports.listen.push(value.parse()?),
                "--connect" => ports.connect.push(value.parse()?),
                "--shared-memory" => allowed.no_shared_memory = *value == "none",
                "--sockets" => allowed.any_socket = *value == "any",
                _ => break,
            }
            words = rest;
        }
        allowed.ports = Some(ports);
        Ok((allowed, words))
    }
}

/// Lock this program in, for ever. Returns whether the files are really locked: old
/// systems cannot do it. Must be called before there are other threads.
#[cfg(target_os = "linux")]
pub fn lock(allowed: &Allowed) -> Result<bool> {
    use landlock::{
        ABI, Access, AccessFs, AccessNet, NetPort, PathBeneath, PathFd, Ruleset, RulesetAttr,
        RulesetCreatedAttr, RulesetStatus, Scope,
    };
    // Files since Linux 5.13 to 6.2, connections since 6.7. What an older system does
    // not know is left out.
    let abi = ABI::V4;
    let (all, read) = (AccessFs::from_all(abi), AccessFs::from_read(abi));
    let mut rules = Ruleset::default().handle_access(all)?;
    if allowed.ports.is_some() {
        rules = rules.handle_access(AccessNet::from_all(abi))?;
        // Since Linux 6.12: do not talk to other programs without a file, or stop them.
        rules = rules.scope(Scope::AbstractUnixSocket)?;
        rules = rules.scope(Scope::Signal)?;
    }
    let mut rules = rules.create()?;

    let system = SYSTEM.iter().chain(&RUNNING).map(PathBuf::from);
    let mut paths: Vec<(PathBuf, _)> = system.map(|p| (p, read)).collect();
    paths.extend(allowed.read.iter().map(|p| (p.clone(), read)));
    paths.extend(allowed.change.iter().map(|p| (p.clone(), all)));
    paths.extend(devices().into_iter().map(|p| (p, all)));
    if !allowed.no_shared_memory {
        paths.push(("/dev/shm".into(), all)); // the driver may share memory between programs
    }
    // NVIDIA's library gives its threads names here, and does not start without that. The
    // engine may only do it for itself. The agent does not know yet which engine it starts.
    let naming = AccessFs::WriteFile | AccessFs::Truncate;
    if allowed.ports.is_some() {
        let itself = std::fs::File::open("/proc/self")?;
        rules = rules.add_rule(PathBeneath::new(&itself, read | naming))?;
        // The rule holds as long as this folder is known to the system. So it stays open
        // for ever, also in the program that takes our place.
        std::mem::forget(rustix::io::dup(&itself)?);
    } else {
        paths.push(("/proc".into(), read | naming));
    }
    // To find the devices again, when the engine gets its own lock.
    paths.push(("/dev".into(), AccessFs::ReadDir.into()));
    for (path, mut access) in paths {
        let Ok(place) = PathFd::new(&path) else {
            continue; // not every system has all of them
        };
        if !path.is_dir() {
            access &= AccessFs::from_file(abi);
        }
        rules = rules.add_rule(PathBeneath::new(place, access))?;
    }
    if let Some(ports) = &allowed.ports {
        for port in &ports.listen {
            rules = rules.add_rule(NetPort::new(*port, AccessNet::BindTcp))?;
        }
        for port in &ports.connect {
            rules = rules.add_rule(NetPort::new(*port, AccessNet::ConnectTcp))?;
        }
    }
    let result = rules.restrict_self()?;
    Ok(result.ruleset != RulesetStatus::NotEnforced)
}

#[cfg(target_os = "linux")]
fn devices() -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir("/dev") else {
        return Vec::new();
    };
    let ours = |path: &PathBuf| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        DEVICES.contains(&name.as_ref()) || name.starts_with(DEVICES[0])
    };
    entries.flatten().map(|e| e.path()).filter(ours).collect()
}

/// For the engine: no sockets except TCP, which [`lock`] restricts, and two kinds that stay
/// on this computer: a rare one that NVIDIA's library opens for itself and does not start
/// without (the desktop uses another kind), and questions to the system about its own
/// network. Also no access to the owner's key ring, and no rooms of its own inside the
/// system, where it would have more rights. For ever, too.
#[cfg(target_os = "linux")]
pub fn restrict_calls(allowed: &Allowed) -> Result<()> {
    if allowed.any_socket {
        return Ok(());
    }
    use seccompiler::{
        BpfProgram, SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter,
        SeccompRule,
    };
    let when = |argument, op, value: i32| {
        SeccompCondition::new(argument, SeccompCmpArgLen::Dword, op, value as u64)
    };
    let family = |value| when(0, SeccompCmpOp::Eq, value);
    let not_family = |value| when(0, SeccompCmpOp::Ne, value);
    let kind = |value| when(1, SeccompCmpOp::MaskedEq(0xf), value);
    let not_protocol = |value| when(2, SeccompCmpOp::Ne, value);
    let mut sockets = vec![
        vec![
            not_family(libc::AF_INET)?,
            not_family(libc::AF_INET6)?,
            not_family(libc::AF_UNIX)?,
            not_family(libc::AF_NETLINK)?,
        ],
        // The desktop, and other programs on this computer. Left is SOCK_SEQPACKET.
        vec![family(libc::AF_UNIX)?, kind(libc::SOCK_STREAM)?],
        vec![family(libc::AF_UNIX)?, kind(libc::SOCK_DGRAM)?],
        vec![family(libc::AF_UNIX)?, kind(libc::SOCK_RAW)?], // the same as SOCK_DGRAM
    ];
    for internet in [libc::AF_INET, libc::AF_INET6] {
        // The lock for files and ports knows only plain TCP. Multipath TCP would pass it.
        sockets.push(vec![
            family(internet)?,
            not_protocol(0)?,
            not_protocol(libc::IPPROTO_TCP)?,
        ]);
        for other in [libc::SOCK_DGRAM, libc::SOCK_RAW, libc::SOCK_SEQPACKET] {
            sockets.push(vec![family(internet)?, kind(other)?]);
        }
    }
    let rules = |conditions: Vec<Vec<_>>| -> Result<Vec<SeccompRule>, _> {
        conditions.into_iter().map(SeccompRule::new).collect()
    };
    let new_user = SeccompCmpOp::MaskedEq(libc::CLONE_NEWUSER as u64);
    let new_user = when(0, new_user, libc::CLONE_NEWUSER)?;
    let always = Vec::new;
    let refused = vec![
        (libc::SYS_socket, rules(sockets)?),
        (libc::SYS_io_uring_setup, always()), // could open sockets in another way
        (libc::SYS_keyctl, always()),
        (libc::SYS_add_key, always()),
        (libc::SYS_request_key, always()),
        (libc::SYS_unshare, always()),
        (libc::SYS_setns, always()),
        (libc::SYS_clone, rules(vec![vec![new_user]])?),
        (libc::SYS_bpf, always()),
        (libc::SYS_perf_event_open, always()),
        (libc::SYS_userfaultfd, always()),
    ];
    // Its wishes are in memory, where a filter can't look. Programs that hear that the
    // system does not know this call take `clone`.
    let unknown = vec![(libc::SYS_clone3, always())];
    for (calls, error) in [(refused, libc::EPERM), (unknown, libc::ENOSYS)] {
        let filter = SeccompFilter::new(
            with_second_numbers(calls),
            SeccompAction::Allow,
            SeccompAction::Errno(error as u32),
            std::env::consts::ARCH.try_into()?,
        )?;
        let program: BpfProgram = filter.try_into()?;
        seccompiler::apply_filter(&program)?;
    }
    Ok(())
}

/// Some systems with Intel and AMD processors know each call under a second number, too.
#[cfg(target_os = "linux")]
fn with_second_numbers<T: Clone>(calls: Vec<(i64, T)>) -> std::collections::BTreeMap<i64, T> {
    const SECOND: i64 = 0x4000_0000;
    let second = calls
        .clone()
        .into_iter()
        .map(|(n, rule)| (n | SECOND, rule));
    let second: Vec<_> = second.filter(|_| cfg!(target_arch = "x86_64")).collect();
    calls.into_iter().chain(second).collect()
}

#[cfg(not(target_os = "linux"))]
pub fn restrict_calls(_: &Allowed) -> Result<()> {
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn lock(_: &Allowed) -> Result<bool> {
    let _ = (SYSTEM, RUNNING, DEVICES);
    Ok(false)
}

/// The driver creates its devices when a program needs them for the first time, with a
/// helper that needs administrator rights. After the lock, that is not possible.
pub fn wake_card() {
    let mut helper = std::process::Command::new("nvidia-modprobe");
    helper.args(["-u", "-c", "0"]);
    let _ = helper.stderr(std::process::Stdio::null()).status();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_guard_understands_what_is_allowed() {
        let allowed = Allowed {
            read: vec!["/a b".into()],
            change: vec!["/c".into()],
            ports: Some(Ports {
                listen: vec![1, 2],
                connect: vec![3],
            }),
            ..Allowed::default()
        };
        let mut words = allowed.to_words();
        words.extend(["/engine".into(), "--read".into(), "x".into()]);
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let (read, rest) = Allowed::from_words(&words).unwrap();
        assert_eq!(read, allowed);
        assert_eq!(rest, ["/engine", "--read", "x"]);
    }
}
