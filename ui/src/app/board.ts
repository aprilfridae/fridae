import {
  SW, aiName, api, app, composerEl, docEl, el, esc, fridaeApp, hooks,
  isHelper, projKey, putAttr, putText, putTitle, setScale, swTip, swarmOf, thingOf,
} from "./state";
import { TAB_W, TAB_H } from "../chat/PullBar";
import { sideDrawerPaths } from "../chat/tab";

export function teamsToStore() {
  const teams: Record<string, any> = {};
  for (const [lead, t] of app.swarm) teams[lead] = { run: t.run || null, members: t.members || [] };
  fridaeApp().store.set({ teams });
}

let stepsT: any = 0;
export function stepsToStore() {
  const steps: Record<string, any> = {};
  for (const p of app.agents.values()) if (p.steps || p.recent) steps[p.id] = { n: p.steps || 0, recent: p.recent || [] };
  fridaeApp().store.set({ steps });
}

export function stepsSoon() {
  if (app.view !== "all" || stepsT) return;
  stepsT = setTimeout(() => { stepsT = 0; stepsToStore(); }, 250);
}

const swTimers = new Map<string, any>();
const swBusy = new Map<string, boolean | string>();

export function swarmSoon(lead: string) {
  if (!lead || swTimers.has(lead)) return;
  swTimers.set(lead, setTimeout(() => { swTimers.delete(lead); loadSwarm(lead); }, 120));
}

export async function loadSwarm(lead: string) {
  if (swBusy.has(lead)) { swBusy.set(lead, "again"); return; }
  swBusy.set(lead, true);
  let again = false;
  try {
    const had = app.swarm.get(lead), last = had && had.run && had.board.length ? had.board[had.board.length - 1].t : 0;
    const r = await api("/api/swarm?lead=" + encodeURIComponent(lead) + (last ? "&since=" + last : ""));
    if (!r || typeof r !== "object" || !("run" in r)) return;
    if (last && r.run !== had.run) { app.swarm.delete(lead); teamsToStore(); again = true; return; }
    const s = had && had.run === r.run ? had : { board: [] as any[], seen: 0, gen: 0 };
    s.run = r.run || null;
    s.ceiling = r.ceiling;
    s.members = Array.isArray(r.members) ? r.members.filter((m: any) => m && m.id) : [];
    if (!s.run) { s.board = []; s.seen = 0; }
    for (const l of (s.run && r.board) || []) {
      if (!l || typeof l.t !== "number") continue;
      if (l.t < last || (l.t === last && s.board.some((x: any) => x.t === l.t && x.from === l.from && x.text === l.text))) continue;
      s.board.push(l);
    }
    if (s !== had) s.seen = s.board.length;
    if (s.board.length > 600) {
      const cut = s.board.length - 600;
      s.board.splice(0, cut);
      s.seen = Math.max(0, s.seen - cut);
      s.gen++;
    }
    app.swarm.set(lead, s);
    teamsToStore();
    if (bdLead() === lead) paintBoard();
  } catch {}
  finally {
    const more = swBusy.get(lead) === "again";
    swBusy.delete(lead);
    if (again || more) swarmSoon(lead);
  }
}

export function swarmPrime() {
  const leads = new Set<string>();
  for (const r of Object.values(app.rvAll)) if (r && r.run && r.run.lead) leads.add(r.run.lead);
  for (const h of app.agents.values()) if (isHelper(h) && h.parent) leads.add(h.parent);
  const p = app.current ? app.agents.get(app.current) : null;
  if (p) leads.add(isHelper(p) ? p.parent : p.id);
  leads.forEach(swarmSoon);
}

export function swarmFocus(p: any) {
  if (p) swarmSoon(isHelper(p) ? p.parent : p.id);
  paintBoard();
}

let bdShut = false, bdNarrow = false, bdNarrowOpen = false;
try { bdShut = localStorage.getItem("board-shut") === "1"; } catch {}
const BD_FOOT_H = 64, BD_FOOT_W = 16;
const BD_OPEN_MS = 260, BD_CLOSE_MS = 220;
const bdEase = (u: number) => (u >= 1 ? 1 : u <= 0 ? 0 : 1 - Math.pow(1 - u, 2.1));
const bdStill = () => typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
let bdMetrics = { w: TAB_H, h: TAB_W, open: false, panelW: 340, tabW: TAB_H, H: 500, boxW: 360 };
let bdBoxDim = { w: 0, h: 0 };
const bdSpring = {
  w: TAB_H, h: TAB_W, fromW: TAB_H, fromH: TAB_W, toW: TAB_H, toH: TAB_W, t0: 0, dur: BD_OPEN_MS,
  raf: 0, running: false, ready: false,
  open: false, arrived: false, side: 0, peak: 340,
};

