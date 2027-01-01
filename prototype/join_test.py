"""New computers join a running group with one command, crash, come back and leave.

    python3 join_test.py MODEL.gguf [SPEED_TEST_MODEL.gguf]
    VORQIFY_RELAY=1 python3 join_test.py MODEL.gguf   they meet at a relay. It can also
                                   be the address of one that already runs
    python3 join_test.py ports     only checks that no other program uses its ports

Each new computer is the real agent (`vorqify-agent share`) with a folder of its own.
It downloads the engine and its part from a small web server here, and gets its orders
from the stand-in server. Nothing leaves this computer.

The new computers use the processor, except the first one. It uses the NVIDIA card if
VORQIFY_CARD_ENGINE is the path of the packed engine for it (.tar.gz), and otherwise a
made-up card, so that everything but the card itself is tested.
Needs SKIPPY and VORQIFY_AGENT, and `cargo build --release --bins --examples`.
"""
import json
import os
import shutil
import signal
import subprocess
import sys
import tarfile
import time
import urllib.request
from pathlib import Path

os.environ.setdefault("VORQIFY_PARTS", "3")
os.environ.setdefault("VORQIFY_COPIES", "1")

import cluster  # noqa: E402  (the settings above must come first)
import failure_tests  # noqa: E402
from failure_tests import Question, Report  # noqa: E402
import range_server  # noqa: E402

FOLDER = cluster.RUN / "join"
WEB = FOLDER / "web"
WEB_PORT = 9210
RELAY_PORT = 9211
TOKENS = 200
CARD_ENGINE = os.environ.get("VORQIFY_CARD_ENGINE")
agents = {}   # name -> process


def web(name):
    return f"http://127.0.0.1:{WEB_PORT}/{name}"


def describe(out, model, *options):
    tool = Path(cluster.AGENT).parent / "examples" / "prepare_model"
    system = f"linux-{os.uname().machine}"
    subprocess.run([tool, "--file", model, "--url", web(Path(model).name), "--name", out,
                    "--engine", "0.80.18", "--extra-memory-mb", "700",
                    "--build", f"{system}-cpu", WEB / "engine.tar.gz", web("engine.tar.gz"),
                    "--build", f"{system}-cuda12", WEB / "card.tar.gz", web("card.tar.gz"),
                    "--key", FOLDER / "maker-key", "--out", WEB / f"{out}.json", *options],
                   check=True, stdout=subprocess.DEVNULL)


def publish(model, small):
    """Everything that a new computer downloads."""
    WEB.mkdir(parents=True)
    for file in {model, small}:
        (WEB / file.name).symlink_to(file)
    with tarfile.open(WEB / "engine.tar.gz", "w:gz", compresslevel=1) as archive:
        archive.add(cluster.engine(), "skippy")
        folders = os.environ.get("LD_LIBRARY_PATH", "").split(":")
        for folder in [Path(cluster.engine()).parent, *map(Path, filter(None, folders))]:
            for library in folder.glob("*.so*"):
                archive.add(library.resolve(), library.name)
        # a released engine has its libraries here
        libraries = Path(cluster.engine()).parent / "native-runtimes"
        if libraries.is_dir():
            archive.add(libraries, libraries.name)
    (WEB / "card.tar.gz").symlink_to(CARD_ENGINE or WEB / "engine.tar.gz")
    describe("model", model, "--plan", cluster.PLAN)
    describe("speed", small)
    range_server.start(WEB, WEB_PORT)


