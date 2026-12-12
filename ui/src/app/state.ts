import { api as apiCall } from "../api";
import { isAgentChatId, isDirectorChatId } from "../agents/servers";
import { SW, splitExpert, swTip } from "../sidebar/team";

export { SW, splitExpert, swTip };

export const docEl = (id: string) => document.getElementById(id) as any;

export const ALL_AIS: [string, string, string, string][] = [
  ["claude", "Claude", "Claude Code", "Install Claude Code from claude.com/claude-code and sign in once."],
  ["gemini", "Gemini", "Google's Antigravity tool", "Install Antigravity's command-line tool (agy) from antigravity.google, then run agy once in a terminal to sign in."],
  ["chatgpt", "ChatGPT", "OpenAI's Codex tool", "Install Codex from chatgpt.com/codex, then sign in to it here."],
  ["cursor", "Cursor", "the Cursor Agent tool", "Install the Cursor Agent command-line tool from cursor.com/cli, then run cursor-agent login once in a terminal to sign in."],
  ["opencode", "OpenCode", "OpenCode's command-line tool", "Install OpenCode from opencode.ai. Fridae signs in to it on its own, below."],
];

export const VIEWS = ["chat", "promos", "newproj", "all"];
export const MODAL_CLASSES = ["setup", "usage", "routines", "pd-open"];
export const STAGE_NAMES: [string, string][] = [
  ["idea", "Idea"], ["design", "Design"], ["build", "Build"],
  ["test", "Test"], ["launch", "Launch"], ["promote", "Promote"],
];
export const LEAD_CARDS = [
  "Waiting for your answer in the Lead's chat",
  "The studio run is paused. Resume it in the Lead's chat",
  "Waiting for your answer in Review",
  "The studio run is paused. Resume it in Review",
];

const params = new URLSearchParams(location.search);
export const ONCE = params.has("once");
export const SHOW = params.get("show");
export const OPEN_MENU = params.has("menu");

export const app = {
  after: 0,
  status: {} as any,
  AIS: ALL_AIS.slice(),
  curProj: null as string | null,
  homeProj: null as string | null,
  view: "chat",
  draftAi: null as string | null,
  lastChat: {} as Record<string, string>,
  lastTab: {} as Record<string, string>,
  agents: new Map<string, any>(),
  current: null as string | null,
  openSeq: 0,
  pendingSelect: null as { id: string; tab?: string } | null,
  wantProj: {} as Record<string, string>,
  draftSeed: {} as Record<string, any>,
  ensuring: false,
  draftOn: false,
  xpWhen: new Map<string, number>(),
  saved: { chats: [], deleted: [] } as any,
  projects: { projects: [], default_parent: "", git: false } as any,
  rvAll: {} as Record<string, any>,
  rvDone: new Map<string, { at: number; gone?: boolean; said: string }>(),
  swarm: new Map<string, any>(),
  bootMark: Infinity,
  booted: false,
  appBoot: null as any,
  scale: 100,
  panelFrom: null as Element | null,
};

/* Cross-module UI callbacks wired at startup to keep state.ts free of circular runtime calls. */
export const hooks = {
  paintNeeds: () => {},
  openSetup: (_section?: string) => {},
  openChatById: (_id: string) => {},
  closeOverlays: () => {},
  setView: (_v: string) => {},
};

const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, v));
try {
  const saved0 = JSON.parse(localStorage.getItem("place") || "null");
  if (saved0 && typeof saved0.proj === "string") {
    app.curProj = saved0.proj;
    app.view = saved0.view || "chat";
  }
} catch {}
try { app.scale = clamp(parseInt(localStorage.getItem("scale") || "100", 10) || 100, 70, 200); } catch {}
try {
  const w = parseInt(localStorage.getItem("side-w") || "", 10);
  document.documentElement.style.setProperty("--side-w", (w ? clamp(w, 200, 480) : 260) + "px");
} catch {}

export const fridaeApp = () => window.fridae;
export const api = (path: string, body?: unknown) => apiCall(path, body);
export const esc = (s: string) =>
  String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

export function el(tag: string, cls?: string, html?: string): any {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (html !== undefined) e.innerHTML = html;
  return e;
}

