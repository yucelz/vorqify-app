"""A split model over two real computers: this one, and an Intel MacBook.

Started by ubuntu.sh. The model has three parts. The first and the last are here,
the middle one is on the MacBook. A spare copy of the middle part starts here only
when we test what happens if the MacBook disappears.

    this computer:  part 1, part 3, later a spare part 2
    MacBook:        part 2, in a Linux container
"""
import http.server
import json
import os
import secrets
import shutil
import socket
import sys
import tarfile
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent.parent / "prototype"))
os.environ["VORQIFY_PARTS"], os.environ["VORQIFY_COPIES"] = "3", "2"

import cluster  # noqa: E402  (the settings above must come first)
import failure_tests  # noqa: E402

FIRST, MAC, SPARE, LAST = (0, 0), (1, 0), (1, 1), (2, 0)
LISTEN_BASE = 47600      # where our routers wait for the MacBook
WEB_PORT = 47680         # the MacBook gets its files here
TOKENS = 60
ENGINE_SECONDS = 120     # the MacBook's engine may take this long to start
MOVE_SECONDS = 600       # time to walk to the MacBook and change its Wi-Fi
RESULTS = cluster.RUN / "home_test.txt"
# Our own relay in place of the free public ones: its address and the file with its certificate.
RELAY, RELAY_CERTIFICATE = os.environ.get("RELAY"), os.environ.get("SSL_CERT_FILE")


def say(text=""):
    line = f"[{time.strftime('%H:%M:%S')}] {text}" if text else ""
    print(line, flush=True)
    with open(RESULTS, "a") as results:
        results.write(line + "\n")


def my_address():
    """This computer's address in the home network. Sends nothing."""
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        s.connect(("192.0.2.1", 9))
        return s.getsockname()[0]


def prepare(address, folder):
    """The group file, and the settings of all four members."""
    cfg = cluster.Config(3, 2)
    members, configs = [], {}
    for number, (part, copy) in enumerate((FIRST, MAC, SPARE, LAST)):
        on_mac = (part, copy) == MAC
        key = folder / "key" if on_mac else cluster.RUN / "keys" / f"home-{part}-{copy}"
        name = cluster.member(part, copy)
        members.append(dict(
            id=name, part=part, key=cluster.public_key(key),
            addresses=[] if on_mac else [f"{address}:{LISTEN_BASE + number}"]))
        configs[part, copy] = dict(
            member=name, key="/test/key" if on_mac else str(key),
            saved_data="/tmp/saved" if on_mac else str(cluster.RUN / "saved" / name),
            listen=None if on_mac else f"0.0.0.0:{LISTEN_BASE + number}",
            engine=f"127.0.0.1:{cfg.copy_port(part, copy)}",
            engine_out=f"127.0.0.1:{cfg.hop_port(part + 1, copy)}",
            status=f"127.0.0.1:{cluster.STATUS_BASE + part * 10 + copy}",
            # the spare only helps when the MacBook is gone
            work_ms=5000 if (part, copy) == SPARE else 10)
    group = json.dumps(dict(members=members, places=cluster.LANES, public_relays=not RELAY,
                            relays=[RELAY] if RELAY else []))
    cluster.GROUP.write_text(group)
    for (part, copy), config in configs.items():
        if (part, copy) != MAC:
            path = cluster.RUN / f"router-{part}-{copy}.json"
            path.write_text(json.dumps(config))
    (folder / "group.json").write_text(group)
    (folder / "config.json").write_text(json.dumps(configs[MAC]))

    cluster.write_configs(cfg)
    stage = json.loads((cluster.RUN / "part-1-0.json").read_text())
    stage["model_path"] = stage["source_model_path"] = "/test/model.gguf"
    (folder / "part.json").write_text(json.dumps(stage))


def pack(model, folder):
    """Everything the MacBook needs, in one file."""
    archive = cluster.RUN / "home-test-mac.tar"
    os.umask(0o077)   # it holds the MacBook's key for this test
    with tarfile.open(archive, "w", dereference=True) as tar:
        for name in ("key", "group.json", "config.json", "part.json"):
            tar.add(folder / name, name)
        if RELAY:
            tar.add(RELAY_CERTIFICATE, "relay.pem")
        tar.add(HERE / "container.sh", "container.sh")
        tar.add(cluster.AGENT, "vorqify-agent")
        tar.add(model, "model.gguf")
        tar.add(Path(cluster.engine()).parent, "engine")
    return archive


