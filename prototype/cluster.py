"""Run a split model on this computer: several parts, several copies of each.

    export SKIPPY=/path/to/skippy
    python3 cluster.py plan model.gguf    # split the model, once
    python3 cluster.py up                 # start the engines and the router
    python3 cluster.py down

Everything it writes goes to the `run` folder next to this file. These optional
settings are read from the environment: VORQIFY_PARTS (8), VORQIFY_COPIES (3),
VORQIFY_CONTEXT (2048 tokens), VORQIFY_PLACES (6 questions at once), VORQIFY_THREADS
(1 for each engine) and VORQIFY_GPU (0, or 1 to use the GPU).

VORQIFY_AGENT is the path of the vorqify-agent program. With it, every copy gets
its own router in Rust, like a real computer. Without it, one central router in
Python (router.py) serves all of them.
"""
import argparse
import json
import os
import shutil
import signal
import socket
import subprocess
import sys
import time
import urllib.request
from pathlib import Path

from router import Config

HERE = Path(__file__).resolve().parent
RUN = HERE / "run"
PLAN = RUN / "plan"
PIDS = RUN / "pids.json"
EVENTS = RUN / "events.jsonl"
PARTS = int(os.environ.get("VORQIFY_PARTS", 8))
COPIES = int(os.environ.get("VORQIFY_COPIES", 3))
CONTEXT = int(os.environ.get("VORQIFY_CONTEXT", 2048))
GPU = os.environ.get("VORQIFY_GPU") == "1"
FIRST_PORT = 9337   # copy c of the first part answers users on FIRST_PORT + c
LANES = int(os.environ.get("VORQIFY_PLACES", 6))   # questions each copy can hold at once
THREADS = os.environ.get("VORQIFY_THREADS", "1")
MODEL_ID = "test-model"
LOADING_SECONDS = 240
AGENT = os.environ.get("VORQIFY_AGENT")
AGENT = AGENT and str(Path(AGENT).resolve())
GROUP = RUN / "group.json"      # for the routers in Rust
SERVER_KEY = RUN / "keys" / "server"
ROUTER_BASE = 12000             # they talk to each other here
STATUS_BASE = 13000             # and tell their state here
MEMBER_PORT = 9100              # the stand-in server for the list of members
member_server_options = []   # for every start of that server
running = {}        # name -> process, for those started by this program


def engine():
    path = os.environ.get("SKIPPY")
    if not path or not Path(path).is_file():
        sys.exit("Set SKIPPY to the path of the skippy program first.")
    return str(Path(path).resolve())


def libraries():
    """The engine must use the libraries that come with it, and not download others."""
    return ["--runtime-selection", "cuda" if GPU else "cpu"]


def spawn(name, command):
    """Start one process, and remember it so that `down` can stop it."""
    # normally one thread each, so that many engines can share one computer
    env = dict(os.environ, RAYON_NUM_THREADS=THREADS, OMP_NUM_THREADS=THREADS,
               SKIPPY_LAST_STAGE_DECODE_BATCH="1",
               SKIPPY_ANALYTICS="0")   # released engines report usage unless told not to
    with open(RUN / f"{name}.log", "w") as log:
        process = subprocess.Popen(command, cwd=HERE, env=env, stdout=log, stderr=log,
                                   start_new_session=True)
    pids = json.loads(PIDS.read_text()) if PIDS.exists() else {}
    running[name] = process
    pids[name] = process.pid
    PIDS.write_text(json.dumps(pids))


def send_signal(part, copy, number):
    """To the engine, and to its router if it has its own."""
    pids = json.loads(PIDS.read_text())
    for name in (f"router-{part}-{copy}", f"part-{part}-{copy}"):
        if name in pids:
            os.kill(pids[name], number)


def kill_engine(part, copy):
    running.pop(f"part-{part}-{copy}", None)
    os.kill(json.loads(PIDS.read_text())[f"part-{part}-{copy}"], signal.SIGKILL)


def kill_member_server():
    running.pop("member-server").kill()


def kill(part, copy):
    for name in (f"router-{part}-{copy}", f"part-{part}-{copy}"):
        running.pop(name, None)   # it ends because we want it to
    send_signal(part, copy, signal.SIGKILL)


def freeze(part, copy):
    send_signal(part, copy, signal.SIGSTOP)


def thaw(part, copy):
    send_signal(part, copy, signal.SIGCONT)


def member(part, copy):
    """The name of a copy among the routers in Rust."""
    return f"{part * 16 + copy + 1:x}"


def copy_of(member_id):
    return divmod(int(member_id, 16) - 1, 16)


def write_group(cfg, delay_ms, mbps):
    """The group file for the server, and the settings of each computer."""
    members = []
    server = dict(url=f"http://127.0.0.1:{MEMBER_PORT}/", key=public_key(SERVER_KEY))
    for part in range(PARTS):
        for copy in range(cfg.copies):
            at = part * 10 + copy
            key = RUN / "keys" / member(part, copy)
            address = f"{cfg.host}:{ROUTER_BASE + at}"
            members.append(dict(id=member(part, copy), part=part, key=public_key(key),
                                addresses=[address]))
            (RUN / f"router-{part}-{copy}.json").write_text(json.dumps(dict(
                member=member(part, copy), key=str(key), server=server, listen=address,
                saved_data=str(RUN / "saved" / member(part, copy)),
                engine=f"{cfg.host}:{cfg.copy_port(part, copy)}",
                engine_out=f"{cfg.host}:{cfg.hop_port(part + 1, copy)}",
                status=f"{cfg.host}:{STATUS_BASE + at}",
                test_delay_ms=delay_ms, test_mbps=mbps)))
    set_members(members)


