"""Fridae's line to the user's Muse (Meta's assistant), over Meta's own Muse Gadget SDK (kit/musegadget).

Fridae starts it and talks to it in lines of JSON, one object each way per line.

  run   keeps the connection to the user's Muse, asks it things in side chats, and passes on what Muse asks of Fridae.
        First line in: {"name", "guide", "commands"}, and {"record"} right after a pairing.
        In:  {"op": "ask", "id", "thread", "text"}  {"op": "cancel", "id"}  {"op": "result", "id", "ok", "payload"|"error"}
        Out: {"ev": "up", "muse"}  {"ev": "down", "why"}  {"ev": "unpaired"}
             {"ev": "doing", "id", "text"}  {"ev": "more", "id", "msg", "text"}  {"ev": "said", "id", "msg", "text"}
             {"ev": "done", "id", "text", "partial"}  {"ev": "failed", "id", "why"}  {"ev": "tool", "id", "name", "args"}
  pair  opens Bluetooth for the Muse app on the user's phone, and hands what it gave to Fridae.
        First line in: {"mac", "token"}.  Out: {"ev": "open", "name", "seconds"}  {"ev": "phone"}  {"ev": "paired", "record"}
        {"ev": "failed", "why"}

Muse gets Fridae's own tools and nothing else: no shell and no files (kit/musegadget/executor.py).
"""

from __future__ import annotations

import asyncio
import json
import logging
import os
import sys
import threading
import time

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "kit"))

ONLINE_WAIT_S = 180.0      # a Muse that sleeps is woken, which takes a while
TURN_S = 30 * 60.0
SILENT_S = 10 * 60.0       # nothing heard, and nothing going on
TOOL_S = 600.0
AFTER_TOOL_S = 6.0         # what a tool gave is read before a turn can be over
WINDOW_S = 600

_out = threading.Lock()


def say(ev: str, **more: object) -> None:
    line = json.dumps({"ev": ev, **more}, ensure_ascii=False)
    with _out:
        sys.stdout.write(line + "\n")
        sys.stdout.flush()


# ------------------------------------------------------------------------------------------------------------------- run

