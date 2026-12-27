"""A small model that answers the VS Code extension, on this computer only.

Started by start.sh. The model is split into 3 parts. Three test computers hold one part
each. Each is the real sharing program with a folder of its own, and works on the
processor. They get their parts from vorqify-server, like members' computers:

    VS Code -> vorqify-server -> part 1 -> part 2 -> part 3

vorqify-server checks who asks, counts the questions, and gives each one to a computer that
holds the first part.

When you press Share my GPU, your graphics card gets a copy of one part too. Then the test
computer with the same part pauses, so that your card really does the work. It comes back
when your card stops, also in the middle of an answer.
"""
import hashlib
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

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE.parent.parent / "prototype"), str(HERE.parent)]
CONTEXT = 8192   # tokens for one question and its answer
PARTS = 3
# PLACES must be the same number in vorqify-server, compose.yaml
os.environ.update(VORQIFY_PARTS=str(PARTS), VORQIFY_COPIES="1", VORQIFY_PLACES="2",
                  VORQIFY_CONTEXT=str(CONTEXT))

import cluster  # noqa: E402  (the settings above must come first)
import range_server  # noqa: E402

SERVER = os.environ.get("VORQIFY_SERVER", "http://127.0.0.1:8080")
WEB_PORT = 9210  # SHARED_MODEL_URL in vorqify-server
# vorqify-server runs in Docker, and can't reach programs that listen only on 127.0.0.1
ADDRESS = os.environ.get("VORQIFY_ADDRESS") or "127.0.0.1"
FOLDER = cluster.RUN / "local"
WEB = FOLDER / "web"
# The folder of the sharing program that the extension starts.
MEMBER = Path.home() / ".local" / "share" / "vorqify"
# The extension trusts models that are signed with this key.
MAKER_KEY = MEMBER / "test-maker-key"
LOADING_SECONDS = 300
computers = {}   # folder -> process


def say(text):
    print(f"[{time.strftime('%H:%M:%S')}] {text}", flush=True)


def web(name):
    return f"http://127.0.0.1:{WEB_PORT}/{name}"


def publish(model, name):
    """Everything that a new computer downloads, and who has signed it."""
    shutil.rmtree(WEB, ignore_errors=True)
    WEB.mkdir(parents=True)
    (WEB / "model.gguf").symlink_to(model)
    builds = []
    for kind in ("cpu", "cuda12"):
        if archive := os.environ.get(f"VORQIFY_ENGINE_{kind}"):
            (WEB / f"{kind}.tar.gz").symlink_to(archive)
            builds += ["--build", f"linux-{os.uname().machine}-{kind}", archive,
                       web(f"{kind}.tar.gz")]
    tool = Path(cluster.AGENT).parent / "examples" / "prepare_model"
    subprocess.run([tool, "--file", model, "--url", web("model.gguf"), "--name", name,
                    "--plan", cluster.PLAN, "--engine", "0.80.18", "--extra-memory-mb", "700",
                    *builds, "--key", FOLDER / "maker-key", "--out", WEB / "model.json"],
                   check=True, stdout=subprocess.DEVNULL)
    MAKER_KEY.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    MAKER_KEY.write_text(cluster.public_key(FOLDER / "maker-key"))
    for address in {"127.0.0.1", ADDRESS}:
        range_server.start(WEB, WEB_PORT, address)


def users_of(port):
    """The programs that listen on this port, or None if there are none. Those of other users are left out."""
    lines = [line.split() for line in Path("/proc/net/tcp").read_text().splitlines()[1:]]
    sockets = {f"socket:[{line[9]}]" for line in lines
               if line[3] == "0A" and int(line[1].split(":")[1], 16) == port}
    if not sockets:
        return None
    found = {}
    for process in Path("/proc").glob("[0-9]*"):
        try:
            if any(os.readlink(file) in sockets for file in (process / "fd").iterdir()):
                found[int(process.name)] = (process / "cmdline").read_text(errors="replace").split("\0")
        except OSError:
            pass  # it has ended, or belongs to another user
    return found


def free_port():
    """An earlier start.sh ends, also one that was put aside with Ctrl+Z."""
    found = users_of(WEB_PORT)
    if found is None:
        return
    for number, command in found.items():
        if any(part.endswith("tests/local/model.py") for part in command[:4]):
            say("An earlier start.sh is still running. It ends now, and this one takes over")
            os.kill(number, signal.SIGTERM)
            os.kill(number, signal.SIGCONT)
            cluster.wait_until(lambda: not Path(f"/proc/{number}").exists(),
                               f"the end of the earlier start.sh (process {number})", 45)
            return
    names = ", ".join(f"{' '.join(command).strip()} (process {number})"
                      for number, command in found.items()) or "a program of another user"
    raise RuntimeError(f"Port {WEB_PORT} is needed here, but this uses it: {names}\n"
                       f"End that program, and start again. To see it: sudo ss -ltnp 'sport = :{WEB_PORT}'")


