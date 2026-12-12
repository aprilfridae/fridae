/* Settings, Connections: AIs, sign-in status, extra accounts, and OpenCode sign-in per computer. */
import { useEffect, useState } from "preact/hooks";
import { api } from "../api";
import { cell, store, useStore, type Ai } from "../store";
import { host } from "../host";
import { accError, elsewhereSaid, linkLine, noticeOf, openCodeSignIn, openLink, pressAccount, pressAccountAt, pressOpenCode, pressSignIn, pressSignInAt, signInLine, signInOf, signOutAt } from "../ai";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { Switch } from "../ui/Switch";
import { CopyBtn, Press } from "../ui/controls";
import { AiLogo } from "../ui/AiLogo";
import { SlideTabs } from "../ui/SlideTabs";
import { Grow, hueOf, initialOf, MorphPane } from "../ui/MorphPane";
import { at, nameOf, troubleOf } from "../remote/route";

const accBusy = cell(false);
const SignIn = ({ ai, label, action, busy, main }: { ai: string; label: string; action: string; busy?: boolean; main?: boolean }) =>
  <Press cls={main ? "pill sm main" : undefined} disabled={busy} onPress={() => (ai === "opencode" ? pressOpenCode(action) : pressSignIn(ai, action))}>{label}</Press>;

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

const Code = ({ code }: { code: string }) => <><span class="wg-code">{code}</span><CopyBtn text={code} label="Copy code" /></>;

const ORDER = ["claude", "gemini", "chatgpt", "cursor", "opencode"];
const MORE_AIS: Record<string, Ai> = {
  cursor: ["cursor", "Cursor", "the Cursor Agent tool", "Install the Cursor Agent command-line tool from cursor.com/cli."],
  chatgpt: ["chatgpt", "ChatGPT", "OpenAI's Codex tool", "Install Codex from chatgpt.com/codex, then sign in to it here."],
};
function aisOf(a: any, mine: Ai[]): Ai[] {
  const offered: string[] = Array.isArray(a?.offered) ? a.offered : mine.map((x) => x[0]);
  const known = (id: string) => mine.find((x) => x[0] === id) || MORE_AIS[id];
  const ids = [...ORDER, ...mine.map((x) => x[0]).filter((id) => !ORDER.includes(id))];
  return ids.filter((id) => offered.includes(id) && known(id)).map((id) => known(id)!);
}
const waitingIn = (x: any) => !!x && (x.login || {}).state === "waiting";
export function needsYou(a: any): boolean {
  if (!a) return false;
  const have = a.installed || {}, si = a.sign_in || {};
  if (have.opencode && waitingIn(a.opencode)) return true;
  return Object.keys(si).some((id) => { const s = si[id]; return !!have[id.split(":")[0]] && !!s?.offered && (s.state === "out" || waitingIn(s)); });
}
const Av = ({ who }: { who: string }) => <span class={"wg-av " + hueOf(who)} aria-hidden="true">{initialOf(who)}</span>;
const Avs = ({ who }: { who: string[] }) => (who.length ? <span class="wg-avs" title={who.join("\n")}>{who.slice(0, 3).map((w) => <Av who={w} />)}</span> : null);
const Dots = () => <span class="pair-dots" aria-hidden="true"><i /><i /><i /></span>;
const Mark = ({ ai }: { ai: string }) => <span class="wg-mark"><AiLogo ai={ai} size={16} /></span>;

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
  if (said?.text) return <div class="wg-steps" role="status"><span>{said.text}</span>{said.confirm && <Press onPress={() => act(id, "sure")}>Sign in anyway</Press>}</div>;
  if (!oc && login.state === "failed" && s.state === "out") {
    return <div class="wg-steps" role="status"><span class="coffee-inline">{"The sign-in did not finish" + (login.message ? ": " + login.message + (/[.!?]$/.test(login.message) ? "" : ".") : ".") + " Press Sign in to try again."}</span></div>;
  }
  return null;
}