export const putText = (n: Element | null, t: string) => { if (n && n.textContent !== t) n.textContent = t; };
export const putTitle = (n: HTMLElement | null, t: string) => { if (n && n.title !== t) n.title = t; };
export function putAttr(n: Element | null, k: string, v: string | null) {
  if (!n) return;
  if (v === null) { if (n.hasAttribute(k)) n.removeAttribute(k); }
  else if (n.getAttribute(k) !== v) n.setAttribute(k, v);
}

export function slideMark(host: HTMLElement | null) {
  if (!host) return;
  /* The dock switcher's pill slides to the pressed panel at once, on its own transition: it is the control
     that was pressed, so it answers the press and is never held back or hidden for the panel's entrance. */
  let m = host.querySelector(":scope > .slide-mark") as HTMLElement | null;
  if (!m) {
    m = el("span", "slide-mark");
    m!.setAttribute("aria-hidden", "true");
    host.prepend(m!);
    host.classList.add("slide-host");
    new ResizeObserver(() => slideMark(host)).observe(host);
  }
  const on = host.querySelector(":scope > .on") as HTMLElement | null;
  if (!on || on.hidden || !on.offsetWidth) {
    m!.classList.remove("go");
    m!.style.opacity = "0";
    host.classList.remove("marked");
    return;
  }
  // Write only on change: hosts re-call this on every resize/render, and
  // rewriting identical values churns style recalc without moving anything.
  const tr = `translate(${on.offsetLeft}px, ${on.offsetTop}px)`;
  if (m!.style.transform !== tr) m!.style.transform = tr;
  const w = on.offsetWidth + "px"; if (m!.style.width !== w) m!.style.width = w;
  const h = on.offsetHeight + "px"; if (m!.style.height !== h) m!.style.height = h;
  if (m!.style.opacity !== "1") m!.style.opacity = "1";
  host.classList.add("marked");
  if (!m!.classList.contains("go")) requestAnimationFrame(() => requestAnimationFrame(() => m!.classList.add("go")));
}

export function setScale(v: number) {
  app.scale = clamp(Math.round(v / 5) * 5, 70, 200);
  if (window.__fridaeZoom && window.ipc?.postMessage) {
    document.documentElement.style.zoom = "";
    window.ipc.postMessage("win:zoom|" + app.scale / 100);
  } else {
    document.documentElement.style.zoom = String(app.scale / 100);
  }
  try { localStorage.setItem("scale", String(app.scale)); } catch {}
  fridaeApp()?.store.set({ scale: app.scale });
}

window.setScale = setScale;
try {
  Object.defineProperty(window, "scale", {
    get: () => app.scale,
    set: (v: number) => { app.scale = v; },
    configurable: true,
  });
} catch {}

export const composerEl = () => document.querySelector(".composer") as HTMLElement | null;
export const hasOpenModal = () => MODAL_CLASSES.some((c) => document.body.classList.contains(c));
export const bdName = (s: any) => String(s || "").trim().replace(/^@/, "").toLowerCase();

export const homeOf = (id: string | null | undefined) => (fridaeApp() && id ? fridaeApp().remote.homeOf(id) : "");
export const isHome = (key: string | null | undefined) => !!(fridaeApp() && key && fridaeApp().remote.isHome(key));
export const machineOf = (key: string | null | undefined) => (fridaeApp() && key ? fridaeApp().remote.machineOf(key) : "");
export const isHelper = (p: any) => !!(p && (p.parent || p.team));
export const isChat = (p: any) =>
  !!p && !isHelper(p) && !p.persistent && !p.agentOwner && !isDirectorChatId(p.id) && !isAgentChatId(p.id);
export const isPage = (v: string) => v === "newproj" || v === "all";
export const gameTab = (v: string) => v === "promos";

export const projKey = (p: any) => {
  const of = p?.parent && app.agents.get(p.parent);
  return of?.project?.path || p?.project?.path || homeOf(p?.id);
};

export function pane(id: string) {
  let p = app.agents.get(id);
  if (p) return p;
  p = { id, name: "New chat", turn: null, busy: false, now: "", last: "Idle", xps: {} };
  app.agents.set(id, p);
  fridaeApp().chat.opened(p);
  hooks.paintNeeds();
  return p;
}

export const projectChats = (key: string) =>
  [...app.agents.values()].filter(
    (p) => isChat(p) && projKey(p) === key && (p.started || p.busy || p.id === app.current || (key && !p.started))
  );

