"""Switch copies off while the real engine is answering, and check the answers.

    python3 failure_tests.py recovery   # which failures an answer survives
    python3 failure_tests.py length     # how the pause grows with the conversation
    python3 failure_tests.py members    # only with VORQIFY_AGENT: the signed list

Prepare the engine and the model first, see README.md. Exits with 1 on a failure.

With VORQIFY_AGENT set, the routers in Rust are tested instead of the one in
Python. Then a lost copy is a whole lost computer, engine and router together, and
the user asks through a stand-in server and must never see an error.
"""
import http.client
import json
import sys
import threading
import time

import cluster

sys.path.append(str(cluster.HERE.parent / "tests"))
from stand_in_server import StandInServer  # noqa: E402

COPIES = cluster.COPIES
LAST = cluster.PARTS - 1
TOPICS = ["a river", "a lamp", "the sea", "a horse", "a clock", "winter"]
FILLER = "The old man walked along the road and looked at the hills. "
# This tiny model sends less data per token than the 80B. At this speed one
# token takes as long to send as an 80B token at 20 Mbit/s (an estimate).
LIKE_80B_AT_20_MBPS = 11.25
SERVER_PORT = 9200
server = None   # the stand-in server, with the routers in Rust


def start(**settings):
    global server
    cluster.up(COPIES, **settings)
    if cluster.AGENT:
        server = StandInServer(SERVER_PORT, [
            (cluster.FIRST_PORT + c, cluster.STATUS_BASE + c) for c in range(COPIES)])
        cluster.wait_until(lambda: all(l.works for l in server.leaders), "the server")
    else:
        time.sleep(16)   # the router starts its health checks after 15 seconds


class Question(threading.Thread):
    """Streams one answer. Without the stand-in server, it asks another copy itself
    if the first part is lost."""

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
            "127.0.0.1", SERVER_PORT if server else cluster.FIRST_PORT + self.first,
            timeout=60)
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
        cluster.restart_copy(part, copy)
    cluster.wait_until(lambda: not cluster.state()["down"], "all copies to be up")
    for part, copy in copies:
        if part == 0:
            cluster.wait_until(lambda: cluster.first_part_ready(copy), "the first part")


class Report:
    def __init__(self):
        self.failed = False

    def check(self, name, question, reference=None, same_text_required=True):
        """Without a reference, only check that the answer is complete."""
        good = len(question.times) == question.wanted and not (server and question.errors)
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
    start()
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

    if cluster.AGENT:
        def engine_only(part):
            def action(path):
                cluster.kill_engine(part, path[part])
                time.sleep(1)
                cluster.start_copy(part, path[part])
                return []
            return action
        one("only the engine of a middle part closed", engine_only(4))
        one("only the engine of the last part closed", engine_only(LAST))
        one("only the engine of the first part closed", engine_only(0),
            same_text_required=False)
        one("every part but the first closed",
            lambda path: kill_all([(p, c) for p, c in path.items() if p]))

    def all_copies(_):
        kill_all([(LAST, copy) for copy in range(COPIES)])
        time.sleep(5)
        cluster.restart_copy(LAST, 1)
        return [(LAST, 0), (LAST, 2)]
    one("all copies of the last part gone for 5 s", all_copies)

    for name, part in (("middle", 3), ("last", LAST), ("first", 0)):
        if part == 0 and not server:
            continue   # the router in Python cannot help here
        question = Question(0, tokens)
        question.wait_for(20)
        frozen = (part, current_path()[part])
        cluster.freeze(*frozen)
        question.finish()
        report.check(f"{name} part frozen", question, references[0], same_text_required=part != 0)
        cluster.thaw(*frozen)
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
    start(mbps=LIKE_80B_AT_20_MBPS)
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


def members(report):
    """The list of members changes, ends, or comes from somebody else."""
    tokens, valid = 60, 12

    def check(name, good, text=""):
        report.failed |= not good
        print(f"{'ok  ' if good else 'FAIL'} {name}{text}", flush=True)

    def router(part, copy):
        return cluster.ask(cluster.STATUS_BASE + part * 10 + copy)

    def alone(part, copy):
        return all(route == "none" for route in router(part, copy)["routes"].values())

    everywhere = [(p, c) for p in range(cluster.PARTS) for c in range(COPIES)]

    def together():
        states = [router(*m) for m in everywhere]
        return all(not s["down"] and len(s["routes"]) == len(everywhere) - 1 for s in states)

    def seconds_until(what, condition):
        start = time.monotonic()
        cluster.wait_until(condition, what)
        return f" after {time.monotonic() - start:.1f} s"

    start()
    everybody = json.loads(cluster.GROUP.read_text())["members"]
    reference = Question(0, tokens).finish()
    report.check("no failure", reference)

    question = Question(0, tokens)
    question.wait_for(20)
    removed = (4, current_path()[4])
    name = cluster.member(*removed)
    cluster.set_members([m for m in everybody if m["id"] != name])
    took = seconds_until("the member to be cut off", lambda: alone(*removed))
    check("the removed member is cut off", True, took)
    report.check("member removed during an answer", question.finish(), reference)
    time.sleep(5)
    check("it cannot come back by itself",
          alone(*removed) and name not in router(0, 0)["routes"])
    for copy in range(COPIES):   # now it is the only copy
        if copy != removed[1]:
            cluster.kill(4, copy)
    cluster.set_members(everybody)
    report.check("only the member that joined again can help",
                 Question(0, tokens).finish(), reference)
    restore([(4, copy) for copy in range(COPIES) if copy != removed[1]])

    cluster.kill_member_server()
    report.check("server gone", Question(0, tokens).finish(), reference)
    cluster.start_member_server("--valid", str(valid))
    number = router(0, 0)["list"]
    cluster.wait_until(lambda: router(0, 0)["list"] > number, "a new list")
    time.sleep(valid * 2)
    check("lists are renewed in time", together())
    cluster.kill_member_server()
    false_key = cluster.RUN / "keys" / "false-server"
    cluster.public_key(false_key)
    cluster.start_member_server(key=false_key)
    took = seconds_until("the list to end", lambda: all(alone(*m) for m in everywhere))
    check("only a false server is left, and nobody trusts anybody", True, took)
    log = (cluster.RUN / "router-0-0.log").read_text()
    check("the routers say why", "not from our server" in log and "no longer valid" in log)
    cluster.kill_member_server()
    cluster.start_member_server()
    took = seconds_until("all to be back", together)
    check("the real server is back", True, took)
    report.check("and so are the answers", Question(0, tokens).finish(), reference)


if __name__ == "__main__":
    tests = {"recovery": recovery, "length": length}
    if cluster.AGENT:
        tests["members"] = members
    if len(sys.argv) != 2 or sys.argv[1] not in tests:
        sys.exit(__doc__)
    result = Report()
    try:
        tests[sys.argv[1]](result)
    finally:
        cluster.down()
    sys.exit(result.failed)