def make_service(setup: dict):
    from musegadget import config, identity
    from musegadget.executor import Executor
    from musegadget.link_client import DeviceDescription, LinkSession, Outcome, HttpStreamError, acknowledgement
    from musegadget.muse_turn import MuseTurn, _strip_controls
    from musegadget import __version__
    from musegadget.service import Service, _ReplyReader, _follow, _reply_text, _stream_problem, _wait_for_event

    class Turn(MuseTurn):
        """Says each change as it comes."""

        def __init__(self, thread: str, rid: int) -> None:
            super().__init__(thread)
            self.rid, self.shown, self.doing = rid, {}, None

        def feed(self, event: dict) -> list:
            out, p = super().feed(event), event.get("payload")
            # (this side chat is Fridae's alone, so what Muse is at here is about this message)
            if event.get("event") == "agent.status" and isinstance(p, dict) and p.get("session_id", self.session_id) == self.session_id:
                code, what = p.get("activity_code"), p.get("activity_text")
                what = _strip_controls(what).strip() if isinstance(what, str) else ""
                what = what or (code.capitalize() if code in ("thinking", "researching", "planning") else "")
                if what and what != self.doing:
                    self.doing = what
                    say("doing", id=self.rid, text=what[:200])
            for e in out:
                if hasattr(e, "message_id"):
                    had, done = self.shown.get(e.message_id, ("", False))
                    if e.done and (not done or e.text != had):
                        if e.text.strip():
                            say("said", id=self.rid, msg=e.message_id, text=e.text)
                    elif not e.done and e.text != had and e.text.startswith(had):
                        say("more", id=self.rid, msg=e.message_id, text=e.text[len(had):])
                    self.shown[e.message_id] = (e.text, e.done)
            return out

    class Line(Service):
        def __init__(self, commands: dict, **more: object) -> None:
            super().__init__(**more)
            self.commands, self.session, self.up = commands, None, asyncio.Event()
            self.calls: dict[int, list] = {}
            self.call_n, self.call_lock, self.call_over = 0, threading.Lock(), 0.0
            self.asks: dict[int, asyncio.Task] = {}

        def describe(self):
            return DeviceDescription(node_id=self.identity.node_id, display_name=self.display_name, version=__version__,
                                     commands=self.commands, model_id=self.model_id, model_name=self.model_name, guide=self.guide)

        def run_command(self, name: str, params: dict, timeout_ms: int | None = None) -> dict:
            if name not in self.commands:
                return {"ok": False, "error": "There is no such command."}
            came = threading.Event()
            with self.call_lock:
                self.call_n += 1
                n = self.call_n
                slot = self.calls[n] = [came, None]
            say("tool", id=n, name=name, args=params)
            came.wait(min((timeout_ms or TOOL_S * 1000) / 1000, TOOL_S))
            with self.call_lock:
                self.calls.pop(n, None)
                self.call_over = time.monotonic()
            return slot[1] or {"ok": False, "error": "Fridae did not answer in time. Look whether it was done before you try again."}

        def answered(self, m: dict) -> None:
            with self.call_lock:
                slot = self.calls.get(m.get("id"))
            if slot is not None:
                slot[1] = {"ok": True, "payload": m.get("payload")} if m.get("ok") else {"ok": False, "error": str(m.get("error") or "It did not work.")}
                slot[0].set()

        async def serve(self, session: LinkSession, vm: dict, stop: asyncio.Event) -> Outcome:
            async def watch() -> None:
                await session.registered.wait()
                self.session = session
                self.up.set()
                for _ in range(20):   # its name comes a moment later
                    if session.muse_name:
                        break
                    await asyncio.sleep(0.1)
                say("up", muse=session.muse_name or "")
            watcher = asyncio.ensure_future(watch())
            outcome = Outcome.CLOSED
            try:
                outcome = await session.run(stop)
                return outcome
            finally:
                watcher.cancel()
                self.up.clear()
                self.session = None
                if outcome is Outcome.UNPAIRED:
                    say("unpaired")
                else:
                    say("down", why=outcome.value)

        async def online(self, rid: int, until: float):
            if self.session is None:
                say("doing", id=rid, text="Waking Muse")
            await asyncio.wait_for(self.up.wait(), max(min(ONLINE_WAIT_S, until - time.monotonic()), 0.1))
            session = self.session
            if session is None:
                raise ConnectionError("Muse went away again")
            return session

        async def ask(self, rid: int, thread: str, text: str) -> None:
            follower = None
            try:
                until, turn = time.monotonic() + TURN_S, Turn(thread, rid)
                reader, sent = _ReplyReader(turn), False
                while True:
                    try:
                        session = await self.online(rid, until)
                    except (asyncio.TimeoutError, ConnectionError):
                        if sent:
                            return say("done", id=rid, text=_reply_text(turn), partial=True, why="The connection to Muse was lost. It may still answer there.")
                        return say("failed", id=rid, why="Muse could not be reached. Open the Muse app once, which wakes it, and try again.")
                    opened = asyncio.Event()
                    follower = asyncio.ensure_future(_follow(session, thread, opened, reader))
                    await _wait_for_event(opened, follower, 30)
                    fresh = False
                    if not opened.is_set():
                        failure = None if not follower.done() or follower.cancelled() else follower.exception()
                        fresh = isinstance(failure, HttpStreamError) and failure.status == 404   # the message makes the side chat
                        if not fresh:
                            if not follower.done():
                                follower.cancel()
                            if isinstance(failure, HttpStreamError) and failure.status in (401, 403):
                                return say("failed", id=rid, why="Muse does not let Fridae into this side chat.")
                            await asyncio.sleep(2)
                            if time.monotonic() > until:
                                return say("failed", id=rid, why="Muse does not show its replies now. Try again.")
                            continue
                    if not sent:
                        result = await session.send_chat(text, thread)
                        if not result.get("ok"):
                            return say("failed", id=rid, why=refused(result.get("status")))
                        reader.acknowledge(acknowledgement(result), fresh=fresh)
                        sent = True
                        if fresh:
                            follower = asyncio.ensure_future(_follow(session, thread, asyncio.Event(), reader))
                    while not follower.done():
                        now = time.monotonic()
                        at_work = bool(self.calls) or now - self.call_over < AFTER_TOOL_S
                        if not at_work and (turn.settled(now) or (_reply_text(turn) and turn.complete(now))):
                            return say("done", id=rid, text=_reply_text(turn), partial=False)
                        if now > until or (not at_work and not turn.busy and now - turn.last_activity > SILENT_S):
                            return say("done", id=rid, text=_reply_text(turn), partial=True, why="Muse has not finished in the time a message has. It may still answer there.")
                        reader.changed.clear()
                        await _wait_for_event(reader.changed, follower, 0.5)
                    # the stream ended: it goes on in the next connection, unless Muse sent what cannot be read
                    if isinstance(None if follower.cancelled() else follower.exception(), ValueError):
                        return say("done", id=rid, text=_reply_text(turn), partial=True, why=_stream_problem(follower))
                    await asyncio.sleep(1)
            except asyncio.CancelledError:
                raise
            except Exception as exc:  # noqa: BLE001 - whoever asked has to hear that it came to nothing
                logging.getLogger("fridae").warning("ask failed: %s: %s", type(exc).__name__, exc)
                say("failed", id=rid, why="Muse did not take the message. Try again.")
            finally:
                if follower is not None and not follower.done():
                    follower.cancel()
                self.asks.pop(rid, None)

    def refused(status: object) -> str:
        if status == 429:
            return "Muse is over what your plan allows for now."
        return f"Muse did not take the message (error {status})."

    ident = identity.load_or_create()
    if isinstance(setup.get("record"), dict):
        config.save_pairing(setup["record"])
        ident = identity.load_or_create()
    return Line(commands=setup["commands"], identity=ident, executor=Executor(), sdk_token=config.sdk_token(), display_name=setup["name"],
                model_id="fridae", model_name="Fridae", guide=setup["guide"])