function bdWant() {
  const bodyEl = document.querySelector(".body") as HTMLElement | null;
  const H = Math.max(TAB_W, (bodyEl && bodyEl.clientHeight) || 500);
  const bw = (bodyEl && bodyEl.clientWidth) || 900;
  const panelW = bdNarrow ? Math.max(240, Math.min(300, Math.round(bw * 0.42))) : 340;
  const u = docEl("bd-unread") as HTMLElement | null;
  const badgeW = u && !u.hidden ? Math.max(16, Math.ceil(Math.max(u.offsetWidth, u.scrollWidth) || (u.textContent || "").length * 7 + 6)) : 0;
  const tabW = badgeW ? Math.max(24, badgeW + 8) : TAB_H;
  const open = bdNarrow ? bdNarrowOpen : !bdShut;
  const boxW = Math.ceil(panelW + BD_FOOT_W + Math.max(tabW, 48) + 4);
  bdMetrics = { w: open ? panelW : tabW, h: open ? H : Math.min(TAB_W, H), open, panelW, tabW, H, boxW };
  return bdMetrics;
}

function bdDraw(t = bdMetrics) {
  const board = docEl("board") as HTMLElement | null;
  if (!board || board.hidden) return;
  const s = bdSpring;
  board.style.setProperty("--bd-w", t.panelW + "px");
  if (t.open) s.peak = t.panelW;
  const dw = Math.max(TAB_H * 0.6, s.w);
  const dh = Math.max(TAB_W * 0.6, Math.min(t.H, s.h));
  if (t.open && !s.arrived) {
    const sd = Math.abs(dw - t.w) < 0.8 ? 0 : Math.sign(dw - t.w);
    if (sd === 0 || (s.side && sd !== s.side)) s.arrived = true;
    else s.side = sd;
  }
  const there = t.open && s.arrived;
  const k = there ? 1 : Math.max(0, Math.min(1, (dw - t.tabW) / Math.max(1, s.peak - t.tabW)));
  const f = Math.max(0, Math.min(1, (k - 0.6) / 0.4));
  const boxW = Math.max(t.boxW, Math.ceil(dw + BD_FOOT_W + 4));
  const p = sideDrawerPaths(dw, dh, t.H, boxW, { h: BD_FOOT_H, w: BD_FOOT_W, f });

  const colW = !t.open && k < 0.01 ? 0 : Math.max(0, dw - t.tabW * (1 - k));
  board.style.width = colW.toFixed(2) + "px";

  const dimsChanged = bdBoxDim.w !== boxW || bdBoxDim.h !== t.H;
  const glass = docEl("bd-glass") as HTMLElement | null;
  if (glass) {
    if (dimsChanged) glass.style.width = boxW + "px";
    const cut = `path('${p.fill}')`;
    glass.style.clipPath = cut;
    (glass.style as any).webkitClipPath = cut;
  }

  const edge = docEl("bd-edge") as unknown as SVGSVGElement | null;
  const path = docEl("bd-edge-path") as unknown as SVGPathElement | null;
  if (edge && path) {
    if (dimsChanged) {
      edge.setAttribute("width", String(boxW));
      edge.setAttribute("height", String(t.H));
      edge.setAttribute("viewBox", `0 0 ${boxW} ${t.H}`);
    }
    path.setAttribute("d", p.line);
  }

  const clip = docEl("bd-clip") as HTMLElement | null;
  if (clip) {
    if (dimsChanged) clip.style.width = boxW + "px";
    const cut = `path('${p.fill}')`;
    clip.style.clipPath = cut;
    (clip.style as any).webkitClipPath = cut;
  }
  if (dimsChanged) bdBoxDim = { w: boxW, h: t.H };

  const panel = docEl("bd-panel") as HTMLElement | null;
  if (panel) {
    const op = there ? 1 : Math.max(0, Math.min(1, (k - 0.35) / 0.55, t.open ? 1 - Math.max(0, dw - t.w) / 40 : 1));
    panel.style.left = "";
    panel.style.right = "0";
    panel.style.opacity = String(op);
    panel.style.pointerEvents = op > 0.2 ? "auto" : "none";
    panel.toggleAttribute("inert", !t.open);
  }

  const rail = docEl("bd-rail") as HTMLElement | null;
  if (rail) {
    const y0 = Math.max(0, (t.H - dh) / 2);
    rail.style.top = y0.toFixed(2) + "px";
    rail.style.width = dw.toFixed(2) + "px";
    rail.style.height = dh.toFixed(2) + "px";
    rail.style.opacity = String(Math.max(0, 1 - k * 2.5));
    const railGone = k > 0.05;
    rail.style.pointerEvents = railGone ? "none" : "";
    rail.toggleAttribute("inert", t.open);
  }

  const foot = docEl("bd-foot") as HTMLElement | null;
  if (foot) {
    foot.style.right = (dw - 0.5).toFixed(2) + "px";
    foot.style.top = ((t.H - BD_FOOT_H) / 2).toFixed(2) + "px";
    foot.style.width = (BD_FOOT_W * f).toFixed(2) + "px";
    foot.style.height = BD_FOOT_H + "px";
    foot.style.opacity = String(Math.max(0, (f - 0.4) / 0.6));
    const hidden = f <= 0.6;
    foot.style.pointerEvents = hidden ? "none" : "auto";
    foot.tabIndex = hidden ? -1 : 0;
    foot.toggleAttribute("inert", hidden);
    foot.setAttribute("aria-hidden", hidden ? "true" : "false");
  }
}

