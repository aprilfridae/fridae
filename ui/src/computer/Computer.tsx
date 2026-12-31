/* A Bot's panel, beside its chat: its computer live, its crew, what it does by the clock and where it is signed in; for the master
   Bot, the screens of all the others. The picture is the Bot's whole screen; with "Take control" the mouse and the keyboard are
   the user's there until they hand them back. */
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { H } from "../chat/host";
import { useTick } from "../chat/chatStore";
import { CardFold } from "../chat/CardFold";
import { useStore } from "../store";
import { botsPage, isMaster, master } from "../bots/page";
import { Crew, Wall, wallTitle } from "../bots/Wall";
import "../bots/bots.css";
import { bots, serviceOf } from "../settings/bots";
import { askManager, dueLine, dueOf, due, managerByChat, managers, managersOf, type Manager } from "../manager/model";
import { newBot } from "../manager/NewBot";
import { kindOf } from "../manager/servers";
import { remember, remembered } from "../saved";
import { Check, stroke, X } from "../ui/icons";
import { halt, quiet, still } from "../util";
import { signInAsk } from "./ask";
import { Care, SignedIn } from "./Care";
import { act, closeView, frame, handFile, hands, keyMove, look, lookAgain, noFile, openView, placeOf, view, type Look, type Move } from "./state";
import "./computer.css";

const Grow = stroke(14, 14, 1.4, "M8.5 2H12v3.5M12 2 8 6M5.5 12H2V8.5M2 12l4-4");
const Shrink = stroke(14, 14, 1.4, "M12 5.5H8.5V2M8.5 5.5 12.5 1.5M2 8.5h3.5V12M5.5 8.5l-4 4");
const Hand = stroke(15, 24, 1.8, "M8 13V5.500a1.500 1.500 0 0 1 3 0V12m0-7.500a1.500 1.500 0 0 1 3 0V12m0-5.500a1.500 1.500 0 0 1 3 0V13m0-3.500a1.500 1.500 0 0 1 3 0V15a7 7 0 0 1-7 7h-1.500a7 7 0 0 1-5.600-2.900l-2.700-3.900a1.600 1.600 0 0 1 2.500-2L8 15.500");
const Keys = stroke(15, 24, 1.7, "M3 6h18v12H3zM7 10h.01M11 10h.01M15 10h.01M7 14h10");

/** Who has the mouse, in a few words. */
export const wordOf = (l: Look): string =>
  !l.on ? (l.preparing ? "Being set up" : "Off") : l.by === "you" ? "You have control" : l.by === "other" ? "In use from another window" : l.by === "bot" ? `${l.bot} is using it` : "Idle";

function Screen({ chat, l, say }: { chat: string; l: Look; say: (why: string) => void }) {
  const img = useRef<HTMLImageElement>(null), box = useRef<HTMLDivElement>(null), hand = useRef<ReturnType<typeof hands> | null>(null);
  const [there, setThere] = useState(false), mine = l.by === "you", at = useRef({ x: 0, y: 0 });

  /* one picture after the other, for as long as somebody can see it */
  useEffect(() => {
    let over = false, n = 0;
    const wait = (ms: number) => new Promise((f) => setTimeout(f, ms));
    void (async () => {
      while (!over) {
        if (document.hidden) { await wait(400); continue; }
        const began = performance.now(), got = await frame(chat, n);
        if (over) return;
        if (got?.jpeg && img.current) {
          img.current.src = "data:image/jpeg;base64," + got.jpeg;
          n = got.n;
          setThere(true);
          await img.current.decode?.().catch(() => {});
        }
        if (got && !got.look.on) { n = 0; setThere(false); await wait(1500); }
        else if (!got) await wait(1500);
        else if (!got.jpeg && performance.now() - began < 500) await wait(500);
      }
    })();
    return () => { over = true; };
  }, [chat]);

  useEffect(() => {
    if (!mine) return;
    hand.current = hands(chat, say);
    box.current?.focus({ preventScroll: true });
    return () => { hand.current?.end(); hand.current = null; };
  }, [mine, chat]);

  const send = (m: Move) => hand.current?.send(m);
  const place = (e: { clientX: number; clientY: number }) => (at.current = placeOf(img.current!.getBoundingClientRect(), e.clientX, e.clientY, l.w, l.h));
  const button = (e: PointerEvent) => (e.button === 2 ? 3 : e.button === 1 ? 2 : 1);
  /* wheels say pixels or lines: about 100 pixels are one notch */
  const notch = useRef({ x: 0, y: 0 });
  useEffect(() => {
    const el = box.current;
    if (!el || !mine) return;
    const wheel = (e: WheelEvent) => {
      halt(e);
      const by = e.deltaMode ? 33 : 1, n = notch.current;
      n.x += e.deltaX * by; n.y += e.deltaY * by;
      const dx = Math.trunc(n.x / 60), dy = Math.trunc(n.y / 60);
      if (dx || dy) { n.x -= dx * 60; n.y -= dy * 60; send({ t: "wheel", ...place(e), dx, dy }); }
    };
    el.addEventListener("wheel", wheel, { passive: false });
    return () => el.removeEventListener("wheel", wheel);
  }, [mine]);

  return (
    <div
      ref={box} class={"cp-screen" + (mine ? " mine" : "") + (there && l.on ? " live" : "")} style={{ aspectRatio: `${l.w} / ${l.h}` }}
      tabIndex={mine ? 0 : -1} role={mine ? "application" : "img"} aria-label={mine ? `${l.bot}'s screen. What you press and type goes there. Shift and Escape leaves it.` : `${l.bot}'s screen, live`}
      onPointerDown={mine ? (e) => { halt(e); box.current?.focus({ preventScroll: true }); box.current?.setPointerCapture(e.pointerId); send({ t: "down", ...place(e), b: button(e) }); } : undefined}
      onPointerMove={mine ? (e) => send({ t: "move", ...place(e) }) : undefined}
      onPointerUp={mine ? (e) => { halt(e); send({ t: "up", ...place(e), b: button(e) }); } : undefined}
      onPointerCancel={mine ? () => send({ t: "up", ...at.current, b: 1 }) : undefined}
      onContextMenu={mine ? halt : undefined}
      onKeyDown={mine ? (e) => {
        if (e.key === "Escape" && e.shiftKey) { halt(e); box.current?.blur(); return; }
        const m = keyMove(e);
        if (m) { halt(e); send(m); } else e.stopPropagation();
      } : undefined}
      onPaste={mine ? (e) => { const s = e.clipboardData?.getData("text/plain"); halt(e); if (s) send({ t: "text", s: s.slice(0, 8000) }); } : undefined}
    >
      <img ref={img} alt="" draggable={false} />
    </div>
  );
}

