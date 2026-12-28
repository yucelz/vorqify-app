"""Runs on the small rented machine: vorqify-server, and the whole test.

It builds our programs, starts vorqify-server behind an encrypted address, tells the
rented cards what to do, asks the questions, and prints what it has measured as lines that
start with `VQ result`. Nobody has to steer it. In the end it sends the cards away.

Everything comes from environment variables that rent.py sets, or rehearse.py for a free
rehearsal. All accounts and questions are made up.
"""
import collections
import hashlib
import json
import os
import re
import secrets
import statistics
import subprocess
import sys
import threading
import time
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

FOLDER = Path(os.environ.get("VQ_FOLDER", "/vorqify"))
SITE = os.environ["VQ_SITE"]
PORT = int(SITE.rsplit(":", 1)[1])
SECRET = os.environ["VQ_SECRET"]
CARDS = int(os.environ.get("VQ_CARDS", 6))
PARTS = int(os.environ.get("VQ_PARTS", 3))
# The cards go home after so many minutes, whatever is still missing.
MINUTES = float(os.environ.get("VQ_MINUTES", 150))
TOKENS = int(os.environ.get("VQ_TOKENS", 200))
CONTEXT = int(os.environ.get("VQ_LONG_INPUT", 8000))
PROGRAMS = Path(os.environ.get("VQ_PROGRAMS", FOLDER / "build/vorqify-app/target/release"))
SERVER = Path(os.environ.get("VQ_SERVER", FOLDER / "build/vorqify-server/target/release/vorqify-server"))
DATABASE = os.environ.get("VQ_DATABASE", "postgres://vorqify:vorqify@127.0.0.1/vorqify")
FILES = FOLDER / "files"      # what the cards may download
# A tiny model comes first, with so many places. It shows how the cards reach each other.
TRY = int(os.environ.get("VQ_TRY", 0))
SETTINGS = [dict(places=int(p)) for p in os.environ.get("VQ_PLACES", "6,12").split(",") if p]
API, HELPER = 8080, 8090      # both only inside this machine
START = time.monotonic()
cards = {}                    # name -> the last report, and its orders
lock = threading.Lock()
server = None
direct = True                 # the cards use a port that is open from outside
member_key = "vq_" + secrets.token_urlsafe(32)


def say(*words):
    print("VQ", time.strftime("%H:%M:%S"), "server", *words, flush=True)


def result(what, **numbers):
    say("result", json.dumps(dict(what=what, **numbers)))


def left():
    return MINUTES - (time.monotonic() - START) / 60


# ---- the machine

def sql(text):
    done = subprocess.run(["psql", DATABASE, "-v", "ON_ERROR_STOP=1", "-qAt", "-c", text],
                          capture_output=True, text=True)
    if done.returncode:
        raise RuntimeError(done.stderr)
    return done.stdout.strip()


def start_web():
    """nginx keeps the encrypted connections, and passes requests on."""
    config = FOLDER / "nginx.conf"
    log = FOLDER / "nginx.log"
    config.write_text(f"""
pid {FOLDER}/nginx.pid;
error_log {log};
events {{ worker_connections 4096; }}
http {{
  access_log off;
  client_max_body_size 8m;
  proxy_buffering off;
  proxy_request_buffering off;
  proxy_read_timeout 600s;
  proxy_http_version 1.1;
  proxy_set_header Connection "";
  client_body_temp_path {FOLDER}/tmp; proxy_temp_path {FOLDER}/tmp;
  fastcgi_temp_path {FOLDER}/tmp; uwsgi_temp_path {FOLDER}/tmp; scgi_temp_path {FOLDER}/tmp;
  upstream api {{ server 127.0.0.1:{API}; keepalive 64; }}
  server {{
    listen {PORT} ssl;
    ssl_certificate {FOLDER}/site.pem;
    ssl_certificate_key {FOLDER}/site.key;
    location /v1/sharing {{ proxy_pass http://api; }}
    location /{SECRET}/files/ {{ alias {FILES}/; }}
    location = /{SECRET}/card {{ proxy_pass http://127.0.0.1:{HELPER}; }}
    location / {{ return 404; }}
  }}
}}
""")
    (FOLDER / "tmp").mkdir(exist_ok=True)
    subprocess.run(["nginx", "-c", config, "-e", log], check=True)