def ask_server():
    """The key that signs its orders, and which model it has."""
    try:
        with urllib.request.urlopen(f"{SERVER}/v1/sharing", timeout=5) as answer:
            answer = json.load(answer)
            return answer["server_key"], answer["model"]
    except (OSError, ValueError, KeyError) as error:
        raise RuntimeError(f"vorqify-server does not answer at {SERVER}. Start it first "
                           f"(step 1), in its newest version. ({error})") from None


def wait_for_server():
    """It looks for a new model every 10 seconds."""
    model = hashlib.sha256((WEB / "model.json").read_bytes()).hexdigest()
    say("Waiting until vorqify-server has the model")
    cluster.wait_until(lambda: ask_server()[1] == model, "vorqify-server. It could not read the "
                       f"model from port {WEB_PORT}, perhaps because of a firewall", 45)


def start_computer(number, key):
    folder = FOLDER / f"computer-{number}"
    folder.mkdir(parents=True, exist_ok=True)
    with open(FOLDER / f"computer-{number}.log", "w") as log:
        computers[folder] = subprocess.Popen(
            [cluster.AGENT, "share", "--server", f"{SERVER}/v1/sharing/", "--server-key", key,
             "--maker-key", MAKER_KEY.read_text(), "--data", folder, "--processor", "yes",
             "--mode", "always", "--listen", "127.0.0.1:0"], stdout=log, stderr=log)


def status(folder):
    """What the sharing program in this folder says. None if there is none."""
    try:
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(1)
            s.connect(str(folder / "agent.sock"))
            with s.makefile() as lines:
                return json.loads(lines.readline())
    except (OSError, ValueError):
        return None


def wish(folder, do):
    with socket.socket(socket.AF_UNIX) as s:
        s.connect(str(folder / "agent.sock"))
        s.sendall(json.dumps(dict(do=do)).encode() + b"\n")


def make_room(resting):
    """The test computer with the same part as your card rests. Returns which one rests now."""
    yours = status(MEMBER)
    part = yours["model"]["part"] if yours and yours["state"] == "ready" else None
    if resting and part is None:
        wish(resting, "resume")
        say("Your card has stopped. The test computer takes its part again.")
        return None
    if resting is None and part is not None:
        for folder in computers:
            state = status(folder)
            if state and state["model"] and state["model"]["part"] == part:
                wish(folder, "pause")
                say(f"Your card holds part {part} now. The test computer with this part rests.")
                return folder
    return resting


def wait_until_ready():
    shown, deadline = None, time.monotonic() + LOADING_SECONDS
    while True:
        states = [status(folder) for folder in computers]
        ready = [s for s in states if s and s["state"] == "ready" and s["connected"] >= PARTS - 1]
        if len(ready) == PARTS:
            return
        line = ", ".join(s["state"] if s else "starting" for s in states)
        if line != shown:
            say(f"The three test computers: {line}")
            shown = line
        check()
        if time.monotonic() > deadline:
            raise RuntimeError(f"The test computers do not get ready. Their logs are in {FOLDER}")
        time.sleep(1)


def check():
    for folder, process in computers.items():
        if process.poll() is not None:
            log = (FOLDER / f"{folder.name}.log").read_text(errors="replace")
            raise RuntimeError(f"{folder.name} ended. The end of its log:\n{log[-3000:]}")


def stop():
    for process in computers.values():
        process.terminate()
    for process in computers.values():
        try:
            process.wait(10)
        except subprocess.TimeoutExpired:
            process.kill()


def main(model, name):
    free_port()
    key, _ = ask_server()
    cluster.plan(model, quiet=True)
    publish(Path(model).resolve(), name)
    # Your card may still share from last time. It waits, so that our three computers have
    # all parts without it.
    yours = status(MEMBER)
    waits = yours and yours["pause"] != "asked"
    if waits:
        wish(MEMBER, "pause")
    wait_for_server()
    for number in range(1, PARTS + 1):
        start_computer(number, key)
    wait_until_ready()
    if waits:
        wish(MEMBER, "resume")
    say(f"Ready. {name} answers questions from vorqify-server, in 3 parts on 3 test computers.")
    say("Keep this window open. Ctrl+C stops the model.")
    resting = None
    while True:
        time.sleep(0.5)
        check()
        resting = make_room(resting)


if __name__ == "__main__":
    if len(sys.argv) != 3 or not cluster.AGENT:
        sys.exit("Start start.sh instead.")
    # a closed terminal must also stop the engines
    for number in (signal.SIGTERM, signal.SIGHUP):
        signal.signal(number, lambda *_: sys.exit(0))
    try:
        main(*sys.argv[1:])
    except KeyboardInterrupt:
        say("Stopped")
    except (RuntimeError, OSError) as error:
        sys.exit(f"\n{error}")
    finally:
        stop()
