/* Settings, Connections: each AI with whether it is found on this computer, who is signed in and what it needs from
   you; more accounts; Fridae's own OpenCode sign-in; GitHub; Roblox Studio and its plugin; Blender; the promo engine;
   the full check. */
import { useEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { cell, store, useStore } from "../store";
import { host } from "../host";
import { ghAct } from "../project/github";
import { engineInstall } from "../promos/engine";
import { accError, accountOf, accountsOf, aiName, elsewhereSaid, linkLine, noticeOf, openCodeSignIn, openLink, pressAccount, pressOpenCode, pressSignIn, pressSignInAt, signInLine, signInOf } from "../ai";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { Switch } from "../ui/Switch";
import { Press } from "../ui/Press";
import { DotRow, ListRow } from "../ui/Row";
import { AiLogo } from "../ui/AiLogo";
import { at, nameOf } from "../remote/route";

/* one Add or Remove at a time: the rows move up when one is removed, so a second click must never land on the next
   account's Remove while the first is still on its way (and for a moment after, for a double click's second half) */
const accBusy = cell(false);
async function account(ai: string, action: string, name: string) {
  if (accBusy.get()) return;
  accBusy.set(true);
  try { await pressAccount(ai, action, name); } finally { accBusy.poke(); setTimeout(() => accBusy.set(false), 600); }
}
const SignIn = ({ ai, label, action, busy }: { ai: string; label: string; action: string; busy?: boolean }) =>
  <Press disabled={busy} onPress={() => (ai === "opencode" ? pressOpenCode(action) : pressSignIn(ai, action))}>{label}</Press>;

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
/* what this AI needs from you now, under its row: one line and its buttons (and, signing in the link way, the box for
   what the sign-in page showed) */
function Notice({ ai }: { ai: string }) {
  const n = noticeOf(ai), login = signInOf(ai).login || {};
  const paste = login.state === "waiting" && login.link && login.paste && login.url && !login.pasted;
  const done = async (text: string) => { await api("/api/signin", { ai, action: "paste", text }); await host.refresh(); };
  return <div class="notice">{n && <span class="nt"><span>{n.text}</span>{paste && <PasteBox done={done} />}{n.buttons.map(([label, action]) => <SignIn ai={ai} label={label} action={action} />)}</span>}</div>;
}
/* Fridae's own OpenCode sign-in, under OpenCode's row: where it stands, in one short line (what to do about it is the
   notice above it), and Sign in again once it is signed in. */
function OpenCodeRow({ busy }: { busy: boolean }) {
  const s = openCodeSignIn();
  const what = s.signed.length ? "Signed in: " + s.signed.join(", ") + "." : s.pending ? "Signed in." : s.known ? "Not signed in. Your own OpenCode is never changed." : "Checking the sign-in...";
  return <ListRow cls="oc-row" name="Fridae's OpenCode" line={what}><div class="act">{s.signed.length > 0 && !s.buttons.length && <SignIn ai="opencode" label="Sign in again" action="login" busy={busy} />}</div></ListRow>;
}
/* More accounts, under the AI's own row (which is account 1): one line per added account with its sign-in (the same
   line and buttons as any sign-in) or who is signed in, and Remove; then one line to add another. Your own account is
   never changed from here. */
function AccountRows({ ai, busy }: { ai: string; busy: boolean }) {
  const acc = accountOf(ai), list = accountsOf(ai);
  const left = (acc.left || []).length ? "A removed account's folder could not be deleted and may still hold its sign-in. Delete it yourself: " + acc.left.join(", ") + " " : "";
  return (
    <>
      {list.map((a) => {
        const id = a.id, s = signInOf(id), line = signInLine(id), waiting = (s.login || {}).state === "waiting";
        const text = a.changed ? "Fridae has stopped using this account: its keychain settings were changed from outside Fridae. Check that your own Gemini sign-in still works, then remove this account and add it again."
          : a.broken ? "Fridae does not use this account: its folder was changed from outside, or its keychain could not be opened. Remove it and add it again."
          : line.text ? line.text
          : s.state === "in" && s.same ? "Signed in as " + s.who + ", the same account as one above it, so it adds no usage. Remove it, sign out of that account in your browser, and add another."
          : s.state === "in" && s.by_key ? "A key or token on this computer signs it in, not an account of its own, so chats do not move to it."
          : s.state === "in" ? "Signed in" + (s.who ? " as " + s.who : "") + "." + (a.used ? " Out of usage for now." : "")
          : s.checked ? "Could not check this account just now. Fridae tries again every few minutes."
          : "Checking the sign-in...";
        return (
          <ListRow cls="oc-row" name={"Account " + a.n} line={text}><div class="act">
            {/* (an account the app will not use offers no sign-in: only Remove) */}
            {!a.broken && !a.changed && line.buttons.map(([label, action]) => <SignIn ai={id} label={label} action={action} busy={busy} />)}
            {!waiting && <button class="pill sm" disabled={busy} onClick={() => account(ai, "remove", a.name)}>Remove</button>}
          </div></ListRow>
        );
      })}
      <ListRow cls="oc-row" name={list.length ? "Another account" : "More accounts"} line={accError[ai] || left + (list.length ? "Add as many as you have. They are used in this order, your own first." : "None. Add one to carry on when your account runs out of usage.")}>
        <div class="act">{list.length < (acc.most || 20) && <button class="pill sm" disabled={busy} onClick={() => account(ai, "add", "")}>Add account</button>}</div>
      </ListRow>
    </>
  );
}
/* Who's signed in where: the AIs down the side, this computer and every paired one across the top. Each square says
   which account is signed in there (its email, with a round initial), or offers to sign in, or says the AI is not
   installed. Pressing an AI's row opens what it needs and its other accounts under it, growing out of the row. */
type Cell = { kind: "missing" | "checking" | "in" | "out" | "found"; who: string; more: string[] };
export function cellFor(a: any, id: string): Cell {
  const none: Cell = { kind: "missing", who: "", more: [] };
  if (!a || !(a.installed || {})[id]) return none;
  if (id === "opencode") {
    const oc = a.opencode || {}, signed: string[] = oc.signed_in || [];
    return { kind: signed.length ? "in" : oc.known === false ? "checking" : "found", who: signed.join(", "), more: [] };
  }
  const si = a.sign_in || {}, s = si[id];
  if (!s) return { kind: "found", who: "", more: [] };
  const more = ((a.accounts || {})[id] || {}).accounts || [];
  const others = more.map((x: any) => si[x.id]).filter((x: any) => x && x.state === "in").map((x: any) => x.who || "another account");
  return { kind: s.state === "in" ? "in" : s.state === "out" ? "out" : "checking", who: s.state === "in" ? s.who || "" : "", more: others };
}
const HUES = ["a1", "a2", "a3", "a4"];
const hue = (w: string) => HUES[[...w].reduce((n, c) => (n * 31 + c.charCodeAt(0)) >>> 0, 7) % HUES.length];
const Av = ({ who }: { who: string }) => <span class={"wg-av " + hue(who)} aria-hidden="true">{(who.match(/[a-z0-9]/i) || ["?"])[0].toUpperCase()}</span>;
/* Not installed: Install runs the AI's maker's own installer on that computer (one at a time, in the background);
   while it runs the square says so, and one that did not work says why when pointed at, with Try again. */
function Missing({ id, how, inst, go }: { id: string; how: string; inst: any; go?: (ais: string[]) => void }) {
  const i = inst || {}, done = (i.done || {})[id];
  if (i.now === id || (i.waiting || []).includes(id)) return <div class="wg-cell none wg-busy"><span class="pair-dots" aria-hidden="true"><i></i><i></i><i></i></span><span>{i.now === id ? "Installing..." : "Waiting to install"}</span></div>;
  const failed = done && !done.ok;
  return (
    <div class="wg-cell none" title={failed ? done.note : how || undefined}>
      <span>{failed ? "Didn't install" : "Not installed"}</span>
      {go && (i.can || []).includes(id) && <button class="pill sm wg-install" onClick={() => go([id])}>{failed ? "Try again" : "Install"}</button>}
    </div>
  );
}
/* while a sign-in on another computer waits: the steps are under the table */
const Waiting = () => <div class="wg-cell none wg-busy"><span class="pair-dots" aria-hidden="true"><i></i><i></i><i></i></span><span>Signing in...</span></div>;
/* `a`: that computer's status of its AIs, for another computer's square; `act` presses its sign-in from here */
function Square({ c, id, here, how, inst, go, a, act }: { c: Cell; id: string; here: boolean; how: string; inst?: any; go?: (ais: string[]) => void; a?: any; act?: (id: string, action: string) => unknown }) {
  if (c.kind === "missing") return <Missing id={id} how={here ? how : ""} inst={inst} go={go} />;
  if (c.kind === "checking") return <div class="wg-cell none">Checking...</div>;
  if (c.kind === "found" && id === "opencode" && !here && act) {
    /* Fridae's OpenCode over there: its device sign-in, with the code shown here */
    const oc = (a && a.opencode) || {};
    if ((oc.login || {}).state === "waiting") return <Waiting />;
    if (oc.pending) return <div class="wg-cell"><span class="wg-tag">Installed</span><span class="wg-sub">Signed in</span></div>;
    return <div class="wg-cell none"><span>Free models</span><Press onPress={() => act(id, "login")}>Sign in</Press></div>;
  }
  if (c.kind === "found") return <div class="wg-cell"><span class="wg-tag">Installed</span><span class="wg-sub">{id === "opencode" ? "Free models" : "It doesn't say which account"}</span></div>;
  if (c.kind === "out" && !here) {
    const s = ((a && a.sign_in) || {})[id] || {};
    if ((s.login || {}).state === "waiting") return <Waiting />;
    return <div class="wg-cell none">{s.offered && act ? <Press onPress={() => act(id, "login")}>Sign in</Press> : <span>Not signed in</span>}</div>;
  }
  if (c.kind === "out") {
    const offered = signInOf(id).offered;
    return <div class="wg-cell none">{offered ? <SignIn ai={id} label="Sign in here" action="login" /> : <span>Not signed in</span>}</div>;
  }
  const all = [c.who || "Signed in", ...c.more];
  return (
    <div class={"wg-cell" + (c.more.length ? " more" : "")} title={all.join("\n")}>
      {all.slice(0, 3).map((w) => <Av who={w} />)}
      <span class="wg-mail">{c.who || "Signed in"}{c.more.length ? <small>{" + " + c.more.length + " more"}</small> : null}</span>
    </div>
  );
}
/* A sign-in on another computer, finished from here: under the table, one line per AI that is signing in there (or
   whose last press said something): what to do on the sign-in page, its code, the box for what the page showed, Open
   the sign-in page (in this computer's browser) and Cancel. */
function Elsewhere({ m, id, a, act }: { m: string; id: string; a: any; act: (id: string, action: string, text?: string) => unknown }) {
  const said = elsewhereSaid.get()[m + "|" + id];
  const oc = id === "opencode", s = (oc ? a.opencode : (a.sign_in || {})[id]) || {}, login = s.login || {};
  const where = <b>{aiName(id) + " on " + nameOf(m) + ":"}</b>;
  if (login.state === "waiting" && (oc || login.link)) {
    const l = oc ? { ...login, link: true } : login;
    return (
      <div class="wg-away" role="status">
        {where}<span>{linkLine(id, l, true)}</span>
        {l.code && l.url && <Code code={l.code} />}
        {l.paste && l.url && !l.pasted && <PasteBox done={(text) => act(id, "paste", text)} />}
        {l.url && <Press onPress={() => openLink(l.url)}>Open the sign-in page</Press>}
        <Press onPress={() => act(id, "cancel")}>Cancel</Press>
      </div>
    );
  }
  if (said && said.text) return (
    <div class="wg-away" role="status">
      {where}<span>{said.text}</span>
      {said.confirm && <Press onPress={() => act(id, "sure")}>Sign in anyway</Press>}
    </div>
  );
  if (!oc && login.state === "failed" && s.state === "out") return (
    <div class="wg-away" role="status">{where}<span>{"The sign-in did not finish" + (login.message ? ": " + login.message + (/[.!?]$/.test(login.message) ? "" : ".") : ".") + " Press Sign in to try again."}</span></div>
  );
  return null;
}
/* the other computers' status, read while this page is open (each one's GET /api/status, through /m/<machine>/) */
function useTheirs(ms: { id: string; online: boolean }[], fast: boolean, again: number) {
  const [theirs, setTheirs] = useState<Record<string, any>>({});
  const key = ms.map((m) => m.id + (m.online ? "+" : "-")).join(",") + (fast ? "!" : "") + again;
  useEffect(() => {
    let live = true;
    const read = () => ms.filter((m) => m.online).forEach(async (m) => {
      let r: any = null; try { r = await api(at(m.id, "/api/status")); } catch (e) {}
      if (live && r && r.ai) setTheirs((t) => ({ ...t, [m.id]: r.ai }));
    });
    read(); const t = setInterval(read, fast ? 3000 : 15000);
    return () => { live = false; clearInterval(t); };
  }, [key]);
  return theirs;
}
function Ais() {
  const status = useStore((s) => s.status), ais = useStore((s) => s.ais), machines = useStore((s) => s.machines), busy = accBusy.use();
  const [again, setAgain] = useState(0), [said, setSaid] = useState("");
  /* (read every few seconds while one is installing or signing in over there) */
  const busyAt = (a: any) => !!(a && ((a.install && (a.install.now || (a.install.waiting || []).length))
    || Object.values(a.sign_in || {}).some((x: any) => x && x.login && x.login.state === "waiting") || ((a.opencode || {}).login || {}).state === "waiting"));
  elsewhereSaid.use();
  const [open, setOpen] = useState<Record<string, boolean>>({});
  const mine = status.ai || {}, have = mine.installed || {};
  const theirs = useTheirs(machines, Object.values(theirsSeen).some(busyAt), again);
  theirsSeen = theirs;
  if (!("ai" in status)) return <div class="wg" id="ai-list"></div>;
  const cols = machines.length + 2;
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
  return (
    <div class="wg" id="ai-list">
      <table class="wg-table">
        <thead><tr><th></th><th>{nameOf("")}</th>{machines.map((m) => <th class={m.online ? "" : "off"}>{m.name}{m.online ? "" : <small> offline</small>}</th>)}</tr></thead>
        {ais.map(([id, name, via, how]) => {
          /* what it needs from you, or its other accounts: there to open; open by itself while it needs you */
          /* (a plain "Not signed in." is the square's own Sign in here: said once, not again under the row) */
          const need = noticeOf(id), needs = !!need && !(need.text === "Not signed in." && cellFor(mine, id).kind === "out");
          const more = have[id] && (needs || id === "opencode" || accountOf(id).offered || accountOf(id).why_not);
          const isOpen = more && (open[id] ?? needs);
          return (
            <tbody class={isOpen ? "open" : ""} data-ai={id}>
              <tr>
                <th scope="row" class="wg-ai">
                  <button class="wg-name" disabled={!more} aria-expanded={more ? !!isOpen : undefined} onClick={() => setOpen((o) => ({ ...o, [id]: !isOpen }))}>
                    <AiLogo ai={id} size={16} /><span><b>{name}</b><small>{via}</small></span>{more && <span class="wg-chev" aria-hidden="true"></span>}
                  </button>
                </th>
                <td><Square c={cellFor(mine, id)} id={id} here={true} how={how} inst={mine.install} go={installOn("")} /></td>
                {machines.map((m) => <td class={m.online ? "" : "off"}><Square c={cellFor(theirs[m.id], id)} id={id} here={false} how="" inst={(theirs[m.id] || {}).install} go={m.online ? installOn(m.id) : undefined} a={theirs[m.id]} act={m.online ? signInOn(m.id) : undefined} /></td>)}
              </tr>
              {more && <tr class="wg-more"><td colSpan={cols}><div class="wg-grow"><div class="sg-list">
                {needs && <Notice ai={id} />}
                {id === "opencode" && <OpenCodeRow busy={busy} />}
                {accountOf(id).offered && <AccountRows ai={id} busy={busy} />}
                {!accountOf(id).offered && accountOf(id).why_not && <ListRow cls="oc-row" name="More accounts" line={accountOf(id).why_not}><div class="act"></div></ListRow>}
              </div></div></td></tr>}
            </tbody>
          );
        })}
      </table>
      {machines.filter((m) => m.online && theirs[m.id]).map((m) => ais.map(([id]) => <Elsewhere m={m.id} id={id} a={theirs[m.id]} act={signInOn(m.id)} />))}
      {said && <p class="wg-said" role="status">{said}</p>}
    </div>
  );
}
/* the other computers' last status, for the poll's pace (fast while one of them is installing) */
let theirsSeen: Record<string, any> = {};
/* GitHub's row, laid out like the AIs' rows. Fridae keeps the sign-in to itself: agents never get it, and nothing is
   sent to GitHub unless you press a button in a project. Connecting is a one-time code entered on GitHub. */
function GitHub() {
  const gh = useStore((s) => s.gh), note = useStore((s) => s.ghNote), busy = useStore((s) => s.ghBusy), [copied, setCopied] = useState("");
  if (!gh) return <div class="sg-list" id="gh-row"></div>;
  const p = gh.pending, act = (label: string, f: () => void, off?: boolean) => <button class="pill sm" disabled={busy || off} onClick={f}>{label}</button>;
  const copy = async () => {
    let ok = false; try { ok = !!(await api("/api/copy", { text: p.user_code })).ok; } catch (e) {}
    setCopied(ok ? "Copied" : "Could not copy"); setTimeout(() => setCopied(""), 1500);
  };
  return (
    <div class="sg-list" id="gh-row">
      <DotRow dot={gh.connected ? "ok" : p ? "live" : ""} name="GitHub">
        {gh.connected ? <small>{gh.avatar_url && /^https:\/\//.test(gh.avatar_url) && <img class="gh-avatar" alt="" src={gh.avatar_url} />}{"Connected as " + (gh.login || "your GitHub account") + ". Fridae only uses it when you press Put on GitHub or Push now in a project."}</small>
          : <small>{p ? "Enter this code on GitHub's page, then press Authorize. Fridae carries on by itself once you have."
            : gh.configured === false ? "GitHub sign-in isn't set up in this copy of Fridae yet."
            : "Not connected. Connect to put your projects on GitHub and send your work there when you press a button. Fridae asks GitHub to let it make and update your repositories (private ones too) and to see your username."}</small>}
        <div class="gh-code" hidden={gh.connected || !p}>{!gh.connected && p ? p.user_code : ""}</div>
        {/* what an AI could do with it, said plainly: in Full auto an AI runs commands as you */}
        <small class="gh-note">{gh.configured !== false ? "In Full auto, an AI runs commands as you and could read this sign-in." : ""}</small>
        <div class="notice">{note || gh.error ? note || gh.error : gh.forgot ? <><span>Fridae forgot your sign-in. To fully remove access, revoke Fridae Studios on GitHub.</span>{act("Open GitHub settings", () => api("/api/github/open", { what: "settings" }))}</> : null}</div>
        <div class="act">
          {gh.connected ? act("Disconnect", () => ghAct("disconnect"))
            : p ? <>{act(copied || "Copy", copy)}{act("Open GitHub", () => api("/api/github/open", { what: "device" }))}{act("Cancel", () => ghAct("cancel"))}</>
            : gh.configured === false ? act("Connect", () => {}, true)
            : act("Connect", () => ghAct("connect"))}
        </div>
      </DotRow>
    </div>
  );
}
/* The Studio plugin, as one line. `note`: what the last press of Install or Remove said, shown until the app's status
   is asked again. */
const plugNote = cell<{ text: string; at: number }>({ text: "", at: -1 });
function pluginLine(pl: any, note: string) {
  if (note) return note;
  if (!pl.listening) return "Another copy of Fridae is already linked to Studio, so this window is not.";
  if (pl.connected) return "Connected" + (pl.place && pl.place.name ? " to " + pl.place.name : "") + "." + (pl.running_version && pl.running_version !== pl.wanted_version ? " Studio runs an older copy: press Update plugin, then restart Studio." : "");
  if (pl.installed) return "Installed" + (pl.current ? "" : " (an older copy: press Update plugin)") + ", not connected. " + (pl.studio_running ? "Restart Studio so it loads the plugin, and allow it to talk to this app." : "It connects when Studio is open.");
  return "Not installed. It tells the agent what you have selected, and lets you undo a turn.";
}
const Need = ({ ok, name, what }: { ok: boolean; name: string; what: string }) => <DotRow dot={ok ? "ok" : ""} name={name}><small>{what}</small></DotRow>;
function Studio() {
  const status = useStore((s) => s.status), polls = useStore((s) => s.polls), note = plugNote.use(), pl = status.plugin || {};
  const known = status.studio !== undefined, said = (text: string) => plugNote.set({ text, at: store.get().polls });
  /* Linux: Roblox makes no Studio for it, so say that once instead of offering what cannot work */
  if (pl.studio_here === false) return (
    <Group id="set-studio" find="plugin roblox" title="Roblox Studio">
      <div class="sg-list" id="needs"><Need ok={false} name="Roblox Studio" what={pl.studio_note || "Roblox Studio isn't available on this system."} /></div>
    </Group>
  );
  return (
    <Group id="set-studio" find="plugin roblox" title="Roblox Studio">
      <div class="sg-list" id="needs">
        {known && <Need ok={!!status.studio} name="Roblox Studio" what={status.studio ? "Its MCP server is on, so agents in Roblox projects can work in your place." : "For Roblox projects. In Studio, open Assistant settings and turn on the MCP server."} />}
        {known && <Need ok={!!pl.connected} name="Studio plugin" what={pluginLine(pl, note.at === polls ? note.text : "")} />}
      </div>
      <SettingsRow id="set-plugin" title="Install or remove the plugin" desc="Tells the agent what you have selected in Studio, shows it new errors, and lets you undo a whole turn."
        ctl={<>
          <button class="pill" id="plug-install" title={"ai" in status ? "The plugin tells the agent what you have selected in Studio, shows it new errors, and lets you undo a whole turn. It talks only to this app on this computer." : undefined}
            onClick={async () => { const r = await api("/api/plugin", { action: "install" }); await host.refresh(); if (!r.ok) said(r.error || "Could not install the plugin."); }}>{pl.installed ? (pl.current ? "Reinstall plugin" : "Update plugin") : "Install plugin"}</button>
          <button class="pill" id="plug-remove" hidden={!pl.installed} onClick={async () => { await api("/api/plugin", { action: "remove" }); await host.refresh(); said("Removed. Studio stops using it the next time it starts."); }}>Remove plugin</button>
        </>} />
    </Group>
  );
}
function Blender() {
  const status = useStore((s) => s.status);
  return (
    <Group id="set-blender" title="Blender">
      <div class="sg-list" id="needs-blender">
        {status.studio !== undefined && <Need ok={!!status.blender} name="Blender" what={status.blender ? "Found. Roblox projects use it for 3D models, icons and animations." : "For Roblox projects. Not found: install Blender, then open Settings again."} />}
      </div>
    </Group>
  );
}
/* The promo engine: the same row the Promos tab shows, shorter, at its top. The old page works out what it says. */
function Engine() {
  const e = useStore((s) => s.engine) || { text: "Checking...", button: "", error: "", bar: -1, ready: false, running: false, title: undefined as string | undefined };
  const bar = useRef(-1); if (e.bar >= 0) bar.current = e.bar;
  return (
    <Group id="set-engine" find="promo video" title="Promo engine">
      <SettingsRow cls={"eng-row" + (e.ready ? " ready" : "")} title="Promo engine" desc={e.text} descCls="eng-state" descTitle={e.title} ctlCls="act"
        ctl={<button class="pill eng-install" hidden={!e.button} disabled={e.running} onClick={() => engineInstall()}>{e.button || "Install"}</button>}>
        <div class="eng-bar" hidden={e.bar < 0}><i style={bar.current >= 0 ? "width: " + bar.current + "%" : undefined}></i></div><pre class="eng-error">{e.error}</pre>
      </SettingsRow>
    </Group>
  );
}
function Check() {
  const out = useStore((s) => s.setupOut);
  return (
    <Group id="set-check" title="Check everything">
      <SettingsRow id="set-full-check" title="Run a full check" desc="Finds every program the tools use and says how to fix what is missing."
        ctl={<button class="pill" id="b-check" onClick={() => { store.set({ setupOut: "Checking..." }); api("/api/setup", {}); }}>Run full check</button>} after={<pre id="setup-out">{out}</pre>} />
      <SettingsRow id="set-other-apps" title="Connect other apps" desc="Adds these tools to Claude Code, Antigravity or Cursor, to use them outside this window."
        ctl={<button class="pill" id="b-agents" title="Adds these tools to Claude Code, Antigravity or Cursor, to use them outside this window." onClick={async () => { const r = await api("/api/connect", {}); store.set({ setupOut: r.text }); }}>Connect other apps</button>} />
    </Group>
  );
}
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
      <Group id="set-github" title="GitHub"><GitHub /></Group>
      <Studio />
      <Blender />
      <Engine />
      <Check />
    </>
  );
}