/** For a phone, a password manager or another alphabet: a line that is typed there as it is. */
function TypeLine({ chat, say }: { chat: string; say: (why: string) => void }) {
  const [hid, setHid] = useState(false), box = useRef<HTMLInputElement>(null), out = useRef<ReturnType<typeof hands> | null>(null);
  useEffect(() => { out.current = hands(chat, say); box.current?.focus(); return () => out.current?.end(); }, [chat]);
  const key = (k: string) => <button type="button" class="pill" onClick={() => out.current?.send({ t: "key", k })}>{k === "Escape" ? "Esc" : k}</button>;
  return (
    <form class="cp-type" autocomplete="off" onSubmit={(e) => { halt(e); const b = box.current!; if (b.value) out.current?.send({ t: "text", s: b.value }); b.value = ""; b.focus(); }}>
      <div class="cp-line">
        <input ref={box} type={(hid ? "password" : "text") as "text"} aria-label="Text to type on its screen" placeholder="Click a field above, then type here" autocomplete="off" autocapitalize="off" spellcheck={false} />
        <button type="button" class="linkish" aria-pressed={hid} onClick={() => setHid(!hid)}>{hid ? "Show" : "Hide"}</button>
      </div>
      <button class="pill main">Type it</button>
      <span class="cp-keys">{["Tab", "Enter", "Backspace", "Escape"].map(key)}</span>
    </form>
  );
}

/** The page there asks for a file: one of this device's goes to it. */
function FileAsk({ chat, say }: { chat: string; say: (why: string) => void }) {
  const box = useRef<HTMLInputElement>(null), [busy, setBusy] = useState("");
  const give = async (f?: File | null) => { if (!f || busy) return; setBusy(f.name); say(""); const why = await handFile(chat, f); setBusy(""); if (why) say(why); };
  return (
    <div class="cp-ask" role="group" aria-label="The page asks for a file" onDragOver={halt} onDrop={(e) => { halt(e); void give(e.dataTransfer?.files[0]); }}>
      <p role="status">{busy ? <>Giving it <b>{busy}</b>…</> : <><b>The page asks for a file.</b> Choose one here, or drop it on the screen.</>}</p>
      <input ref={box} type="file" hidden onChange={(e) => { const el = e.currentTarget as HTMLInputElement; void give(el.files?.[0]); el.value = ""; }} />
      <button type="button" class="pill" disabled={!!busy} onClick={() => void noFile(chat)}>Not now</button>
      <button type="button" class="pill main" disabled={!!busy} onClick={() => box.current?.click()}>Choose a file</button>
    </div>
  );
}