function bdSync(animate: boolean) {
  const board = docEl("board") as HTMLElement | null;
  if (!board || board.hidden) {
    cancelAnimationFrame(bdSpring.raf);
    bdSpring.running = false;
    bdSpring.ready = false;
    return;
  }
  const t = bdWant();
  const s = bdSpring;
  board.style.setProperty("--bd-w", t.panelW + "px");
  const flipped = t.open !== s.open;
  if (flipped) { s.open = t.open; s.arrived = false; s.side = 0; }
  if (!animate && s.running && !flipped) {
    s.toW = t.w; s.toH = t.h;
    return;
  }
  if (!animate || !s.ready || bdStill()) {
    cancelAnimationFrame(s.raf);
    s.running = false;
    s.w = t.w; s.h = t.h; s.fromW = t.w; s.fromH = t.h; s.toW = t.w; s.toH = t.h;
    s.ready = true;
    if (t.open) s.arrived = true;
    bdDraw(t);
    return;
  }
  s.fromW = s.w; s.fromH = s.h; s.toW = t.w; s.toH = t.h;
  s.t0 = performance.now();
  const frac = t.panelW > 0 ? Math.abs(t.w - s.w) / Math.max(1, t.panelW - t.tabW) : 1;
  s.dur = Math.max(110, Math.round((t.open ? BD_OPEN_MS : BD_CLOSE_MS) * Math.max(0.4, frac)));
  if (s.running) return;
  s.running = true;
  const step = (now: number) => {
    s.raf = 0;
    const goal = bdMetrics;
    const u = Math.max(0, Math.min(1, (now - s.t0) / Math.max(1, s.dur)));
    const e = bdEase(u);
    s.w = s.fromW + (s.toW - s.fromW) * e;
    s.h = s.fromH + (s.toH - s.fromH) * e;
    const done = u >= 1;
    if (done) { s.w = s.toW; s.h = s.toH; if (goal.open) s.arrived = true; }
    bdDraw(goal);
    if (!done) s.raf = requestAnimationFrame(step);
    else s.running = false;
  };
  s.raf = requestAnimationFrame(step);
}
let bdFilter = { f: "all", name: "" };
const bdDrawn = { sig: "", n: 0, prev: null as any, lead: "" };
const BD_HUES = ["#8db4ff", "#f3a6c8", "#93dcae", "#f2c27a", "#bfa4ff", "#7fd3d6", "#ff9e86", "#d3d67c"];
const bdName = (s: any) => String(s || "").trim().replace(/^@/, "").toLowerCase();
const bdIsMe = (s: any) => ["you", "user", "me"].includes(bdName(s));
const bdReEsc = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

function bdHue(s: any, name: string) {
  const n = bdName(name);
  if (!n || bdIsMe(n) || ["all", "lead", "system", "app"].includes(n)) return "";
  const i = ((s && s.members) || []).findIndex((m: any) => bdName(m.name) === n);
  if (i >= 0) return BD_HUES[i % BD_HUES.length];
  let h = 0;
  for (const ch of n) h = (h * 31 + ch.charCodeAt(0)) >>> 0;
  return BD_HUES[h % BD_HUES.length];
}

const bdStyle = (c: string) => (c ? ' style="--c:' + c + '"' : "");
export function bdLead() {
  const p = app.current ? app.agents.get(app.current) : null;
  return p && !isHelper(p) ? p.id : null;
}

const bdToMe = (l: any) => (l.to || []).some(bdIsMe) || /(^|[^\w-])@(you|user|me)\b/i.test(l.text || "");
function bdHas(l: any, name: string) {
  if (bdName(l.from) === name || (l.to || []).some((t: any) => bdName(t) === name)) return true;
  return new RegExp("(^|[^\\w-])@" + (l.kind === "system" ? "?" : "") + bdReEsc(name) + "(?![\\w-])", "i").test(l.text || "");
}
const bdKeep = (l: any) => (bdFilter.f === "me" ? bdToMe(l) : bdFilter.f === "one" ? bdHas(l, bdFilter.name) : true);
const bdTime = (t: number, long?: boolean) => {
  const d = new Date(t > 1e12 ? t : t * 1000);
  return long ? d.toLocaleString([], { weekday: "short", hour: "numeric", minute: "2-digit", second: "2-digit" }) : d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
};

function bdWho(_s: any, name: string) {
  const n = bdName(name);
  return bdIsMe(n) ? "You" : n === "lead" ? "Lead" : n === "all" ? "everyone" : n === "system" || n === "app" || !n ? "Fridae" : n;
}

function bdTo(_s: any, l: any) {
  const to = [...new Set((l.to || []).map(bdName).filter(Boolean))];
  if (!to.length) return "";
  if (to.includes("all")) return "to everyone";
  return "to " + to.map((t) => (bdIsMe(t) ? "you" : t === "lead" ? "the Lead" : "@" + t)).join(", ");
}

