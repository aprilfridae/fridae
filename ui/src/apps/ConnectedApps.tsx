/* Connected apps: what the user's Bots may use, Gmail and Slack and the like. Connect, sign in again, disconnect, and which Bot
   may use which. The same page in Settings and on a server's own page; what it shows is on the computer that the Bots live on. */
import { useCallback, useEffect, useMemo, useRef, useState } from "preact/hooks";
import { engines, home, loadEngines } from "../bots/page";
import { nameOf } from "../remote/route";
import { useStore } from "../store";
import { onConsole } from "../console/mode";
import { showPage } from "../settings/state";
import { ModalShell } from "../sidebar/DeleteChat";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { Lens, stroke, X } from "../ui/icons";
import { valOf } from "../util";
import { Connect } from "./Connect";
import { Mark } from "./Mark";
import { Who } from "./Who";
import { connecting, load, loadCatalog, mine, offered, says, tell, whoMay, type Account, type App, type May, type State } from "./model";
import "./apps.css";

const Plus = stroke(14, 14, 1.5, "M7 2.500v9M2.500 7h9");
const FIRST = 12, MORE = 60;
type Ask = { title: string; text: string; go: string; going: string; body: Record<string, unknown> };

export function ConnectedApps() {
  const e = home(engines.use()), machines = useStore("machines"), [known, setKnown] = useState(!!e), open = useStore((s) => s.settings.open);
  useEffect(() => { void loadEngines().finally(() => setKnown(true)); }, []);
  if (!e) return <Group id="set-apps" title="Connected apps">{known
    ? <SettingsRow title="Your Bots live on a server" desc="Connected apps are what your Bots can use, like your mail or your calendar. Install fridae on a Linux server and pair it, and you can connect them here."
      ctl={!onConsole && <button type="button" class="pill sm" onClick={() => showPage("computers")}>{machines.length ? "Computers" : "Pair a server"}</button>} />
    : <SettingsRow title="Looking for your Bots…" />}</Group>;
  return <Page key={e.m} m={e.m} on={e.on} open={open} />;
}

