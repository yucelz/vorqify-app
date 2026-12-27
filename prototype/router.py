"""Prototype path router. It sits between the parts of a split model.

Each part of the model is held by several copies. For every question the router
picks one copy of each part, and keeps what was sent to it. When a copy
disappears, the router sends the saved data to another copy of that part only,
drops the output that was already delivered, and the answer goes on.

This is a throwaway prototype for experiments on one computer. It runs as one
central program, keeps all saved data in memory and has no security. The real
router will be written in Rust and will run on the members' computers.

How the pieces connect (part 0 is the "first part", which talks to the user):

    copy o of part s-1  --> hop port (s, o)  --> router --> any copy of part s
    last part           --> return port      --> router --> first part of the question

The router does not understand the engine's messages. It relies on four facts
about the stage connections of Skippy 0.80.0 and 0.80.18:

    - a server sends a 4-byte ready word when a connection opens;
    - every message starts with a header of at least 80 bytes;
    - the header holds the message kind (int32) at byte 0, and the question id
      and session id (two uint64) at byte 64;
    - message kind 3 means "stop", and ends the question.
"""
import argparse
import asyncio
import json
import random
import struct
import time
from dataclasses import dataclass

READY_BYTES = 4
HEADER_BYTES = 80
IDS_OFFSET = 64
KIND_STOP = 3
READ_SIZE = 1 << 18
CONNECTION_ERRORS = (OSError, asyncio.TimeoutError, asyncio.IncompleteReadError)


@dataclass
class Config:
    parts: int
    copies: int
    delay: float = 0.0          # simulated delay for each trip, seconds
    mbps: float = 0.0           # simulated upload speed, 0 = no limit
    probe_every: float = 0.5    # how often each copy is checked, seconds
    probe_timeout: float = 1.0  # no ready word after this long = frozen
    probe_after: float = 15.0   # wait for the engines to load before checking
    reattach_timeout: float = 60.0
    host: str = "127.0.0.1"
    copy_base: int = 10000
    hop_base: int = 11000
    return_port: int = 9500
    control_port: int = 9300
    events_file: str | None = None

    def copy_port(self, part, copy):
        """Where the engine holding this copy listens."""
        return self.copy_base + part * 10 + copy

    def hop_port(self, part, owner):
        """Where copy `owner` of the previous part connects to reach `part`."""
        return self.hop_base + part * 10 + owner


class Link:
    """Writes in order to one connection, with simulated delay and speed."""

    def __init__(self, writer, cfg):
        self.writer = writer
        self.cfg = cfg
        self.queue = asyncio.Queue()
        self.free_at = 0.0
        self.closed = False
        self.task = asyncio.create_task(self._run())

    def push(self, data):
        if self.closed or not data:
            return
        sending = len(data) * 8 / (self.cfg.mbps * 1e6) if self.cfg.mbps else 0
        self.free_at = max(self.free_at, time.monotonic()) + sending
        self.queue.put_nowait((self.free_at + self.cfg.delay, bytes(data)))

    async def _run(self):
        try:
            while True:
                due, data = await self.queue.get()
                wait = due - time.monotonic()
                if wait > 0:
                    await asyncio.sleep(wait)
                if data is None:
                    break
                self.writer.write(data)
                await self.writer.drain()
        except OSError:
            pass
        self.writer.close()

    def close(self, now=False):
        """Close after everything queued was sent, or at once."""
        if self.closed:
            return
        self.closed = True
        if now:
            self.task.cancel()
            self.writer.close()
        else:
            due = max(self.free_at, time.monotonic()) + self.cfg.delay
            self.queue.put_nowait((due, None))


class Incoming:
    """One connection from a copy of the previous part."""

    def __init__(self, writer, cfg):
        self.link = Link(writer, cfg)
        self.request = None
        self.header = bytearray()
        self.repeated = 0     # bytes of a replay still to be dropped
        self.position = 0     # where the replay is in the saved data
        self.different = 0    # replayed bytes that differ from the saved ones