def offer(address, archive):
    """Give the files to whoever knows the secret part of the address."""
    secret = secrets.token_hex(8)
    base = f"http://{address}:{WEB_PORT}/{secret}"
    script = (HERE / "mac.sh").read_text().replace("@ADDRESS@", base).encode()

    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            if self.path == f"/{secret}":
                self.send_response(200)
                self.end_headers()
                self.wfile.write(script)
            elif self.path == f"/{secret}/files.tar":
                self.send_response(200)
                self.send_header("Content-Length", str(archive.stat().st_size))
                self.end_headers()
                with open(archive, "rb") as data:
                    shutil.copyfileobj(data, self.wfile)
            else:
                self.send_error(404)

        def log_message(self, *_):
            pass

    server = http.server.ThreadingHTTPServer((address, WEB_PORT), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server, f"curl -fsS {base} | bash"


def mac():
    """How the first part sees the MacBook."""
    state = cluster.ask(cluster.STATUS_BASE)
    name = cluster.member(*MAC)
    return dict(route=state["routes"].get(name, "none"), works=name not in state["down"],
                delay=state["delays"].get(name))


def wait_for_mac(seconds, works=True):
    """True when the MacBook is connected, and its engine works if `works`."""
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        cluster.check_running()
        now = mac()
        if now["works"] if works else now["route"] != "none":
            return True
        time.sleep(0.5)
    return False


def router_ready():
    try:
        return bool(cluster.ask(cluster.STATUS_BASE))
    except (OSError, ValueError):
        return False


def connection(name):
    time.sleep(5)   # a direct way is often found a moment later
    now = mac()
    delay = "unknown" if now["delay"] is None else f"{2 * now['delay']:.0f} ms"
    ways = dict(direct="directly", relay="through a relay", none="not at all")
    say(f"{name}: connected {ways[now['route']]}, round trip {delay}")


def speed(name):
    """Answers that must pass through the MacBook, because there is no spare."""
    one = failure_tests.Question(0, TOKENS).finish()
    many = [failure_tests.Question(i, TOKENS) for i in range(cluster.LANES)]
    for question in many:
        question.finish()
    complete = all(len(q.times) == TOKENS for q in [one, *many])

    def rate(questions):
        times = [t for q in questions for t in q.times]
        return (len(times) - 1) / (max(times) - min(times)) if len(times) > 1 else 0
    say(f"{'ok  ' if complete else 'FAIL'} {name}: {rate([one]):.1f} tokens a second for one "
        f"question, {rate(many):.1f} in total for {len(many)}")
    return one, complete


def lose_the_mac(reference):
    """The user turns off the MacBook's Wi-Fi in the middle of an answer."""
    cluster.start_router(*SPARE, "--group", str(cluster.GROUP))
    cluster.start_copy(*SPARE)
    spare = cluster.member(*SPARE)
    cluster.wait_loaded(lambda: spare not in cluster.ask(cluster.STATUS_BASE)["down"],
                        "the spare part")
    say()
    say(">>> Turn OFF the Wi-Fi of the MacBook now. A model is answering all the time.")
    deadline = time.monotonic() + MOVE_SECONDS
    while time.monotonic() < deadline:
        question = failure_tests.Question(0, TOKENS)
        parts = set()
        while question.is_alive():
            for path in cluster.state()["paths"].values():
                parts.add(path["1"])
            time.sleep(0.05)
        if parts == {MAC[1], SPARE[1]}:
            good = question.text == reference.text and not question.errors
            say(f"{'ok  ' if good else 'FAIL'} the MacBook left during an answer: pause "
                f"{question.pause():.1f} s, {'same' if question.text == reference.text else 'different'}"
                f" text, {len(question.times)}/{TOKENS} tokens")
            return good
        if parts == {SPARE[1]}:
            say("The MacBook left between two answers. The next answer used the spare part.")
            return True
    say("The MacBook was still connected, so this was not tested.")
    return False


def test(model):
    cluster.plan(model, quiet=True)
    folder = cluster.RUN / "home-test-mac"
    shutil.rmtree(folder, ignore_errors=True)
    folder.mkdir(parents=True)
    RESULTS.write_text("")
    address = os.environ.get("VORQIFY_ADDRESS") or my_address()
    prepare(address, folder)
    server, command = offer(address, pack(model, folder))

    for member in (FIRST, LAST):
        cluster.start_router(*member, "--group", str(cluster.GROUP))
        cluster.start_copy(*member)
    cluster.wait_loaded(router_ready, "the router")

    say("Both computers must be in the same Wi-Fi. On the MacBook, open Docker Desktop, then")
    say("open the Terminal and run this one command:")
    print(f"\n    {command}\n", flush=True)
    while not wait_for_mac(60, works=False):
        say("Still waiting for the MacBook")
    server.shutdown()
    connection("Home Wi-Fi")
    engine_works = wait_for_mac(ENGINE_SECONDS)
    good = engine_works
    if engine_works:
        cluster.wait_loaded(lambda: cluster.first_part_ready(0), "the first part")
        reference, good = speed("Home Wi-Fi")
        if not RELAY:       # tested on 27 December 2026, and the relay changes nothing here
            if not lose_the_mac(reference):
                good = False
            cluster.kill(*SPARE)
    else:
        say("The engine does not run on the MacBook. Its window shows why.")
        say("The encrypted connection works, so we continue with only that.")

    say()
    say(">>> Now connect the MacBook to your phone's hotspot, not to the home Wi-Fi.")
    input("    Press Enter here when that is done. ")
    if not wait_for_mac(MOVE_SECONDS, engine_works):
        say("FAIL the MacBook did not come back")
        return False
    connection("Phone hotspot")
    if engine_works:
        good &= speed("Phone hotspot")[1]
    return good


if __name__ == "__main__":
    if len(sys.argv) != 2 or not cluster.AGENT:
        sys.exit("Start ubuntu.sh instead.")
    try:
        passed = test(sys.argv[1])
        say()
        say("All good." if passed else "Finished, but not everything worked.")
        say(f"The results are in {RESULTS}. You can close the window on the MacBook.")
    except KeyboardInterrupt:
        sys.exit("Stopped")
    finally:
        cluster.down()
    sys.exit(not passed)
