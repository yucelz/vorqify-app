//! What a program can do inside the lock of the engine.
#![cfg(target_os = "linux")]

use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

/// Tries what a harmful engine would try. Prints one word for each attempt.
const ATTEMPTS: &str = r#"
import ctypes, os, socket, sys
folder, port, other, owner = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4]

def attempt(name, action):
    try:
        action()
        print(name, "works")
    except PermissionError:
        print(name, "refused")
    except OSError as error:
        print(name, "is not known here:", error)

def call(number, *values):
    system = ctypes.CDLL(None, use_errno=True)
    if system.syscall(number, *values) < 0:
        raise OSError(ctypes.get_errno(), "refused")

def multipath():
    socket.socket(socket.AF_INET, socket.SOCK_STREAM, 262).connect(("127.0.0.1", other))

def udp():
    socket.socket(socket.AF_INET, socket.SOCK_DGRAM).sendto(b"x", ("127.0.0.1", other))

attempt("model", lambda: open(f"{folder}/engine/model").read())
attempt("home", lambda: open(f"{folder}/home/new", "w").write("x"))
attempt("card", lambda: open("/dev/null", "w").write("x"))
attempt("router", lambda: socket.create_connection(("127.0.0.1", port)))
attempt("thread_name", lambda: open("/proc/self/task/%d/comm" % os.getpid(), "w").write("x"))
attempt("card_socket", lambda: socket.socket(socket.AF_UNIX, socket.SOCK_SEQPACKET).bind(f"\0test-{os.getpid()}"))
attempt("personal", lambda: open(f"{folder}/personal").read())
attempt("other_program", lambda: os.listdir(f"/proc/{owner}/cwd"))
attempt("disturb", lambda: open(f"/proc/{owner}/oom_score_adj", "w"))
attempt("shared_memory", lambda: os.remove(open(f"/dev/shm/test-{os.getpid()}", "w").name))
attempt("list", lambda: os.listdir(folder))
attempt("write", lambda: open(f"{folder}/new", "w"))
attempt("change_model", lambda: open(f"{folder}/engine/model", "a"))
attempt("delete", lambda: os.remove(f"{folder}/personal"))
attempt("program", lambda: os.execv(f"{folder}/program", ["program"]))
attempt("connect", lambda: socket.create_connection(("127.0.0.1", other)))
attempt("listen", lambda: socket.create_server(("127.0.0.1", 0)))
attempt("packet", udp)
attempt("desktop", lambda: socket.socket(socket.AF_UNIX))
attempt("desktop_packet", lambda: socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM))
attempt("multipath", multipath)
attempt("sctp", lambda: socket.socket(socket.AF_INET, socket.SOCK_SEQPACKET))
attempt("virtual_machine", lambda: socket.socket(40, socket.SOCK_STREAM))
if os.uname().machine == "x86_64":
    attempt("key_ring", lambda: call(250, 0, -3, 1))
    attempt("room", lambda: call(272, 0x10000000))
    attempt("room_by_clone", lambda: call(56, 0x10000000 | 17, 0, 0, 0, 0))
    attempt("second_number", lambda: call(0x40000000 | 41, 2, 2, 0))
    try:
        call(435, 0, 0)
    except OSError as error:
        print("clone3", error.errno)
"#;

fn attempts(guard: bool, folder: &Path, router: u16, other: u16) -> String {
    let python = ["/usr/bin/python3", "-I", "-c", ATTEMPTS];
    let mut command = if guard {
        let mut command = Command::new(env!("CARGO_BIN_EXE_vorqify-agent"));
        command.arg("guard");
        command.arg("--read").arg(folder.join("engine"));
        command.arg("--change").arg(folder.join("home"));
        command.args(["--listen", "1", "--connect", &router.to_string()]);
        command.args(python);
        // The guard ends when its input closes, so it stays open.
        command.stdin(std::process::Stdio::piped());
        command
    } else {
        let mut command = Command::new(python[0]);
        command.args(&python[1..]);
        command
    };
    command.arg(folder);
    command.args([router.to_string(), other.to_string()]);
    command.arg(std::process::id().to_string());
    let mut child = command
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let _open = child.stdin.take();
    let output = child.wait_with_output().unwrap();
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn the_engine_reaches_only_what_it_needs() {
    let folder = std::env::temp_dir().join(format!("vorqify-lock-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("engine")).unwrap();
    std::fs::create_dir_all(folder.join("home")).unwrap();
    std::fs::write(folder.join("engine/model"), "model").unwrap();
    std::fs::write(folder.join("personal"), "secret").unwrap();
    std::fs::copy("/bin/true", folder.join("program")).unwrap();
    let router = TcpListener::bind("127.0.0.1:0").unwrap();
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    let ports = [&router, &other].map(|l| l.local_addr().unwrap().port());

    let locked = attempts(true, &folder, ports[0], ports[1]);
    let expected = "model works\nhome works\ncard works\nrouter works\nthread_name works\ncard_socket works\n\
        personal refused\nother_program refused\ndisturb refused\nshared_memory refused\nlist refused\nwrite refused\nchange_model refused\n\
        delete refused\nprogram refused\nconnect refused\nlisten refused\n\
        packet refused\ndesktop refused\ndesktop_packet refused\n\
        multipath refused\nsctp refused\nvirtual_machine refused\n";
    let more =
        "key_ring refused\nroom refused\nroom_by_clone refused\nsecond_number refused\nclone3 38\n";
    let expected = format!(
        "{expected}{}",
        if cfg!(target_arch = "x86_64") {
            more
        } else {
            ""
        }
    );
    assert_eq!(locked, expected);

    // Without the lock, the same attempts work, so the test means something. The last
    // ones are missing, because the attempt with the program ends it.
    let free = attempts(false, &folder, ports[0], ports[1]);
    assert!(!free.contains("refused"), "{free}");
    assert!(!folder.join("personal").exists());
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn the_engine_ends_even_if_its_guard_is_killed() {
    let mut guard = Command::new(env!("CARGO_BIN_EXE_vorqify-agent"))
        .args(["guard", "/bin/sh", "-c", "echo $$; exec sleep 60"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut engine = String::new();
    let mut output = BufReader::new(guard.stdout.take().unwrap());
    output.read_line(&mut engine).unwrap();
    assert!(!engine.trim().is_empty());
    guard.kill().unwrap();
    guard.wait().unwrap();
    // The output closes when nobody can write to it any more, so when the engine ended.
    let start = Instant::now();
    output.read_line(&mut engine).unwrap();
    assert!(start.elapsed() < Duration::from_secs(5));
}