class PartRequest:
    """One question at one part: its chosen copy, and the data to replay."""

    def __init__(self, router, ids, part, incoming):
        self.router = router
        self.ids = ids
        self.part = part
        self.incoming = incoming
        self.sent = bytearray()       # everything sent to this part
        self.received = bytearray()   # everything it answered
        self.copy = None
        self.backend = None
        self.reader = None
        self.ended = False
        self.task = asyncio.create_task(self._connect(replay=False))

    @property
    def question(self):
        return self.ids[0]

    def fail_over(self):
        self.copy = None
        if self.backend:
            self.backend.close(now=True)
            self.backend = None
        self.task.cancel()
        if self.reader:
            self.reader.cancel()
        self.task = asyncio.create_task(self._connect(replay=True))

    def drop(self):
        self.ended = True
        self.router.requests.pop((self.question, self.part), None)
        self.task.cancel()
        if self.backend:
            self.backend.close()

    async def _connect(self, replay):
        router, cfg = self.router, self.router.cfg
        started = time.time()
        while True:
            copy = router.pick_copy(self.part)
            if copy is None:   # all copies are gone, wait for one to return
                await asyncio.sleep(0.1)
                continue
            self.copy = copy
            try:
                if replay:     # a new connection costs two round trips
                    await asyncio.sleep(4 * cfg.delay)
                reader, writer, _ = await router.dial(cfg.copy_port(self.part, copy))
                break
            except CONNECTION_ERRORS:
                self.copy = None
                router.mark_down(self.part, copy, "refused")
        self.backend = Link(writer, cfg)
        self.backend.push(self.sent)
        self.reader = asyncio.create_task(
            self._read(reader, len(self.received), copy, started if replay else None))
        router.log("replay" if replay else "path", question=self.question, part=self.part,
                   copy=copy, bytes=len(self.sent), waited=round(time.time() - started, 3))

    async def _read(self, reader, repeated, copy, replay_started):
        router = self.router
        try:
            while data := await reader.read(READ_SIZE):
                if repeated:   # output we already delivered before the failure
                    cut = min(repeated, len(data))
                    repeated -= cut
                    data = data[cut:]
                    if not data:
                        continue
                if replay_started:
                    router.log("caught_up", question=self.question, part=self.part, copy=copy,
                               took=round(time.time() - replay_started, 3))
                    replay_started = None
                self.received += data
                if self.incoming:
                    self.incoming.link.push(data)
        except OSError:
            pass
        if self.ended or self.copy != copy:
            return
        if self.question in router.abandoned:   # the engine is only tidying up
            self.drop()
            return
        self.reader = None
        router.mark_down(self.part, copy, "closed")
        if self.copy == copy and not self.ended:   # it was already marked down
            self.fail_over()


