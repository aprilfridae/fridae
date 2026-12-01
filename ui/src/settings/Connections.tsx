/* Settings, Connections: each AI with whether it is found on this computer, who is signed in and what it needs from
   you; more accounts; Fridae's own OpenCode sign-in. (GitHub, Roblox Studio, Blender, the promo engine and the full
   check are on Tools.) */
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { cell, store, useStore, type Ai } from "../store";
import { host } from "../host";
import { accError, elsewhereSaid, linkLine, noticeOf, openCodeSignIn, openLink, pressAccount, pressAccountAt, pressOpenCode, pressSignIn, pressSignInAt, signInLine, signInOf, signOutAt } from "../ai";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { Switch } from "../ui/Switch";
import { Press } from "../ui/Press";
import { AiLogo } from "../ui/AiLogo";
import { at, nameOf, troubleOf } from "../remote/route";

/* one Add or Remove at a time: the rows move up when one is removed, so a second click must never land on the next
   account's Remove while the first is still on its way (and for a moment after, for a double click's second half) */
const accBusy = cell(false);
const SignIn = ({ ai, label, action, busy, main }: { ai: string; label: string; action: string; busy?: boolean; main?: boolean }) =>
  <Press cls={main ? "pill sm main" : undefined} disabled={busy} onPress={() => (ai === "opencode" ? pressOpenCode(action) : pressSignIn(ai, action))}>{label}</Press>;

/* The box for what a sign-in's page shows (Claude's code; for Gemini the code, or the address of the page Google ends
   on), sent to the tool that waits for it, and to nothing else. Done is pressed, or Enter. */
function PasteBox({ done }: { done: (text: string) => unknown }) {
  const [text, setText] = useState("");
  const send = async () => { if (text.trim()) await done(text); };
  return (
    <span class="wg-paste">
      <input class="field" type="text" autocomplete="off" spellcheck={false} maxLength={4096} placeholder="Paste it here" aria-label="What the sign-in page showed" value={text}
        onInput={(e) => setText((e.target as HTMLInputElement).value)} onKeyDown={(e) => { if (e.key === "Enter") send(); }} />
      <Press disabled={!text.trim()} onPress={send}>Done</Press>
    </span>
  );
}
/* the code a sign-in's page asks for, big enough to read across, with Copy */
function Code({ code }: { code: string }) {
  const [copied, setCopied] = useState("");
  const copy = async () => {
    let ok = false; try { ok = !!(await api("/api/copy", { text: code })).ok; } catch (e) {}
    setCopied(ok ? "Copied" : "Could not copy"); setTimeout(() => setCopied(""), 1500);
  };
  return <><span class="wg-code">{code}</span><button class="pill sm" onClick={copy}>{copied || "Copy code"}</button></>;
}
/* Who's signed in where, one computer at a time: a row of tabs (this computer, then each paired one), and under it
   that computer's AIs, one row each: its mark, its name, the account signed in (or what it lacks), the accounts'
   round initials, and what can be pressed (Install, Sign in, + Add account). Added accounts sit under their AI's row,
   each with Remove. What a sign-in needs from you (the link to open, a code, the box for what its page showed,
   Cancel) opens below the row it belongs to, growing out of it. A tab has a dot when something there needs you. */

/* the AIs a computer offers, in this order: this computer's list (ALL_AIS in index.html), with the ones this computer
   leaves out but that one offers (Cursor on a Linux server, seen from a Windows PC), and ChatGPT. ChatGPT is not in
   ALL_AIS: that list is also the chats' AI picker, which offers no ChatGPT yet; its sign-in and install work, so it
   has its row here only. */
