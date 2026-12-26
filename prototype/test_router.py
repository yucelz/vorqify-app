"""Tests for the router with a stand-in engine. Run: python3 test_router.py

The stand-in follows the same connection rules as Skippy, but does simple sums
instead of running a model. Like a real model part, its output depends on
everything it was sent before, so a wrong or incomplete replay changes the answer.
"""
import asyncio
import hashlib
import socket
import struct
import unittest

from router import Config, Router

READY = b"RDY!"
KIND_DATA = 1
KIND_STOP = 3
PAYLOAD = 300   # larger than a header, so messages also arrive in pieces


def message(kind, question, payload=b""):
    head = struct.pack("<iI", kind, len(payload)).ljust(64, b"\0")
    return head + struct.pack("<QQ", question, 7) + payload


def step(state, payload):
    state = hashlib.sha256(state + payload).digest()
    return state, (state * 10)[:PAYLOAD]


def first_payload(question, i):
    return (b"%d:%d " % (question, i)).ljust(PAYLOAD, b".")


def expected(question, count, parts):
    """The right answer, worked out without any network."""
    states, acks, results = [b""] * parts, b"", []
    for i in range(count):
        payload = first_payload(question, i)
        for part in range(1, parts):
            states[part], payload = step(states[part], payload)
            if part == 1:
                acks += states[1][:4]
        results.append(payload[:8])
    return results, acks


async def read_message(reader):
    head = await reader.readexactly(80)
    kind, size = struct.unpack_from("<iI", head)
    return kind, struct.unpack_from("<Q", head, 64)[0], await reader.readexactly(size)


class FakeCopy:
    """One copy of one part."""

    def __init__(self, cfg, part, copy):
        self.cfg, self.part, self.copy = cfg, part, copy
        self.running = asyncio.Event()
        self.running.set()
        self.tasks, self.writers = set(), set()

    async def start(self):
        self.server = await asyncio.start_server(
            self.accept, self.cfg.host, self.cfg.copy_port(self.part, self.copy))

    def kill(self):
        self.server.close()
        for writer in self.writers:
            writer.transport.abort()
        for task in self.tasks:
            task.cancel()
        self.tasks, self.writers = set(), set()

    async def accept(self, reader, writer):
        self.tasks.add(asyncio.current_task())
        self.writers.add(writer)
        await self.running.wait()
        writer.write(READY)
        try:
            await self.serve(reader, writer)
        except (OSError, asyncio.IncompleteReadError):
            pass
        writer.close()

    async def connect(self, port):
        reader, writer = await asyncio.open_connection(self.cfg.host, port)
        self.writers.add(writer)
        assert await reader.readexactly(4) == READY
        return reader, writer

    async def close_with(self, reader, writer):
        """Like the engine, close a question's connection when its return closes."""
        try:
            await reader.read()
        except OSError:
            pass
        writer.close()

    async def serve(self, reader, writer):
        last = self.part == self.cfg.parts - 1
        out, state = None, b""
        try:
            while True:
                kind, question, payload = await read_message(reader)
                await self.running.wait()
                if out is None:
                    port = (self.cfg.return_port if last
                            else self.cfg.hop_port(self.part + 1, self.copy))
                    back, out = await self.connect(port)
                    if last:
                        self.tasks.add(asyncio.create_task(self.close_with(back, writer)))
                        out.write(message(KIND_DATA, question))
                if kind == KIND_STOP:
                    if not last:
                        out.write(message(KIND_STOP, question))
                    continue
                state, payload = step(state, payload)
                writer.write(state[:4])
                out.write(payload[:8] if last else message(KIND_DATA, question, payload))
        finally:
            if out:
                out.close()


class FakeFirst(FakeCopy):
    """The first part: sends the question and collects the answer."""

    def __init__(self, cfg, copy):
        super().__init__(cfg, 0, copy)
        self.answers = {}

    async def serve(self, reader, writer):
        head = await reader.readexactly(80)
        queue = self.answers[struct.unpack_from("<Q", head, 64)[0]]
        while True:
            queue.put_nowait(await reader.readexactly(8))

    async def ask(self, question, count, progress=None):
        queue = self.answers[question] = asyncio.Queue()
        reader, writer = await asyncio.open_connection(
            self.cfg.host, self.cfg.hop_port(1, self.copy))
        self.writers.add(writer)
        assert await reader.readexactly(4) == READY
        results = []
        for i in range(count):
            writer.write(message(KIND_DATA, question, first_payload(question, i)))
            results.append(await queue.get())
            if progress:
                progress(i)
            await asyncio.sleep(0.01)
        acks = await reader.readexactly(4 * count)
        writer.write(message(KIND_STOP, question))
        await asyncio.sleep(0.1)
        writer.close()
        return results, acks


def free_base(size):
    """The start of a run of free ports."""
    for base in range(20000, 32000, size):
        try:
            for port in range(base, base + size):
                with socket.socket() as s:
                    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
                    s.bind(("127.0.0.1", port))
            return base
        except OSError:
            continue
    raise RuntimeError("no free ports")


