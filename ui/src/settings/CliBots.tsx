/* Settings, Tools, Bots: command line agents on this computer that can be a Bot. The public list of those that speak the Agent
   Client Protocol, one the user names, and what each still needs before it answers. */
import { useMemo, useState } from "preact/hooks";
import { CopyBtn, DotRow } from "../ui/controls";
import { Lens, X, stroke } from "../ui/icons";
import { openPage } from "../chat/appTools";
import { useStore } from "../store";
import { askBots, serviceSays, type Bots, type Offer, type Service } from "./bots";
import "./bot.css";

const Prompt = stroke(16, 16, 1.5, <><rect x="1.75" y="2.75" width="12.5" height="10.5" rx="2" /><path d="M4.75 6.25L6.5 8l-1.75 1.75M8.25 10h3" /></>);
/** A program's own drawing, in the text's colour like the AIs' logos. (Only its outline is used, so it is never a page of its own.) */
export function ProgramMark({ mark, size = 16 }: { mark?: string | null; size?: number }) {
  const box = { width: size + "px", height: size + "px" };
  if (!mark) return <span class="gb-mark" style={box} aria-hidden="true">{Prompt}</span>;
  const url = `url("data:image/svg+xml,${encodeURIComponent(mark)}") center / contain no-repeat`;
  return <span class="gb-mark drawn" style={{ ...box, mask: url, WebkitMask: url }} aria-hidden="true" />;
}

export function CliBots({ b }: { b: Bots }) {
  const [adding, setAdding] = useState(false), [list, setList] = useState<Offer[] | null>(null), [error, setError] = useState(""), [busy, setBusy] = useState(false);
  const mine = b.services.filter((s) => s.program);
  const send = async (body: Record<string, unknown>) => {
    setBusy(true); setError("");
    const r = await askBots(body);
    setBusy(false);
    if (!r.ok) setError(r.error || "That did not work.");
    return r;
  };
  const show = async () => {
    setAdding(!adding); setError("");
    if (adding) return;
    const r = await askBots({ programs: true });
    if (r.ok) setList(r.programs); else { setList([]); setError(r.error || "The list could not be fetched."); }
  };
  const add = async (program: Record<string, unknown>) => { const r = await send({ program }); if (r.ok) setAdding(false); return !!r.ok; };
  return <div class="gb-all gb-clis" id="bots-cli">
    <div class="gb-may">
      <div class="gb-what"><span>CLIs</span><small>Any command line agent can be a Bot: Muse Code, Copilot, Grok Build, goose and more. It runs on this computer, with your account there.</small></div>
      <button type="button" class="pill sm" id="gb-add-cli" aria-expanded={adding} onClick={() => void show()}>{adding ? "Close" : "Add a CLI"}</button>
    </div>
    <div class={"wg-grow gb-grow" + (adding ? " open" : "")} inert={!adding}><div class="wg-grow-in"><Offers list={list} have={mine} busy={busy} add={add} /></div></div>
    {error && <div class="notice coffee-inline" role="alert">{error}</div>}
    {mine.length > 0 && <div class="sg-list gb-services">{mine.map((s) => <One key={s.id} s={s} send={send} />)}</div>}
  </div>;
}

function Offers({ list, have, busy, add }: { list: Offer[] | null; have: Service[]; busy: boolean; add(p: Record<string, unknown>): Promise<boolean> }) {
  const [q, setQ] = useState(""), [own, setOwn] = useState(false), [name, setName] = useState(""), [command, setCommand] = useState("");
  const words = q.toLowerCase().split(/\s+/).filter(Boolean), there = new Set(have.map((s) => s.program?.id));
  const hits = useMemo(() => (list || []).filter((o) => words.every((w) => `${o.name} ${o.id} ${o.about}`.toLowerCase().includes(w))), [list, q]);
  const addOwn = async () => { if (command.trim() && (await add({ name: name.trim(), command: command.trim() }))) { setName(""); setCommand(""); setOwn(false); } };
  return <div class="gb-offers">
    <div class="mp-search-box">
      <span class="mp-search-ico">{Lens}</span>
      <input type="search" class="field mp-search-in" id="gb-find-cli" placeholder={list?.length ? `Search ${list.length} CLIs` : "Search"} aria-label="Search CLIs" autocomplete="off" spellcheck={false} value={q} onInput={(e) => setQ(e.currentTarget.value)} />
      {q && <button type="button" class="mp-search-clear" aria-label="Clear search" onClick={() => setQ("")}>{X}</button>}
    </div>
    {list === null ? <p class="gb-note" role="status">Getting the list…</p> : <ul class="gb-shelf" aria-label="CLIs">
      {hits.map((o) => <li key={o.id}>
        <ProgramMark mark={o.mark} size={18} />
        <div><b>{o.name}</b><small title={o.about}>{o.about}</small></div>
        {o.have || there.has(o.id) ? <small class="gb-has">Added</small> : o.needs ? <small class="gb-has" title={`It is run with ${o.needs}. Install that on this computer first.`}>Needs {o.needs}</small>
          : <button type="button" class="pill sm" disabled={busy} aria-label={`Add ${o.name}`} onClick={() => void add({ id: o.id })}>Add</button>}
      </li>)}
      {!hits.length && <li class="gb-none">{q ? `Nothing on the list is called "${q}". You can add it yourself below.` : "The list is empty."}</li>}
    </ul>}
    <button type="button" class="gb-own" aria-expanded={own} onClick={() => setOwn(!own)}>{own ? "Never mind" : "Add one that is not on the list"}</button>
    <div class={"wg-grow gb-grow" + (own ? " open" : "")} inert={!own}><div class="wg-grow-in"><form class="gb-form" onSubmit={(e) => { e.preventDefault(); void addOwn(); }}>
      <label><span>Name</span><input class="field" maxLength={40} autocomplete="off" placeholder="My agent" value={name} onInput={(e) => setName(e.currentTarget.value)} /></label>
      <label class="wide"><span>Command that starts it</span><input class="field" autocomplete="off" spellcheck={false} placeholder="my-agent acp" value={command} onInput={(e) => setCommand(e.currentTarget.value)} /></label>
      <button type="submit" class="pill sm" disabled={busy || !command.trim()}>Add</button>
    </form></div></div>
  </div>;
}