class Router:
    def __init__(self, cfg):
        self.cfg = cfg
        self.ready = None
        self.alive = {(p, c): True for p in range(cfg.parts) for c in range(cfg.copies)}
        self.requests = {}      # (question, part) -> PartRequest
        self.returns = {}       # question -> its open return connection
        self.first_copy = {}    # question -> copy of the first part it uses
        self.abandoned = set()  # questions whose first part left before the end
        self.tasks = []
        self.servers = []
        self.events = open(cfg.events_file, "a", buffering=1) if cfg.events_file else None

    # ---- shared helpers

    def log(self, event, **details):
        if self.events:
            self.events.write(json.dumps(dict(time=time.time(), event=event, **details)) + "\n")

    async def dial(self, port):
        """Connect and wait for the ready word. A frozen copy never sends it."""
        limit = self.cfg.probe_timeout
        reader, writer = await asyncio.wait_for(
            asyncio.open_connection(self.cfg.host, port), limit)
        try:
            ready = await asyncio.wait_for(reader.readexactly(READY_BYTES), limit)
        except BaseException:
            writer.close()
            raise
        return reader, writer, ready

    def pick_copy(self, part):
        """The working copy with the fewest questions, or None."""
        load = {c: 0 for c in range(self.cfg.copies) if self.alive[part, c]}
        for request in self.requests.values():
            if request.part == part and not request.ended and request.copy in load:
                load[request.copy] += 1
        if not load:
            return None
        least = min(load.values())
        return random.choice([c for c, n in load.items() if n == least])

    def mark_down(self, part, copy, why):
        if not self.alive[part, copy]:
            return
        self.alive[part, copy] = False
        self.log("copy_down", part=part, copy=copy, why=why)
        for request in list(self.requests.values()):
            if (request.part, request.copy) == (part, copy) and not request.ended:
                request.fail_over()

    # ---- from one part to the next

    def _hop_handler(self, part, owner):
        async def handle(reader, writer):
            incoming = Incoming(writer, self.cfg)
            writer.write(self.ready)
            try:
                while data := await reader.read(READ_SIZE):
                    self._feed(incoming, part, owner, data)
            except OSError:
                pass
            request = incoming.request
            if request and request.incoming is incoming:
                await self._sender_left(request)
            incoming.link.close(now=True)
        return handle

    async def _sender_left(self, request):
        """The previous part closed. Its replacement may take the question over."""
        if request.ended or request.part == 1:   # nobody can replay for the first part
            if not request.ended:
                self.abandoned.add(request.question)
            request.drop()
            return
        request.incoming = None
        deadline = time.monotonic() + self.cfg.reattach_timeout
        previous = (request.question, request.part - 1)
        await asyncio.sleep(0.3)
        while (request.incoming is None and previous in self.requests
               and time.monotonic() < deadline):
            await asyncio.sleep(0.2)
        if request.incoming is None:
            request.drop()

    def _feed(self, incoming, part, owner, data):
        if incoming.request and incoming.request.ended:   # connections are reused
            incoming.request.drop()
            incoming.request = None
        if incoming.request is None:
            incoming.header += data
            if len(incoming.header) < HEADER_BYTES:
                return
            data = bytes(incoming.header)
            incoming.header.clear()
            incoming.request = self._attach(incoming, part, owner, data)
        request = incoming.request
        if request.incoming is not incoming:   # a replaced copy woke up again
            return
        if incoming.repeated:
            data = self._drop_repeated(incoming, request, data)
            if not data:
                return
        search_from = max(0, len(request.sent) - HEADER_BYTES + 1)
        request.sent += data
        if request.backend:
            request.backend.push(data)
        self._check_stop(request, search_from)

    def _attach(self, incoming, part, owner, header):
        """Start a question at this part, or continue one after a replacement."""
        ids = struct.unpack_from("<QQ", header, IDS_OFFSET)
        if part == 1:
            self.first_copy[ids[0]] = owner
        request = self.requests.get((ids[0], part))
        if request is None or request.ended:
            request = self.requests[ids[0], part] = PartRequest(self, ids, part, incoming)
            return request
        old, request.incoming = request.incoming, incoming
        incoming.repeated = len(request.sent)
        incoming.position = incoming.different = 0
        if old:
            old.link.close(now=True)
        incoming.link.push(request.received)
        self.log("reattach", question=ids[0], part=part, repeated=incoming.repeated)
        return request

    def _drop_repeated(self, incoming, request, data):
        cut = min(incoming.repeated, len(data))
        saved = request.sent[incoming.position:incoming.position + cut]
        if saved != data[:cut]:
            incoming.different += sum(a != b for a, b in zip(saved, data))
        incoming.position += cut
        incoming.repeated -= cut
        if not incoming.repeated:
            self.log("replay_dropped", question=request.question, part=request.part,
                     bytes=incoming.position, different=incoming.different)
        return data[cut:]

    def _check_stop(self, request, position):
        ids = struct.pack("<QQ", *request.ids)
        stop = struct.pack("<i", KIND_STOP)
        while (position := request.sent.find(ids, position)) >= 0:
            start = position - IDS_OFFSET
            if start >= 0 and request.sent[start:start + 4] == stop:
                request.ended = True
                self.log("stop", question=request.question, part=request.part)
                return
            position += 1

    # ---- from the last part back to the first

    async def _return_handler(self, reader, writer):
        writer.write(self.ready)
        try:
            header = await reader.readexactly(HEADER_BYTES)
        except CONNECTION_ERRORS:
            writer.close()
            return
        question = struct.unpack_from("<Q", header, IDS_OFFSET)[0]
        lane = self.returns.get(question)
        repeated = 0
        if lane is None:
            port = self.cfg.copy_port(0, self.first_copy.get(question, 0))
            try:
                first_reader, first_writer, _ = await self.dial(port)
            except CONNECTION_ERRORS as error:
                self.log("return_failed", question=question, error=repr(error))
                writer.close()
                return
            first_writer.write(header)
            lane = dict(link=Link(first_writer, self.cfg), delivered=0, writer=writer)
            self.returns[question] = lane
            asyncio.create_task(self._watch_first(question, lane, first_reader))
        else:   # the last part was replaced
            old, lane["writer"] = lane["writer"], writer
            old.close()
            repeated = lane["delivered"]
            self.log("return_reattach", question=question, repeated=repeated)
        try:
            while data := await reader.read(READ_SIZE):
                if lane["writer"] is not writer:
                    break
                cut = min(repeated, len(data))
                repeated -= cut
                data = data[cut:]
                lane["delivered"] += len(data)
                lane["link"].push(data)
        except OSError:
            pass
        writer.close()

    async def _watch_first(self, question, lane, reader):
        try:
            while await reader.read(READ_SIZE):
                pass
        except OSError:
            pass
        self.returns.pop(question, None)
        self.first_copy.pop(question, None)
        lane["writer"].close()
        lane["link"].close(now=True)

    # ---- health checks and control

    async def _probe(self, part, copy):
        await asyncio.sleep(self.cfg.probe_after)
        while True:
            await asyncio.sleep(self.cfg.probe_every)
            try:
                _, writer, _ = await self.dial(self.cfg.copy_port(part, copy))
                writer.close()
                if not self.alive[part, copy]:
                    self.alive[part, copy] = True
                    self.log("copy_up", part=part, copy=copy)
            except asyncio.TimeoutError:
                self.mark_down(part, copy, "no_answer")
            except CONNECTION_ERRORS:
                self.mark_down(part, copy, "refused")

    def state(self):
        """The path of every running question, and the copies that are down."""
        paths = {}
        for (question, part), request in self.requests.items():
            if not request.ended:
                path = paths.setdefault(str(question), {"0": self.first_copy.get(question)})
                path[str(part)] = request.copy
        return dict(paths=paths, down=[list(k) for k, up in self.alive.items() if not up])

    async def _control_handler(self, reader, writer):
        writer.write(json.dumps(self.state()).encode())
        await writer.drain()
        writer.close()

    async def start(self):
        """Learn the ready word from the last part, then open all ports."""
        for _ in range(200):
            try:
                _, writer, self.ready = await self.dial(
                    self.cfg.copy_port(self.cfg.parts - 1, 0))
                writer.close()
                break
            except CONNECTION_ERRORS:
                await asyncio.sleep(0.2)
        else:
            raise RuntimeError("the last part did not start")
        host = self.cfg.host
        for part in range(1, self.cfg.parts):
            for owner in range(self.cfg.copies):
                self.servers.append(await asyncio.start_server(
                    self._hop_handler(part, owner), host, self.cfg.hop_port(part, owner),
                    backlog=256))
        self.servers.append(await asyncio.start_server(
            self._return_handler, host, self.cfg.return_port))
        self.servers.append(await asyncio.start_server(
            self._control_handler, host, self.cfg.control_port))
        self.tasks = [asyncio.create_task(self._probe(p, c)) for p, c in self.alive]


async def main():
    parser = argparse.ArgumentParser(description="Prototype path router")
    parser.add_argument("--parts", type=int, required=True)
    parser.add_argument("--copies", type=int, required=True)
    parser.add_argument("--delay-ms", type=float, default=30)
    parser.add_argument("--mbps", type=float, default=0, help="0 = no limit")
    parser.add_argument("--events", help="write one JSON line per event to this file")
    args = parser.parse_args()
    router = Router(Config(args.parts, args.copies, args.delay_ms / 1000, args.mbps,
                           events_file=args.events))
    await router.start()
    await asyncio.Event().wait()


if __name__ == "__main__":
    asyncio.run(main())
