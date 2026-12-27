"""Switch copies off while the real engine is answering, and check the answers.

    python3 failure_tests.py recovery   # which failures an answer survives
    python3 failure_tests.py length     # how the pause grows with the conversation

Prepare the engine and the model first, see README.md. Exits with 1 on a failure.
"""
import http.client
import json
import sys
import threading
import time

import cluster

COPIES = cluster.COPIES
LAST = cluster.PARTS - 1
TOPICS = ["a river", "a lamp", "the sea", "a horse", "a clock", "winter"]
FILLER = "The old man walked along the road and looked at the hills. "
# This tiny model sends less data per token than the 80B. At this speed one
# token takes as long to send as an 80B token at 20 Mbit/s (an estimate).
LIKE_80B_AT_20_MBPS = 11.25


class Question(threading.Thread):
    """Streams one answer. If the first part is lost, it asks another copy."""

    def __init__(self, topic, tokens, first=0, filler=0):
        super().__init__(daemon=True)
        self.prompt = (FILLER * filler + f"Write a very long story about {TOPICS[topic]} "
                       f"number {topic}. Once upon a time")
        self.wanted, self.first = tokens, first
        self.text, self.times, self.errors = "", [], []
        self.start()

    def run(self):
        while len(self.times) < self.wanted and len(self.errors) < 6:
            try:
                self.stream()
                return
            except (OSError, http.client.HTTPException, RuntimeError) as error:
                self.errors.append(repr(error))
                self.first = (self.first + 1) % COPIES

    def stream(self):
        connection = http.client.HTTPConnection(
            "127.0.0.1", cluster.FIRST_PORT + self.first, timeout=60)
        connection.request("POST", "/v1/completions", json.dumps(dict(
            model=cluster.MODEL_ID, prompt=self.prompt + self.text,
            max_tokens=self.wanted - len(self.times), temperature=0, stream=True,
            ignore_eos=True)), {"Content-Type": "application/json"})
        response = connection.getresponse()
        if response.status != 200:
            raise RuntimeError(f"{response.status} {response.read()[:200]}")
        for line in response:
            line = line.strip()
            if line == b"data: [DONE]":
                return
            if not line.startswith(b"data:"):
                continue
            data = json.loads(line[5:])
            if data.get("error"):
                raise RuntimeError(str(data["error"])[:200])
            if data.get("choices") and data["choices"][0].get("text"):
                self.text += data["choices"][0]["text"]
                self.times.append(time.time())
        raise RuntimeError("the answer was cut off")

    def wait_for(self, tokens):
        cluster.wait_until(lambda: len(self.times) >= tokens or not self.is_alive(),
                           f"{tokens} tokens")
        if len(self.times) < tokens:
            raise RuntimeError(f"no answer: {self.errors}")

    def finish(self):
        self.join(120)
        return self

    def pause(self):
        """The longest wait between two pieces of the answer."""
        return max((b - a for a, b in zip(self.times, self.times[1:])), default=0)


def current_path():
    """The path of the only running question: {part: copy}."""
    (path,) = cluster.state()["paths"].values()
    return {int(part): copy for part, copy in path.items()}


def restore(copies):
    """Bring lost copies back before the next test."""
    for part, copy in copies:
        cluster.start_copy(part, copy)
    cluster.wait_until(lambda: not cluster.state()["down"], "all copies to be up")
    for part, copy in copies:
        if part == 0:
            cluster.wait_until(lambda: cluster.first_part_ready(copy), "the first part")


class Report:
    def __init__(self):
        self.failed = False

    def check(self, name, question, reference=None, same_text_required=True):
        """Without a reference, only check that the answer is complete."""
        good = len(question.times) == question.wanted
        text = ""
        if reference:
            same = question.text == reference.text
            good &= same or not same_text_required
            text = f"{'same' if same else 'different'} text, "
        self.failed |= not good
        print(f"{'ok  ' if good else 'FAIL'} {name}: pause {question.pause():.1f} s, "
              f"{text}{len(question.times)}/{question.wanted} tokens"
              + (f", errors {question.errors}" if question.errors else ""), flush=True)


def recovery(report):
    tokens = 60
    cluster.up(COPIES)
    time.sleep(16)   # the router starts its health checks after 15 seconds
    references = [Question(i, tokens) for i in range(len(TOPICS))]
    for question in references:
        question.wait_for(1)
    paths = [tuple(p.values()) for p in cluster.state()["paths"].values()]
    print(f"{len(set(paths))} different paths for {len(paths)} questions")
    for question in references:
        question.finish()
        report.check("no failure", question)

    def one(name, action, same_text_required=True):
        question = Question(0, tokens)
        question.wait_for(20)
        lost = action(current_path())
        question.finish()
        report.check(name, question, references[0], same_text_required)
        restore(lost)

    def kill_all(copies):
        for part, copy in copies:
            cluster.kill(part, copy)
        return copies

    one("middle part closed", lambda path: kill_all([(4, path[4])]))
    one("last part closed", lambda path: kill_all([(LAST, path[LAST])]))
    one("two neighbours closed", lambda path: kill_all([(5, path[5]), (6, path[6])]))
    one("first part closed", lambda path: kill_all([(0, path[0])]), same_text_required=False)

    def three_in_a_row(_):
        lost = []
        for part in (1, 2, 3):
            lost += kill_all([(part, current_path()[part])])
            time.sleep(2.5)
        return lost
    one("three parts closed in a row", three_in_a_row)

    def all_copies(_):
        kill_all([(LAST, copy) for copy in range(COPIES)])
        time.sleep(5)
        cluster.start_copy(LAST, 1)
        return [(LAST, 0), (LAST, 2)]
    one("all copies of the last part gone for 5 s", all_copies)

    frozen = []

    def freeze(path):
        frozen.append((3, path[3]))
        cluster.freeze(*frozen[0])
        return []
    question = Question(0, tokens)
    question.wait_for(20)
    freeze(current_path())
    question.finish()
    report.check("middle part frozen", question, references[0])
    cluster.thaw(*frozen[0])
    restore([])

    questions = [Question(i, tokens) for i in range(len(TOPICS))]
    for question in questions:
        question.wait_for(20)
    using = sum(p["4"] == 0 for p in cluster.state()["paths"].values())
    cluster.kill(4, 0)
    print(f"six questions, one copy closed ({using} questions were using it)")
    for question, reference in zip(questions, references):
        report.check("  one of six", question.finish(), reference)


def length(report):
    tokens = 30
    cluster.up(COPIES, mbps=LIKE_80B_AT_20_MBPS)
    time.sleep(16)
    for filler in (0, 30, 115):
        reference = Question(1, tokens, filler=filler).finish()
        report.check(f"{len(reference.prompt.split())} words, no failure",
                     reference)
        for name, part in (("closed", 4), ("frozen", 4), ("first part closed", 0)):
            question = Question(1, tokens, filler=filler)
            question.wait_for(12)
            lost = (part, current_path()[part])
            (cluster.freeze if name == "frozen" else cluster.kill)(*lost)
            question.finish()
            report.check(f"  {name}", question, reference, same_text_required=part != 0)
            if name == "frozen":
                cluster.thaw(*lost)
                restore([])
            else:
                restore([lost])


if __name__ == "__main__":
    tests = {"recovery": recovery, "length": length}
    if len(sys.argv) != 2 or sys.argv[1] not in tests:
        sys.exit(__doc__)
    result = Report()
    try:
        tests[sys.argv[1]](result)
    finally:
        cluster.down()
    sys.exit(result.failed)