function stepsHere(id: string) {
  const n = noticeOf(id);
  if (!n || n.text === "Not signed in." || (id === "opencode" && n.text.startsWith("Free models only"))) return null;
  const login = id === "opencode" ? {} : signInOf(id).login || {};
  const hasCode = login.state === "waiting" && login.link && !!login.code && !!login.url;
  const paste = login.state === "waiting" && login.link && login.paste && login.url && !login.pasted;
  const done = async (text: string) => { await api("/api/signin", { ai: id, action: "paste", text }); await host.refresh(); };
  return (
    <div class="wg-steps" role="status">
      <span class={login.state === "failed" ? "coffee-inline" : ""}>{hasCode ? linkLine(id, login, true) : n.text}</span>
      {hasCode && <Code code={login.code} />}
      {paste && <PasteBox done={done} />}
      {n.buttons.map(([label, action]) => <SignIn ai={id} label={label} action={action} main={action === "open" || action === "login" || action === "sure"} />)}
    </div>
  );
}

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

function NotInstalled({ ai: [id, name, , how], on }: { ai: Ai; on: On }) {
  const i = on.a.install || {}, done = (i.done || {})[id], failed = !!done && !done.ok;
  if (i.now === id || (i.waiting || []).includes(id)) return <Row id={id} mark={<Mark ai={id} />} name={name} line={<><Dots />{i.now === id ? "Installing..." : "Waiting to install"}</>} />;
  const can = !!on.go && (i.can || []).includes(id);
  return <Row id={id} mark={<Mark ai={id} />} name={name} line={failed ? "Didn't install" : "Not installed"} title={!on.m && !failed ? how || undefined : undefined}
    act={can && <button class="pill sm" onClick={() => on.go!([id])}>{failed ? "Try again" : "Install"}</button>}
    steps={failed && done.note ? <div class="wg-steps"><span class="coffee-inline">{done.note}</span></div> : null} />;
}

function OpenCode({ on }: { on: On }) {
  const here = !on.m, a = on.a, oc = a.opencode || {}, signed: string[] = oc.signed_in || [], waiting = waitingIn(oc);
  const si = a.sign_in || {}, acc = (a.accounts || {}).opencode || {}, list: any[] = acc.accounts || [];
  const others = list.map((x) => si[x.id]).filter((x) => x?.state === "in").map((x) => x.who || "another account");
  const s = here ? openCodeSignIn() : null, steps = here ? stepsHere("opencode") : stepsAt(on.m, "opencode", a, on.act);
  const unsure = oc.known === false && !!oc.checked, settled = oc.known !== false || unsure;
  const baseLine = waiting ? <><Dots />Signing in...</> : signed.length ? signed.join(", ") : oc.pending ? "Signed in"
    : unsure ? "Couldn't check the sign-in just now. Fridae tries again every minute." : oc.known === false ? "Checking the sign-in..." : "Free models only";
  const line = typeof baseLine === "string" && others.length ? `${baseLine} + ${others.length} more` : baseLine;
  const signIn = waiting || oc.pending ? null
    : here ? (signed.length ? (!s!.buttons.length && <SignIn ai="opencode" label="Sign in again" action="login" busy={on.busy} />) : settled && !steps && <SignIn ai="opencode" label="Sign in" action="login" main />)
    : !signed.length && settled && <Press cls="pill sm main" onPress={() => on.act("opencode", "login")}>Sign in</Press>;
  const add = acc.offered && list.length < (acc.most || 20)
    && <button class="pill sm wg-add" disabled={on.busy} onClick={() => account(on.m, "opencode", "add", "", on.again)}>+ Add account</button>;
  const notes = [here ? accError.opencode : "", here && (acc.left || []).length ? "A removed account's folder could not be deleted and may still hold its sign-in. Delete it yourself: " + acc.left.join(", ") : "",
    !acc.offered && acc.why_not ? acc.why_not : ""].filter(Boolean);
  return (
    <div class="wg-ai" data-ai="opencode">
      <Row id="opencode" mark={<Mark ai="opencode" />} name="OpenCode" line={line} title="Fridae's own OpenCode sign-in. Your own OpenCode is never changed."
        act={(signIn || add) && <>{signIn}{add}</>}
        steps={steps || notes.length ? <>{steps}{notes.map((t) => <div class="wg-steps"><span>{t}</span></div>)}</> : null} />
      {list.length > 0 && <div class="wg-subs">{list.map((x) => <Added key={x.id} ai="opencode" x={x} on={on} />)}</div>}
    </div>
  );
}