async def run(setup: dict, lines: "asyncio.Queue[dict | None]") -> None:
    from musegadget import config
    line = make_service(setup)
    keep = asyncio.ensure_future(line.run())

    async def paired() -> None:
        """A pairing that Muse took back, or that ran out, ends here too."""
        while True:
            state, _ = await asyncio.to_thread(config.pairing_state)
            if state in (config.GONE, config.REJECTED):
                return say("unpaired")
            await asyncio.sleep(15)
    watch = asyncio.ensure_future(paired())
    try:
        while not keep.done():
            getter = asyncio.ensure_future(lines.get())
            await asyncio.wait({getter, keep}, return_when=asyncio.FIRST_COMPLETED)
            if not getter.done():
                getter.cancel()
                break
            m = getter.result()
            if m is None:
                break
            op, n = m.get("op"), m.get("id")
            if op == "ask":
                line.asks[n] = asyncio.ensure_future(line.ask(n, m["thread"], m["text"]))
            elif op == "cancel" and n in line.asks:
                line.asks[n].cancel()
            elif op == "result":
                line.answered(m)
    finally:
        watch.cancel()
        for t in list(line.asks.values()):
            t.cancel()
        line.stop()
        await asyncio.wait({keep}, timeout=10)   # (a new pair of keys under way is saved first)
        if keep.done() and not keep.cancelled() and keep.exception() is not None:
            say("down", why=str(keep.exception())[:300])


# ------------------------------------------------------------------------------------------------------------------ pair

class Radio:
    """The Bluetooth side that the kit's setup talks through, on Windows, Mac and Linux alike (bless)."""

    def __init__(self, name: str, on_write, on_disconnect) -> None:
        self.name, self.on_write, self.on_disconnect = name, on_write, on_disconnect
        self.loop = self.server = self.queue = None

    def mtu(self) -> int:
        return 163

    def send_packets(self, packets: list) -> None:
        self.loop.call_soon_threadsafe(self.queue.put_nowait, list(packets))

    def disconnect(self, delay: float) -> None:
        # (no system lets a program hang up on the phone: the session is forgotten, and the app starts over)
        threading.Timer(delay, self.on_disconnect).start()

    async def open(self) -> None:
        from bless import BlessServer, GATTAttributePermissions as May, GATTCharacteristicProperties as Is
        from musegadget_uuids import RX, SERVICE, TX
        self.loop, self.queue = asyncio.get_running_loop(), asyncio.Queue()
        self.service, self.tx = SERVICE, TX
        more = {"name_overwrite": True} if sys.platform == "win32" else {}
        self.server = BlessServer(name=self.name, loop=self.loop, **more)
        self.server.read_request_func = lambda c, **_: c.value or bytearray()
        self.server.write_request_func = self._write
        await self.server.add_new_service(SERVICE)
        await self.server.add_new_characteristic(SERVICE, RX, Is.write | Is.write_without_response, None, May.writeable)
        await self.server.add_new_characteristic(SERVICE, TX, Is.read | Is.notify, None, May.readable)
        await self.server.start(**({"prioritize_local_name": False} if sys.platform == "darwin" else {}))

    def _write(self, characteristic, value, **_) -> None:
        characteristic.value = value
        self.on_write(bytes(value))

    async def run(self, over: asyncio.Event) -> None:
        from musegadget.ble_framing import CHUNK_STAGGER_S

        async def out() -> None:
            while True:
                for p in await self.queue.get():
                    self.server.get_characteristic(self.tx).value = bytearray(p)
                    self.server.update_value(self.service, self.tx)
                    await asyncio.sleep(CHUNK_STAGGER_S)
        sender, was = asyncio.ensure_future(out()), False
        try:
            while not over.is_set():
                now = bool(await self.server.is_connected())
                if now and not was:
                    say("phone")
                if was and not now:
                    self.on_disconnect()
                was = now
                try:
                    await asyncio.wait_for(over.wait(), 1)
                except asyncio.TimeoutError:
                    pass
        finally:
            sender.cancel()
            await self.server.stop()