def set_members(members):
    """The server gives a new list to everybody at once."""
    new = GROUP.with_suffix(".new")
    new.write_text(json.dumps(dict(parts=PARTS, places=LANES, members=members)))
    new.replace(GROUP)


def start_member_server(*options, key=SERVER_KEY):
    """It signs the list of members, in the place of vorqify-server."""
    program = Path(AGENT).parent / "examples" / "member_server"
    spawn("member-server", [str(program), "--group", str(GROUP), "--key", str(key),
                            "--listen", f"127.0.0.1:{MEMBER_PORT}", *member_server_options,
                            *options])


def public_key(path):
    """Makes a new secret key if the file does not exist."""
    return subprocess.run([AGENT, "key", str(path)], check=True, capture_output=True,
                          text=True).stdout.strip()


def start_router(part, copy, *options):
    spawn(f"router-{part}-{copy}", [
        AGENT, "router", "--config", str(RUN / f"router-{part}-{copy}.json"),
        "--events", str(EVENTS), *options])


def restart_copy(part, copy):
    """Bring a copy back after `kill`."""
    if AGENT:
        start_router(part, copy)
    start_copy(part, copy)


def start_copy(part, copy):
    command = [engine(), "serve", "--config", str(RUN / f"part-{part}-{copy}.json"),
               "--stage-transport", "binary", "--max-inflight", str(LANES),
               "--threads", THREADS, "--threads-batch", THREADS, "--prefix-cache", "off", *libraries()]
    if part == 0:
        command += ["--bind-addr", f"127.0.0.1:{FIRST_PORT + copy}",
                    "--generation-concurrency", str(LANES),
                    "--speculative-strategy", "disabled"]
    else:
        command += ["--worker-only"]
    spawn(f"part-{part}-{copy}", command)


def plan(model, quiet=False):
    engine_path = engine()
    down()
    shutil.rmtree(PLAN, ignore_errors=True)
    RUN.mkdir(exist_ok=True)
    workers = [arg for i in range(PARTS) for arg in ("--worker", f"127.0.0.1:{9400 + i}")]
    subprocess.run([engine_path, "plan-split", "--model-path", str(Path(model).resolve()),
                    "--model-id", MODEL_ID, *workers, "--ctx-size", str(CONTEXT),
                    "--lanes", str(LANES), "--n-gpu-layers", "-1" if GPU else "0",
                    *libraries(), "--output-dir", str(PLAN)], check=True,
                   stdout=subprocess.DEVNULL if quiet else None,
                   env=dict(os.environ, SKIPPY_ANALYTICS="0"))


def write_configs(cfg):
    """Point every copy at the router instead of at the next part."""
    for part in range(PARTS):
        stage = json.loads((PLAN / f"stage-{part}.json").read_text())
        for copy in range(cfg.copies):
            stage["bind_addr"] = f"{cfg.host}:{cfg.copy_port(part, copy)}"
            stage["upstream"] = None
            if part == PARTS - 1:   # answers go back to the first part
                port = cfg.hop_port(PARTS, copy) if AGENT else cfg.return_port
                stage["upstream"] = dict(stage_id="stage-0", stage_index=0,
                                         endpoint=f"{cfg.host}:{port}",
                                         persistent_lane_marker=False)
            else:
                stage["downstream"]["endpoint"] = f"{cfg.host}:{cfg.hop_port(part + 1, copy)}"
            (RUN / f"part-{part}-{copy}.json").write_text(json.dumps(stage))


def first_part_ready(copy):
    try:
        url = f"http://127.0.0.1:{FIRST_PORT + copy}/v1/models"
        with urllib.request.urlopen(url, timeout=2) as answer:
            return b'"id"' in answer.read()
    except OSError:
        return False


def wait_until(check, what, seconds=60):
    deadline = time.monotonic() + seconds
    while not check():
        if time.monotonic() > deadline:
            raise RuntimeError(f"timed out waiting for {what}; see the logs in {RUN}")
        time.sleep(0.2)


def check_running():
    """Stop at once, with the reason, if an engine or the router ended by itself."""
    for name, process in running.items():
        if process.poll() is not None:
            log = (RUN / f"{name}.log").read_text(errors="replace")
            raise RuntimeError(f"{name} ended with code {process.returncode}. "
                               f"The end of its log:\n{log[-3000:]}")


def wait_loaded(check, what):
    """Like wait_until, for an engine that is loading."""
    def loaded():
        check_running()
        return check()
    wait_until(loaded, what, LOADING_SECONDS)