function Page({ m, on, open }: { m: string; on: boolean; open: boolean }) {
  const [s, setS] = useState<State | null>(null), [all, setAll] = useState<App[]>([]), pick = connecting.use();
  const [query, setQuery] = useState(""), [most, setMost] = useState(FIRST), [said, setSaid] = useState("");
  const [ask, setAsk] = useState<Ask | null>(null), [busy, setBusy] = useState(false), [askErr, setAskErr] = useState(""), wrap = useRef<HTMLDivElement>(null);
  const [who, setWho] = useState<{ app: App; may: May } | null>(null), whoWrap = useRef<HTMLDivElement>(null);
  const live = useRef(true), from = useRef<HTMLElement | null>(null);
  const reload = useCallback(async () => { const now = await load(m); if (live.current) setS(now); }, [m]);
  useEffect(() => { live.current = true; void reload(); return () => { live.current = false; connecting.set(null); }; }, [m, on]);
  const ready = s?.state === "ready" && !s.again, up = !!s?.ok && s.state !== "off";
  useEffect(() => { if (up) void loadCatalog(m).then((l) => { if (live.current && l.length) setAll(l); }); }, [m, ready, up]);
  /* a sign-in goes on, or the engine is coming up: looked at again by itself */
  const waits = !pick && (s?.state === "signing" || s?.state === "off" || (s && !s.ok) || Object.values(s?.services || {}).some((l) => l.some((a) => a.state === "waiting")));
  useEffect(() => {
    if (!open) return;
    const t = setInterval(() => { if (!document.hidden && !connecting.get()) void reload(); }, waits ? 4000 : 60000);
    return () => clearInterval(t);
  }, [waits, open, reload]);

  const services = s?.services || {}, have = useMemo(() => mine(services, all), [s, all]), can = useMemo(() => offered(all, services, query), [all, s, query]);
  const start = (app: App, old?: Account) => { from.current = document.activeElement as HTMLElement; setSaid(""); connecting.set({ app, old }); };
  const close = () => { connecting.set(null); from.current?.isConnected && from.current.focus(); void reload(); };
  const confirm = (a: Ask) => { from.current = document.activeElement as HTMLElement; setAskErr(""); setAsk(a); requestAnimationFrame(() => document.getElementById("ba-ask-no")?.focus()); };
  const shut = () => { if (!busy) { setAsk(null); from.current?.isConnected && from.current.focus(); } };
  const goAsk = async () => { setBusy(true); setAskErr(""); const r = await tell(m, ask!.body); await reload(); setBusy(false); if (r.ok) setAsk(null); else setAskErr(r.error!); };
  const off = (app: App, a: Account) => confirm({ title: `Disconnect ${a.label ? `${a.label} from ${app.name}` : app.name}?`, go: "Disconnect", going: "Disconnecting…", body: { do: "disconnect", app: app.slug, name: app.name, account: a.id },
    text: `Your Bots can't use it any more, and routines that need it will stop working. It is signed out at Composio too, for everything that uses your apps there. Nothing in ${app.name} is deleted.` });
  const choose = (app: App) => { from.current = document.activeElement as HTMLElement; setAskErr(""); setWho({ app, may: { ...(s?.may?.[app.slug] || {}) } }); requestAnimationFrame(() => whoWrap.current?.querySelector<HTMLElement>("select, button")?.focus()); };
  const shutWho = () => { if (!busy) { setWho(null); from.current?.isConnected && from.current.focus(); } };
  const save = async () => { setBusy(true); setAskErr(""); const r = await tell(m, { do: "bots", app: who!.app.slug, name: who!.app.name, bots: who!.may }); await reload(); setBusy(false); if (r.ok) shutWho(); else setAskErr(r.error!); };

  if (!s) return <Group id="set-apps" title="Connected apps"><SettingsRow title="Loading your apps…" /></Group>;
  if (!s.ok || s.state === "off" || s.state === "no") return <Group id="set-apps" title="Connected apps"><SettingsRow title={s.state === "no" ? "Apps can't be connected on this server" : s.ok ? "Your Bots are starting" : "Your apps can't be shown"} desc={s.error} ctl={<button type="button" class="pill sm" onClick={() => void reload()}>Try again</button>} /></Group>;
  const button = (words: string, name: string, f: () => void, cls = "") => <button type="button" class={"pill sm" + cls} aria-label={`${words}: ${name}`} onClick={f}>{words}</button>;
  const one = (app: App, a: Account) => a.state === "waiting" ? button("Cancel", app.name, () => void tell(m, { do: "disconnect", app: app.slug, name: app.name, account: a.id }).then(reload))
    : <>{a.state === "out" && button("Sign in again", `${app.name} ${a.label}`, () => start(app, a), " main")}{button("Disconnect", `${app.name} ${a.label}`, () => off(app, a))}</>;
  const more = (app: App, l: Account[]) => l.some((a) => a.state === "on") && <button type="button" class="pill sm ba-more" aria-label={`Add another ${app.name} account`} title={`Add another ${app.name} account`} onClick={() => start(app)}>{Plus}<span>Account</span></button>;
  return <>
    {(ready || have.length > 0 || s.again || s.error) && <Group id="set-apps" title={m ? `Connected on ${nameOf(m)}` : "Connected"}>
      {(s.error || said) && <div class="ba-err" role="alert"><span>{said || s.error}</span>{s.again && <button type="button" class="pill sm main" onClick={() => start(have[0]?.app || can[0])}>Sign in again</button>}</div>}
      {have.length > 0 ? <ul class="ba-list">{have.map(({ app, accounts }) => {
        const line = says(accounts), many = accounts.length > 1;
        return <li key={app.slug}>
          <div class="ba-app"><Mark slug={app.slug} name={app.name} /><div class="ba-text"><b>{app.name}</b><small class={line.bad ? "bad" : ""}>{line.text}{!line.bad && accounts.some((a) => a.state === "on") && " · " + whoMay(s.may?.[app.slug], s.bots || [])}</small></div><div class="ba-acts">{accounts.some((a) => a.state !== "waiting") && button("Bots", app.name, () => choose(app))}{more(app, accounts)}{!many && one(app, accounts[0])}</div></div>
          {many && <ul class="ba-accounts">{accounts.map((a) => <li key={a.id}><div class="ba-text"><b>{a.label || "First account"}</b>{a.state !== "on" && <small class={a.state === "out" ? "bad" : ""}>{a.state === "out" ? "Signed out" : "Waiting for you to sign in"}</small>}</div><div class="ba-acts">{one(app, a)}</div></li>)}</ul>}
        </li>;
      })}</ul> : !s.error && <SettingsRow title="Nothing connected yet" desc="Pick an app below. You sign in on its own page, and pick which Bots may use it." />}
      {have.length > 0 && <p class="ba-part">Only the Bots you pick for an app can use it. They ask you in their chat before they send, post, share, pay or delete.</p>}
      {s.whole === false && !s.error && <p class="ba-part">Some accounts could not be read just now, so this list may not be complete.</p>}
    </Group>}

    <Group id={ready || have.length > 0 || s.error ? "set-apps-add" : "set-apps"} title={ready || have.length ? "Add an app" : "Connect an app"} bare>
      {!ready && !have.length && !s.again && <p class="ba-lede">Connect your mail, calendar or anything else you work with, and pick which Bots may use it for you: answer a message, plan a day, look something up.</p>}
      <div class="mp-search-box">
        <span class="mp-search-ico">{Lens}</span>
        <input type="search" class="field mp-search-in" id="ba-find" placeholder={ready && all.length > 40 ? `Search ${all.length} apps` : "Search apps"} aria-label="Search apps" autocomplete="off" value={query} onInput={(ev) => { setQuery(valOf(ev)); setMost(FIRST); }} />
        {query && <button type="button" class="mp-search-clear" aria-label="Clear search" onClick={() => setQuery("")}>{X}</button>}
      </div>
      {can.length > 0 ? <ul class="ba-grid">{can.slice(0, most).map((a) => <li key={a.slug}><button type="button" aria-label={`Connect ${a.name}`} onClick={() => start(a)}><Mark slug={a.slug} name={a.name} /><span class="ba-text"><b>{a.name}</b><small>{a.line}</small></span><i>{Plus}</i></button></li>)}</ul>
        : <p class="st-note" role="status">{!all.length ? "Loading the apps…" : query ? `Nothing found for “${query.trim()}”.${ready ? "" : " Connect a first app, and hundreds more can be searched here."}` : "Every app in the list is connected."}</p>}
      {can.length > most && <button type="button" class="pill sm ba-all" onClick={() => setMost(most + MORE)}>{most === FIRST ? `Show more apps` : "Show more"}</button>}
    </Group>

    {(ready || s.again) && <Group id="set-apps-composio" title="Sign-ins">
      <SettingsRow title="Kept by Composio" desc={`A service that holds the sign-in of each app${s.place ? `, in your workspace ${s.place}` : ""}. Neither fridae nor your Bots see a password.`}
        ctl={<button type="button" class="pill sm" onClick={() => confirm({ title: "Sign out of Composio?", go: "Sign out", going: "Signing out…", body: { do: "sign-out" }, text: "Your Bots can't use any connected app until you sign in again. The apps stay connected at Composio, so they are back when you do." })}>Sign out</button>} />
    </Group>}

    {pick && <Connect key={pick.app.slug + (pick.old?.id || "")} m={m} app={pick.app} old={pick.old} state={s} reload={reload} onClose={close} />}
    {who && <ModalShell id="ba-may" on busy={busy} title={`Which Bots may use ${who.app.name}?`} err={askErr} okLabel={busy ? "Saving…" : "Save"} descId="ba-may-h" onClose={shutWho} onConfirm={() => void save()} wrapRef={whoWrap}
      getStops={(el) => [...el.querySelectorAll<HTMLElement>("select, button:not(:disabled)")]}><Who bots={s.bots || []} may={who.may} asked={s.asked?.[who.app.slug]} onPick={(may) => setWho({ ...who, may })} /></ModalShell>}
    {ask && <ModalShell id="ba-ask" on busy={busy} title={ask.title} err={askErr} descId="ba-ask-say" okLabel={busy ? ask.going : ask.go} onClose={shut} onConfirm={() => void goAsk()} wrapRef={wrap}
      getStops={() => [document.getElementById("ba-ask-no"), document.getElementById("ba-ask-go")]}><p class="sub" id="ba-ask-say">{ask.text}</p></ModalShell>}
  </>;
}