def start_server(places):
    global server
    if server:
        server.terminate()
        server.wait(20)
    env = dict(os.environ, DATABASE_URL=DATABASE, LISTEN_ADDR=f"127.0.0.1:{API}",
               SHARED_MODEL_URL=f"{SITE}/{SECRET}/files/model-{places}.json",
               PLACES=str(places), DAILY_QUESTIONS="1000000",
               RELAYS=os.environ.get("VQ_RELAYS", ""))
    env.pop("RUST_LOG", None)
    with open(FOLDER / "server.log", "a") as log:
        server = subprocess.Popen([SERVER], env=env, stdout=log, stderr=log)
    wait(lambda: info().get("model") == model_name(places), "vorqify-server to read the model", 90)


def model_name(places):
    return hashlib.sha256((FILES / f"model-{places}.json").read_bytes()).hexdigest()


def info():
    try:
        with urllib.request.urlopen(f"http://127.0.0.1:{API}/v1/sharing", timeout=3) as answer:
            return json.load(answer)
    except (OSError, ValueError):
        return {}


def make_member():
    """One made-up member, who asks all questions, and another one who owns the cards."""
    digest = hashlib.sha256(member_key.encode()).hexdigest()
    for name in ("asks", "shares"):
        sql(f"""WITH u AS (INSERT INTO users (id, email, password_hash)
                VALUES (gen_random_uuid(), '{name}@vorqify.test', 'none') RETURNING id)
                INSERT INTO accepted_terms SELECT id, 'draft', now() FROM u""")
    sql(f"""INSERT INTO access_keys (token_hash, user_id, name)
            SELECT '\\x{digest}', id, 'test' FROM users WHERE email = 'asks@vorqify.test'""")


# ---- the cards

def new_lines(before, now):
    """Both are the end of the same log."""
    at = now.rfind(before[-200:]) if before else -1
    return (now[at + len(before[-200:]):] if at >= 0 else now).splitlines()


class Helper(BaseHTTPRequestHandler):
    """What the cards say, and what they should do."""
    protocol_version = "HTTP/1.1"

    def do_POST(self):
        report = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        name = report["name"]
        if not re.fullmatch(r"[a-z0-9-]{1,20}", name) or not re.fullmatch(r"[0-9a-f]{64}", report["key"]):
            self.send_error(400)
            return
        with lock:
            card = cards.get(name)
        if card is None:
            sql(f"""INSERT INTO computers (user_id, key, name)
                    SELECT id, '\\x{report["key"]}', '{name}' FROM users
                    WHERE email = 'shares@vorqify.test' ON CONFLICT DO NOTHING""")
            member = sql(f"SELECT replace(id::text, '-', '') FROM computers "
                         f"WHERE key = '\\x{report['key']}'")
            # After an update of this machine, the cards still run the old program.
            n = report["done"]
            orders = [dict(number=n + 1, do="stop"), dict(number=n + 2, do="start", direct=direct)]
            card = dict(orders=orders, events=[], member=member, busy=[], log="")
            say("new card:", name)
        with lock:
            card = cards.setdefault(name, card)
            for line in new_lines(card["log"], report["log"]):
                say(name, "log:", line[:900])
            card.update(status=report["status"], log=report["log"], done=report["done"],
                        seen=time.monotonic())
            card["events"] += report["events"]
            for event in report["events"]:
                if event["event"] in ("route", "lost", "replaced", "path"):
                    say(name, json.dumps({k: v for k, v in event.items() if k not in ("time", "at")}))
            if report["card"]:
                card["busy"].append((time.monotonic(), *report["card"]))
            answer = dict(orders=card["orders"], server_key=info().get("server_key"),
                          maker_key=os.environ["VQ_MAKER_KEY"])
        body = json.dumps(answer).encode()
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


