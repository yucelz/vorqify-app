"""Like server.py, but for the test of a model that thinks before it answers.

Three cards of a usual kind hold one part each, and answer three questions:

- How fast is an answer when the model is split over real cards?
- How long does the thinking let a member wait, and is a longer one worth it?
- Does the small agent repair harder code with it? See repairs.ts and broken/.
"""
import json
import os
import shutil
import statistics
import subprocess
import sys
import time
from pathlib import Path

import server
from server import FOLDER, SETTINGS, TOKENS, TRY, ask_at_once, cards, left, result, say, wait_for_cards

HERE = Path(__file__).resolve().parent
APP = Path(os.environ.get("VQ_APP", FOLDER / "build/vorqify-app"))
NODE = os.environ.get("VQ_NODE", FOLDER / "node/bin/node")
PLACES = SETTINGS[0]["places"]
# The most tokens for thoughts, one after the other. The time may end before the last one.
THINKING = [int(n) for n in os.environ.get("VQ_THINKING", "0,2000,4000").split(",")]
LAST_MINUTES = 3        # to end the test and send the cards away
QUESTIONS = [
    "Write a Python function that merges overlapping intervals.",
    "What is wrong here? `def add(item, items=[]): items.append(item); return items`",
    "Write a TypeScript function that groups a list of objects by a key, with exact types.",
    "My Python program must read a 20 GB log file and count the ten most usual IP addresses. How?",
]


def think(most):
    """The server starts again with this limit. The cards keep their files."""
    os.environ["THINKING_TOKENS"] = str(most)
    parts = {name: server.part_of(name) for name in cards}
    server.order(cards, "stop")
    server.wait(lambda: server.carried_out(cards), "the cards to stop", 60)
    server.start_server(PLACES)
    server.order(cards, "start")
    wait_for_cards(10)
    if {name: server.part_of(name) for name in cards} != parts:
        say("the cards have other parts now")


def log_of_questions(count):
    """Tokens and seconds of the last questions, from the server's own list."""
    time.sleep(1)       # it is written just after the end of an answer
    rows = server.sql(f"SELECT tokens_written, milliseconds FROM question_log ORDER BY id DESC LIMIT {count}")
    return [[int(n) for n in row.split("|")] for row in rows.splitlines()]


def waiting(most):
    """How long a member waits for the first word: alone, and with others."""
    for group in (QUESTIONS[:1], QUESTIONS):
        asked = [server.Question(0, 3 * TOKENS, text=text) for text in group]
        for question in asked:
            question.thread.join()
        good = [q for q in asked if q.good and q.words]
        result("thinking", most=most, at_once=len(asked), good=len(good),
               problems=sorted({str(q.problem) for q in asked if not q.good}),
               first_word_s=[round(q.first(), 1) for q in good],
               thoughts=[q.thoughts for q in good],
               answer_s=[round(q.words[-1][0] - q.begun, 1) for q in good],
               tokens_and_ms=log_of_questions(len(asked)))


def repairs(most, minutes):
    folder = FOLDER / f"repairs-{most}"
    shutil.rmtree(folder, ignore_errors=True)
    shutil.copytree(APP / "tests/rented/broken", folder)
    env = {name: value for name, value in os.environ.items() if not name.startswith(("VQ_", "VAST_", "CONTAINER_"))}
    env |= dict(VQ_KEY=server.member_key, PATH=f"{Path(NODE).parent}:{env['PATH']}")
    program = subprocess.Popen(
        ["timeout", str(max(60, int(minutes * 60))), NODE, "--no-warnings",
         APP / "tests/rented/repairs.ts", f"http://127.0.0.1:{server.API}", folder, str(PLACES)],
        env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    ends = []
    for line in program.stdout:
        try:
            told = json.loads(line)
        except ValueError:
            say("repairs:", line.strip()[:400])
            continue
        result("repair", most=most, **told)
        if "passed" in told:
            ends.append(told)
    waits = [told["seconds"] for told in ends if told["passed"]]
    result("repairs", most=most, passed=sum(told["passed"] for told in ends), of=len(ends),
           in_time=program.wait() == 0, usual_seconds=round(statistics.median(waits)) if waits else None)


def test():
    if TRY:
        wait_for_cards(25)      # they are rented after this machine
        server.try_connections()
        server.next_model(TRY, PLACES)
    wait_for_cards(max(left() - 30, 5))
    for step, most in enumerate(THINKING):
        if left() < 5:
            say("no time for", most, "tokens of thoughts")
            return
        think(most)
        if step == 0:
            ask_at_once(1, 20, places=PLACES)      # the first one is always slow
            for count in (1, 1, PLACES):
                ask_at_once(count, TOKENS, places=PLACES)
            ask_at_once(1, 50, reads=server.CONTEXT, places=PLACES)
        # Nothing may take the time of everything after it.
        minutes = left() - LAST_MINUTES
        repairs(most, minutes if step == len(THINKING) - 1 else minutes / 2)
        if left() > 10:
            waiting(most)


if __name__ == "__main__":
    server.test = test
    sys.exit(server.main())