const ORDER = ["claude", "gemini", "cursor", "opencode", "chatgpt"];
const MORE_AIS: Record<string, Ai> = {
  cursor: ["cursor", "Cursor", "the Cursor Agent tool", "Install the Cursor Agent command-line tool from cursor.com/cli."],
  chatgpt: ["chatgpt", "ChatGPT", "OpenAI's Codex tool", "Install Codex from chatgpt.com/codex, then sign in to it here."],
};
function aisOf(a: any, mine: Ai[]): Ai[] {
  const offered: string[] = Array.isArray(a && a.offered) ? a.offered : mine.map((x) => x[0]);
  const known = (id: string) => mine.find((x) => x[0] === id) || MORE_AIS[id];
  const ids = [...ORDER, ...mine.map((x) => x[0]).filter((id) => !ORDER.includes(id))];
  return ids.filter((id) => offered.includes(id) && known(id)).map((id) => known(id)!);
}
const waitingIn = (x: any) => !!x && (x.login || {}).state === "waiting";
/* whether a computer has something that needs you: an installed AI (or an added account) not signed in, or a
   sign-in waiting */
export function needsYou(a: any): boolean {
  if (!a) return false;
  const have = a.installed || {}, si = a.sign_in || {};
  if (have.opencode && waitingIn(a.opencode)) return true;
  return Object.keys(si).some((id) => { const s = si[id]; return !!have[id.split(":")[0]] && !!s && !!s.offered && (s.state === "out" || waitingIn(s)); });
}
const HUES = ["a1", "a2", "a3", "a4"];
const hue = (w: string) => HUES[[...w].reduce((n, c) => (n * 31 + c.charCodeAt(0)) >>> 0, 7) % HUES.length];
const Av = ({ who }: { who: string }) => <span class={"wg-av " + hue(who)} aria-hidden="true">{(who.match(/[a-z0-9]/i) || ["?"])[0].toUpperCase()}</span>;
const Avs = ({ who }: { who: string[] }) => (who.length ? <span class="wg-avs" title={who.join("\n")}>{who.slice(0, 3).map((w) => <Av who={w} />)}</span> : null);
const Dots = () => <span class="pair-dots" aria-hidden="true"><i></i><i></i><i></i></span>;

/* Something opening below a row: it grows out of the row (its height from nothing to its own), and shrinks back
   into it when there is nothing more to say, showing what it said while it does. */
function Grow({ children }: { children?: any }) {
  const has = children !== null && children !== undefined && children !== false;
  const kept = useRef<any>(null), [, redo] = useState(0);
  if (has) kept.current = children;
  const shut = (e: Event) => { if (e.target === e.currentTarget && !has && kept.current) { kept.current = null; redo((n) => n + 1); } };
  return <div class={"wg-grow" + (has ? " open" : "")} onTransitionEnd={shut}><div class="wg-grow-in">{has ? children : kept.current}</div></div>;
}

/* A sign-in on another computer, finished from here (under the row of the AI or account it is for): what to do on the
   sign-in page, its code, the box for what the page showed, Open the sign-in page (in this computer's browser) and
   Cancel; or what the last press said; or why the last sign-in did not finish. Nothing to say: null. */
function stepsAt(m: string, id: string, a: any, act: (id: string, action: string, text?: string) => unknown) {
  const said = elsewhereSaid.get()[m + "|" + id];
  const oc = id === "opencode", s = (oc ? a.opencode : (a.sign_in || {})[id]) || {}, login = s.login || {};
  if (login.state === "waiting" && (oc || login.link)) {
    const l = oc ? { ...login, link: true } : login;
    return (
      <div class="wg-steps" role="status">
        <span>{linkLine(id, l, true)}</span>
        {l.code && l.url && <Code code={l.code} />}
        {l.paste && l.url && !l.pasted && <PasteBox done={(text) => act(id, "paste", text)} />}
        {l.url && <Press cls="pill sm main" onPress={() => openLink(l.url)}>Open the sign-in page</Press>}
        <Press onPress={() => act(id, "cancel")}>Cancel</Press>
      </div>
    );
  }
  if (said && said.text) return (
    <div class="wg-steps" role="status"><span>{said.text}</span>{said.confirm && <Press onPress={() => act(id, "sure")}>Sign in anyway</Press>}</div>
  );
  if (!oc && login.state === "failed" && s.state === "out") return (
    <div class="wg-steps" role="status"><span>{"The sign-in did not finish" + (login.message ? ": " + login.message + (/[.!?]$/.test(login.message) ? "" : ".") : ".") + " Press Sign in to try again."}</span></div>
  );
  return null;
}
/* what this computer's own sign-in needs from you now, under its row: one line and its buttons (and, signing in the
   link way, the box for what the page showed). A plain "Not signed in." is the row's own Sign in: not said again. */
