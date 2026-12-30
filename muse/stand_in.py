"""Plays the user's Muse, for tests: `stand_in.py run` is fridae_muse.py with a Muse of its own in place of Meta's, which does the
real handshake and speaks the real frames. What it does depends on the message:
  "use NAME {json}"  calls that command of Fridae's and says what came of it
  "drop"             the connection ends in the middle of the answer, and goes on in the next one
  "slow"             starts to answer and never ends
  "unpair"           takes the pairing back
  anything else      an answer in two pieces, with the message's last line in it
"""
from __future__ import annotations

import asyncio
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import fridae_muse as line   # (puts the kit in reach)
from musegadget import config, link_client, muse_api, service
from musegadget.link_client import MessageDecoder, encode_message
from musegadget.noise import ApplicationResponse, BodyChunk, NoiseFrameDecoder, NoiseXXResponder, ServiceFrame, encode_noise_frames
from musegadget.noise.envelope import decode_service_frame, decode_service_request
from musegadget.noise.transport import encode_response_envelope


class Pipe:
    def __init__(self, inbox, outbox) -> None:
        self.inbox, self.outbox = inbox, outbox

    async def send(self, data) -> None:
        await self.outbox.put(data)

    async def recv(self):
        data = await self.inbox.get()
        if data is None:
            raise ConnectionError("closed")
        return data

    async def close(self) -> None:
        await self.outbox.put(None)


class Muse:
    """What outlives a connection."""

    def __init__(self) -> None:
        self.threads: dict[str, list] = {}   # what was said, and is still to be said, in each side chat
        self.subs: dict[str, list] = {}
        self.n = self.seq = 0
        self.log = open(os.environ["STAND_IN_LOG"], "a", encoding="utf-8") if os.environ.get("STAND_IN_LOG") else None

    def note(self, **m) -> None:
        if self.log:
            self.log.write(json.dumps(m) + "\n")
            self.log.flush()

    def event(self, thread: str, name: str, **payload) -> dict:
        self.seq += 1
        return {"type": "event", "event": name, "seq": self.seq, "payload": {"session_id": thread, **payload}}