def order(names, do, **more):
    with lock:
        for name in names:
            orders = cards[name]["orders"]
            if do == "start":
                more["direct"] = direct
            orders.append(dict(number=orders[-1]["number"] + 1, do=do, **more))


def carried_out(names):
    return all(cards[name]["done"] >= cards[name]["orders"][-1]["number"] for name in names)


def part_of(name):
    """Counted from 0. None if it holds nothing now."""
    model = cards[name]["status"].get("model")
    return model["part"] - 1 if model else None


def is_ready(name, others):
    state = cards[name]["status"]
    return state["state"] == "ready" and state["connected"] >= others


def wait(check, what, seconds):
    end = time.monotonic() + seconds
    while not check():
        if time.monotonic() > end or left() < 0:
            raise RuntimeError(f"waited too long for {what}")
        time.sleep(0.5)


def wait_for_cards(minutes):
    """All are ready, and know each other."""
    start, shown = time.monotonic(), None

    def ready():
        nonlocal shown
        with lock:
            now = sorted((n, c["status"]["state"], part_of(n), c["status"].get("connected"),
                          c["status"].get("message") or "") for n, c in cards.items())
        if now != shown:
            say("cards:", "; ".join(" ".join(map(str, line)) for line in now))
            shown = now
        return len(now) == CARDS and all(is_ready(name, CARDS - 1) for name, *_ in now)
    try:
        wait(ready, "the cards", minutes * 60)
    except RuntimeError:
        for name, card in cards.items():
            say("log of", name, card["log"][-1200:].replace("\n", " | "))
        raise
    copies = [sum(part_of(name) == part for name in cards) for part in range(PARTS)]
    result("cards ready", seconds=round(time.monotonic() - start), copies=copies)


# ---- the questions

TASK = "Write a Python function that %s. Explain your choices in detail, then add many tests."
JOBS = ["merges overlapping intervals", "parses a CSV line with quotes",
        "finds the longest palindrome", "implements an LRU cache", "validates an IPv4 address",
        "topologically sorts a graph", "formats a duration in words", "computes an edit distance"]


def filler(tokens):
    """Made-up code to read, about this many tokens long."""
    lines = (f"def step_{n}(value):\n    return value * {n} + {n % 7}\n" for n in range(100000))
    text = ""
    while len(text) < tokens * 2.4:
        text += next(lines)
    return text