function stepsHere(id: string) {
  const n = noticeOf(id);
  if (!n || n.text === "Not signed in." || (id === "opencode" && n.text.startsWith("Free models only"))) return null;
  const login = id === "opencode" ? {} : signInOf(id).login || {};
  const paste = login.state === "waiting" && login.link && login.paste && login.url && !login.pasted;
  const done = async (text: string) => { await api("/api/signin", { ai: id, action: "paste", text }); await host.refresh(); };
  return (
    <div class="wg-steps" role="status">
      <span>{n.text}</span>{paste && <PasteBox done={done} />}
      {n.buttons.map(([label, action]) => <SignIn ai={id} label={label} action={action} main={action === "open" || action === "login" || action === "sure"} />)}
    </div>
  );
}

/* One row: the AI's (or an added account's) mark, name, line, initials and buttons, and what opens below it. */
function Row(p: { id: string; mark: any; name: string; line: any; title?: string; who?: string[]; act?: any; steps?: any; sub?: boolean }) {
  return (
    <div class={"wg-unit" + (p.sub ? " sub" : "")} data-ai={p.sub ? undefined : p.id} data-account={p.sub ? p.id : undefined}>
      <div class="wg-row">
        {p.mark}
        <span class="wg-nm" title={p.title}><b>{p.name}</b><small>{p.line}</small></span>
        {p.who && <Avs who={p.who} />}
        {p.act && <span class="wg-act">{p.act}</span>}
      </div>
      <Grow>{p.steps || null}</Grow>
    </div>
  );
}
type On = { m: string; a: any; act: (id: string, action: string, text?: string) => unknown; go?: (ais: string[]) => void; busy: boolean; again: () => void };

/* Not installed: Install runs the AI's maker's own installer on that computer (one at a time, in the background); while
   it runs the row says so, and one that did not work says why below it, with Try again. */
function NotInstalled({ ai, on }: { ai: Ai; on: On }) {
  const [id, name, , how] = ai, i = on.a.install || {}, done = (i.done || {})[id], failed = !!done && !done.ok;
  const mark = <span class="wg-mark"><AiLogo ai={id} size={16} /></span>;
  if (i.now === id || (i.waiting || []).includes(id)) return <Row id={id} mark={mark} name={name} line={<><Dots />{i.now === id ? "Installing..." : "Waiting to install"}</>} />;
  const can = !!on.go && (i.can || []).includes(id);
  return <Row id={id} mark={mark} name={name} line={failed ? "Didn't install" : "Not installed"} title={!on.m && !failed ? how || undefined : undefined}
    act={can && <button class="pill sm" onClick={() => on.go!([id])}>{failed ? "Try again" : "Install"}</button>}
    steps={failed && done.note ? <div class="wg-steps"><span>{done.note}</span></div> : null} />;
}
/* Fridae's own OpenCode sign-in (OpenCode's device sign-in; free models work without it). Your own OpenCode is never
   changed. */