/** The computer itself: how it stands, its screen, and what the user can do there, as one thing. */
function Machine({ chat, l }: { chat: string; l: Look }) {
  useTick();
  const v = view.use(), [err, setErr] = useState(""), [busy, setBusy] = useState(""), [typing, setTyping] = useState(false);
  const mine = l.by === "you", ask = signInAsk(H.agents.get(chat));
  useEffect(() => { if (!mine) setTyping(false); else setErr(""); }, [mine]);
  const run = async (what: "start" | "take" | "give") => {
    if (busy) return;
    setBusy(what); setErr("");
    const r = await act(chat, what);
    setBusy("");
    if (!r?.ok) setErr(r?.error || "The server didn't answer. Try again.");
  };
  const done = async () => { const r = await quiet("/api/app-card", { agent: ask!.chat, card: ask!.card, answer: "allow" }); if (!r?.ok) setErr("That didn't reach the app. Try again."); };
  return (
    <section class={"cp-box" + (l.on ? " on" : "") + (mine ? " mine" : "")} aria-label={`${l.bot}'s computer`}>
      <header class="cp-bar">
        <span class={"cp-by by-" + (l.on ? l.by || "free" : "off")} role="status">{l.on ? wordOf(l) : l.preparing ? "Its computer is being set up. This happens once and takes a few minutes." : "Its computer is off, and turns on when it needs it"}</span>
        {!l.on && !l.preparing && <button type="button" class="cp-go" disabled={!!busy} onClick={() => void run("start")}>{busy === "start" ? "Turning on…" : "Turn on"}</button>}
        {l.on && !mine && <button type="button" class="cp-go" disabled={!!busy} onClick={() => void run("take")}>{Hand}{busy === "take" ? `Waiting for ${l.bot}…` : "Take control"}</button>}
        <Care chat={chat} l={l} say={setErr} />
        {l.on && <button type="button" class="icon cp-big" aria-label={v.big ? "Make it smaller" : "Make it bigger"} title={v.big ? "Beside the chat" : "Over the whole window"} onClick={() => view.set({ ...v, big: !v.big })}>{v.big ? Shrink : Grow}</button>}
      </header>
      {ask && <div class="cp-ask" role="note"><p><b>{ask.title}</b> {ask.text}</p><button type="button" class="pill main" onClick={() => void done()}>{Check}I'm done</button></div>}
      {mine && l.file && <FileAsk chat={chat} say={setErr} />}
      <div class="cp-open" inert={!l.on}><div onDragOver={mine ? halt : undefined} onDrop={mine ? (e) => {
        halt(e);
        const f = e.dataTransfer?.files[0];
        if (f) void (l.file ? handFile(chat, f) : Promise.resolve("The page doesn't ask for a file right now. Press its upload button first.")).then(setErr);
      } : undefined}>
        <Screen chat={chat} l={l} say={setErr} />
        <CardFold face={typing && mine ? "type" : "none"}>{typing && mine ? <TypeLine chat={chat} say={setErr} /> : <span />}</CardFold>
        <CardFold face={mine ? "mine" : "none"}>{mine ? <footer class="cp-foot">
          <p>{l.bot} waits until you hand it back.</p>
          <button type="button" class={"pill" + (typing ? " on" : "")} aria-pressed={typing} onClick={() => setTyping(!typing)}>{Keys}Type a line</button>
          <button type="button" class="pill main" disabled={!!busy} onClick={() => void run("give")}>Hand back</button>
        </footer> : <span />}</CardFold>
      </div></div>
      {err && <p class="cp-err" role="alert">{err}</p>}
    </section>
  );
}

const DUE = { ran: "Ran", failed: "Did not work", running: "Running", next: "", off: "" } as const;
function ComingUp({ m }: { m: Manager }) {
  const all = managers.use(), clock = due.use(), now = Date.now() / 1000;
  const list = dueOf(m, clock, Object.values(all).filter((x) => x.id && !x.twin).map((x) => x.chat)).map((d) => ({ d, l: dueLine(d, now) })).sort((a, b) => a.l.at - b.l.at);
  if (!list.length) return null;
  return (
    <section aria-label="Coming up">
      <h3>Coming up</h3>
      <ul class="cp-list">{list.slice(0, 8).map(({ d, l }) => <li key={d.id} class={l.state === "failed" ? "bad" : ""} title={d.when}><b>{d.name}</b>{DUE[l.state] && <small>{DUE[l.state]}</small>}<time>{l.time}</time></li>)}</ul>
    </section>
  );
}

/** One that Grok (or another service) answers for can become the user's own. On the server it then uses its computer itself. */
function OwnIt({ m, name }: { m: Manager; name: string }) {
  const [busy, setBusy] = useState(false), [err, setErr] = useState(""), who = serviceOf(bots.use(), m.by), bot = kindOf(m.project) === "Bot";
  if (who?.program) return null;
  const go = async () => { if (busy) return; setBusy(true); setErr(""); const r = await askManager(m.key, { action: "own" }); setBusy(false); if (!r?.ok) setErr(r?.error || "That didn't work. Try again."); };
  return <section><p class="cp-say">{name} is answered by {who?.name || "another service"}, {bot ? "so only its chats use this computer" : "not by your own AI"}. <button type="button" class="linkish" disabled={busy} onClick={() => void go()}>{busy ? "Moving…" : "Run it on my own AI"}</button>{bot && " to have it use the computer itself"}. Its chat, jobs and routines stay.</p>{err && <p class="cp-err" role="alert">{err}</p>}</section>;
}

function Panel({ chat }: { chat: string }) {
  const l = look.use(), v = view.use(), all = managers.use(), top = isMaster(chat), m = managerByChat(all, chat);
  master.use();
  const crew = m && !m.id ? managersOf(all, m.project).filter((x) => x.id && !x.twin) : [], name = top ? wallTitle(all) : m?.name || l.bot;
  const has = l.has && l.chat === chat;
  return (
    <section class={"cp" + (v.big && l.on ? " full" : "")} aria-label={top ? name : name + "'s panel"} onKeyDown={(e) => { if (e.key === "Escape" && !e.defaultPrevented) { halt(e); shut(); document.getElementById("chat-computer")?.focus(); } }}>
      <header class="cp-head">
        <b>{name}</b>{m?.role && <span title={m.role}>{m.role}</span>}
        <button type="button" class="icon" aria-label="Close" title="Close (Esc)" onClick={shut}>{X}</button>
      </header>
      <div class="cp-all">
        {top && <Wall />}
        {has && top && <h3>The master Bot's own computer</h3>}
        {has && <Machine chat={chat} l={l} />}
        {m?.there && <OwnIt key={m.key} m={m} name={name} />}
        {m && !m.id && <section aria-label="Crew">
          <h3>Crew{crew.length > 0 && <button type="button" class="linkish" onClick={() => newBot(m.project)}>Add one</button>}</h3>
          {crew.length ? <Crew crew={crew} /> : <p class="cp-say">{name} works alone. <button type="button" class="linkish" onClick={() => newBot(m.project)}>Give it a crew</button> for work it should hand on.</p>}
        </section>}
        {m && <ComingUp m={m} />}
        {has && <SignedIn chat={chat} l={l} />}
      </div>
    </section>
  );
}

const leadsCrew = (all: Record<string, Manager>, chat: string) => { const m = managerByChat(all, chat); return !!m && !m.id && managersOf(all, m.project).some((x) => x.id && !x.twin); };
/* On the Bots page the panel comes by itself, until the user shuts it. */
const SHUT = "bots-panel";
const roomFor = () => document.body.offsetWidth >= 1180;
function shut() { closeView(); if (botsPage.get()) remember(SHUT, "shut"); }
export function flipPanel(chat: string) { if (view.get().chat === chat) shut(); else { remember(SHUT, ""); openView(chat); } }

/** Beside the chat where there is room, over it where there is none. */
export function ComputerSide() {
  const v = view.use(), l = look.use(), nav = useStore("nav"), aside = useRef<HTMLDivElement>(null), all = managers.use(), page = botsPage.use();
  master.use();
  const chat = nav.view === "chat" ? nav.chat || "" : "", bot = !!chat && (isMaster(chat) || !!managerByChat(all, chat));
  const open = !!chat && v.chat === chat && (bot || (l.has && l.chat === chat));
  /* it comes by itself when it has something to show, so also when the Bot turns its computer on */
  const worth = bot && (isMaster(chat) || (l.on && l.chat === chat) || leadsCrew(all, chat));
  const [stays, setStays] = useState(open);
  useEffect(() => { void lookAgain(chat); }, [chat]);
  useEffect(() => {
    if (v.chat && v.chat !== chat) closeView();
  }, [chat]);
  useEffect(() => { if (page && worth && roomFor() && remembered(SHUT) !== "shut") openView(chat); }, [chat, page, worth]);
  if (open && !stays) setStays(true);
  useLayoutEffect(() => {
    const el = aside.current?.parentElement;
    el?.classList.toggle("on", open);
    el?.classList.toggle("big", open && v.big && l.on);
    if (open || !stays) return;
    const t = setTimeout(() => setStays(false), still() ? 0 : 180);
    return () => clearTimeout(t);
  }, [open, v.big, l.on, stays]);
  return <div class="cp-in" ref={aside} inert={!open}>{stays && <Panel key={v.chat || "last"} chat={v.chat || chat || l.chat} />}</div>;
}