def part_ready(cfg, part, copy):
    """A loaded engine greets every new connection with a 4-byte word."""
    try:
        with socket.create_connection((cfg.host, cfg.copy_port(part, copy)), timeout=2) as s:
            return len(s.recv(4)) == 4
    except OSError:
        return False


def up(copies=COPIES, delay_ms=30, mbps=0):
    engine()
    if len(list(PLAN.glob("stage-*.json"))) != PARTS:
        sys.exit(f"Split the model into {PARTS} parts first: python3 cluster.py plan model.gguf")
    down()
    EVENTS.unlink(missing_ok=True)
    cfg = Config(PARTS, copies)
    write_configs(cfg)
    for part in range(PARTS - 1, 0, -1):
        for copy in range(copies):
            start_copy(part, copy)
    for part in range(1, PARTS):
        for copy in range(copies):
            wait_loaded(lambda: part_ready(cfg, part, copy), f"copy {copy} of part {part}")
    if AGENT:
        write_group(cfg, delay_ms, mbps)
        start_member_server()
        for part in range(PARTS):
            for copy in range(copies):
                start_router(part, copy)
    else:
        spawn("router", [sys.executable, str(HERE / "router.py"), "--parts", str(PARTS),
                         "--copies", str(copies), "--delay-ms", str(delay_ms),
                         "--mbps", str(mbps), "--events", str(EVENTS)])
    wait_loaded(router_ready, "the router")
    for copy in range(copies):
        start_copy(0, copy)
    for copy in range(copies):
        wait_loaded(lambda: first_part_ready(copy), f"copy {copy} of the first part")
    if AGENT:
        wait_loaded(lambda: not state()["down"], "the routers to find each other")


def down():
    """Stop the processes that `up` started."""
    running.clear()
    if PIDS.exists():
        for pid in json.loads(PIDS.read_text()).values():
            try:
                os.killpg(pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
        PIDS.unlink()
        time.sleep(0.5)


def check_ports(*others):
    """Stops with a clear message if another program already uses a port of the group."""
    down()   # what an earlier test left behind
    cfg = Config(PARTS, COPIES)
    ports = {MEMBER_PORT, *others}
    for copy in range(COPIES):
        ports.add(FIRST_PORT + copy)
        for part in range(PARTS):
            ports |= {cfg.copy_port(part, copy), cfg.hop_port(part + 1, copy),
                      ROUTER_BASE + part * 10 + copy, STATUS_BASE + part * 10 + copy}
    busy = []
    for port in sorted(ports):
        with socket.socket() as s:
            s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            try:
                s.bind(("127.0.0.1", port))
            except OSError:
                busy.append(port)
    if not busy:
        return
    lines = ["Another program already uses a port that this test needs:"]
    for port in busy:
        found = subprocess.run(["lsof", "-nP", f"-iTCP:{port}", "-sTCP:LISTEN", "-Fpc"],
                               capture_output=True, text=True).stdout if shutil.which("lsof") else ""
        fields = {line[0]: line[1:] for line in found.splitlines()}
        name = f"{fields['c']}, process {fields['p']}" if "p" in fields else "unknown program"
        lines.append(f"    port {port}: {name}")
    lines += ["If tests/local/start.sh is running in another window, stop it there with Ctrl+C.",
              "Otherwise stop the program above, then start this test again."]
    sys.exit("\n".join(lines))


def ask(port, timeout=5):
    """The state of one router."""
    data = b""
    with socket.create_connection(("127.0.0.1", port), timeout=timeout) as s:
        while piece := s.recv(65536):
            data += piece
    return json.loads(data)


def state():
    """The running paths, and the copies that are down."""
    if not AGENT:
        return ask(Config.control_port)
    paths, down = {}, set()
    copies = [copy_of(m["id"]) for m in json.loads(GROUP.read_text())["members"]]
    for part, copy in copies:
        try:
            answer = ask(STATUS_BASE + part * 10 + copy, timeout=1)
        except (OSError, ValueError):
            down.add((part, copy))
            continue
        down |= {copy_of(name) for name in answer["down"]}
        if part == 0:   # the leader knows the whole path
            for question in answer["questions"]:
                path = map(copy_of, question["path"])
                if question["path"]:
                    paths[str(question["request"])] = {str(p): c for p, c in path}
    return dict(paths=paths, down=[list(c) for c in sorted(down)])


def router_ready():
    try:
        state()
        return True
    except OSError:
        return False


def events(since=0):
    with open(EVENTS) as lines:
        return [e for e in map(json.loads, lines) if e["time"] >= since]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Run a split model on this computer")
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("plan", help="split a model into parts").add_argument("model")
    start = commands.add_parser("up", help="start the engines and the router")
    start.add_argument("--copies", type=int, default=COPIES)
    start.add_argument("--delay-ms", type=float, default=30)
    start.add_argument("--mbps", type=float, default=0, help="0 = no limit")
    commands.add_parser("down", help="stop everything")
    args = parser.parse_args()
    if args.command == "plan":
        plan(args.model)
    elif args.command == "up":
        up(args.copies, args.delay_ms, args.mbps)
        print("Ready on ports", ", ".join(str(FIRST_PORT + c) for c in range(args.copies)))
    else:
        down()