def made_up_card(name, free_mb):
    """Something that looks like the program of NVIDIA's driver. The programs that use
    the card are in the file `programs` next to it."""
    # inside its own folder, because it cannot open anything else
    program = FOLDER / name / "driver" / "nvidia-smi"
    program.parent.mkdir(parents=True)
    programs = program.parent / "programs"
    programs.touch()
    (program.parent / "heat").write_text("60")
    (program.parent / "clock").write_text("1800")
    (program.parent / "used").write_text("1500")
    # The agent starts it inside its own lock, so it can also try to open other files.
    (FOLDER / "personal").write_text("secret")
    program.write_text(f"""#!/bin/sh
cat {FOLDER}/personal > {program.parent}/personal 2> {program.parent}/refused
if [ "$1" = pmon ]; then
  echo "# gpu         pid   type     sm    mem    command"
  while cat {programs}; do sleep 1; done
elif [ "$1" = dmon ]; then
  echo "# gpu    pwr  gtemp  mtemp   mclk   pclk"
  while echo "    0     90     $(cat {program.parent}/heat)      -   6000   $(cat {program.parent}/clock)"; do sleep 1; done
elif [ "$1" = --query-compute-apps=pid ]; then
  [ -e {program.parent}/broken ] || pgrep -f '^{FOLDER / name}/engines/'
elif [ "$1" = --query-gpu=memory.used ]; then
  cat {program.parent}/used
elif [ "$1" = --query-gpu=clocks.max.sm ]; then
  echo 2100
else
  echo 'GPU-0, {free_mb}, Made-up card'
fi
""")
    program.chmod(0o755)
    return dict(os.environ, PATH=f"{program.parent}:{os.environ['PATH']}")


def share(name, *options, remember=True, card=False, env=None, inside=()):
    """The one command. `inside` can put it into a container."""
    with open(FOLDER / f"{name}.log", "a") as log:
        process = subprocess.Popen([
            *inside, cluster.AGENT, "share", "--server", f"http://127.0.0.1:{cluster.MEMBER_PORT}",
            "--server-key", cluster.public_key(cluster.SERVER_KEY),
            "--maker-key", cluster.public_key(FOLDER / "maker-key"),
            "--data", FOLDER / name, "--listen", "127.0.0.1:0",
            "--events", cluster.EVENTS, "--idle-after", "5",
            *([] if card else ["--processor", "yes"]), *(options or ["--mode", "always"])], stdout=log, stderr=log, env=env)
    if remember:
        agents[name] = process
    return process


def status(name):
    answer = subprocess.run([cluster.AGENT, "status", "--data", FOLDER / name],
                            capture_output=True, text=True)
    return json.loads(answer.stdout) if answer.returncode == 0 else {"state": "none"}


def ready(name):
    state = status(name)
    return state["state"] == "ready" and state["connected"] > 0


def seconds_until(check, what, limit=120):
    start = time.monotonic()
    cluster.wait_until(check, what, limit)
    return time.monotonic() - start


def wait_for_computer(name):
    """Shows what it does meanwhile, because a slow computer needs minutes."""
    shown = []

    def look():
        state = status(name)["state"]
        if state not in shown[-1:]:
            shown.append(state)
            print(f"     {time.strftime('%H:%M:%S')} computer {name}: {state}", flush=True)
        if state == "problem":
            raise RuntimeError(f"computer {name}: {status(name).get('message')}")
        return ready(name)

    return seconds_until(look, f"computer {name}", 900)


def engines(name):
    """The engines that run from the folder of this computer."""
    found = subprocess.run(["pgrep", "-f", f"^{FOLDER / name}/engines/"],
                           capture_output=True, text=True).stdout.split()
    return [int(pid) for pid in found]


