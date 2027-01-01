"""Like server.py, but for the short test of our own relay with a tiny model.

It starts `iroh-relay` on this machine, and answers three questions:

- Do computers without an open port find a direct way to each other?
- What happens to them when the relay ends?
- How fast is an answer if the relay can't tell them their public address, as in a network
  that lets no UDP through? Then all data goes through the relay's HTTPS port.
"""
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

import server
from server import FOLDER, TRY, ask_at_once, cards, lock, result, say, wait_for_cards

PROGRAM = os.environ.get("VQ_RELAY_PROGRAM", FOLDER / "relay/bin/iroh-relay")
HERE = Path(__file__).resolve().parent
SETTINGS_FILE = next(f for f in (HERE / "relay.toml", HERE.parent.parent / "relay/relay.toml") if f.exists())
# Any free ports. The first for HTTPS, and the second one, for UDP, tells public addresses.
TCP = os.environ.get("VQ_RELAY_TCP") or os.environ["VAST_TCP_PORT_70001"]
UDP = os.environ.get("VQ_RELAY_UDP") or os.environ["VAST_UDP_PORT_70002"]
HOST = server.SITE.split("/")[2].rsplit(":", 1)[0]
relay = None


def start_relay(with_udp):
    global relay
    folder = FOLDER / "relay-files"
    folder.mkdir(exist_ok=True)
    shutil.copy(FOLDER / "site.pem", folder / "default.crt")
    shutil.copy(FOLDER / "site.key", folder / "default.key")
    # Our settings for a real server, with other addresses and certificates.
    text = SETTINGS_FILE.read_text()
    for name, value in dict(
            http_bind_addr='"127.0.0.1:8091"', https_bind_addr=f'"0.0.0.0:{TCP}"',
            quic_bind_addr=f'"0.0.0.0:{UDP}"', enable_quic_addr_discovery=str(with_udp).lower(),
            url=f'"http://127.0.0.1:{server.API}/v1/relay/access"', hostname=f'"{HOST}"',
            cert_mode='"Manual"', cert_dir=f'"{folder}"').items():
        text, changed = re.subn(rf"^{name} = .*$", f"{name} = {value}", text, flags=re.MULTILINE)
        if changed != 1:
            raise RuntimeError(f"{SETTINGS_FILE} should have one line for {name}")
    config = folder / "config.toml"
    config.write_text(text)
    with open(FOLDER / "relay.log", "a") as log:
        relay = subprocess.Popen([PROGRAM, "--config-path", config], stdout=log, stderr=log)
    time.sleep(2)
    if relay.poll() is not None:
        raise RuntimeError("the relay does not start: " + (FOLDER / "relay.log").read_text()[-800:])


def end_relay():
    if relay and relay.poll() is None:
        relay.kill()
        relay.wait()


def ways():
    """How each two computers reach each other: name -> name -> the way."""
    names = {}
    found = {}
    with lock:
        for name, card in cards.items():
            names[int(card["member"], 16)] = name
        for name, card in cards.items():
            for event in card["events"]:
                if event["event"] == "route":
                    other = names.get(int(event["member"], 16))
                    if other:
                        found["-".join(sorted((name, other)))] = event["route"]
    return dict(sorted(found.items()))


def measure(what):
    ask_at_once(1, 20, places=TRY)      # the first one is always slow
    questions = [q for _ in range(3) for q in ask_at_once(1, 100, places=TRY)]
    ask_at_once(TRY, 100, places=TRY)
    result("relay", when=what, ways=ways(),
           speeds=[round(q.speed(), 1) if q.good and q.words else None for q in questions])


def test():
    wait_for_cards(15)
    time.sleep(20)      # finding a direct way takes a moment
    measure("with the relay")
    question = server.Question(0, 300)
    server.wait(lambda: len(question.words) > 20 or question.problem, "an answer to begin", 60)
    end_relay()
    question.thread.join()
    result("the relay ends", good=question.good, problem=question.problem,
           longest_pause_s=round(question.pause(), 1))
    time.sleep(30)
    measure("30 seconds after the relay has ended")
    start_relay(False)
    server.next_model(TRY, TRY)
    wait_for_cards(5)
    time.sleep(20)
    measure("the relay's UDP port is closed")


if __name__ == "__main__":
    os.environ["VQ_RELAYS"] = f"https://{HOST}:{TCP}?udp={UDP}"
    server.direct = False
    server.test = test
    try:
        start_relay(True)
        good = server.main()
    finally:
        end_relay()
    say("the relay has ended")
    sys.exit(good)
