/* A Bot's panel, beside its chat: its computer live, what it does by the clock, and the project's other Bots. The picture is the
   Bot's whole screen; with "Take control" the mouse and the keyboard are the user's there until they hand them back. */
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { CardFold } from "../chat/CardFold";
import { useStore } from "../store";
import { host } from "../host";
import { botsPage } from "../bots/page";
import { dueLine, dueOf, due, managerByChat, managers, managersOf, projectName, type Due, type Manager } from "../manager/model";
import { newBot } from "../manager/NewBot";
import { BotFaceOf } from "../manager/ProjectBotFace";
import { remember, remembered } from "../saved";
import { stroke, X } from "../ui/icons";
import { Switch } from "../ui/Switch";
import { halt, listen, quiet, still } from "../util";
import { act, closeView, film, hands, keyMove, look, lookAgain, openView, placeOf, view, type Look, type Move } from "./state";
import { atOnce, Edge } from "./Edge";
import "./computer.css";

const Grow = stroke(14, 14, 1.4, "M8.5 2H12v3.5M12 2 8 6M5.5 12H2V8.5M2 12l4-4");
const Shrink = stroke(14, 14, 1.4, "M12 5.5H8.5V2M8.5 5.5 12.5 1.5M2 8.5h3.5V12M5.5 8.5l-4 4");
const Power = stroke(14, 14, 1.4, "M7 1.8v5M4 3.4a4.800 4.800 0 1 0 6 0");
const Hand = stroke(15, 24, 1.8, "M8 13V5.500a1.500 1.500 0 0 1 3 0V12m0-7.500a1.500 1.500 0 0 1 3 0V12m0-5.500a1.500 1.500 0 0 1 3 0V13m0-3.500a1.500 1.500 0 0 1 3 0V15a7 7 0 0 1-7 7h-1.500a7 7 0 0 1-5.600-2.900l-2.700-3.900a1.600 1.600 0 0 1 2.500-2L8 15.500");
const Keys = stroke(15, 24, 1.7, "M3 6h18v12H3zM7 10h.01M11 10h.01M15 10h.01M7 14h10");

/** How it stands and who has the mouse, in a few words. */
export const wordOf = (l: Look, bot: string): string =>
  l.on ? (l.by === "you" ? "You have control" : l.by === "other" ? "In use from another window" : l.by === "bot" ? `${bot} is using it` : "On, nothing to do")
    : l.preparing ? "Its computer is being set up. This happens once and takes a few minutes." : l.starting ? "Turning on" : "Its computer is off, and turns on when it needs it";