function Added({ ai, x, on }: { ai: string; x: any; on: On }) {
  const here = !on.m, id = x.id, s = (on.a.sign_in || {})[id] || {}, waiting = waitingIn(s);
  const line = here ? signInLine(id) : { text: "", buttons: [] as [string, string][] };
  const text = x.changed ? "Fridae has stopped using this account: its keychain settings were changed from outside Fridae. Check that your own Gemini sign-in still works, then remove this account and add it again."
    : x.broken ? "Fridae does not use this account: its folder was changed from outside, or its keychain could not be opened. Remove it and add it again."
    : here && line.text ? line.text : waiting ? "Signing in..."
    : s.state === "in" && s.same ? `Signed in as ${s.who}, the same account as one above it, so it adds no usage. Remove it, sign out of that account in your browser, and add another.`
    : s.state === "in" && s.by_key ? `A key or token on ${here ? "this computer" : "that computer"} signs it in, not an account of its own, so chats do not move to it.`
    : s.state === "in" ? `Signed in${s.who ? " as " + s.who : ""}.${x.used ? " Out of usage for now." : ""}`
    : s.state === "out" ? "Not signed in."
    : s.checked ? "Could not check this account just now. Fridae tries again every few minutes." : "Checking the sign-in...";
  const signIn = x.broken || x.changed ? null
    : here ? line.buttons.map(([label, action]) => <SignIn ai={id} label={label} action={action} busy={on.busy} />)
    : (s.state === "out" || (s.state !== "in" && s.checked)) && s.offered && !waiting && <Press onPress={() => on.act(id, "login")}>Sign in</Press>;
  const mark = s.state === "in" ? <Av who={s.who || "Account " + x.n} /> : <span class="wg-av none" aria-hidden="true">{x.n}</span>;
  return <Row sub id={id} mark={mark} name={"Account " + x.n} line={text}
    act={<>{signIn}{!waiting && <button class="pill sm" disabled={on.busy} onClick={() => account(on.m, ai, "remove", x.name, on.again)}>Remove</button>}</>}
    steps={here ? stepsHere(id) : stepsAt(on.m, id, on.a, on.act)} />;
}

