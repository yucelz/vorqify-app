"""A stand-in for the part of vorqify-server that knows the members' computers.

In the tests, the user talks only to this server. For the VS Code extension, the real
vorqify-server stands in front: it checks who asks and counts the questions. This one
gives each question to a computer that holds the first part. When that computer leaves
in the middle of an answer, it gives the question and the answer so far to another one,
and the user only sees a pause. The wording can change after that point.

It answers like the OpenAI API, always with a stream:

    POST /v1/completions        a text to continue, for the tests
    POST /v1/chat/completions   messages, from vorqify-server
    GET  /v1/models             the model's name and how much it can read at once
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


class Refused(Exception):
    """There will be no answer. The code tells vorqify-server why."""

    def __init__(self, code, message):
        super().__init__(message)
        self.code = code


class UserLeft(Exception):
    """Nobody waits for the answer any more."""


def chat_prompt(messages):
    """Messages in the format that the Qwen and SmolLM models know, without thinking first."""
    def clean(text):   # a file must not be able to end its own message
        return text.replace("<|im_start|>", "<im_start>").replace("<|im_end|>", "<im_end>")
    turns = [f"<|im_start|>{m['role']}\n{clean(m['content'])}<|im_end|>\n" for m in messages]
    return "".join(turns) + "<|im_start|>assistant\n<think>\n\n</think>\n\n"


class Leader:
    """One computer that holds the first part."""

    def __init__(self, port, status_port):
        self.port, self.status_port = port, status_port
        self.works = False
        self.questions = set()   # open connections to its engine
        threading.Thread(target=self.check, daemon=True).start()

    def looks_good(self):
        try:
            with socket.create_connection(("127.0.0.1", self.status_port),
                                          timeout=SILENT_AFTER) as s:
                return bool(s.recv(1))
        except OSError:
            return False

    def check(self):
        while True:
            self.works = self.looks_good()
            if not self.works:
                for connection in list(self.questions):
                    try:   # wakes the thread that waits for the next word
                        connection.shutdown(socket.SHUT_RDWR)
                    except OSError:
                        pass
            time.sleep(CHECK_EVERY)


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path != "/v1/models":
            self.send_error(404)
            return
        works = self.server.choose({}) is not None
        body = json.dumps(dict(object="list", data=[self.server.model] if works else [])).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        if self.path not in ("/v1/completions", "/v1/chat/completions"):
            self.send_error(404)
            return
        # Only programs may ask. A browser names the page that asks, and would let any page do it.
        if self.headers["Origin"]:
            self.send_error(403)
            return
        question = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        question.update(model=self.server.model["id"], stream=True)
        self.chat = self.path == "/v1/chat/completions"
        if self.chat:
            question["prompt"] = chat_prompt(question.pop("messages"))
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        try:
            self.answer(question)
        except Refused as error:
            self.say(json.dumps(dict(error=dict(code=error.code, message=str(error)))))
        except UserLeft:
            pass

    def answer(self, question):
        wanted, words, text = question["max_tokens"], 0, ""
        tried, moved = {}, time.monotonic()
        while words < wanted:
            if time.monotonic() - moved > GIVE_UP_AFTER:
                raise Refused("model_offline", "No computer can answer now.")
            leader = self.server.choose(tried)
            if leader is None:
                time.sleep(0.1)
                continue
            try:
                for piece in self.ask(leader, dict(
                        question, prompt=question["prompt"] + text, max_tokens=wanted - words)):
                    self.say(json.dumps(self.as_chat(piece) if self.chat else piece))
                    if piece.get("choices") and piece["choices"][0].get("text"):
                        text += piece["choices"][0]["text"]
                        words += 1
                        moved = time.monotonic()
                break
            except GONE:
                tried[leader] = time.monotonic()
                self.server.moves += 1
        self.say("[DONE]")

    @staticmethod
    def as_chat(piece):
        return dict(object="chat.completion.chunk", choices=[
            dict(index=0, delta=dict(content=choice.get("text") or ""),
                 finish_reason=choice.get("finish_reason"))
            for choice in piece.get("choices", [])])

    def say(self, data):
        try:
            self.wfile.write(f"data: {data}\n\n".encode())
            self.wfile.flush()
        except OSError:
            raise UserLeft from None

    def ask(self, leader, question):
        connection = http.client.HTTPConnection("127.0.0.1", leader.port, timeout=60)
        connection.connect()
        stream = connection.sock
        leader.questions.add(stream)
        try:
            connection.request("POST", "/v1/completions", json.dumps(question),
                               {"Content-Type": "application/json"})
            answer = connection.getresponse()
            if answer.status in (400, 413, 422):
                raise Refused("question_refused",
                              f"The model refused this question: {answer.read()[:300]}")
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

    def __init__(self, port, leaders, model=None, address="127.0.0.1"):
        """`leaders` are (port, status port) of each first part, or a Leader. `model` is shown
        to users."""
        super().__init__((address, port), Handler)
        self.leaders = [at if isinstance(at, Leader) else Leader(*at) for at in leaders]
        self.model = model or dict(id="test-model")
        self.moves = 0   # how often a question went to another computer
        threading.Thread(target=self.serve_forever, daemon=True).start()

    def choose(self, tried):
        """A working computer, first those that did not fail for this question."""
        working = [leader for leader in self.leaders if leader.works]
        working.sort(key=lambda leader: (tried.get(leader, 0), len(leader.questions)))
        return working[0] if working else None