function bdMarkup(s: any, text: string) {
  return esc(String(text || "")).replace(/(^|[^\w-])@([\w][\w.-]*[\w]|[\w])/g, (_all, pre, n) =>
    pre + '<span class="bd-at' + (bdIsMe(n) ? " me" : "") + '"' + bdStyle(bdHue(s, n)) + ">@" + n + "</span>"
  );
}

const BD_KINDS: Record<string, string> = { done: "done", verify: "checked", merged: "merged", failed: "failed" };
function bdKindTip(kind: string, thing: string) {
  return kind === "done"
    ? "It says its part is done. It is checked next."
    : kind === "verify"
      ? "A checker's verdict: it ran the " + thing + "'s checks and read the change against the brief."
      : kind === "merged"
        ? "Checked and added to the run's copy of the " + thing + "."
        : kind === "failed"
          ? "A check did not pass. It goes back to the member with what failed."
          : "";
}

function bdLine(s: any, l: any, prev: any, thing: string) {
  const kind = l.kind === "system" || BD_KINDS[l.kind] ? l.kind : "msg";
  if (kind === "system") {
    const d = el("div", "bd-l k-system", "<span></span>");
    d.firstChild.textContent = l.text || "";
    d.title = bdTime(l.t, true);
    return d;
  }
  const mine = bdIsMe(l.from);
  const d = el("div", "bd-l k-" + kind + (mine ? " mine" : bdToMe(l) ? " tome" : ""));
  const same =
    prev && prev.kind !== "system" && kind === "msg" && (prev.kind || "msg") === "msg" &&
    bdName(prev.from) === bdName(l.from) &&
    (prev.to || []).map(bdName).join() === (l.to || []).map(bdName).join() && l.t - prev.t < 120;
  if (same) d.classList.add("cont");
  const meta = el("div", "bd-meta", '<b class="bd-from"' + bdStyle(bdHue(s, l.from)) + '></b><span class="bd-to"></span><span class="bd-k"></span><time></time>');
  meta.querySelector(".bd-from").textContent = bdWho(s, l.from);
  const to = bdTo(s, l);
  meta.querySelector(".bd-to").textContent = to;
  meta.querySelector(".bd-to").title = to;
  const k = meta.querySelector(".bd-k");
  if (BD_KINDS[kind]) {
    k.innerHTML = kind === "done" || kind === "merged"
      ? '<svg width="9" height="9" viewBox="0 0 9 9" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="' + (kind === "done" ? "M1.5 4.8 3.6 6.8 7.5 2.2" : "M2.5 1.5v6M2.5 4.5c2.5 0 4-1 4-3") + '"/></svg>'
      : "";
    k.append(BD_KINDS[kind]);
    k.title = bdKindTip(kind, thing);
  }
  const time = meta.querySelector("time");
  time.textContent = bdTime(l.t);
  time.title = bdTime(l.t, true);
  d.appendChild(meta);
  d.appendChild(el("div", "bd-text", bdMarkup(s, l.text)));
  return d;
}

export function bdFit() {
  const ta = docEl("bd-say");
  if (!ta) return;
  ta.style.height = "auto";
  ta.style.height = Math.min(ta.scrollHeight, 120) + "px";
}

function bdHint(text: string, bad?: boolean) {
  const h = docEl("bd-hint");
  if (!h) return;
  h.dataset.said = text ? "1" : "";
  h.textContent = text || "";
  h.classList.toggle("bad", !!bad);
  paintPost();
}

function bdTargets(s: any, text: string) {
  const valid = new Set(["all", "lead"].concat((s.members || []).map((m: any) => bdName(m.name))));
  const got: string[] = [], unknown: string[] = [];
  for (const m of String(text).matchAll(/(^|[^\w-])@([\w][\w.-]*[\w]|[\w])/g)) {
    const n = bdName(m[2]);
    (valid.has(n) ? got : unknown).push(n);
  }
  return { to: got.includes("all") ? ["all"] : [...new Set(got)], unknown };
}

function paintPost() {
  const s = swarmOf(bdLead()), ta = docEl("bd-say"), h = docEl("bd-hint");
  if (!s || !ta || !h) return;
  const text = ta.value.trim();
  const t = bdTargets(s, text);
  const send = docEl("bd-send");
  if (send) send.disabled = !text || !t.to.length || !!send.dataset.busy;
  if (h.dataset.said) return;
  h.classList.remove("bad");
  const naming = /(^|[^\w-])@[\w.-]*$/.test(ta.value.slice(0, ta.selectionStart));
  h.textContent = text && !t.to.length && naming
    ? "Pick a name, or keep typing."
    : text && !t.to.length
      ? (t.unknown.length ? "No one on this team is called @" + t.unknown[0] + ". Type @ to pick a name." : "Start with @ and a name, or @all, so it reaches someone.")
      : t.to.includes("all")
        ? "Goes to everyone on the team. Enter posts."
        : t.to.length
          ? "Goes to " + t.to.map((n) => (n === "lead" ? "the Lead" : "@" + n)).join(", ") + ", and wakes " + (t.to.length === 1 ? "it" : "them") + " if parked. Enter posts."
          : "@name wakes one member, @all reaches everyone. The Lead reads it all.";
}

