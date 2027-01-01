"""A stand-in for vorqify-server, for tests on one computer.

The user talks only to this server. It gives each question to a computer that
holds the first part. When that computer leaves in the middle of an answer, the
server gives the question and the answer so far to another one, and the user only
sees a pause. The wording can change after that point.

It answers POST /v1/completions with a stream, and nothing else.
"""
import http.client
import json
import socket
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

CHECK_EVERY = 0.5     # seconds
SILENT_AFTER = 1.0    # a computer that does not answer for this long is gone
GIVE_UP_AFTER = 60.0
GONE = (OSError, http.client.HTTPException, ValueError)


class Leader:
    """One computer that holds the first part."""

    def __init__(self, port, status_port):
        self.port, self.status_port = port, status_port
        self.works = False
        self.questions = set()   # open connections to its engine
        threading.Thread(target=self.check, daemon=True).start()

    def check(self):
        while True:
            try:
                with socket.create_connection(("127.0.0.1", self.status_port),
                                              timeout=SILENT_AFTER) as s:
                    self.works = bool(s.recv(1))
            except OSError:
                self.works = False
            if not self.works:
                for connection in list(self.questions):
                    try:   # wakes the thread that waits for the next word
                        connection.shutdown(socket.SHUT_RDWR)
                    except OSError:
                        pass
            time.sleep(CHECK_EVERY)


class Handler(BaseHTTPRequestHandler):
    def do_POST(self):
        question = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        wanted, words, text = question["max_tokens"], 0, ""
        tried, moved = {}, time.monotonic()
        while words < wanted:
            leader = self.server.choose(tried)
            if leader is None:
                if time.monotonic() - moved > GIVE_UP_AFTER:
                    self.say(json.dumps(dict(error="No computer can answer now.")))
                    return
                time.sleep(0.1)
                continue
            try:
                for piece in self.ask(leader, dict(
                        question, prompt=question["prompt"] + text, max_tokens=wanted - words)):
                    self.say(json.dumps(piece))
                    if piece.get("choices") and piece["choices"][0].get("text"):
                        text += piece["choices"][0]["text"]
                        words += 1
                        moved = time.monotonic()
                break
            except GONE:
                tried[leader] = time.monotonic()
                self.server.moves += 1
        self.say("[DONE]")

    def say(self, data):
        self.wfile.write(f"data: {data}\n\n".encode())
        self.wfile.flush()

    def ask(self, leader, question):
        connection = http.client.HTTPConnection("127.0.0.1", leader.port, timeout=60)
        connection.connect()
        stream = connection.sock
        leader.questions.add(stream)
        try:
            connection.request("POST", "/v1/completions", json.dumps(question),
                               {"Content-Type": "application/json"})
            answer = connection.getresponse()
            if answer.status != 200:
                raise ValueError(answer.read()[:200])
            for line in answer:
                if line.strip() == b"data: [DONE]":
                    return
                if line.startswith(b"data:"):
                    piece = json.loads(line[5:])
                    if piece.get("error"):
                        raise ValueError(piece["error"])
                    yield piece
            raise ValueError("the answer was cut off")
        finally:
            leader.questions.discard(stream)
            connection.close()

    def log_message(self, *_):
        pass


class StandInServer(ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, port, leaders):
        super().__init__(("127.0.0.1", port), Handler)
        self.leaders = [Leader(*ports) for ports in leaders]
        self.moves = 0   # how often a question went to another computer
        threading.Thread(target=self.serve_forever, daemon=True).start()

    def choose(self, tried):
        """A working computer, first those that did not fail for this question."""
        working = [leader for leader in self.leaders if leader.works]
        working.sort(key=lambda leader: (tried.get(leader, 0), len(leader.questions)))
        return working[0] if working else None