function AiRow({ ai, on }: { ai: Ai; on: On }) {
  const [id, name] = ai, here = !on.m, a = on.a;
  const [ask, setAsk] = useState(""), [outSaid, setOutSaid] = useState({ k: "", t: "" });
  if (!(a.installed || {})[id]) return <NotInstalled ai={ai} on={on} />;
  if (id === "opencode") return <OpenCode on={on} />;
  const si = a.sign_in || {}, s = si[id], acc = (a.accounts || {})[id] || {}, list: any[] = acc.accounts || [], waiting = waitingIn(s);
  const others = list.map((x) => si[x.id]).filter((x) => x?.state === "in").map((x) => x.who || "another account");
  const mine = s?.state === "in" ? s.who || "" : null;
  const line = !s ? "Installed. It doesn't say which account."
    : waiting ? <><Dots />Signing in...</>
    : mine !== null ? (mine || "Signed in") + (others.length ? ` + ${others.length} more` : "")
    : s.state === "out" ? "Not signed in" : s.checked ? "Couldn't check the sign-in just now." : "Checking...";
  const steps = here ? stepsHere(id) : stepsAt(on.m, id, a, on.act);
  const notes = [here ? accError[id] : "", here && (acc.left || []).length ? "A removed account's folder could not be deleted and may still hold its sign-in. Delete it yourself: " + acc.left.join(", ") : "",
    mine !== null && !acc.offered && acc.why_not ? acc.why_not : ""].filter(Boolean);
  const unchecked = id === "claude" && s?.state === "unknown" && s.checked && !waiting;
  const retry = unchecked && !steps && <Press onPress={async () => {
    try {
      await api(here ? "/api/signin" : at(on.m, "/api/signin"), { ai: id, action: "check" });
      setOutSaid({ k: key, t: "" });
      if (here) await host.refresh(); else on.again();
    } catch { setOutSaid({ k: key, t: "Couldn't reach Fridae. Try again." }); }
  }}>Check again</Press>;
  const signIn = (s?.state === "out" || unchecked) && s.offered && !waiting
    && (here ? !steps && <SignIn ai={id} label="Sign in" action="login" main /> : !(elsewhereSaid.get()[on.m + "|" + id] || {}).confirm && <Press cls="pill sm main" onPress={() => on.act(id, "login")}>Sign in</Press>);
  const add = acc.offered && list.length < (acc.most || 20)
    && <button class="pill sm wg-add" disabled={on.busy} onClick={() => account(on.m, id, "add", "", on.again)}>+ Add account</button>;
  const where = here ? "this computer" : nameOf(on.m), key = on.m + "|" + id, asking = ask === key, outText = outSaid.k === key ? outSaid.t : "";
  const out = mine !== null && s.sign_out && !waiting
    && <button class="pill sm" aria-expanded={asking ? "true" : "false"} onClick={() => { setOutSaid({ k: "", t: "" }); setAsk(asking ? "" : key); }}>Sign out</button>;
  const sure = asking && <div class="wg-steps" role="group" aria-label={"Sign out of " + name}>
    <span>{`Sign ${mine || "this account"} out of ${name} on ${where}? Everything there that uses ${name} is signed out too, the terminal included.`}</span>
    <Press cls="pill sm danger" onPress={async () => { const t = await signOutAt(on.m, id); setAsk(""); setOutSaid({ k: key, t }); if (here) await host.refresh(); else on.again(); }}>Sign out</Press>
    <button class="pill sm" onClick={() => setAsk("")}>Cancel</button></div>;
  return (
    <div class="wg-ai" data-ai={id}>
      <Row id={id} mark={<Mark ai={id} />} name={name} line={line} who={mine !== null ? [mine || "Signed in", ...others] : []}
        act={(retry || signIn || out || add) && <>{retry}{signIn}{out}{add}</>}
        steps={steps || notes.length || sure || outText ? <>{sure}{outText && <div class="wg-steps" role="status"><span>{outText}</span></div>}{steps}{notes.map((t) => <div class="wg-steps"><span class="coffee-inline">{t}</span></div>)}</> : null} />
      {list.length > 0 && <div class="wg-subs">{list.map((x) => <Added key={x.id} ai={id} x={x} on={on} />)}</div>}
    </div>
  );
}

async function account(m: string, ai: string, action: string, name: string, after?: () => void) {
  if (accBusy.get()) return;
  accBusy.set(true);
  try { await (m ? pressAccountAt(m, ai, action, name) : pressAccount(ai, action, name)); if (after) after(); }
  finally { accBusy.poke(); setTimeout(() => accBusy.set(false), 600); }
}

function useTheirs(ms: { id: string; online: boolean }[], fast: boolean, again: number) {
  const [theirs, setTheirs] = useState<Record<string, any>>({});
  const open = useStore((s) => s.settings.open);
  const key = (open ? "o" : "c") + ms.map((m) => m.id + (m.online ? "+" : "-")).join(",") + (fast ? "!" : "") + again;
  useEffect(() => {
    let live = true;
    const read = () => {
      if (document.hidden || !store.get().settings.open) return;
      ms.filter((m) => m.online).forEach(async (m) => {
        try { const r = await api(at(m.id, "/api/status")); if (live && r?.ai) setTheirs((t) => ({ ...t, [m.id]: r.ai })); } catch {}
      });
    };
    read(); const t = setInterval(read, fast ? 3000 : 15000);
    return () => { live = false; clearInterval(t); };
  }, [key]);
  return theirs;
}