function OpenCode({ on }: { on: On }) {
  const here = !on.m, oc = on.a.opencode || {}, signed: string[] = oc.signed_in || [], waiting = waitingIn(oc);
  const mark = <span class="wg-mark"><AiLogo ai="opencode" size={16} /></span>;
  const s = here ? openCodeSignIn() : null, steps = here ? stepsHere("opencode") : stepsAt(on.m, "opencode", on.a, on.act);
  /* `checked`: a check was tried and could not tell (OpenCode did not answer); it is tried again every minute */
  const unsure = oc.known === false && !!oc.checked, settled = oc.known !== false || unsure;
  const line = waiting ? <><Dots />Signing in...</> : signed.length ? signed.join(", ") : oc.pending ? "Signed in"
    : unsure ? "Couldn't check the sign-in just now. Fridae tries again every minute." : oc.known === false ? "Checking the sign-in..." : "Free models only";
  const act = waiting || oc.pending ? null
    : here ? (signed.length ? (!s!.buttons.length && <SignIn ai="opencode" label="Sign in again" action="login" busy={on.busy} />) : settled && !steps && <SignIn ai="opencode" label="Sign in" action="login" main />)
    : !signed.length && settled && <Press cls="pill sm main" onPress={() => on.act("opencode", "login")}>Sign in</Press>;
  return <Row id="opencode" mark={mark} name="OpenCode" line={line} title="Fridae's own OpenCode sign-in. Your own OpenCode is never changed." act={act}
    steps={steps} />;
}
/* An added account, under its AI's row: who is signed in to it (or what it needs), and Remove. */
function Added({ ai, x, on }: { ai: string; x: any; on: On }) {
  const here = !on.m, id = x.id, s = (on.a.sign_in || {})[id] || {}, waiting = waitingIn(s);
  const line = here ? signInLine(id) : { text: "", buttons: [] as [string, string][] };
  const text = x.changed ? "Fridae has stopped using this account: its keychain settings were changed from outside Fridae. Check that your own Gemini sign-in still works, then remove this account and add it again."
    : x.broken ? "Fridae does not use this account: its folder was changed from outside, or its keychain could not be opened. Remove it and add it again."
    : here && line.text ? line.text
    : waiting ? "Signing in..."
    : s.state === "in" && s.same ? "Signed in as " + s.who + ", the same account as one above it, so it adds no usage. Remove it, sign out of that account in your browser, and add another."
    : s.state === "in" && s.by_key ? "A key or token on " + (here ? "this computer" : "that computer") + " signs it in, not an account of its own, so chats do not move to it."
    : s.state === "in" ? "Signed in" + (s.who ? " as " + s.who : "") + "." + (x.used ? " Out of usage for now." : "")
    : s.state === "out" ? "Not signed in."
    : s.checked ? "Could not check this account just now. Fridae tries again every few minutes."
    : "Checking the sign-in...";
  const usable = !x.broken && !x.changed;
  const signIn = !usable ? null
    : here ? line.buttons.map(([label, action]) => <SignIn ai={id} label={label} action={action} busy={on.busy} />)
    : s.state === "out" && s.offered && !waiting && <Press onPress={() => on.act(id, "login")}>Sign in</Press>;
  const mark = s.state === "in" ? <Av who={s.who || "Account " + x.n} /> : <span class="wg-av none" aria-hidden="true">{x.n}</span>;
  return <Row sub id={id} mark={mark} name={"Account " + x.n} line={text}
    act={<>{signIn}{!waiting && <button class="pill sm" disabled={on.busy} onClick={() => account(on.m, ai, "remove", x.name, on.again)}>Remove</button>}</>}
    steps={here ? null : stepsAt(on.m, id, on.a, on.act)} />;
}
/* Claude, Gemini, Cursor or ChatGPT on one computer: the account signed in there (with how many more), Sign in when
   none is, + Add account for one that can have more; its added accounts under it. */