async function bdPost() {
  const lead = bdLead(), s = swarmOf(lead), ta = docEl("bd-say"), send = docEl("bd-send");
  if (!lead || !s || !ta || !send || send.dataset.busy) return;
  const text = ta.value.trim();
  if (!text) return;
  const { to } = bdTargets(s, text);
  if (!to.length) { paintPost(); return; }
  send.dataset.busy = "1";
  paintPost();
  let r: any;
  try { r = await api("/api/swarm", { action: "post", lead, to, text }); } catch { r = { ok: false, error: "Could not reach the app." }; }
  delete send.dataset.busy;
  if (r && r.ok) {
    ta.value = "";
    bdFit();
    bdHint("");
    if (bdFilter.f === "me") bdFilter = { f: "all", name: "" };
    loadSwarm(lead);
  } else {
    bdHint((r && r.error) || "That did not post. Try again.", true);
  }
}

let bdAc = { items: [] as any[], at: 0, from: 0, q: null as string | null };
function bdAcPaint() {
  const ta = docEl("bd-say"), list = docEl("bd-ac"), s = swarmOf(bdLead());
  if (!ta || !list) return;
  const upto = ta.value.slice(0, ta.selectionStart), m = /(^|[^\w-])@([\w.-]*)$/.exec(upto);
  const shut = () => { list.classList.remove("on"); bdAc.items = []; ta.removeAttribute("aria-activedescendant"); };
  if (!s || !m || document.activeElement !== ta || ta.selectionStart !== ta.selectionEnd) return shut();
  const q = m[2].toLowerCase(), members = s.members || [];
  const all = [{ n: "all", what: "Everyone on the team", dot: "", c: "" }]
    .concat(members.some((x: any) => bdName(x.name) === "lead") ? [] : [{ n: "lead", what: "The Lead, who sees everything", dot: "", c: "" }])
    .concat(members.map((x: any) => ({
      n: bdName(x.name),
      what: [x.role, (SW[x.status] || {}).word].filter(Boolean).join(" · "),
      dot: (SW[x.status] || {}).dot || "",
      c: bdHue(s, x.name),
    })));
  const hits = all.filter((c) => c.n.startsWith(q)).concat(all.filter((c) => !c.n.startsWith(q) && c.n.includes(q)));
  if (!hits.length || (hits.length === 1 && hits[0].n === q)) return shut();
  bdAc = { items: hits, at: bdAc.q === q ? Math.min(bdAc.at, hits.length - 1) : 0, from: upto.length - m[2].length - 1, q };
  list.replaceChildren(...hits.map((c, i) => {
    const b = el("button", "bd-opt" + (i === bdAc.at ? " sel" : ""), '<span class="dot' + c.dot + '"' + (c.dot ? "" : ' style="visibility:hidden"') + "></span><b" + bdStyle(c.c) + ">@" + esc(c.n) + "</b><small></small>");
    b.id = "bd-opt-" + i;
    b.setAttribute("role", "option");
    b.setAttribute("aria-selected", i === bdAc.at ? "true" : "false");
    b.tabIndex = -1;
    b.querySelector("small").textContent = c.what;
    b.onmousedown = (e: MouseEvent) => { e.preventDefault(); bdPick(i); };
    return b;
  }));
  list.classList.add("on");
  ta.setAttribute("aria-activedescendant", "bd-opt-" + bdAc.at);
  const sel = list.children[bdAc.at];
  if (sel) sel.scrollIntoView({ block: "nearest" });
}

function bdPick(i: number) {
  const ta = docEl("bd-say"), it = bdAc.items[i];
  if (!ta || !it) return;
  const end = ta.selectionStart, rest = ta.value.slice(end).replace(/^[\w.-]*/, "");
  ta.value = ta.value.slice(0, bdAc.from) + "@" + it.n + " " + rest.replace(/^\s+/, "");
  const at = bdAc.from + it.n.length + 2;
  ta.setSelectionRange(at, at);
  docEl("bd-ac").classList.remove("on");
  bdAc.items = [];
  bdFit();
  bdHint("");
  ta.focus();
}