def make_setup(setup: dict, transport, finished):
    """The kit's own setup, but that what the phone gives goes to Fridae and is not kept here."""
    from musegadget import __version__, config, muse_api, network
    from musegadget.ble_setup import ProvisionFailed, SetupController
    from musegadget.identity import Identity
    from musegadget.pairing import PairingSession
    ident, token = Identity(setup["mac"]), setup["token"]

    class Online:
        is_online = cached_online = staticmethod(lambda: True)
        current_connection_entry = staticmethod(network.current_connection_entry)

    def provision(c, commit) -> None:
        v2 = c.api_url_v2 if c.api_url_v2.startswith("https://") else ""
        vms, _ = muse_api.fetch_vms_with_status(c.access_token, muse_api.api_root(v2))
        if not vms:
            raise ProvisionFailed("auth_failed")
        record = {"access_token": c.access_token, "refresh_token": c.refresh_token, "token_type": "device", "username": c.username,
                  "api_url": c.api_url if c.api_url.startswith("https://") else "", "api_url_v2": v2, "noise_host": c.noise_host,
                  "access_token_saved_at": int(time.time()), "sdk_token_hint": config.sdk_token_hint(token), "node_id": ident.setup_node_id}
        if c.preferred_vm_id:
            record["preferred_vm_id"] = c.preferred_vm_id
        if not commit(lambda: True):
            raise ProvisionFailed("error_storage")
        say("paired", record=record)
    session = PairingSession(node_id=ident.setup_node_id, device_id=ident.device_id, mac=ident.mac, firmware_version=__version__, sdk_token=token)
    return ident, SetupController(pairing=session, identity=ident, version=__version__, transport=transport, network=Online(), provision=provision, on_complete=finished)


async def pair(setup: dict, lines: "asyncio.Queue[dict | None]", radio=Radio) -> None:
    over, loop, control = asyncio.Event(), asyncio.get_running_loop(), None
    line = radio("", lambda p: control.on_write(p), lambda: control.on_disconnect())
    # (time for the phone to read the last word)
    ident, control = make_setup(setup, line, lambda: loop.call_soon_threadsafe(loop.call_later, 1.5, over.set))
    line.name = ident.ble_name
    try:
        await line.open()
    except Exception as exc:  # noqa: BLE001 - each system says it in its own way
        logging.getLogger("fridae").warning("bluetooth: %s: %s", type(exc).__name__, exc)
        return say("failed", why="Bluetooth could not be opened on this computer. Switch it on, allow Fridae to use it if you are asked, and try again.")
    say("open", name=ident.ble_name, seconds=WINDOW_S)
    control.start()

    async def ended() -> None:
        while await lines.get() is not None:
            pass
        over.set()
    end, late = asyncio.ensure_future(ended()), loop.call_later(WINDOW_S, over.set)
    try:
        await line.run(over)
    finally:
        end.cancel()
        late.cancel()
        control.stop()


def main() -> int:
    logging.basicConfig(level=logging.INFO, stream=sys.stderr, format="%(message)s")
    what = {"run": run, "pair": pair}.get(sys.argv[1] if len(sys.argv) > 1 else "")
    first = sys.stdin.readline()
    if what is None or not first:
        return 2

    async def go() -> None:
        loop, lines = asyncio.get_running_loop(), asyncio.Queue()

        def read() -> None:
            for raw in sys.stdin:
                try:
                    m = json.loads(raw)
                except ValueError:
                    continue
                if isinstance(m, dict):
                    loop.call_soon_threadsafe(lines.put_nowait, m)
            loop.call_soon_threadsafe(lines.put_nowait, None)
        threading.Thread(target=read, daemon=True).start()
        await what(json.loads(first), lines)
    asyncio.run(go())
    return 0


if __name__ == "__main__":
    sys.exit(main())