function AiRow({ ai, on }: { ai: Ai; on: On }) {
  const [id, name] = ai, here = !on.m, a = on.a;
  /* (before any early return: a row keeps the same hooks whatever it shows) */
  const [ask, setAsk] = useState(""), [outSaid, setOutSaid] = useState({ k: "", t: "" });
  if (!(a.installed || {})[id]) return <NotInstalled ai={ai} on={on} />;
  if (id === "opencode") return <OpenCode on={on} />;
  const si = a.sign_in || {}, s = si[id], acc = (a.accounts || {})[id] || {}, list: any[] = acc.accounts || [], waiting = waitingIn(s);
  const others = list.map((x) => si[x.id]).filter((x) => x && x.state === "in").map((x) => x.who || "another account");
  const mine = s && s.state === "in" ? s.who || "" : null;
  const line = !s ? "Installed. It doesn't say which account."
    : waiting ? <><Dots />Signing in...</>
    : mine !== null ? (mine || "Signed in") + (others.length ? " + " + others.length + " more" : "")
    : s.state === "out" ? "Not signed in"
    : "Checking...";
  const steps = here ? stepsHere(id) : stepsAt(on.m, id, a, on.act);
  const notes = [here ? accError[id] : "", here && (acc.left || []).length ? "A removed account's folder could not be deleted and may still hold its sign-in. Delete it yourself: " + acc.left.join(", ") : "",
    mine !== null && !acc.offered && acc.why_not ? acc.why_not : ""].filter(Boolean);
  const signIn = s && s.state === "out" && s.offered && !waiting
    && (here ? !steps && <SignIn ai={id} label="Sign in" action="login" main /> : !(elsewhereSaid.get()[on.m + "|" + id] || {}).confirm && <Press cls="pill sm main" onPress={() => on.act(id, "login")}>Sign in</Press>);
  const add = mine !== null && acc.offered && list.length < (acc.most || 20)
    && <button class="pill sm wg-add" disabled={on.busy} onClick={() => account(on.m, id, "add", "", on.again)}>+ Add account</button>;
  /* Sign out on the AI's own account: asks first, under the row (it signs that computer's terminal out too) */
  const where = here ? "this computer" : nameOf(on.m), key = on.m + "|" + id;
  const asking = ask === key, outText = outSaid.k === key ? outSaid.t : "";
  const out = mine !== null && s.sign_out && !waiting
    && <button class="pill sm" aria-expanded={asking ? "true" : "false"} onClick={() => { setOutSaid({ k: "", t: "" }); setAsk(asking ? "" : key); }}>Sign out</button>;
  const sure = asking && <div class="wg-steps" role="group" aria-label={"Sign out of " + name}>
    <span>{"Sign " + (mine || "this account") + " out of " + name + " on " + where + "? Everything there that uses " + name + " is signed out too, the terminal included."}</span>
    <Press cls="pill sm danger" onPress={async () => { const t = await signOutAt(on.m, id); setAsk(""); setOutSaid({ k: key, t }); if (here) await host.refresh(); else on.again(); }}>Sign out</Press>
    <button class="pill sm" onClick={() => setAsk("")}>Cancel</button></div>;
  const outNote = outText && <div class="wg-steps" role="status"><span>{outText}</span></div>;
  return (
    <div class="wg-ai" data-ai={id}>
      <Row id={id} mark={<span class="wg-mark"><AiLogo ai={id} size={16} /></span>} name={name} line={line} who={mine !== null ? [mine || "Signed in", ...others] : []}
        act={(signIn || out || add) && <>{signIn}{out}{add}</>}
        steps={steps || notes.length || sure || outNote ? <>{sure}{outNote}{steps}{notes.map((t) => <div class="wg-steps"><span>{t}</span></div>)}</> : null} />
      {list.length > 0 && <div class="wg-subs">{list.map((x) => <Added key={x.id} ai={id} x={x} on={on} />)}</div>}
    </div>
  );
}