export function paintBoard(animate = false) {
  const board = docEl("board");
  if (!board) return;
  const lead = bdLead(), s = swarmOf(lead), on = !!(s && s.run);
  board.hidden = !on;
  board.parentNode.classList.toggle("with-board", on);
  if (!on) { bdSync(false); const ac = docEl("bd-ac"); if (ac) ac.classList.remove("on"); return; }
  if (bdDrawn.lead !== lead) {
    bdDrawn.lead = lead || "";
    bdSpring.ready = false;
    bdFilter = { f: "all", name: "" };
    const ta = docEl("bd-say");
    if (ta) ta.value = "";
    bdFit();
    bdHint("");
  }
  const open = bdNarrow ? bdNarrowOpen : !bdShut;
  const thing = thingOf(projKey(app.agents.get(lead!)));
  board.classList.toggle("narrow", bdNarrow);
  board.classList.toggle("shut", !open);
  putAttr(docEl("bd-rail"), "aria-expanded", open ? "true" : "false");
  const members = s.members || [];
  if (bdFilter.f === "one" && !members.some((m: any) => bdName(m.name) === bdFilter.name)) bdFilter = { f: "all", name: "" };

  const count: Record<string, number> = {};
  members.forEach((m: any) => { count[m.status] = (count[m.status] || 0) + 1; });
  const parts = ["working", "verifying", "parked", "merged", "failed", "stopped"].filter((k) => count[k]).map((k) => count[k] + " " + SW[k].word);
  const cap = typeof s.ceiling === "number" ? s.ceiling : app.status.swarm_ceiling;
  const sum = docEl("bd-sum"), ssig = parts.join() + "|" + cap;
  if (sum && sum.dataset.sig !== ssig) {
    sum.dataset.sig = ssig;
    sum.textContent = (parts.length ? parts.join(" · ") : "The team is getting ready") + (cap ? " · " : "");
    if (cap) {
      const b = el("button", "linkish");
      b.textContent = "up to " + cap + " at once";
      b.title = "How many experts may work at the same time: Settings, Experts";
      b.onclick = () => hooks.openSetup("experts");
      sum.appendChild(b);
    }
    sum.title = sum.textContent;
  }

  const who = docEl("bd-who");
  const wsig = members.map((m: any) => [m.id, m.name, m.role, m.status, m.ai, m.model, m.studio_turn ? 1 : 0].join("|")).join("\n") + "\n" + bdFilter.f + bdFilter.name;
  if (who && who.dataset.sig !== wsig) {
    who.dataset.sig = wsig;
    who.replaceChildren(...members.map((m: any) => {
      const n = bdName(m.name), sw = SW[m.status] || { word: m.status || "", dot: "" };
      const c = el("button", "bd-m" + (m.status === "parked" || m.status === "stopped" ? " dim" : ""), '<span class="dot' + sw.dot + '"></span><span></span>');
      c.style.setProperty("--c", bdHue(s, n));
      c.lastChild.textContent = n;
      if (m.studio_turn) c.appendChild(el("i", "bd-turn", "Studio"));
      const ai = m.ai ? aiName(m.ai) + (m.model ? " · " + m.model : "") : "";
      c.title = [["@" + n, m.role, sw.word, ai].filter(Boolean).join(" · ") + ".", swTip(m.status, thing, m.role), m.studio_turn ? "It has the Studio turn." : "", "Press to see only its lines."].filter(Boolean).join(" ");
      const pressed = bdFilter.f === "one" && bdFilter.name === n;
      c.setAttribute("aria-pressed", pressed ? "true" : "false");
      c.onclick = () => { bdFilter = pressed ? { f: "all", name: "" } : { f: "one", name: n }; paintBoard(); };
      return c;
    }));
  }

  const toMe = s.board.filter((l: any) => !bdIsMe(l.from) && bdToMe(l)).length;
  docEl("bd-seg").querySelectorAll("button").forEach((b: any) => {
    const isOn = bdFilter.f === b.dataset.f;
    b.classList.toggle("on", isOn);
    putAttr(b, "aria-pressed", isOn ? "true" : "false");
    if (b.dataset.f === "me") {
      const t = "To you" + (toMe ? '<span class="n">' + toMe + "</span>" : "");
      if (b.innerHTML !== t) b.innerHTML = t;
      b.title = "Only what the team wrote to you";
    }
  });
  const only = docEl("bd-only"), m1 = bdFilter.f === "one" && members.find((m: any) => bdName(m.name) === bdFilter.name);
  only.hidden = !m1;
  if (m1 && only.dataset.sig !== m1.id + bdFilter.name) {
    only.dataset.sig = m1.id + bdFilter.name;
    only.innerHTML = "Only <b" + bdStyle(bdHue(s, bdFilter.name)) + ">@" + esc(bdFilter.name) + "</b>";
    const go = el("button", "linkish", "Open its chat");
    go.onclick = () => hooks.openChatById(m1.id);
    only.appendChild(go);
  } else if (!m1) {
    only.dataset.sig = "";
  }

  const log = docEl("bd-log"), fsig = lead + "|" + s.run + "|" + s.gen + "|" + bdFilter.f + "|" + bdFilter.name;
  const wasDown = log.scrollHeight - log.scrollTop - log.clientHeight < 48;
  let fresh = false;
  if (bdDrawn.sig !== fsig || s.board.length < bdDrawn.n) {
    log.replaceChildren();
    bdDrawn.sig = fsig;
    bdDrawn.n = 0;
    bdDrawn.prev = null;
    fresh = true;
  }
  const add: HTMLElement[] = [];
  for (let i = bdDrawn.n; i < s.board.length; i++) {
    const l = s.board[i];
    if (!bdKeep(l)) continue;
    add.push(bdLine(s, l, bdDrawn.prev, thing));
    bdDrawn.prev = l;
  }
  bdDrawn.n = s.board.length;
  if (add.length) {
    const e0 = log.querySelector(".bd-empty");
    if (e0) e0.remove();
    if (!fresh && open) add.forEach((n) => n.classList.add("enter"));
    log.append(...add);
  }
  if (!log.querySelector(".bd-l")) {
    const say0 = bdFilter.f === "me"
      ? "Nothing written to you yet. When a member needs you, it shows here."
      : bdFilter.f === "one"
        ? "Nothing from or to @" + bdFilter.name + " yet."
        : "Nothing on the board yet. The team writes here as it works on your " + thing + ": who is doing what, questions for each other, and every check.";
    let e0 = log.querySelector(".bd-empty");
    if (!e0) { e0 = el("p", "bd-empty"); log.appendChild(e0); }
    putText(e0, say0);
  }
  if (fresh || wasDown) log.scrollTop = log.scrollHeight;

  if (open && !document.hidden && app.view === "chat") s.seen = s.board.length;
  const unread = Math.max(0, s.board.length - s.seen), u = docEl("bd-unread");
  const hadUnread = !u.hidden, prevBadge = u.textContent || "", nextBadge = unread > 99 ? "99+" : String(unread);
  u.hidden = !unread || open;
  putText(u, nextBadge);
  putTitle(docEl("bd-rail"), "Show the team board" + (unread ? " (" + unread + " new " + (unread === 1 ? "line" : "lines") + ")" : ""));
  bdSync(animate || (bdSpring.ready && !open && (hadUnread !== !u.hidden || (!u.hidden && prevBadge !== nextBadge))));
  paintPost();
}