class Question:
    def __init__(self, number, tokens, reads=0, text=None):
        self.words = []     # (when, text)
        self.thoughts = 0   # pieces of text that the model kept for itself, about one a token
        self.finish = self.problem = None
        self.tokens = tokens
        self.text = text or TASK % JOBS[number % len(JOBS)]
        if reads:
            self.text = f"Here is a file:\n{filler(reads)}\n{self.text}"
        self.thread = threading.Thread(target=self.run)
        self.begun = time.monotonic()
        self.thread.start()

    def run(self):
        body = json.dumps(dict(messages=[dict(role="user", content=self.text)],
                               max_tokens=self.tokens, temperature=0)).encode()
        request = urllib.request.Request(
            f"http://127.0.0.1:{API}/v1/chat/completions", body,
            {"Content-Type": "application/json", "Authorization": f"Bearer {member_key}"})
        try:
            with urllib.request.urlopen(request, timeout=300) as answer:
                for line in answer:
                    if not line.startswith(b"data: {"):
                        continue
                    data = json.loads(line[6:])
                    if "error" in data:
                        self.problem = data["error"]["code"]
                        return
                    choice = data["choices"][0]
                    self.thoughts += bool(choice["delta"].get("thinking"))
                    if choice["delta"]["content"]:
                        self.words.append((time.monotonic(), choice["delta"]["content"]))
                    self.finish = choice["finish_reason"] or self.finish
        except (OSError, ValueError) as error:
            self.problem = str(error)

    @property
    def answer(self):
        return "".join(text for _, text in self.words)

    @property
    def good(self):
        return self.finish is not None and self.problem is None

    def first(self):
        return self.words[0][0] - self.begun

    def written(self):
        """Tokens. Exact when the answer was cut at the limit, and about right otherwise."""
        return self.tokens if self.finish == "length" else max(2, len(self.answer) // 4)

    def speed(self):
        return (self.written() - 1) / max(self.words[-1][0] - self.words[0][0], 0.001)

    def pause(self, after=0):
        """The longest wait for the next word that ended after this moment."""
        times = [when for when, _ in self.words]
        waits = [b - a for a, b in zip(times, times[1:]) if b > after]
        return max(waits, default=0)


def busy(since):
    """How busy the cards were, in percent, and the most memory in MB."""
    with lock:
        shares = [s for c in cards.values() for when, s, _ in c["busy"] if when > since]
        memory = [m for c in cards.values() for *_, m in c["busy"]]
    return (round(statistics.mean(shares)) if shares else None), max(memory, default=None)


def ask_at_once(count, tokens, reads=0, places=0):
    start = time.monotonic()
    questions = [Question(n, tokens, reads) for n in range(count)]
    for question in questions:
        question.thread.join()
    took = time.monotonic() - start
    good = [q for q in questions if q.good and q.words]
    percent, memory = busy(start)
    result("speed", places=places, at_once=count, reads=reads, good=len(good),
           problems=sorted({str(q.problem) for q in questions if not q.good}),
           tokens_a_second_each=round(statistics.mean(q.speed() for q in good), 1) if good else None,
           tokens_a_second_total=round(sum(q.written() for q in good) / took, 1),
           first_word_s=[round(f(q.first() for q in good), 1) for f in (min, max)] if good else None,
           card_busy_percent=percent, card_memory_mb=memory,
           slowed=sorted(name for name, c in cards.items() if c["status"].get("slowed")))
    if not good:
        for name, card in cards.items():
            say("log of", name, card["log"][-700:].replace("\n", " | "))
    return questions


def running_paths():
    """The members that work on each running answer now, by what the first parts have told."""
    paths = {}
    with lock:
        events = [e for c in cards.values() for e in c["events"]]
    for event in sorted(events, key=lambda e: e["time"]):
        key = (event["at"], event.get("question"))
        if event["event"] == "path":
            paths[key] = [int(member, 16) for member in event["path"]]
        elif event["event"] == "replaced" and key in paths:
            paths[key][event["part"]] = int(event["member"], 16)
        elif event["event"] == "ended":
            paths.pop(key, None)
    return paths


def lose_a_card(part, count):
    """A card with this part vanishes while it works on answers, at about 1,500 tokens."""
    before = [Question(n, 300, reads=1300) for n in range(count)]
    for question in before:
        question.thread.join()
    questions = [Question(n, 300, reads=1300) for n in range(count)]

    def writing():
        return all(len(q.answer) > 400 or q.problem for q in questions)
    wait(writing, "the answers to begin", 240)
    members = {int(c["member"], 16): name for name, c in cards.items()}
    work = [members.get(path[part]) for path in running_paths().values()]
    work = [name for name in work if name]
    with_part = [name for name in cards if part_of(name) == part]
    victim = max(with_part, key=work.count)
    order([victim], "kill")
    wait(lambda: carried_out([victim]), "the card to vanish", 30)
    gone = time.monotonic()
    for question in questions:
        question.thread.join()
    result("a card leaves", part=part + 1, worked_on=work.count(victim),
           good=sum(q.good for q in questions), of=count,
           problems=sorted({str(q.problem) for q in questions if not q.good}),
           longest_pause_s=round(max(q.pause(gone - 3) for q in questions), 1),
           usual_longest_pause_s=round(max(q.pause() for q in before), 1),
           same_text=sum(a.answer == b.answer for a, b in zip(before, questions)))
    order([victim], "start")
    wait_for_cards(10)


# ---- the test

def routes():
    """How the cards reach each other now: how many ways are direct, and how many not."""
    now = {}
    with lock:
        for name, card in cards.items():
            for event in card["events"]:
                if event["event"] == "route":
                    now[name, event["member"]] = event["route"]
    return collections.Counter(now.values())


def next_model(old, new):
    """All cards change to another description."""
    parts = {name: part_of(name) for name in cards}
    order(cards, "stop")
    wait(lambda: carried_out(cards), "the cards to stop", 60)
    with lock:
        for card in cards.values():
            card["events"].clear()
    if old != new:
        order(cards, "keep_files", old=model_name(old), new=model_name(new))
        start_server(new)
    # One card for each part first, and then the others. So everybody gets the same part again,
    # and needs no new download.
    copy = lambda name: sorted(n for n in cards if parts[n] == parts[name]).index(name)
    for name in sorted(cards, key=copy):
        order([name], "start")
        wait(lambda: carried_out([name]) and part_of(name) is not None, f"{name} to start again", 60)


def try_connections():
    """With and without an open port. The faster way stays."""
    global direct
    speeds = []
    for direct in (True, False):
        if not direct:
            next_model(TRY, TRY)
        wait_for_cards(10)
        time.sleep(10)
        ask_at_once(1, 20, places=TRY)
        questions = ask_at_once(1, 100, places=TRY) + ask_at_once(1, 100, places=TRY)
        speeds.append(min(q.speed() if q.words else 0 for q in questions))
        ways = routes()
        result("connections", open_port=direct, routes=ways, tokens_a_second=round(speeds[-1], 1))
        if set(ways) == {"direct"}:
            return
    direct = speeds[0] > speeds[1]


def test():
    first = SETTINGS[0]["places"]
    if TRY:
        try_connections()
        next_model(TRY, first)
    wait_for_cards(max(left() - 30, 5))
    result("connections", open_port=direct, routes=routes())
    ask_at_once(1, 20, places=first)    # the first one is always slow
    for count in (1, 1, first, 2 * first, 4 * first):
        ask_at_once(count, TOKENS, places=first)
    ask_at_once(1, 50, reads=CONTEXT, places=first)
    for part in (*range(1, PARTS), 0):
        lose_a_card(part, first)   # so many fit on the copy that is left
    for before, setting in zip(SETTINGS, SETTINGS[1:]):
        if left() < 20:
            say("no time for the next setting")
            return
        places = setting["places"]
        next_model(before["places"], places)
        wait_for_cards(15)
        for count in (1, 2 * places, 4 * places):
            ask_at_once(count, TOKENS, places=places)


def set_up():
    say("site:", SITE)
    start_web()
    end = time.monotonic() + 60
    while True:
        try:
            sql("SELECT 1")
            break
        except RuntimeError:
            if time.monotonic() > end:
                raise
            time.sleep(1)
    sql("DROP SCHEMA public CASCADE; CREATE SCHEMA public")    # the machine may have started again
    start_server(TRY or SETTINGS[0]["places"])
    make_member()
    helper = ThreadingHTTPServer(("127.0.0.1", HELPER), Helper)
    threading.Thread(target=helper.serve_forever, daemon=True).start()
    # The cards wait for this file, so it comes last, and all at once.
    (FILES / "new").write_bytes((PROGRAMS / "vorqify-agent").read_bytes())
    (FILES / "new").rename(FILES / "vorqify-agent")
    say("ready for the cards")


def main():
    good = False
    try:
        set_up()
        test()
        good = True
    except (RuntimeError, subprocess.CalledProcessError) as error:
        say("the test stopped:", error)
        log = FOLDER / "server.log"
        if log.exists():
            say("server log:", log.read_text()[-1500:].replace("\n", " | "))
    finally:
        if cards:
            order(cards, "goodbye")
            time.sleep(15)
        if server:
            server.terminate()
        subprocess.run(["nginx", "-c", FOLDER / "nginx.conf", "-s", "stop"], check=False)
        result("end", good=good, minutes=round((time.monotonic() - START) / 60))
    return 0 if good else 1


if __name__ == "__main__":
    sys.exit(main())