function Screen({ chat, bot, l, say }: { chat: string; bot: string; l: Look; say: (why: string) => void }) {
  const img = useRef<HTMLImageElement>(null), below = useRef<HTMLImageElement>(null), box = useRef<HTMLDivElement>(null), hand = useRef<ReturnType<typeof hands> | null>(null);
  const [there, setThere] = useState(false), mine = l.by === "you", at = useRef({ x: 0, y: 0 });

  /* one picture after the other, for as long as somebody can see it. Each is made ready in the image below and then laid on top:
     WebKit shows nothing while an image that is in view loads its next picture */
  useEffect(() => {
    const two = [img.current!, below.current!], urls = ["", ""];
    let top = 0, over = false;
    const end = film(chat, {
      seen: () => !document.hidden,
      show: async (pic) => {
        const next = 1 - top, el = two[next], old = urls[next];
        el.src = urls[next] = URL.createObjectURL(pic);
        URL.revokeObjectURL(old);
        await el.decode();
        if (over) return;
        el.style.zIndex = "1"; two[top].style.zIndex = "0";
        top = next;
        setThere(true);
      },
      off: () => setThere(false),
    });
    return () => { over = true; end(); urls.forEach((u) => URL.revokeObjectURL(u)); };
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
      tabIndex={mine ? 0 : -1} role={mine ? "application" : "img"} aria-label={mine ? `${bot}'s screen. What you press and type goes there. Shift and Escape leaves it.` : `${bot}'s screen, live`}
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
      <img ref={below} alt="" draggable={false} />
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

/** The computer itself: how it stands, its screen, and what the user can do there, as one thing. */
function Machine({ chat, bot, l }: { chat: string; bot: string; l: Look }) {
  const v = view.use(), [err, setErr] = useState(""), [busy, setBusy] = useState(""), [typing, setTyping] = useState(false), mine = l.by === "you";
  useEffect(() => { if (!mine) setTyping(false); else setErr(""); }, [mine]);
  const run = async (what: "start" | "stop" | "take" | "give" | "allow" | "never") => {
    if (busy) return;
    setBusy(what); setErr("");
    const r = await act(chat, what);
    setBusy("");
    if (!r?.ok) setErr(r?.error || "The server didn't answer. Try again.");
  };
  const on = l.starting || busy === "start";
  if (!l.allowed) return (
    <section class="cp-box" aria-label={`${bot}'s computer`}>
      <header class="cp-bar"><span class="cp-by by-off" role="status">{bot} works without a computer</span><button type="button" class="cp-go" disabled={!!busy} onClick={() => void run("allow")}>Give it one</button></header>
      {err && <p class="cp-err" role="alert">{err}</p>}
    </section>
  );
  return (
    <section class={"cp-box" + (l.on ? " on" : "") + (mine ? " mine" : "")} aria-label={`${bot}'s computer`}>
      <header class="cp-bar">
        <span class={"cp-by by-" + (l.on ? l.by || "free" : "off")} role="status">{on && !l.on ? "Turning on" : wordOf(l, bot)}</span>
        {!l.on && !on && <button type="button" class="linkish cp-never" title={`${bot} only talks and hands out work. What is on its computer stays, and you can give it back.`} disabled={!!busy} onClick={() => void run("never")}>Never use one</button>}
        {!l.on && !l.preparing && <button type="button" class="cp-go" disabled={on} onClick={() => void run("start")}>{on ? "One moment…" : "Turn on"}</button>}
        {l.on && !mine && <button type="button" class="cp-go" disabled={!!busy} onClick={() => void run("take")}>{Hand}Take control</button>}
        {l.on && !mine && <button type="button" class="icon" aria-label="Turn it off" title="Turn it off. What is on it stays." disabled={!!busy} onClick={() => void run("stop")}>{Power}</button>}
        {l.on && <button type="button" class="icon cp-big" aria-label={v.big ? "Make it smaller" : "Make it bigger"} title={v.big ? "Beside the chat" : "Over the whole window"} onClick={() => view.set({ ...v, big: !v.big })}>{v.big ? Shrink : Grow}</button>}
      </header>
      <div class="cp-open" inert={!l.on}><div>
        <Screen chat={chat} bot={bot} l={l} say={setErr} />
        <CardFold face={typing && mine ? "type" : "none"}>{typing && mine ? <TypeLine chat={chat} say={setErr} /> : <span />}</CardFold>
        <CardFold face={mine ? "mine" : "none"}>{mine ? <footer class="cp-foot">
          <p>{bot} waits until you hand it back.</p>
          <button type="button" class={"pill" + (typing ? " on" : "")} aria-pressed={typing} onClick={() => setTyping(!typing)}>{Keys}Type a line</button>
          <button type="button" class="pill main" disabled={!!busy} onClick={() => void run("give")}>Hand back</button>
        </footer> : <span />}</CardFold>
      </div></div>
      {err && <p class="cp-err" role="alert">{err}</p>}
    </section>
  );
}

/** What a server's Bot does by itself: routines of its own, which it made when it was asked to. */
function Routines({ m, name }: { m: Manager; name: string }) {
  const all = managers.use(), clock = due.use(), now = Date.now() / 1000, [busy, setBusy] = useState(""), [sure, setSure] = useState(""), [err, setErr] = useState("");
  const list = dueOf(m, clock, Object.values(all).filter((x) => x.id && !x.twin).map((x) => x.chat)).filter((d) => d.own);
  const tell = async (id: string, what: "on" | "off" | "run" | "delete") => {
    if (busy) return;
    setBusy(id); setErr("");
    const r = await quiet("/api/openmausbot", { action: "routine", chat: m.chat, id, do: what });
    setBusy(""); setSure("");
    if (!r?.ok) setErr(r?.error || "The server didn't answer. Try again.");
  };
  const line = (d: Due) => d.running ? "Running now" : !d.on ? d.when + ", paused" : d.when + (d.ok ? (d.next && dueLine(d, now).state === "next" ? `, next ${dueLine(d, now).time}` : "") : ", did not work last time");
  return (
    <section aria-label="Routines">
      <h3>Routines</h3>
      {list.length ? <ul class="cp-rts">{list.map((d) => <li key={d.id} class={d.on ? "" : "off"}>
        <div><b title={d.name}>{d.name}</b><small class={d.ok || d.running || !d.on ? "" : "bad"}>{line(d)}</small></div>
        {sure === d.id ? <span class="cp-sure" role="group" aria-label={`Delete ${d.name}?`}>
          <button type="button" class="linkish cp-del" disabled={!!busy} onClick={() => void tell(d.id, "delete")}>Delete</button><button type="button" class="linkish" disabled={!!busy} onClick={() => setSure("")}>Keep</button>
        </span> : <>
          {!d.running && <button type="button" class="linkish" disabled={!!busy} onClick={() => void tell(d.id, "run")}>Run now</button>}
          <button type="button" class="icon" aria-label={`Delete ${d.name}`} title="Delete" disabled={!!busy} onClick={() => setSure(d.id)}>{X}</button>
          <Switch id={"rt-" + d.id} label={d.name} on={!!d.on} disabled={busy === d.id} onChange={(on) => void tell(d.id, on ? "on" : "off")} />
        </>}
      </li>)}</ul> : <p class="cp-say">None yet. Ask {name} to do something every morning, every hour or on certain days.</p>}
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


function Mate({ m }: { m: Manager }) {
  const chat = useStore((s) => s.chats.find((c) => c.id === m.chat)), needs = !!chat?.asking;
  return <li><button type="button" title={m.role} onClick={() => host.openChatById(m.chat)}><BotFaceOf m={m} size={24} /><b>{m.name || projectName(m.project) + " Bot"}</b><small class={needs ? "needs" : ""}>{needs ? "Needs you" : chat?.busy ? chat.doing || "Working" : m.role}</small></button></li>;
}

function Panel({ chat, big }: { chat: string; big: boolean }) {
  const l = look.use(), all = managers.use(), m = managerByChat(all, chat);
  if (!m) return null;
  const others = managersOf(all, m.project).filter((x) => x.chat !== chat && !x.twin), name = m.name || projectName(m.project) + " Bot", has = l.has && l.chat === chat;
  return (
    <section class={"cp" + (big ? " full" : "")} aria-label={name + "'s panel"} onKeyDown={(e) => { if (e.key === "Escape" && !e.defaultPrevented) { halt(e); shut(); document.getElementById("chat-computer")?.focus(); } }}>
      <header class="cp-head">
        <b>{name}</b>{m.role && <span title={m.role}>{m.role}</span>}
        <button type="button" class="icon" aria-label="Close" title="Close (Esc)" onClick={shut}>{X}</button>
      </header>
      <div class="cp-all">
        {has && <Machine chat={chat} bot={name} l={l} />}
        {m.by === "openmausbot" ? <Routines m={m} name={name} /> : <ComingUp m={m} />}
        <section aria-label="Other Bots in this project">
          <h3>Other Bots in this project{others.length > 0 && <button type="button" class="linkish" onClick={() => newBot(m.project)}>Add one</button>}</h3>
          {others.length ? <ul class="cp-mates">{others.map((x) => <Mate key={x.key} m={x} />)}</ul> : <p class="cp-say">{name} works alone. <button type="button" class="linkish" onClick={() => newBot(m.project)}>Add another Bot</button> for work of its own kind.</p>}
        </section>
      </div>
    </section>
  );
}

/* On the Bots page the panel comes by itself, until the user shuts it. */
const SHUT = "bots-panel";
const roomFor = () => document.body.offsetWidth >= 1180;
function shut() { closeView(); if (botsPage.get()) remember(SHUT, "shut"); }
export function flipPanel(chat: string) { if (view.get().chat === chat) shut(); else { remember(SHUT, ""); openView(chat); } }

/* The same width as in computer.css: from there down the panel lies over the chat and slides in by itself. */
const beside = () => !matchMedia("(max-width: 1080px)").matches;
/** When the fade of `what` in the chat's body (computer.css) is done; on a slow computer that is later than the clock says.
    Only that one is waited for: the others end in the same frame, and would pass for the end of the fade after it. */
function faded(body: HTMLElement, what: ".scroll-frame" | ".cp-in", then: () => void) {
  const over = () => { off(); clearTimeout(late); }, go = () => { over(); then(); };
  const off = listen(body, "transitionend", (e: TransitionEvent) => { if (e.propertyName === "opacity" && (e.target as Element).matches(what)) go(); });
  const late = setTimeout(go, 400);
  return over;
}

/** Beside the chat where there is room, over it where there is none. Beside it, the words of the chat are never squeezed while
    the panel comes: what is there fades out, everything takes its last place at once, and fades in there. */
export function ComputerSide() {
  const v = view.use(), l = look.use(), nav = useStore("nav"), aside = useRef<HTMLDivElement>(null), all = managers.use(), page = botsPage.use();
  const chat = nav.view === "chat" ? nav.chat || "" : "", bot = !!chat && !!managerByChat(all, chat), open = bot && v.chat === chat;
  const [stays, setStays] = useState(open);
  /* whose panel it is and how big, which hold until it is out of sight */
  const last = useRef({ chat: "", big: false });
  if (open) last.current = { chat, big: v.big && l.on };
  const { chat: shown, big } = last.current;
  const swap = useRef({ chat, byItself: false, stop: () => {} }), s = swap.current;
  useEffect(() => { void lookAgain(bot ? chat : ""); }, [chat, bot]);
  /* before anything is painted, so that going from Bot to Bot never shows a chat without its panel in between */
  useLayoutEffect(() => {
    if (v.chat && v.chat !== chat) closeView();
    if (page && bot && roomFor() && remembered(SHUT) !== "shut" && view.get().chat !== chat) { s.byItself = true; openView(chat); }
  }, [chat, page, bot]);
  if (open && !stays) setStays(true);
  useLayoutEffect(() => {
    const el = aside.current!.parentElement!, body = el.parentElement!, was = el.classList.contains("on");
    /* only what the user asks for in the chat in front is shown happening */
    const plain = s.chat !== chat || s.byItself || still();
    s.chat = chat; s.byItself = false;
    s.stop();
    const put = () => atOnce(body, () => { el.classList.toggle("on", open); el.classList.toggle("big", open && last.current.big); });
    const done = () => { delete body.dataset.cp; if (!open) setStays(false); };
    if (plain || !beside()) {
      put();
      if (plain || open) done(); else s.stop = faded(body, ".cp-in", done);
      return;
    }
    const arrive = () => { put(); body.dataset.cp = open ? "in" : "back"; s.stop = faded(body, ".scroll-frame", done); };
    if (was === open) { if (body.dataset.cp) arrive(); else { put(); done(); } return; }
    body.dataset.cp = "out";
    s.stop = faded(body, ".scroll-frame", arrive);
  }, [open, chat]);
  useLayoutEffect(() => { if (open) { const el = aside.current!.parentElement!; if (el.classList.contains("on")) el.classList.toggle("big", big); } }, [open, big]);
  useEffect(() => () => s.stop(), []);
  return <><div class="cp-in" ref={aside} inert={!open}>{stays && <Panel key={shown || "last"} chat={shown || chat} big={big} />}</div><svg class="hf-edge cp-top" aria-hidden="true"><path d="M0 0.5H9999" /></svg><Edge /></>;
}