function One({ s, send }: { s: Service; send(x: Record<string, unknown>): Promise<any> }) {
  const p = s.program!, says = serviceSays(s, 0), [open, setOpen] = useState(false), to = (x: Record<string, unknown>) => send({ service: s.id, ...x });
  /* one that works is a line and a button; one that does not shows what it still needs */
  const settled = s.ready && !p.busy && !s.error, more = !p.page && !p.busy && (!settled || open);
  const rest = <>
    <button type="button" class="pill sm" onClick={() => void to({ check: true })}>Check again</button>
    <button type="button" class="pill sm" title="Its Bots go on with one of your own AIs." onClick={() => void to({ forget: true })}>Remove</button>
  </>;
  return <DotRow dot={says.dot} name={<span class="gb-name"><ProgramMark mark={p.mark} />{s.name}{p.version && <i>{p.version}</i>}</span>}>
    <small role="status">{p.page?.says || says.text}</small>
    <div class="act">
      {p.page ? <>
        {p.page.url ? <button type="button" class="pill sm main" onClick={() => openPage(p.page!.url)}>Open the page</button> : <small>Asking it for its page…</small>}
        <button type="button" class="pill sm" onClick={() => void to({ sign: false })}>Cancel</button>
      </> : settled ? <button type="button" class="pill sm" aria-expanded={open} onClick={() => setOpen(!open)}>{open ? "Close" : "More"}</button>
        : !p.busy && <><SignIn s={s} to={to} />{rest}</>}
    </div>
    <div class={"wg-grow gb-grow" + (more ? " open" : "")} inert={!more}><div class="wg-grow-in">
      <Account s={s} to={to} />
      {settled && <div class="act"><SignIn s={s} to={to} again />{rest}</div>}
    </div></div>
  </DotRow>;
}

/** A command without the folders before its program: what is copied has them. */
const short = (c: string) => c.replace(/^"([^"]*)"|^\S+/, (all, quoted) => (quoted || all).split(/[\\/]/).pop()!);
const byPage = (s: Service) => s.program!.how.filter((w) => !w.command && !w.keys.length);
function SignIn({ s, to, again }: { s: Service; again?: boolean; to(x: Record<string, unknown>): Promise<any> }) {
  const away = useStore((x) => !!x.status?.web_mode), ways = byPage(s).slice(0, 3);
  return <>{ways.map((w) => <button key={w.id} type="button" class={"pill sm" + (again ? "" : " main")} title={w.says} onClick={() => void to({ sign: w.id, away })}>{ways.length > 1 ? w.name : again ? "Sign in again" : "Sign in"}</button>)}</>;
}

/** The other ways into its account: a command for a terminal, and keys. */
function Account({ s, to }: { s: Service; to(x: Record<string, unknown>): Promise<any> }) {
  const p = s.program!, names = [...new Set(p.how.flatMap((w) => w.keys))], runs = p.how.filter((w) => w.command);
  const [which, setWhich] = useState(""), [key, setKey] = useState(""), pick = which || p.has[0] || names[0] || "";
  if (!names.length && !runs.length) return null;
  const save = async () => { const r = await to({ keys: { [pick]: key.trim() } }); if (r.ok) setKey(""); };
  return <div class="gb-account">
    {runs.length > 0 && <div class="gb-run"><span>{s.ready ? "To change its account, copy this into a terminal on this computer." : "Copy this into a terminal on this computer, then check again."}</span>
      {runs.map((w) => <div key={w.id}><code title={w.command}>{short(w.command)}</code><CopyBtn text={w.command} /></div>)}</div>}
    {names.length > 0 && <form class="gb-form" onSubmit={(e) => { e.preventDefault(); if (key.trim()) void save(); }}>
      <label class="wide"><span>{names.length > 1 ? (runs.length || byPage(s).length ? "Or give it a key of yours" : "Give it a key of yours") : `Its key (${names[0]})`}</span>
        <span class="gb-key">{names.length > 1 && <select class="r-sel" aria-label="Which key" value={pick} onChange={(e) => setWhich(e.currentTarget.value)}>{names.map((n) => <option key={n} value={n}>{n}</option>)}</select>}
          <input class="field" type={(/URL$/.test(pick) ? "url" : "password") as any} autocomplete="off" spellcheck={false} aria-label={pick} placeholder={p.has.includes(pick) ? "Saved. Paste a new one to change it" : "Paste it here"} value={key} onInput={(e) => setKey(e.currentTarget.value)} /></span></label>
      <button type="submit" class="pill sm" disabled={!key.trim()}>Save</button>
    </form>}
  </div>;
}
