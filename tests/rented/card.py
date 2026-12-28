"""Runs on each rented card: the real sharing program, started and stopped as server.py says.

It asks server.py every second what to do, and sends back what the sharing program shows.
Everything comes from environment variables that rent.py sets, or rehearse.py for a free
rehearsal. Only Python's own library is needed.
"""
import json
import os
import signal
import socket
import ssl
import subprocess
import time
import urllib.request
from pathlib import Path

NAME = os.environ["VQ_NAME"]
SITE = os.environ["VQ_SITE"]            # https://vorqify.test:PORT
SECRET = os.environ["VQ_SECRET"]        # only our own machines know this part of the address
FOLDER = Path(os.environ.get("VQ_FOLDER", "/vorqify"))
UDP_PORT = os.environ.get("VAST_UDP_PORT_70000")    # open from outside, with the same number
PROCESSOR = os.environ.get("VQ_PROCESSOR") == "1"
AGENT = FOLDER / "vorqify-agent"
DATA = FOLDER / "data"
EVENTS = FOLDER / "events.jsonl"
LOG = FOLDER / "agent.log"
TRUST = ssl.create_default_context(cafile=os.environ["SSL_CERT_FILE"])
agent = None


def say(*words):
    line = " ".join(map(str, ("VQ", time.strftime("%H:%M:%S"), NAME, *words)))
    print(line + "\n", end="", flush=True)


def ask(path, content=None, seconds=30):
    body = None if content is None else json.dumps(content).encode()
    request = urllib.request.Request(f"{SITE}/{SECRET}/{path}", body)
    # The test server is reached directly, also where other traffic goes through a proxy.
    web = urllib.request.build_opener(urllib.request.ProxyHandler({}),
                                      urllib.request.HTTPSHandler(context=TRUST))
    return web.open(request, timeout=seconds)


def get_agent():
    """server.py builds it first, so it takes some minutes until it is there."""
    said = None
    while True:
        try:
            with ask("files/vorqify-agent", seconds=300) as answer:
                AGENT.write_bytes(answer.read())
            AGENT.chmod(0o755)
            return
        except OSError as error:
            if str(error) != said:
                say("waiting for the sharing program:", error)
            said = str(error)
            time.sleep(10)


def start(orders, direct):
    global agent
    if agent and agent.poll() is None:
        return
    get_agent()    # it may be a newer one
    with open(LOG, "a") as log:
        agent = subprocess.Popen(
            [AGENT, "share", "--server", f"{SITE}/v1/sharing/", "--server-key", orders["server_key"],
             "--maker-key", orders["maker_key"], "--data", DATA, "--events", EVENTS,
             *(["--listen", f"0.0.0.0:{UDP_PORT}", "--public", f"{os.environ['PUBLIC_IPADDR']}:{UDP_PORT}"]
               if direct and UDP_PORT else []),
             "--mode", "always", *(["--processor", "yes"] if PROCESSOR else [])],
            stdout=log, stderr=log, start_new_session=True)


def end(hard):
    """`hard` is like pulling the plug: nobody says goodbye."""
    if not agent or agent.poll() is not None:
        return
    if hard:
        os.killpg(agent.pid, signal.SIGKILL)
    else:
        agent.terminate()
    agent.wait(30)


def keep_files(old, new):
    """The next setting uses the same model file, so it need not be downloaded again."""
    before, after = DATA / "models" / old, DATA / "models" / new
    after.mkdir(parents=True, exist_ok=True)
    for file in before.glob("part-*.gguf"):
        if not (after / file.name).exists():
            os.link(file, after / file.name)


def status():
    try:
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(2)
            s.connect(str(DATA / "agent.sock"))
            with s.makefile() as lines:
                return json.loads(lines.readline())
    except (OSError, ValueError):
        return dict(state="none")


def card():
    """How busy the card is, and its used memory."""
    try:
        answer = subprocess.run(["nvidia-smi", "--query-gpu=utilization.gpu,memory.used",
                                 "--format=csv,noheader,nounits"], capture_output=True, text=True,
                                timeout=10)
        return [int(number) for number in answer.stdout.split("\n")[0].split(",")]
    except (OSError, ValueError, subprocess.TimeoutExpired):
        return None


def new_warnings(seen):
    """What the engine complains about. Its log has thousands of other lines."""
    try:
        with open(DATA / "engine.log", "rb") as file:
            size = file.seek(0, 2)
            file.seek(seen if seen <= size else 0)      # it begins again with each start
            data = file.read()
            seen = file.tell()
    except OSError:
        return seen
    for line in data.decode(errors="replace").splitlines():
        if '"type":"warning"' in line or '"type":"error"' in line or "panicked" in line:
            say("engine:", line[-350:])
    return seen


def new_events(seen):
    try:
        with open(EVENTS, "rb") as file:
            file.seek(seen)
            data = file.read()
    except OSError:
        return seen, []
    data = data[:data.rfind(b"\n") + 1]
    return seen + len(data), [json.loads(line) for line in data.splitlines()]


def main():
    FOLDER.mkdir(parents=True, exist_ok=True)
    get_agent()
    DATA.mkdir(exist_ok=True, mode=0o700)
    key = subprocess.run([AGENT, "key", DATA / "key"], check=True, capture_output=True,
                         text=True).stdout.strip()
    done, seen, events, shown, read = 0, 0, [], None, 0
    while True:
        read = new_warnings(read)
        seen, more = new_events(seen)
        events += more
        now = status()
        line = (now["state"], now.get("message"), now.get("connected"))
        if line != shown:
            say(*line, (now.get("model") or {}).get("part"), "locked:", now.get("locked"),
                "GPU % and MB:", card())
            shown = line
        report = dict(name=NAME, key=key, done=done, status=now, card=card(), events=events,
                      log=LOG.read_text(errors="replace")[-2000:] if LOG.exists() else "")
        try:
            with ask("card", report) as answer:
                orders = json.load(answer)
        except (OSError, ValueError) as error:
            say("cannot reach the server:", error)
            time.sleep(3)
            continue
        events = []
        for order in orders["orders"]:
            if order["number"] <= done:
                continue
            say("order:", order["do"])
            if order["do"] == "start":
                start(orders, order["direct"])
            elif order["do"] in ("kill", "stop"):
                end(order["do"] == "kill")
            elif order["do"] == "keep_files":
                keep_files(order["old"], order["new"])
            elif order["do"] == "goodbye":
                end(False)
                return   # what started this program deletes the machine
            done = order["number"]
        time.sleep(1)


if __name__ == "__main__":
    try:
        main()
    finally:
        end(True)