/* The computers' tabs, on one line (scrolling only when there are very many); the highlight slides to the one picked. */
function Tabs({ comps, cur, pick }: { comps: { id: string; name: string; dot: boolean; off: boolean }[]; cur: string; pick: (id: string) => void }) {
  const list = useRef<HTMLDivElement>(null), hi = useRef<HTMLSpanElement>(null), placed = useRef(false);
  /* (slid to a tab picked; put straight there the first time, and when the page's width changes) */
  const place = (slide: boolean) => {
    const l = list.current, h = hi.current, on = l && (l.querySelector(".wg-tab.on") as HTMLElement | null);
    if (!l || !h || !on) return;
    if (!slide) h.style.transition = "none";
    h.style.width = on.offsetWidth + "px"; h.style.transform = "translateX(" + on.offsetLeft + "px)";
    if (!slide) { void h.offsetWidth; h.style.transition = ""; }
    placed.current = true;
    if (l.scrollWidth > l.clientWidth) on.scrollIntoView({ block: "nearest", inline: "nearest" });
  };
  useLayoutEffect(() => place(placed.current));
  useEffect(() => {
    if (typeof ResizeObserver !== "function" || !list.current) return;
    /* the page's width changed: straight there (nothing to watch slide); a tab's own size changed (a dot came or
       went): it slides with it */
    let w = list.current.clientWidth;
    const ro = new ResizeObserver(() => { const now = list.current ? list.current.clientWidth : w; place(now === w); w = now; });
    ro.observe(list.current);
    list.current.querySelectorAll(".wg-tab").forEach((t) => ro.observe(t));
    return () => ro.disconnect();
  }, [comps.map((c) => c.id + c.name).join("|")]);
  const key = (e: KeyboardEvent) => {
    const i = comps.findIndex((c) => c.id === cur), n = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
    if (!n) return;
    e.preventDefault();
    const next = comps[(i + n + comps.length) % comps.length];
    pick(next.id);
    requestAnimationFrame(() => { const b = list.current && (list.current.querySelector(".wg-tab.on") as HTMLElement | null); if (b) b.focus(); });
  };
  return (
    <div class="wg-tabs" role="tablist" aria-label="Computers" ref={list} onKeyDown={key}>
      <span class="wg-tab-hi" ref={hi} aria-hidden="true"></span>
      {comps.map((c) => (
        <button key={c.id} class={"wg-tab" + (c.id === cur ? " on" : "") + (c.off ? " off" : "")} role="tab" aria-selected={c.id === cur} tabIndex={c.id === cur ? 0 : -1} data-m={c.id} onClick={() => pick(c.id)}
          title={c.off ? c.name + " is offline" : c.dot ? "Something on " + c.name + " needs you" : undefined}>
          {c.dot && <span class={"wg-dot" + (c.off ? " off" : "")} aria-hidden="true"></span>}<span class="wg-tab-name" data-t={c.name}><span>{c.name}</span></span>
        </button>
      ))}
    </div>
  );
}
/* The list under the tabs: whenever its height changes (another computer picked, or its AIs arriving after
   "Checking..."), the box moves from the height it shows now to the new one, so nothing jumps, even when you pick
   again halfway through. Switching computers keeps each AI's row where it is: a row that reads the same on both stays
   exactly as it was, and only a row that reads differently (or is new) fades its new content in. Nothing is drawn
   twice, so no text ever overlaps. With reduced motion it just changes. */