function bdOpen(on: boolean) {
  if (bdNarrow) bdNarrowOpen = on;
  else { bdShut = !on; try { localStorage.setItem("board-shut", on ? "0" : "1"); } catch {} }
  paintBoard(true);
  if (on) {
    const panel = docEl("bd-panel");
    if (panel) panel.removeAttribute("inert");
    const log = docEl("bd-log");
    if (log) log.scrollTop = log.scrollHeight;
    docEl("bd-say")?.focus({ preventScroll: true });
  } else {
    const rail = docEl("bd-rail");
    if (rail) {
      rail.removeAttribute("inert");
      rail.focus({ preventScroll: true });
    }
  }
}

export const overPage = () =>
  ["setup", "usage", "routines", "pd-open"].some((c) => document.body.classList.contains(c)) ||
  !!document.querySelector(".dlg-wrap:not([hidden]), #light.on, .pal[aria-modal=true]");
export const takesFiles = () => app.view === "chat" && !overPage();
const addFile = (file: File) => fridaeApp().chat.addFile(file);
const dropTarget = () => {
  if (app.view === "promos") { fridaeApp().promos.dragIn(); return docEl("pr-form"); }
  return composerEl();
};
export const dropOff = () => {
  const c = composerEl();
  if (c) c.classList.remove("drop");
  const pf = docEl("pr-form");
  if (pf) pf.classList.remove("drop");
};
export const addClips = (paths: string[]) => { dropOff(); fridaeApp().chat.addClips(paths); };
export const attachedHere = (e: any) => { dropOff(); fridaeApp().chat.attached(e); };

export function panelOpened(first: Element | null) {
  if (!app.panelFrom) app.panelFrom = document.activeElement;
  if (document.body.classList.contains("pd-open")) (document.querySelector(".app") as any).inert = true;
  else document.querySelectorAll(".stage, #side > :not(.side-foot)").forEach((x: any) => { x.inert = true; });
  if (first) (first as HTMLElement).focus({ preventScroll: true });
}

export function panelClosed() {
  if (document.body.classList.contains("setup") || document.body.classList.contains("usage") || document.body.classList.contains("routines") || document.body.classList.contains("pd-open")) return;
  document.querySelectorAll(".app, .stage, #side > *").forEach((x: any) => { x.inert = false; });
  const back = app.panelFrom;
  app.panelFrom = null;
  if (back && back !== document.body && document.contains(back) && back.getClientRects().length) (back as HTMLElement).focus({ preventScroll: true });
}