export function kindOf(path: string | null | undefined) {
  if (!path) return "plain";
  const pr = (app.projects.projects || []).find((x: any) => x.path === path);
  const t = pr && (pr.type || pr.kind);
  return t === "game" || t === "roblox" ? "game" : "plain";
}

export const thingOf = (path: string | null | undefined) => (kindOf(path) === "game" ? "game" : "project");
export const isGameProj = (key: string | null | undefined) => !!key && kindOf(key) === "game";
export const plainProj = (pr: any) => !!pr && ((pr.type || pr.kind) === "plain" || (!!pr.path && kindOf(pr.path) === "plain"));
export const startStep = (pr: any) => (pr.bible || plainProj(pr) ? "ready" : "kind");
export const parentFor = (kind: string) => (kind === "plain" ? app.projects.default_parent_plain : app.projects.default_parent) || "";

export const boxStatus = () => fridaeApp()?.remote.boxStatus() || app.status;
export function boxAis() {
  const o = boxStatus().ai?.offered;
  return Array.isArray(o) ? ALL_AIS.filter((a) => o.includes(a[0])) : app.AIS;
}
export function defaultAi() {
  const d = boxStatus().ai?.default;
  return boxAis().some((a) => a[0] === d) ? d : "claude";
}
export const chatAi = (p?: any) => p?.ai || (!p && app.draftAi) || defaultAi();
export const aiName = (id: string) => app.AIS.find((x) => x[0] === id)?.[1] ?? (id === "chatgpt" ? "ChatGPT" : "Claude");
export const caps = (ai: string) => boxStatus()?.ai?.caps?.[ai] || {};
export function modeKept(ai: string, id: string) {
  const m = caps(ai).modes;
  return !m || (id === "ask" ? m.ask !== false : m.full !== false);
}
export const allowed = () => app.status.commands || [];

const XP_LAST: Record<string, string> = {
  Stopped: "stopped",
  "Needs attention": "stopped with an error",
  "Needs you": "waiting for an answer",
};
export function xpState(h: any): [string, string] {
  const words = h.busy ? "working · " + (h.now || "starting") : XP_LAST[h.last] || (h.started ? "finished" : "starting");
  return [words, h.busy ? " live" : h.started && h.last !== "Stopped" && h.last !== "Needs attention" ? " ok" : ""];
}

export const cap = (s: string) => (s ? String(s).charAt(0).toUpperCase() + String(s).slice(1) : s);
export const prName = (p: string) => p.split(/[\\/]/).filter(Boolean).pop() || p;
const normPath = (x: string) => String(x || "").replace(/\\/g, "/").replace(/\/+$/, "");
export const samePath = (a: string, b: string) => normPath(a) === normPath(b);

export const swarmOf = (lead: string | null | undefined) => (lead && app.swarm.get(lead)) || null;
export function memberOf(id: string | null | undefined) {
  if (!id) return null;
  for (const s of app.swarm.values()) {
    const m = s.run && (s.members || []).find((x: any) => x?.id === id);
    if (m) return m;
  }
  return null;
}

export const stagesDone = (run: any) => !!(run?.stages?.length && run.stages.every((s: any) => s.status === "done"));
export const runActive = (run: any) => !!(run?.on && !stagesDone(run));
export const rvNeeds = (r: any) => (r?.needs || []).filter((c: any) => !LEAD_CARDS.includes(c.note || ""));
export const rvWaiting = (r: any) => (r?.items || []).filter((i: any) => i.status === "waiting" && !app.rvDone.has(i.id));
export const stageName = (id: string) => STAGE_NAMES.find((s) => s[0] === id)?.[1] ?? cap(id || "");

export const needsOf = (r: any) =>
  rvWaiting(r).filter((i: any) => i.blocking).concat(rvNeeds(r).filter((c: any) => !app.rvDone.has(c.id)));

export function projState(path: string) {
  const r = app.rvAll[path];
  return {
    n: needsOf(r).length,
    working: [...app.agents.values()].some((p) => p.busy && projKey(p) === path),
    strong: rvNeeds(r).some((c: any) => !app.rvDone.has(c.id)) || rvWaiting(r).some((i: any) => i.blocking),
  };
}

export function leadsRun(p: any) {
  const r = p?.project && app.rvAll[p.project.path];
  return !!(r && runActive(r.run) && r.run.lead === p.id);
}

export const chatKnown = (id: string) =>
  !!id && (app.agents.has(id) || (app.saved?.chats || []).some((c: any) => c.id === id));
