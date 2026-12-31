/* The server's own page (/console): Settings' window with the server's pages in it, filled by the few calls those need.
   The chats, their events and the message box are the app's (/chat) and are not started here. */
import { render } from "preact";
import { useEffect } from "preact/hooks";
import { api, streamSse } from "../api";
import { setScale, app } from "../app/state";
import { themeHost } from "../app/themes";
import { setHost, type Host } from "../host";
import { loadManagers, onManagerEvent } from "../manager/model";
import { loadGithub } from "../project/github";
import { loadEngine, onEngine } from "../promos/engine";
import { loadVoice } from "../promos/voice";
import { ALL_AIS } from "../providerSetup";
import { Asks } from "../remote/Asks";
import { loadMachines } from "../remote/remote";
import { bots } from "../settings/bots";
import { acceptPlugins } from "../settings/catalog";
import { Settings } from "../settings/Settings";
import { openBook, openSettings, showPage, thePages } from "../settings/state";
import { CompactNav } from "../sidebar/CompactNav";
import { SideHead } from "../sidebar/SideHead";
import { store, useStore } from "../store";
import { book, find } from "./book";
import { views } from "./views";
import { isLeaving, line, loadAgain, loadRoutines, loadServer, newestEvent, routines, server } from "./data";
import { toChat } from "./leave";

async function refresh() {
  let st: any = null;
  try { st = await api("/api/status"); } catch { return; }
  if (!st?.ai) return;
  acceptPlugins(st.official_plugins);
  const s = store.get(), offered = st.ai.offered, ais = Array.isArray(offered) ? ALL_AIS.filter((a) => offered.includes(a[0])) : ALL_AIS;
  const same = JSON.stringify(st) === JSON.stringify(s.status);
  store.set({ polls: s.polls + 1, ...(same ? null : { status: st }), ...(ais.length === s.ais.length ? null : { ais }) });
}
async function loadProjects() {
  try { const r = await api("/api/projects"); if (Array.isArray(r?.projects)) store.set({ projects: r.projects, projReply: r }); } catch {}
  await loadManagers();
}

/* ---- the page's address names the page in front, so a reload and the browser's back button know it ---- */
const pageInAddress = () => decodeURIComponent(location.hash.slice(1));
function followAddress() {
  const go = () => { const page = pageInAddress() || book.home; if (page !== store.get().settings.page && thePages().some((p) => p.id === page)) showPage(page); };
  window.addEventListener("popstate", go);
  let was = store.get().settings.page;
  store.subscribe(() => {
    const { page } = store.get().settings;
    if (page === was) return;
    was = page;
    if (page !== (pageInAddress() || book.home)) history.pushState(null, "", page === book.home ? "/console" : "#" + page);
  });
}

/* ---- what the server tells as it happens ---- */
let soon: ReturnType<typeof setTimeout> | undefined;
const lookSoon = () => { clearTimeout(soon); soon = setTimeout(() => void loadServer(), 400); };
/** New files of this page are there: taken when nothing is being typed. */
function reloadSoon() {
  const el = document.activeElement as HTMLInputElement | null;
  if (el?.matches?.("input, textarea, select") && el.value) setTimeout(reloadSoon, 1500); else loadAgain();
}
const HEARD: Record<string, (e: any) => void> = {
  console: (e) => { if (e.restarting) line.set("restarting"); lookSoon(); },
  setup: (e) => store.set({ setupOut: e.text }), promo_engine: onEngine, tts: () => void loadVoice(),
  manager: onManagerEvent, bots: (e) => bots.set(e.bots), due: () => { void loadManagers(); if (routines.get()) void loadRoutines(); },
  official_plugins: () => void refresh(), settings_changed: () => void refresh(), accounts_changed: () => void refresh(),
  projects_changed: () => void loadProjects(), server_hooks_changed: () => { window.dispatchEvent(new Event("server_hooks")); },
  user_css: (e) => { (window as any).__applyUserCss?.(e); }, theme_set: themeHost.take,
  ui_updated: reloadSoon, busy: lookSoon, done: lookSoon, error: lookSoon, agent_removed: lookSoon,
};
async function listen() {
  let after = newestEvent(), boot: string | null = null;
  const hear = (r: any) => {
    if (r?.boot && boot && r.boot !== boot) { loadAgain(); return; }
    boot = r?.boot || boot;
    for (const e of r?.events || []) { if (e.id > after) { after = e.id; HEARD[e.kind]?.(e); } }
  };
  while (!isLeaving()) {
    try { if ((await streamSse("/api/events/stream?news=1&after=" + after, hear)) === "unsupported") hear(await api("/api/events?after=" + after)); } catch {}
    // the stream ended: the server stopped, or the way to it broke. It is asked until it answers
    do await new Promise((ok) => setTimeout(ok, 700)); while (!(await loadServer()));
    // what was told meanwhile is asked for instead
    after = Math.max(after, newestEvent());
    void refresh(); void loadManagers();
  }
}

function Console() {
  const s = server.use(), here = line.use(), page = useStore("settings").page, name = s?.name || "Server";
  useEffect(() => { document.title = `${name} · fridae`; }, [name]);
  return <>
    <Settings views={views} root={name} find={find} end={<>
      {here && <span class="st-head-note" role="status">{here === "restarting" ? "Restarting…" : "No answer from the server"}</span>}
      <button type="button" class="pill sm" id="cn-chat" onClick={() => toChat()}>Open chat</button>
    </>} />
    {/* the overview lists these itself */}
    {page !== "server" && <Asks />}
  </>;
}

export async function bootConsole() {
  document.documentElement.classList.add("console");
  document.body.classList.add("setup");
  openBook(book);
  setHost(new Proxy({ refresh, loadProjects, setScale, ...themeHost } as unknown as Host, { get: (own: any, key) => key in own ? own[key] : () => undefined }));
  setScale(app.scale);
  store.set({ theme: themeHost.theme() });
  const asked = pageInAddress();
  openSettings(thePages().some((p) => p.id === asked) ? asked : book.home);
  followAddress();
  const at = (id: string) => document.getElementById(id)!;
  render(<div class="mark"><SideHead arrows={false} /></div>, at("side"));
  render(<CompactNav />, at("side-over"));
  render(<Console />, at("sd"));
  at("sd").setAttribute("aria-label", "Server");
  void refresh(); void loadProjects(); void loadMachines(); void loadGithub(); void loadEngine(); void loadVoice();
  void api("/api/user-theme").then((r: any) => { if (r?.ok) (window as any).__applyUserCss?.(r); }, () => {});
  await loadServer();
  setInterval(() => { if (!document.hidden) { void loadServer(); } }, 5000);
  setInterval(() => { if (!document.hidden) { void refresh(); void loadMachines(); } }, 15000);
  document.addEventListener("visibilitychange", () => { if (!document.hidden) { void loadServer(); void refresh(); } });
  void listen();
}