export function bindBoardAndGlobalListeners() {
  document.addEventListener("animationend", (e: any) => {
    if (e.animationName === "rise" && e.target.classList) e.target.classList.remove("enter");
  });

  if (docEl("bd-rail")) docEl("bd-rail").onclick = () => bdOpen(true);
  if (docEl("bd-foot")) docEl("bd-foot").onclick = () => bdOpen(false);
  if (docEl("bd-shut")) docEl("bd-shut").onclick = () => bdOpen(false);
  if (docEl("bd-seg")) docEl("bd-seg").onclick = (e: MouseEvent) => {
    const b = (e.target as Element).closest("button") as HTMLButtonElement | null;
    if (!b) return;
    bdFilter = { f: b.dataset.f || "all", name: "" };
    paintBoard();
  };
  if (docEl("board")) docEl("board").addEventListener("keydown", (e: KeyboardEvent) => {
    if (e.key === "Escape" && bdNarrow && bdNarrowOpen && !docEl("bd-ac").classList.contains("on")) {
      e.preventDefault();
      bdOpen(false);
    }
  });
  const bodyEl = document.querySelector(".body") as HTMLElement | null;
  if (bodyEl) {
    new ResizeObserver(() => {
      const w = bodyEl.offsetWidth, n = w > 0 && w < 760;
      if (n !== bdNarrow) { bdNarrow = n; if (n) bdNarrowOpen = false; paintBoard(); }
      else if (bdSpring.ready) bdSync(false);
    }).observe(bodyEl);
  }
  document.addEventListener("visibilitychange", () => { if (!document.hidden) paintBoard(); });
  if (docEl("bd-send")) docEl("bd-send").onclick = bdPost;

  const ta = docEl("bd-say");
  if (ta) {
    ta.setAttribute("aria-autocomplete", "list");
    ta.setAttribute("aria-controls", "bd-ac");
    ta.addEventListener("input", () => { bdFit(); bdHint(""); bdAcPaint(); });
    ta.addEventListener("click", bdAcPaint);
    ta.addEventListener("blur", () => setTimeout(bdAcPaint, 0));
    ta.addEventListener("keyup", (e: KeyboardEvent) => {
      if (e.key === "ArrowLeft" || e.key === "ArrowRight" || e.key === "Home" || e.key === "End") bdAcPaint();
    });
    ta.addEventListener("keydown", (e: KeyboardEvent) => {
      if (e.isComposing) return;
      if (docEl("bd-ac").classList.contains("on") && bdAc.items.length) {
        if (e.key === "ArrowDown" || e.key === "ArrowUp") {
          e.preventDefault();
          bdAc.at = (bdAc.at + (e.key === "ArrowDown" ? 1 : -1) + bdAc.items.length) % bdAc.items.length;
          bdAcPaint();
          return;
        }
        if (e.key === "Enter" || e.key === "Tab") { e.preventDefault(); bdPick(bdAc.at); return; }
        if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); docEl("bd-ac").classList.remove("on"); bdAc.items = []; return; }
      }
      if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); bdPost(); }
    });
  }

  document.addEventListener("paste", (e: ClipboardEvent) => {
    if (!takesFiles()) return;
    const items = (e.clipboardData && e.clipboardData.items) || [];
    let took = false;
    for (const it of items) if (it.kind === "file") { const f = it.getAsFile(); if (f) { addFile(f); took = true; } }
    if (took) e.preventDefault();
  });
  ["dragenter", "dragover"].forEach((n) => document.addEventListener(n, (e: any) => {
    if (e.dataTransfer && [...e.dataTransfer.types].includes("Files")) {
      e.preventDefault();
      e.dataTransfer.dropEffect = "copy";
      const t = overPage() ? null : dropTarget();
      if (t) t.classList.add("drop");
    }
  }));
  ["dragleave", "drop"].forEach((n) => document.addEventListener(n, dropOff));
  document.addEventListener("drop", (e: DragEvent) => {
    if (!e.dataTransfer || !e.dataTransfer.files.length) return;
    e.preventDefault();
    if (overPage()) return;
    if (app.view === "promos") {
      fridaeApp().promos.note(
        [...e.dataTransfer.files].some((f) => /^(video|audio)\//.test(f.type || ""))
          ? "Use Attach clips to choose videos: a video dropped here can't be used where it is."
          : "Only video and music files can be used here."
      );
      return;
    }
    if (!takesFiles()) return;
    [...e.dataTransfer.files].forEach(addFile);
  });

  if (docEl("veil")) docEl("veil").onclick = () => hooks.closeOverlays();

  document.addEventListener("keydown", (e: KeyboardEvent) => {
    if (e.key === "Escape" && !e.defaultPrevented) {
      const b = document.body.classList, over = b.contains("setup") || b.contains("usage") || b.contains("routines") || b.contains("pd-open");
      const typing = e.target instanceof Element && !!e.target.closest("textarea, input, select, [contenteditable]");
      hooks.closeOverlays();
      fridaeApp().chat.escape();
      if (over) e.preventDefault();
      if (!over && !typing && app.view === "promos") hooks.setView("chat");
      return;
    }
    if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
    if (e.key === "=" || e.key === "+") { e.preventDefault(); setScale(app.scale + 10); }
    else if (e.key === "-" || e.key === "_") { e.preventDefault(); setScale(app.scale - 10); }
    else if (e.key === "0") { e.preventDefault(); setScale(100); }
  });

  window.addEventListener("wheel", (e: WheelEvent) => {
    if (e.ctrlKey) { e.preventDefault(); setScale(app.scale + (e.deltaY < 0 ? 5 : -5)); }
  }, { passive: false });
}