def ask_directly(address):
    """Without the stand-in server, which knows only the old computers."""
    body = json.dumps(dict(model=cluster.MODEL_ID, prompt="Once upon a time", max_tokens=40,
                           temperature=0, ignore_eos=True)).encode()
    request = urllib.request.Request(f"{address}/v1/completions", body,
                                     {"Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=60) as answer:
        return json.load(answer)["choices"][0]["text"]


def test(report, model, small):
    def check(what, good, detail=""):
        print("ok  " if good else "FAIL", what, detail, flush=True)
        report.failed |= not good

    shutil.rmtree(FOLDER, ignore_errors=True)
    cluster.plan(model, quiet=True)
    publish(model, small)
    cluster.member_server_options += [
        "--model", str(WEB / "model.json"), web("model.json"),
        "--speed-test", str(WEB / "speed.json"), web("speed.json")]
    if "://" in (relay := os.environ.get("VORQIFY_RELAY", "")):
        cluster.member_server_options += ["--relay", relay]
    elif relay:
        relay = Path(cluster.AGENT).parent / "examples" / "relay"
        agents["relay"] = subprocess.Popen([relay, f"127.0.0.1:{RELAY_PORT}"])
        cluster.member_server_options += ["--relay", f"http://127.0.0.1:{RELAY_PORT}"]
    failure_tests.start(delay_ms=10)
    reference = Question(0, TOKENS).finish()
    expected = ask_directly(f"http://127.0.0.1:{cluster.FIRST_PORT}")

    card = {} if CARD_ENGINE else dict(env=made_up_card("a", 8000))
    share("a", card=True, **card)
    took = wait_for_computer("a")
    state = status("a")
    part = state["model"]["part"] - 1
    speed = state["computer"]["speed"]
    check("a new computer joins with one command", True,
          f"after {took:.1f} s, holds part {part + 1}, speed test {speed['writing']:.0f} "
          f"tokens a second")
    print(f"     {state['computer']['gpu']}, engine {state['computer']['system']}")
    engine = Path(f"/proc/{engines('a')[0]}/status").read_text()
    stolen = FOLDER / "a" / "driver"
    check("the agent and its engine are locked away from personal files",
          state["locked"] and "Seccomp:\t2" in engine and (CARD_ENGINE or (
              (stolen / "personal").read_text() == ""
              and "Permission denied" in (stolen / "refused").read_text())))
    if part == 0:   # the engine asks itself whether it is ready, a moment after us
        cluster.wait_until(lambda: '"type":"ready"' in (FOLDER / "a" / "engine.log").read_text(),
                           "the engine to find itself ready", 10)
    share("small", card=True, env=made_up_card("small", 300))
    cluster.wait_until(lambda: status("small")["state"] == "waiting" and
                       "memory" in status("small")["message"], "the small card")
    check("a card with too little memory gets nothing to do", not engines("small"))
    second = share("a", remember=False)
    check("only one agent in a folder", second.wait(10) != 0)

    share("b")
    share("c")
    for name in "bc":
        wait_for_computer(name)
    wait_for_computer("a")   # it may have made room for another program on the card
    parts = {status(name)["model"]["part"] - 1: name for name in "abc"}
    check("three new computers take three different parts", len(parts) == 3)

    # The old computers of part 2 and 3 leave, so the new ones have to do the work.
    question = Question(0, TOKENS)
    question.wait_for(20)
    for old in (1, 2):
        cluster.kill(old, 0)
    question.finish()
    report.check("the new computers take over during an answer", question, reference)

    pid = engines(parts[1])[0]
    os.kill(pid, signal.SIGKILL)
    took = seconds_until(lambda: engines(parts[1]) and ready(parts[1]), "a new engine")
    check("a crashed engine is started again", True, f"after {took:.1f} s")

    agents[parts[2]].kill()
    agents[parts[2]].wait()
    took = seconds_until(lambda: not engines(parts[2]), "the engine to end")
    check("a crashed agent leaves no engine behind", True, f"after {took:.1f} s")
    share(parts[2])
    took = seconds_until(lambda: ready(parts[2]) and status(parts[2])["connected"] >= 3,
                         "the agent to come back")
    check("it comes back with the same part", status(parts[2])["model"]["part"] == 3 and took < 5,
          f"after {took:.1f} s, without a new download")

    # Now only new computers are left.
    cluster.set_members([])
    cluster.kill(0, 0)
    time.sleep(3)
    address = status(parts[0])["answers_at"]
    check("a group of only new computers gives the same answer",
          ask_directly(address) == expected)

    for name in "abc":
        start = time.monotonic()
        subprocess.run([cluster.AGENT, "stop", "--data", FOLDER / name], check=True)
        took = time.monotonic() - start
        check(f"computer {name} stops", not engines(name) and took < 2, f"after {took:.1f} s")


if __name__ == "__main__":
    if len(sys.argv) not in (2, 3) or not cluster.AGENT:
        sys.exit(__doc__)
    result = Report()
    cluster.check_ports(failure_tests.SERVER_PORT, WEB_PORT, RELAY_PORT)
    if sys.argv[1] == "ports":
        sys.exit()
    models = [Path(m).resolve() for m in sys.argv[1:]]
    try:
        test(result, models[0], models[-1])
    finally:
        for process in agents.values():
            if process.poll() is None:
                process.terminate()
                process.wait(10)
        cluster.down()
    sys.exit(result.failed)
