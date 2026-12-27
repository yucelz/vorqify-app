"""Downloads every part of a model by itself, and checks that the engine gives the
same answers with these parts as with the whole model.

    python3 parts_test.py MODEL.gguf

Nothing leaves this computer: a small web server here sends the model, badly on
purpose. Needs VORQIFY_AGENT, and `cargo build --release --bins --examples`.
VORQIFY_PARTS and VORQIFY_COPIES work as for cluster.py.
"""
import json
import re
import subprocess
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import cluster
from failure_tests import Question, TOPICS

FOLDER = cluster.RUN / "parts"
WEB_PORT = 9210
CUT_AFTER = 30_000_000   # the web server closes every connection after this many bytes
TOKENS = 60


class Web(BaseHTTPRequestHandler):
    """Sends pieces of one file."""
    file = None
    sent = 0

    def do_GET(self):
        start, end = map(int, re.fullmatch(r"bytes=(\d+)-(\d+)", self.headers["Range"]).groups())
        size = Web.file.stat().st_size
        self.send_response(206)
        self.send_header("Content-Range", f"bytes {start}-{end}/{size}")
        self.send_header("Content-Length", str(end + 1 - start))
        self.end_headers()
        left = min(end + 1 - start, CUT_AFTER)
        with Web.file.open("rb") as file:
            file.seek(start)
            try:
                while left > 0:
                    data = file.read(min(left, 1 << 16))
                    self.wfile.write(data)
                    Web.sent += len(data)
                    left -= len(data)
            except OSError:
                pass   # the other side has stopped
        self.close_connection = True

    def log_message(self, *_):
        pass


def ask(topics):
    """Ask about these topics at the same time."""
    questions = [Question(topic, TOKENS) for topic in topics]
    for question in questions:
        question.finish()
        if question.errors or len(question.times) < TOKENS:
            sys.exit(f"A question failed: {question.errors}")
    return [question.text for question in questions]


def one_by_one():
    """The engine can choose other words when it answers several questions together."""
    return [ask([topic]) for topic in range(len(TOPICS))]


def describe(model):
    """Write the signed description, and return it with the public key."""
    key = FOLDER / "maker-key"
    maker = cluster.public_key(key)
    tool = Path(cluster.AGENT).parent / "examples" / "prepare_model"
    subprocess.run([tool, "--file", model, "--plan", cluster.PLAN, "--name", "test",
                    "--engine", "0.80.18", "--url", f"http://127.0.0.1:{WEB_PORT}/model.gguf",
                    "--key", key, "--out", FOLDER / "model.json"], check=True)
    return json.loads(json.loads((FOLDER / "model.json").read_text())["model"]), maker


def download(part, maker, stop_after=None):
    """Return the seconds it took, or None if it was stopped after this many bytes."""
    before, start = Web.sent, time.monotonic()
    command = [cluster.AGENT, "download", "--model", FOLDER / "model.json", "--maker", maker,
               "--part", str(part), "--to", FOLDER / f"part-{part}.gguf"]
    process = subprocess.Popen(command, stdout=subprocess.DEVNULL)
    while process.poll() is None:
        if stop_after and Web.sent - before > stop_after:
            process.kill()
            process.wait()
            return None
        time.sleep(0.002)
    if process.returncode:
        sys.exit(f"The download of part {part} failed")
    return time.monotonic() - start


def main(model):
    model = Path(model).resolve()
    FOLDER.mkdir(parents=True, exist_ok=True)
    for old in FOLDER.glob("part-*.gguf"):
        old.unlink()
    cluster.plan(model, quiet=True)
    cluster.up(delay_ms=0)
    expected = one_by_one()
    cluster.down()

    Web.file = model
    web = ThreadingHTTPServer(("127.0.0.1", WEB_PORT), Web)
    threading.Thread(target=web.serve_forever, daemon=True).start()
    description, maker = describe(model)
    for part, settings in enumerate(p["engine_settings"] for p in description["parts"]):
        size = sum(description["pieces"][i]["size"] for i in description["parts"][part]["pieces"])
        before = Web.sent
        stopped = download(part, maker, stop_after=size // 2) is None
        seconds = download(part, maker)
        path = FOLDER / f"part-{part}.gguf"
        print(f"part {part}: {size / 1e6:.1f} MB needed, {(Web.sent - before) / 1e6:.1f} MB sent, "
              f"{path.stat().st_blocks * 512 / 1e6:.1f} MB on the disk"
              f"{', continued after a stop' if stopped else ''}, {seconds:.1f} s")
        # From here on, the engine knows only what was downloaded.
        settings["model_path"] = settings["source_model_path"] = str(path)
        (cluster.PLAN / f"stage-{part}.json").write_text(json.dumps(settings))
    web.shutdown()

    cluster.up(delay_ms=0)
    same = one_by_one() == expected
    print("One at a time: the answers are", "the same" if same else "DIFFERENT")
    ask(range(len(TOPICS)))
    print(f"{len(TOPICS)} at the same time: all answers finished")
    return 0 if same else 1


if __name__ == "__main__":
    if len(sys.argv) != 2 or not cluster.AGENT:
        sys.exit(__doc__)
    try:
        code = main(sys.argv[1])
    finally:
        cluster.down()
    sys.exit(code)