function Pane({ k, children }: { k: string; children: any }) {
  const box = useRef<HTMLDivElement>(null), inner = useRef<HTMLDivElement>(null);
  const last = useRef(0), t = useRef<any>(0), seen = useRef<Map<string, string>>(new Map()), was = useRef<string | null>(null);
  const still = () => matchMedia("(prefers-reduced-motion: reduce)").matches;
  const free = () => { clearTimeout(t.current); if (box.current) box.current.style.height = ""; };
  const grow = (to: number) => {
    const b = box.current; if (!b) return;
    const from = b.style.height ? b.getBoundingClientRect().height : last.current;
    last.current = to;
    if (!from || Math.abs(from - to) < 0.5 || still()) { free(); return; }
    b.style.transition = "none"; b.style.height = from + "px"; void b.offsetHeight;
    b.style.transition = ""; b.style.height = to + "px";
    clearTimeout(t.current); t.current = setTimeout(free, 700);
  };
  useEffect(() => {
    const b = box.current; if (!b) return;
    const end = (e: TransitionEvent) => { if (e.target === b && e.propertyName === "height") free(); };
    b.addEventListener("transitionend", end);
    return () => { b.removeEventListener("transitionend", end); clearTimeout(t.current); };
  }, []);
  /* after every change: on a switch, the rows that read differently fade in; then what each row reads is kept */
  useLayoutEffect(() => {
    const i = inner.current; if (!i) return;
    const rows = Array.from(i.children) as HTMLElement[];
    const id = (r: HTMLElement, n: number) => r.dataset.ai || r.className + ":" + n;
    if (was.current !== null && was.current !== k && !still()) {
      rows.forEach((r, n) => {
        if (seen.current.get(id(r, n)) === r.textContent) return;
        r.classList.remove("wg-fresh"); void r.offsetWidth; r.classList.add("wg-fresh");
        r.addEventListener("animationend", () => r.classList.remove("wg-fresh"), { once: true });
      });
    }
    was.current = k;
    seen.current = new Map(rows.map((r, n) => [id(r, n), r.textContent || ""]));
  });
  useLayoutEffect(() => {
    const i = inner.current; if (!i) return;
    grow(i.offsetHeight);
    if (typeof ResizeObserver !== "function") return;
    const ro = new ResizeObserver(() => { if (inner.current) grow(inner.current.offsetHeight); });
    ro.observe(i);
    return () => ro.disconnect();
  }, []);
  return <div class="wg-pane" ref={box}><div class="wg-list" ref={inner} role="tabpanel">{children}</div></div>;
}

