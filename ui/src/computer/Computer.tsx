/* The live view of a Bot's computer, beside its chat. The picture is the Bot's whole screen; with "Take control" the mouse and
   the keyboard are the user's there until they hand them back. */
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { H } from "../chat/host";
import { useTick } from "../chat/chatStore";
import { CardFold } from "../chat/CardFold";
import { useStore } from "../store";
import { Check, stroke, X } from "../ui/icons";
import { halt, quiet, still } from "../util";
import { signInAsk } from "./ask";
import { Care } from "./Care";
import { act, closeView, frame, hands, keyMove, look, lookAgain, placeOf, view, type Look, type Move } from "./state";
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

function Panel({ chat }: { chat: string }) {
  useTick();
  const l = look.use(), v = view.use(), [err, setErr] = useState(""), [busy, setBusy] = useState(""), [typing, setTyping] = useState(false);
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
    <section class="cp" aria-label={`${l.bot}'s computer`} onKeyDown={(e) => { if (e.key === "Escape" && !e.defaultPrevented) { halt(e); closeView(); document.getElementById("chat-computer")?.focus(); } }}>
      <header class="cp-head">
        <div class="cp-name"><b>{l.bot}'s computer</b><span class={"cp-by by-" + (l.on ? l.by || "free" : "off")} role="status">{wordOf(l)}</span></div>
        <Care chat={chat} l={l} say={setErr} />
        <button type="button" class="icon cp-big" aria-label={v.big ? "Make it smaller" : "Make it bigger"} title={v.big ? "Beside the chat" : "Over the whole window"} onClick={() => view.set({ ...v, big: !v.big })}>{v.big ? Shrink : Grow}</button>
        <button type="button" class="icon" aria-label="Close" title="Close (Esc)" onClick={closeView}>{X}</button>
      </header>
      {ask && <div class="cp-ask" role="note"><p><b>{ask.title}</b> {ask.text}</p><button type="button" class="pill main" onClick={() => void done()}>{Check}I'm done</button></div>}
      <div class="cp-stage">
        <Screen chat={chat} l={l} say={setErr} />
        {!l.on && (
          <div class="cp-off">
            {l.preparing ? <><b>Being set up on your server</b><p>This happens once and takes a few minutes.</p></>
              : <><b>It's off</b><p>It turns on when {l.bot} needs it. Its sign-ins are kept.</p><button type="button" class="pill main" disabled={!!busy} onClick={() => void run("start")}>{busy === "start" ? "Turning on…" : "Turn it on"}</button></>}
          </div>
        )}
      </div>
      <CardFold face={typing && mine ? "type" : "none"}>{typing && mine ? <TypeLine chat={chat} say={setErr} /> : <span />}</CardFold>
      <footer class="cp-foot">
        {l.on && (mine
          ? <button type="button" class="pill main" disabled={!!busy} onClick={() => void run("give")}>Hand back</button>
          : <button type="button" class="pill main" disabled={!!busy} onClick={() => void run("take")}>{Hand}{busy === "take" ? `Waiting for ${l.bot}…` : "Take control"}</button>)}
        {mine && <button type="button" class={"pill" + (typing ? " on" : "")} aria-pressed={typing} onClick={() => setTyping(!typing)}>{Keys}Type a line</button>}
        <p role={err ? "alert" : undefined} class={err ? "bad" : ""}>{err || (mine ? `${l.bot} waits until you hand it back.` : "")}</p>
      </footer>
    </section>
  );
}

/** Beside the chat where there is room, over it where there is none. */
export function ComputerSide() {
  const v = view.use(), l = look.use(), nav = useStore("nav"), aside = useRef<HTMLDivElement>(null);
  const chat = nav.view === "chat" ? nav.chat || "" : "", open = !!chat && v.chat === chat && l.has && l.chat === chat;
  const [stays, setStays] = useState(open);
  useEffect(() => { void lookAgain(chat); }, [chat]);
  useEffect(() => { if (v.chat && v.chat !== chat) closeView(); }, [chat]);
  if (open && !stays) setStays(true);
  useLayoutEffect(() => {
    const el = aside.current?.parentElement;
    el?.classList.toggle("on", open);
    el?.classList.toggle("big", open && v.big);
    if (open || !stays) return;
    const t = setTimeout(() => setStays(false), still() ? 0 : 180);
    return () => clearTimeout(t);
  }, [open, v.big, stays]);
  return <div class="cp-in" ref={aside} inert={!open}>{stays && <Panel key={v.chat || "last"} chat={v.chat || l.chat} />}</div>;
}