const shown = cell("");
let theirsSeen: Record<string, any> = {};
function Ais() {
  const status = useStore((s) => s.status), ais = useStore((s) => s.ais), machines = useStore((s) => s.machines), busy = accBusy.use();
  useStore((s) => s.here);
  const [again, setAgain] = useState(0), [said, setSaid] = useState("");
  const busyAt = (a: any) => !!(a && ((a.install && (a.install.now || (a.install.waiting || []).length)) || Object.values(a.sign_in || {}).some(waitingIn) || waitingIn(a.opencode)));
  elsewhereSaid.use();
  const sel = shown.use(), mine = status.ai || {};
  const theirs = useTheirs(machines, Object.values(theirsSeen).some(busyAt), again);
  theirsSeen = theirs;
  if (!("ai" in status)) return <div class="wg" id="ai-list"></div>;
  const installOn = (machine: string) => async (list: string[]) => {
    setSaid("");
    let r: any = null; try { r = await api(machine ? at(machine, "/api/ais/install") : "/api/ais/install", { ais: list }); } catch {}
    if (!r?.ok) setSaid(r?.error || "Couldn't start the installer. Try again.");
    else if ((r.not_here || []).length) setSaid(r.not_here.join(" "));
    if (machine) setAgain((n) => n + 1); else await host.refresh();
  };
  const signInOn = (machine: string) => async (id: string, action: string, text?: string) => { await pressSignInAt(machine, id, action, text); setAgain((n) => n + 1); };
  const comps = [{ id: "", name: nameOf(""), dot: needsYou(mine), off: false },
    ...machines.map((m) => ({ id: m.id, name: m.name, dot: !m.online || needsYou(theirs[m.id]), off: !m.online }))];
  const cur = comps.some((c) => c.id === sel) ? sel : "", m = machines.find((x) => x.id === cur), a = cur ? theirs[cur] : mine;
  const on: On = { m: cur, a, act: cur ? signInOn(cur) : (id, action) => pressSignIn(id, action), go: !cur || m?.online ? installOn(cur) : undefined, busy, again: () => setAgain((n) => n + 1) };
  const trouble = cur ? troubleOf(cur) : "";
  const body = cur && (!m || !m.online || trouble) ? <p class="wg-off">{nameOf(cur) + (trouble === "unpaired" ? " needs pairing again. Pair it in Settings, Other computers, to see its AIs." : trouble === "changed" ? "'s identity changed, so Fridae doesn't talk to it. Pair it again in Settings, Other computers." : " is offline. Its AIs show here when it's back.")}</p>
    : !a ? <p class="wg-off"><Dots />{"Checking " + nameOf(cur) + "..."}</p>
    : aisOf(a, ais).map((x) => <AiRow key={x[0]} ai={x} on={on} />);
  return (
    <div class="wg" id="ai-list" data-m={cur}>
      {machines.length > 0 && <SlideTabs label="Computers" value={cur} onChange={(id) => shown.set(id)} items={comps.map((c) => ({
        id: c.id, label: c.name, dot: c.dot, off: c.off, dataM: c.id,
        title: c.off ? c.name + " is offline" : c.dot ? "Something on " + c.name + " needs you" : undefined,
      }))} />}
      <MorphPane k={cur} role="tabpanel" always>{body}</MorphPane>
      {said && <p class="wg-said" role="status">{said}</p>}
    </div>
  );
}

export function Connections() {
  const status = useStore((s) => s.status);
  return (
    <Group id="set-ais" find="claude gemini chatgpt cursor opencode account sign in" title="AIs">
      <Ais />
      <SettingsRow id="set-env-keys" find="api key environment billing" title="Use API keys from my environment" labelFor="env-keys" desc="Off: an AI signed in with your plan is never billed to an API key set on this computer."
        more="Off: an AI signed in with your plan is never billed to an API key set on this computer, such as ANTHROPIC_API_KEY. Turn it on if you sign in with a key or a company gateway. It covers Claude, Cursor and ChatGPT; OpenCode never gets these keys, since each one would add a provider billed to it."
        ctl={<Switch id="env-keys" on={!!status.env_keys} onChange={async (on) => { await api("/api/env-keys", { on }); await host.refresh(); }} />} />
    </Group>
  );
}