/* one Add or Remove at a time, here or on another computer (see accBusy) */
async function account(m: string, ai: string, action: string, name: string, after?: () => void) {
  if (accBusy.get()) return;
  accBusy.set(true);
  try { await (m ? pressAccountAt(m, ai, action, name) : pressAccount(ai, action, name)); if (after) after(); }
  finally { accBusy.poke(); setTimeout(() => accBusy.set(false), 600); }
}
/* the other computers' status, read while this page is open (each one's GET /api/status, through /m/<machine>/) */
function useTheirs(ms: { id: string; online: boolean }[], fast: boolean, again: number) {
  const [theirs, setTheirs] = useState<Record<string, any>>({});
  const open = useStore((s) => s.settings.open);   /* (read again as soon as Settings opens) */
  const key = (open ? "o" : "c") + ms.map((m) => m.id + (m.online ? "+" : "-")).join(",") + (fast ? "!" : "") + again;
  useEffect(() => {
    let live = true;
    /* (not while Settings is closed or the window is hidden: nobody sees the answer) */
    const read = () => { if (document.hidden || !store.get().settings.open) return; ms.filter((m) => m.online).forEach(async (m) => {
      let r: any = null; try { r = await api(at(m.id, "/api/status")); } catch (e) {}
      if (live && r && r.ai) setTheirs((t) => ({ ...t, [m.id]: r.ai }));
    }); };
    read(); const t = setInterval(read, fast ? 3000 : 15000);
    return () => { live = false; clearInterval(t); };
  }, [key]);
  return theirs;
}
/* the computer whose AIs are shown ("" this one), kept while Settings is open and closed again */
const shown = cell("");
function Ais() {
  const status = useStore((s) => s.status), ais = useStore((s) => s.ais), machines = useStore((s) => s.machines), busy = accBusy.use();
  useStore((s) => s.here);   /* this computer's name, when it is renamed */
  const [again, setAgain] = useState(0), [said, setSaid] = useState("");
  /* (read every few seconds while one is installing or signing in over there) */
  const busyAt = (a: any) => !!(a && ((a.install && (a.install.now || (a.install.waiting || []).length))
    || Object.values(a.sign_in || {}).some(waitingIn) || waitingIn(a.opencode)));
  elsewhereSaid.use();
  const sel = shown.use();
  const mine = status.ai || {};
  const theirs = useTheirs(machines, Object.values(theirsSeen).some(busyAt), again);
  theirsSeen = theirs;
  if (!("ai" in status)) return <div class="wg" id="ai-list"></div>;
  /* Install: one AI at a time, only the ones you press (no "install everything": no programs for plans you don't
     have), here or on a paired computer */
  const installOn = (machine: string) => async (list: string[]) => {
    setSaid("");
    let r: any = null; try { r = await api(machine ? at(machine, "/api/ais/install") : "/api/ais/install", { ais: list }); } catch (e) {}
    if (!r || !r.ok) setSaid((r && r.error) || "Couldn't start the installer. Try again.");
    else if ((r.not_here || []).length) setSaid(r.not_here.join(" "));
    if (machine) setAgain((n) => n + 1); else await host.refresh();
  };
  /* a sign-in on another computer, pressed here: then that computer's status is read again at once */
  const signInOn = (machine: string) => async (id: string, action: string, text?: string) => { await pressSignInAt(machine, id, action, text); setAgain((n) => n + 1); };
  const comps = [{ id: "", name: nameOf(""), dot: needsYou(mine), off: false },
    ...machines.map((m) => ({ id: m.id, name: m.name, dot: !m.online || needsYou(theirs[m.id]), off: !m.online }))];
  const cur = comps.some((c) => c.id === sel) ? sel : "";
  const m = machines.find((x) => x.id === cur), a = cur ? theirs[cur] : mine;
  const on: On = { m: cur, a, act: cur ? signInOn(cur) : (id: string, action: string) => pressSignIn(id, action), go: !cur || (m && m.online) ? installOn(cur) : undefined, busy, again: () => setAgain((n) => n + 1) };
  const trouble = cur ? troubleOf(cur) : "";
  const body = cur && (!m || !m.online || trouble) ? <p class="wg-off">{nameOf(cur) + (trouble === "unpaired" ? " needs pairing again. Pair it in Settings, Other computers, to see its AIs." : trouble === "changed" ? "'s identity changed, so Fridae doesn't talk to it. Pair it again in Settings, Other computers." : " is offline. Its AIs show here when it's back.")}</p>
    : !a ? <p class="wg-off"><Dots />{"Checking " + nameOf(cur) + "..."}</p>
    : aisOf(a, ais).map((x) => <AiRow key={x[0]} ai={x} on={on} />);
  return (
    <div class="wg" id="ai-list" data-m={cur}>
      {machines.length > 0 && <Tabs comps={comps} cur={cur} pick={(id) => shown.set(id)} />}
      <Pane k={cur}>{body}</Pane>
      {said && <p class="wg-said" role="status">{said}</p>}
    </div>
  );
}
/* the other computers' last status, for the poll's pace (fast while one of them is installing) */
let theirsSeen: Record<string, any> = {};
export function Connections() {
  const status = useStore((s) => s.status);
  return (
    <>
      <Group id="set-ais" find="claude gemini chatgpt cursor opencode account sign in" title="AIs">
        <Ais />
        <SettingsRow id="set-env-keys" find="api key environment billing" title="Use API keys from my environment" labelFor="env-keys" desc="Off: an AI signed in with your plan is never billed to an API key set on this computer."
          more="Off: an AI signed in with your plan is never billed to an API key set on this computer, such as ANTHROPIC_API_KEY. Turn it on if you sign in with a key or a company gateway. It covers Claude, Cursor and ChatGPT; OpenCode never gets these keys, since each one would add a provider billed to it."
          ctl={<Switch id="env-keys" on={!!status.env_keys} onChange={async (on) => { await api("/api/env-keys", { on }); await host.refresh(); }} />} />
      </Group>
    </>
  );
}