class RouterTest(unittest.IsolatedAsyncioTestCase):
    PARTS, COPIES, WORDS = 5, 3, 40

    async def asyncSetUp(self):
        asyncio.get_running_loop().set_debug(False)   # unittest turns it on
        base = free_base(202)
        self.cfg = Config(self.PARTS, self.COPIES, delay=0.001, probe_every=0.05,
                          probe_timeout=0.25, probe_after=0, copy_base=base,
                          hop_base=base + 100, return_port=base + 200,
                          control_port=base + 201)
        self.copies = {}
        for copy in range(self.COPIES):
            self.copies[0, copy] = FakeFirst(self.cfg, copy)
            for part in range(1, self.PARTS):
                self.copies[part, copy] = FakeCopy(self.cfg, part, copy)
        for fake in self.copies.values():
            await fake.start()
        self.router = Router(self.cfg)
        await self.router.start()

    async def asyncTearDown(self):
        for task in self.router.tasks:
            task.cancel()
        for server in self.router.servers:
            server.close()
        for fake in self.copies.values():
            fake.kill()

    def on_path(self, question, part):
        return self.copies[part, self.router.requests[question, part].copy]

    async def check(self, action=None, questions=1):
        """Ask, run `action` in the middle of the answers, and compare them."""
        half = asyncio.Event()

        def progress(i):
            if i == self.WORDS // 2:
                half.set()

        asked = [asyncio.create_task(self.copies[0, q % self.COPIES].ask(
            q + 1, self.WORDS, progress if q == 0 else None)) for q in range(questions)]
        await half.wait()
        if action:
            await action()
        answers = await asyncio.wait_for(asyncio.gather(*asked), 20)
        for q, answer in enumerate(answers):
            self.assertEqual(answer, expected(q + 1, self.WORDS, self.PARTS))

    async def test_no_failure(self):
        await self.check()

    async def test_questions_spread_over_copies(self):
        async def look():
            for part in range(1, self.PARTS):
                used = [r.copy for r in self.router.requests.values() if r.part == part]
                self.assertEqual(sorted(used), [0, 0, 1, 1, 2, 2])
        await self.check(look, questions=6)

    async def test_any_part_killed(self):
        for part in range(1, self.PARTS):
            with self.subTest(part=part):
                async def kill():
                    self.on_path(1, part).kill()
                await self.check(kill)
                await self.asyncTearDown()
                await self.asyncSetUp()

    async def test_only_lost_copy_is_replaced(self):
        async def kill():
            before = {k: r.copy for k, r in self.router.requests.items()}
            lost = self.on_path(1, 2)
            lost.kill()
            await asyncio.sleep(0.2)
            for key, request in self.router.requests.items():
                if key[1] == 2 and before[key] == lost.copy:
                    self.assertNotEqual(request.copy, lost.copy)
                else:
                    self.assertEqual(request.copy, before[key])
        await self.check(kill, questions=6)

    async def test_frozen_copy_and_its_late_output(self):
        async def freeze():
            frozen = self.on_path(1, 3)
            frozen.running.clear()
            await asyncio.sleep(0.5)
            self.assertIn([3, frozen.copy], self.router.state()["down"])
            frozen.running.set()   # whatever it still sends must be ignored
            await asyncio.sleep(0.2)
            self.assertNotIn([3, frozen.copy], self.router.state()["down"])
        await self.check(freeze)

    async def test_two_neighbours_killed_together(self):
        async def kill():
            for fake in (self.on_path(1, 2), self.on_path(1, 3)):
                fake.kill()
        await self.check(kill)

    async def test_three_killed_in_a_row(self):
        async def kill():
            for part in (1, 2, 3):
                self.on_path(1, part).kill()
                await asyncio.sleep(0.1)
        await self.check(kill)

    async def all_copies_gone(self, part):
        async def kill():
            for copy in range(self.COPIES):
                self.copies[part, copy].kill()
            await asyncio.sleep(1)
            await self.copies[part, 1].start()
        await self.check(kill)

    async def test_all_copies_of_last_part_gone_for_a_while(self):
        await self.all_copies_gone(self.PARTS - 1)

    async def test_all_copies_of_middle_part_gone_for_a_while(self):
        await self.all_copies_gone(2)

    async def test_first_part_lost(self):
        """The question ends, and no healthy copy is blamed for it."""
        first = self.copies[0, 0]
        asked = asyncio.create_task(first.ask(1, self.WORDS))
        await asyncio.sleep(0.3)
        self.assertTrue(self.router.requests)
        asked.cancel()
        first.kill()
        await asyncio.sleep(1.5)
        self.assertEqual(self.router.requests, {})
        self.assertEqual(self.router.state()["down"], [[0, 0]])

    async def test_everything_is_cleaned_up(self):
        await self.check(questions=3)
        await asyncio.sleep(1)
        self.assertEqual(self.router.requests, {})
        self.assertEqual(self.router.state()["paths"], {})


if __name__ == "__main__":
    unittest.main(warnings="ignore")
