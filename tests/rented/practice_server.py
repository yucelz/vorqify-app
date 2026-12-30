"""Like server.py, but members' cards practise: how many real bugs does the model repair?

One card holds the whole model, in two parts that work side by side. The model tries every
task of practice.json once, first without thoughts and then with some. No test runs here:
the answers go into the log, and vorqify-server's practice/practice.ts tests them elsewhere.
"""
import base64
import json
import lzma
import os
import sys
import time
import urllib.request

import server
from muse_server import THINKING, think
from server import FOLDER, left, result, say, wait_for_cards

KEY = os.environ["PRACTICE_KEY"] = server.secrets.token_hex(32)
os.environ["CHECK_ONE_IN"] = "0"        # one card has nobody to compare with
# Says that members' questions don't need the cards. There are none here, so it is never used.
os.environ["ONLINE_KEY"] = "not-a-key"
TASKS = json.loads((FOLDER / "practice.json").read_text())
LETTERS = 380           # Vast.ai cuts longer lines


def send(task):
    request = urllib.request.Request(f"http://127.0.0.1:{server.API}/v1/practice", json.dumps(task).encode(),
                                     {"Content-Type": "application/json", "Authorization": f"Bearer {KEY}"})
    with urllib.request.urlopen(request, timeout=30) as answer:
        assert json.load(answer) is True


def show(most, name):
    """One answer with its thoughts, in pieces."""
    row = server.sql(f"SELECT json_build_object('name', name, 'answer', answer, 'written', written, 'model', model) "
                     f"FROM practice WHERE name = '{name}'")
    text = base64.b64encode(lzma.compress(row.encode())).decode()
    pieces = [text[at:at + LETTERS] for at in range(0, len(text), LETTERS)]
    for number, piece in enumerate(pieces, 1):
        say("answer", most, name, f"{number}/{len(pieces)}", piece)


def practise(most, minutes):
    think(most)
    server.sql("DELETE FROM practice; DELETE FROM work")
    for task in TASKS:
        send(task)
    begun, seen = time.monotonic(), set()
    while True:
        states = dict(row.split("|") for row in server.sql("SELECT name, state FROM practice").splitlines())
        for name, state in states.items():
            if state == "written" and name not in seen:
                show(most, name)
                seen.add(name)
        waiting = sum(state == "waiting" for state in states.values())
        if not waiting or time.monotonic() - begun > minutes * 60:
            break
        time.sleep(2)
    time.sleep(1)       # the work is written down just after an answer
    seconds = time.monotonic() - begun
    read, written = map(int, server.sql("SELECT coalesce(sum(tokens_read), 0), coalesce(sum(tokens_written), 0) "
                                        "FROM work WHERE part = (SELECT min(part) FROM work)").split("|"))
    result("practice", most=most, tasks=len(TASKS), written=len(seen), waiting=waiting,
           refused=sum(state == "failed" for state in states.values()), seconds=round(seconds),
           tokens_read=read, tokens_written=written, written_a_second=round(written / seconds, 1),
           card=server.busy(begun))


def test():
    wait_for_cards(max(left() - 30, 5))
    for step, most in enumerate(THINKING):
        if left() < 8:
            say("no time for", most, "tokens of thoughts")
            return
        minutes = left() - 5
        practise(most, minutes if step == len(THINKING) - 1 else minutes / 2)


if __name__ == "__main__":
    server.test = test
    sys.exit(server.main())