class Vm:
    def __init__(self, muse: Muse, ws: Pipe) -> None:
        self.muse, self.ws = muse, ws
        self.frames, self.messages, self.control, self.subs, self.waits = NoiseFrameDecoder(), MessageDecoder(), 0, {}, {}
        self.tasks: set = set()

    async def send(self, frame) -> None:
        for chunk in encode_noise_frames(encode_response_envelope(frame)):
            await self.ws.send(self.seal.encrypt_with_ad(b"", chunk))

    async def reply(self, stream: int, status: int, body: bytes = b"", end: bool = True) -> None:
        await self.send(ServiceFrame.response(stream, ApplicationResponse(status=status, body=body, end_body=end)))

    async def tell(self, message: dict) -> None:
        await self.send(ServiceFrame.body_chunk(self.control, BodyChunk(data=encode_message(message))))

    async def emit(self, thread: str, name: str, **payload) -> None:
        raw = json.dumps(self.muse.event(thread, name, **payload)).encode() + b"\n"
        for stream in [s for s, t in self.subs.items() if t == thread]:
            await self.send(ServiceFrame.body_chunk(stream, BodyChunk(data=raw)))

    async def serve(self) -> None:
        r = NoiseXXResponder()
        r.initialize()
        await self.ws.send(r.read_message1_and_write_message2(await self.ws.recv()))
        r.read_message3(await self.ws.recv())
        self.seal, self.unseal = r.split()
        while True:
            whole = self.frames.decode(self.unseal.decrypt_with_ad(b"", await self.ws.recv()))
            if whole is None:
                continue
            f = decode_service_frame(decode_service_request(whole).payload)
            if f.kind == "request":
                await self.request(f.stream_id, f.value.path, f.value.body)
            elif f.kind == "body_chunk" and f.stream_id == self.control:
                for m in self.messages.feed(f.value.data):
                    await self.heard(m)
            elif f.stream_id in self.subs:
                self.subs.pop(f.stream_id)

    async def request(self, stream: int, path: str, body: bytes) -> None:
        if path == "/api/gadget/control":
            self.control = stream
            await self.reply(stream, 200, end=False)
        elif path == "/api/gadget/me":
            await self.reply(stream, 200, json.dumps({"ok": True, "result": {"api_version": 1, "muse_name": "Ember"}}).encode())
        elif path == "/chat/subscribe":
            thread = json.loads(body)["session_id"]
            if thread not in self.muse.threads:
                return await self.reply(stream, 404)
            self.subs[stream] = thread
            await self.reply(stream, 200, end=False)
            left, self.muse.threads[thread] = self.muse.threads[thread], []
            for text in left:
                await self.finish(thread, text)
        elif path == "/chat/stream":
            m = json.loads(body)
            self.muse.n += 1
            thread, n = m["session_id"], f"u{self.muse.n}"
            self.muse.threads.setdefault(thread, [])
            self.muse.note(said=m["message"], thread=thread)
            await self.reply(stream, 200, json.dumps({"message_id": n, "session_id": thread, "is_thread": True}).encode())
            t = asyncio.ensure_future(self.answer(thread, n, m["message"]))
            self.tasks.add(t)
            t.add_done_callback(self.tasks.discard)

    async def heard(self, m: dict) -> None:
        if m.get("method") == "link.register":
            self.muse.note(registered=m["params"], size=len(json.dumps(m)))
            await self.tell({"type": "res", "id": m["id"], "ok": True})
        elif m.get("method") == "link.result" and m["id"] in self.waits:
            self.waits.pop(m["id"]).set_result(m)

    async def finish(self, thread: str, text: str) -> None:
        self.muse.n += 1
        r = f"r{self.muse.n}"
        await self.emit(thread, "delta.message_start", message_id=r)
        for part in (text[: len(text) // 2], text[len(text) // 2:]):
            await self.emit(thread, "delta.text_append", message_id=r, parent_message_id=r, text=part)
        await self.emit(thread, "delta.message_done", message_id=r, display_text=text)
        await self.emit(thread, "task.status", status="completed")
        await self.emit(thread, "agent.status", activity_code="idle")

    async def answer(self, thread: str, n: str, text: str) -> None:
        for _ in range(100):   # (a new side chat is listened to once its first message made it)
            if thread in self.subs.values():
                break
            await asyncio.sleep(0.02)
        ask = text.split("\n\n[From Fridae, not the user.")[0].strip().splitlines()[-1]
        await self.emit(thread, "message.user", message_id=n, role="user", text=text)
        await self.emit(thread, "agent.status", activity_code="thinking", activity_text="Thinking it over")
        if ask.startswith("use "):
            _, name, args = ask.split(" ", 2)
            done = self.waits[f"i{n}"] = asyncio.get_running_loop().create_future()
            await self.tell({"method": "link.invoke", "id": f"i{n}", "command": name, "params": json.loads(args)})
            m = await done
            await self.finish(thread, "It says: " + json.dumps(m.get("payload") if m["ok"] else m["error"]))
        elif ask == "drop":
            self.muse.threads[thread].append("Here again.")
            await self.ws.close()
        elif ask == "slow":
            await self.emit(thread, "delta.message_start", message_id=f"r{n}")
        elif ask == "unpair":
            await self.tell({"type": "evt", "event": "link.unpaired"})
        else:
            await self.finish(thread, f"You said: {ask}")


def main() -> int:
    muse = Muse()

    async def connect(url, headers):
        there, here = asyncio.Queue(), asyncio.Queue()
        vm = Vm(muse, Pipe(here, there))
        t = asyncio.ensure_future(vm.serve())
        t.add_done_callback(lambda t: t.cancelled() or t.exception())
        return Pipe(there, here)
    init = link_client.LinkSession.__init__
    link_client.LinkSession.__init__ = lambda self, **o: init(self, **{**o, "connect": connect})
    muse_api.fetch_vms_with_status = lambda *a, **k: ([{"vm_url": "wss://vm1.example/", "vm_auth_token": "t", "vm_name": "", "vm_id": "vm1", "is_default": True}], 200)
    service.HEALTHY_RECONNECT_S = service.BACKOFF_BASE_S = 0.05
    service.tls.client_context = lambda: None
    line.AFTER_TOOL_S = 0.2
    if sys.argv[1:] == ["pair"]:
        class Radio(line.Radio):
            """A phone that is done at once."""
            async def open(self):
                pass

            async def run(self, over):
                line.say("phone")
                line.say("paired", record={"access_token": "a", "refresh_token": "r", "token_type": "device", "node_id": "gadget-000001", "access_token_saved_at": 4102444800})
        pair = line.pair
        line.pair = lambda s, q: pair(s, q, Radio)
    return line.main()


if __name__ == "__main__":
    sys.exit(main())
