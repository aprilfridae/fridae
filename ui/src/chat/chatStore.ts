import { backfill, indexDeliveries, rememberEarlier } from "../promos/drafts";
import { syncDrafts } from "../promos/lib";
import { replyText, speak, tts } from "../promos/voice";
import { defaultVoiceOptions, voiceReady } from "../promos/model";
import { changesPeek } from "../changes/state";
import { btwEvent } from "./Btw";
import { useEffect, useLayoutEffect, useReducer } from "preact/hooks";
import { H } from "./host";
import { api } from "../api";
import { at as machinePath, machineOf, eventFrom } from "../remote/route";
import { replyOver } from "../remote/move";
import { accountWord } from "./AccountChip";
import { foldAppTools, foldNoteRead } from "./appTools";
import { store } from "../store";
import { forget, markReview, things } from "../review/model";
import { learnedEvent, learnedItem } from "./Learned";
import { cap, still } from "../util";
import { byBot, managerByChat, managers } from "../manager/model";

const START_LABELS: Record<string, (ai: string) => string> = {
  plugins: (ai) => `Loading ${ai} plugins`, mcp: (ai) => `Starting ${ai} MCP servers`,
  hooks: (ai) => `Loading ${ai} hooks`, skills: (ai) => `Loading ${ai} rules and skills`,
  resume: (ai) => `Resuming ${ai} session`, connecting: (ai) => `Connecting to ${ai}`,
  retrying: () => "Claude request failed · Retrying",
  thinking: () => "Thinking",
};
export const startLabel = (phase: string, ai: string) => (START_LABELS[phase] ? START_LABELS[phase](ai) : `Starting ${ai}`);
/** What a chat says until its AI is up. A Bot is who the user talks to: which AI that starts is none of their concern. */
export const startWords = (p: any, phase: string) => { const m = managerByChat(managers.get(), p.id); return m && byBot(m) ? (phase === "retrying" ? "Trying again" : "Thinking") : startLabel(phase, H.aiName(H.chatAi(p))); };

export type Part = { id: number; k: string; v: number; born: number; [more: string]: any };
export type Row = { id: number; key: string; k: string; v: number; born: number; on?: () => void; h?: number; [more: string]: any };
export type Timeline = { id: number; rows: Row[]; subs: Set<() => void>; follow: boolean; anchor: { row: Row; dy: number } | null; snapSeq: number };

let ids = 0, calmAt = 0, pokeQueued = false, jumps = 0;
const mk = (k: string, more?: Record<string, any>): Row => {
  const id = ++ids;
  return Object.assign({ id, key: k + "-" + id, k, v: 0, born: performance.now() }, more) as Row;
};
export function newTl(): Timeline { return { id: ++ids, rows: [], subs: new Set(), follow: true, anchor: null, snapSeq: 0 }; }
export const tlOf = (p: any): Timeline => p.tl || (p.tl = newTl());
export const changed = (tl: Timeline) => tl.subs.forEach((f) => f());
export function touch(row: Row | null | undefined) { if (!row) return; row.v++; row.on?.(); }
export function partChanged(row: Row | null | undefined, pt: Part) { pt.v++; touch(row); }
function put(tl: Timeline, row: Row) { tl.rows.push(row); changed(tl); return row; }
export function drop(tl: Timeline, row: Row | null | undefined) { const i = row ? tl.rows.indexOf(row) : -1; if (i >= 0) { tl.rows.splice(i, 1); changed(tl); } }
function toEnd(tl: Timeline, row: Row) {
  const i = tl.rows.indexOf(row);
  if (i === tl.rows.length - 1 && i >= 0) return;
  if (i >= 0) tl.rows.splice(i, 1);
  tl.rows.push(row); changed(tl);
}
export function toLatest(tl: Timeline) { tl.follow = true; tl.anchor = null; tl.snapSeq = (tl.snapSeq || 0) + 1; changed(tl); }
export function calm() { calmAt = performance.now(); }
export const fresh = (born: number) => born > calmAt && performance.now() - born < 320;
const ticks = new Set<() => void>();
export function poke() {
  if (pokeQueued) return;
  pokeQueued = true;
  queueMicrotask(() => { pokeQueued = false; ticks.forEach((f) => f()); });
}
export function useTick() {
  const again = useReducer((n: number) => n + 1, 0)[1] as unknown as () => void;
  // Subscribe at mount so input before the first paint still updates the composer.
  useLayoutEffect(() => { ticks.add(again); return () => { ticks.delete(again); }; }, []);
}
const statusTick = (p: any) => (p?._statusSubs as Set<() => void> | undefined)?.forEach((f) => f());
export function useChatStatusTick(p: any) {
  const again = useReducer((n: number) => n + 1, 0)[1] as unknown as () => void;
  useEffect(() => {
    if (!p) return;
    const subs: Set<() => void> = p._statusSubs || (p._statusSubs = new Set());
    subs.add(again);
    return () => { subs.delete(again); };
  }, [p]);
}

export function startState(p: any, row: Row) {
  p.start = { step: p.project ? "ready" : "folder", name: "", parent: "", git: true, kind: "plain", msg: "", focus: false, paint: () => touch(row) };
}
export function opened(p: any) {
  const row = mk("hello", { p, lede: "" });
  startState(p, row);
  put(tlOf(p), row);
}
export const draft: { tl: Timeline | null; p: any } = { tl: null, p: null };
export function showDraft(key: string, pr: any) {
  const proxy: any = { draft: true, key, id: null, project: pr || null, seed: null };
  const tl = newTl(), row = mk("hello", { p: proxy, lede: pr ? `A new chat for ${pr.name}.` : "" });
  startState(proxy, row);
  if (pr) proxy.start.step = H.startStep(pr);
  tl.rows.push(row); draft.tl = tl; draft.p = proxy;
  calm(); poke();
}
export function frontTl(): Timeline | null { const p = H.agents.get(H.current); return p ? tlOf(p) : H.draftOn ? draft.tl : null; }

function newTurn(p: any) {
  if (p.lastTurn) touch(p.lastTurn);
  p.turn = put(tlOf(p), mk("turn", { p, label: p.replyModel || H.aiName(H.chatAi(p)), acct: p.account ? accountWord(p.account) : "", parts: [] as Part[], steps: null, undo: null, nUser: p.userN || 0 }));
  return (p.lastTurn = p.turn) as Row;
}
const turnOf = (p: any): Row => p.turn || newTurn(p);
const part = (k: string, more?: Record<string, any>) => mk(k, more) as Part;
function add(p: any, pt: Part) {
  // Consecutive tools have already closed any streaming prose.
  const last = p.turn?.parts.at(-1)?.k;
  if (last !== "apptool" && last !== "appgroup") closeStreaming(p, "prose");
  const t = turnOf(p); t.parts.push(pt); t.steps = null; touch(t); return pt;
}
function steps(p: any): Part {
  const t = turnOf(p);
  if (!t.steps || t.parts[t.parts.length - 1] !== t.steps) t.parts.push(t.steps = part("steps", { list: [] as any[], live: false, done: false, open: false, userToggled: false }));
  return t.steps;
}
/* What a step printed goes with the step. That may be in the turn above, when a message was steered in while it ran. */
function stepOut(p: any, e: any) {
  const rows = tlOf(p).rows;
  for (let i = rows.length - 1; i >= 0; i--) {
    const r = rows[i];
    if (r.k === "you" && r.typed) return;
    if (r.k !== "turn") continue;
    for (const s of r.parts) {
      const it = s.k === "steps" ? s.list.find((x: any) => x.call === e.call) : null;
      if (it) { it.out = e.tail || ""; it.bad = !!e.error; it.over = true; partChanged(r, s); return; }
    }
  }
}
function calmSteps(t: Row | null) {
  for (const s of t?.parts || []) if (s.k === "steps" && s.live) { s.live = false; if (!s.userToggled) s.open = false; s.v++; }
}
const STATUS_PREFIX = "STATUS:";
const GOAL_PREFIX = "<!-- GOAL_";
const GOAL_COMMENT_RE = /^[ \t]*<!--\s*GOAL_(?:COMPLETE|CANCELLED)\s*-->[ \t]*(?:\r?\n|$)/gim;
const STATUS_KNOWN_RE = /^[ \t]*(?:\*\*|__|[*_`])?[ \t]*STATUS:[ \t]*(CONTINUE|DONE|NEEDS YOU[^\n]*?)[ \t]*(?:\*\*|__|[*_`])?\.?[ \t]*$/i;
const STATUS_ANY_RE = /^[ \t]*(?:\*\*|__|[*_`])?[ \t]*STATUS:[ \t]*([A-Z][A-Z _-]*(?::[^\n]*?)?)[ \t]*(?:\*\*|__|[*_`])?\.?[ \t]*$/;

function stripGoalComments(s: string): string {
  return s.includes("<!--") ? s.replace(GOAL_COMMENT_RE, "") : s;
}

export function parseStatusText(raw: string): { text: string; plain: string; last: string } {
  const cleaned = stripGoalComments(String(raw || "")).trimEnd();
  if (!cleaned) return { text: "", plain: "", last: "" };
  const lastNl = cleaned.lastIndexOf("\n");
  const lastLine = lastNl < 0 ? cleaned : cleaned.slice(lastNl + 1);
  let said: RegExpExecArray | null = null;
  if (lastLine.includes(":")) {
    said = STATUS_KNOWN_RE.exec(lastLine) || STATUS_ANY_RE.exec(lastLine);
  }
  const text = said ? (lastNl < 0 ? "" : cleaned.slice(0, lastNl).trimEnd()) : cleaned;
  let plain = "", last = "";
  if (said) {
    const st = said[1].trim().replace(/(?:\*\*|__|[*_`])+$/, "").trim();
    const up = st.toUpperCase(), colon = st.indexOf(":");
    const word = (colon < 0 ? st : st.slice(0, colon)).trim().toUpperCase(), why = colon < 0 ? "" : st.slice(colon + 1).trim();
    const needs = /^NEEDS YOU/.test(up);
    plain = needs ? st.replace(/^needs you:?\s*/i, "Needs you: ") : word === "DONE" || word === "CONTINUE" ? ""
      : word === "WAITING" ? (why ? "Waiting: " + why : "") : cap(word.toLowerCase()) + (why ? ": " + why : "");
    last = needs ? "Needs you" : word === "DONE" ? "Finished" : word === "CONTINUE" ? "Carrying on" : word === "WAITING" ? "Waiting for you" : "";
  }
  return { text, plain, last };
}

export function cleanStreamingText(raw: string): string {
  const s = stripGoalComments(String(raw || ""));
  if (!s) return "";
  const trimmedEnd = s.trimEnd();
  const lastNl = trimmedEnd.lastIndexOf("\n");
  const lastLine = lastNl < 0 ? trimmedEnd : trimmedEnd.slice(lastNl + 1);
  if (lastLine.includes(":")) {
    const parsed = parseStatusText(trimmedEnd);
    if (parsed.last || parsed.plain || parsed.text !== trimmedEnd) return parsed.text;
  }
  const nl = s.lastIndexOf("\n");
  const tail = nl < 0 ? s : s.slice(nl + 1);
  const lead = tail.replace(/^[ \t]*(?:\*\*|__|[*_`])?[ \t]*/, "");
  if (lead.length > 0) {
    const c0 = lead.charCodeAt(0);
    if (c0 === 83 || c0 === 115 || c0 === 60) {
      const isStatusStart = /^STATUS:/i.test(lead) || (lead.length < STATUS_PREFIX.length && STATUS_PREFIX.startsWith(lead));
      const isGoalStart = /^<!--\s*GOAL_/i.test(lead) || (lead.length <= GOAL_PREFIX.length && GOAL_PREFIX.startsWith(lead.toUpperCase().replace(/\s+/g, " ")));
      if (isStatusStart || isGoalStart) return (nl < 0 ? "" : s.slice(0, nl)).trimEnd();
    }
  }
  return s;
}

function finalizeStreamingProse(t: Row, i: number) {
  const s = t.parts[i];
  const { text } = parseStatusText(s.rawText ?? s.text ?? "");
  s.streaming = false; s.wasStreaming = true; s.unfinalized = true; s.text = text; s.html = ""; s.v = (s.v || 0) + 1;
  if (!text) t.parts.splice(i, 1);
}

function matchesStreamedProse(pt: Part, cleaned: string, text: string): boolean {
  const raw = String(pt.rawText ?? pt.text ?? "").trim();
  const cleanPt = parseStatusText(raw).text.trim();
  const targetClean = text.trim(), targetRaw = cleaned.trim();
  if (!raw && !cleanPt) return false;
  if (targetRaw && raw === targetRaw) return true;
  if (targetClean && cleanPt === targetClean) return true;
  return !!(targetClean && cleanPt && (targetClean.startsWith(cleanPt) || cleanPt.startsWith(targetClean)));
}

function closeStreaming(p: any, kind: "thinking" | "prose") {
  const t = p.turn as Row | null;
  if (!t?.parts.length) return;
  let dirty = false;
  for (let i = t.parts.length - 1; i >= 0; i--) {
    const s = t.parts[i];
    if (s.k !== kind || !s.streaming) continue;
    if (kind === "prose") finalizeStreamingProse(t, i);
    else { s.streaming = false; s.wasStreaming = true; s.v = (s.v || 0) + 1; }
    dirty = true;
  }
  if (dirty) touch(t);
}
function settle(p: any) {
  const t = p.turn as Row | null;
  if (!t) return;
  for (let i = t.parts.length - 1; i >= 0; i--) {
    const s = t.parts[i];
    if (s.k === "steps") { s.live = false; s.done = true; s.v++; }
    else if (s.k === "prose" && s.streaming) finalizeStreamingProse(t, i);
    else if (s.k === "thinking" && s.streaming) { s.streaming = false; s.wasStreaming = true; s.v++; }
  }
  touch(t);
}
export function snapStreamingProse(tl: Timeline | null) {
  for (const row of tl?.rows || []) {
    if (row.k !== "turn" || !Array.isArray(row.parts)) continue;
    for (const pt of row.parts) if (pt.k === "prose" && pt.streaming) pt.shownLen = (pt.text || "").length;
  }
}

export function optimisticUser(id: string, text: string): boolean {
  const p = H.agents?.get(id);
  if (!p || p.busy || !text.trim()) return false;
  const tl = tlOf(p);
  drop(tl, tl.rows.find((r) => r.k === "hello"));
  put(tl, mk("you", { p, n: p.userN || 0, typed: true, text, images: null, files: null, optimistic: true }));
  Object.assign(p, { started: true, busy: true, last: "Done", since: Date.now(), startLabel: startWords(p, "start") });
  p.now = p.startLabel || "Starting";
  newTurn(p).optimistic = true;
  toLatest(tl); statusTick(p); poke();
  return true;
}
export function rollbackOptimistic(id: string) {
  const p = H.agents?.get(id);
  if (!p) return;
  const tl = tlOf(p);
  let removed = false;
  for (let i = tl.rows.length - 1; i >= 0; i--) {
    const r = tl.rows[i];
    if ((r.k === "you" || (r.k === "turn" && !r.parts?.length && !r.undo)) && r.optimistic) {
      tl.rows.splice(i, 1);
      if (p.turn === r) p.turn = null;
      if (p.lastTurn === r) p.lastTurn = null;
      removed = true;
    }
  }
  if (!removed) return;
  changed(tl);
  if (!p.turn) { p.busy = false; p.since = 0; p.startLabel = ""; p.now = ""; }
  statusTick(p); poke();
}

function xpLink(p: any, hid: string, name: string, expert: string, runsOn: string) {
  const x = p.xps[hid] || (p.xps[hid] = { id: hid, name: "", expert: "", runsOn: "", at: Object.keys(p.xps).length, row: null, part: null });
  if (name) x.name = name; if (expert) x.expert = expert; if (runsOn) x.runsOn = runsOn;
  return x;
}
export function paintExpert(h: any) { const x = H.agents.get(h.parent)?.xps[h.id]; if (x?.row) { if (x.part) x.part.v++; touch(x.row); } }

export const nightSaved = (p: any) => !!(p?.night && (p.night.commit || p.night.studio));
export const nightOpen = (p: any) => nightSaved(p) && !p.nightUndone && !p.nightUndoing && !p.busy && !p.studio && !p.night.run;
export function paintNightTag(p: any) {
  const r = p.nightRow as Row | null;
  if (!r) return;
  const run = !!(p.studio || p.night?.run), game = !!p.project, rbx = H.isGameProj(p.project);
  const text = !nightSaved(p)
    ? (game ? (rbx ? "No checkpoint: no git in the project and Studio not connected" : "No checkpoint: the project has no git") : "No checkpoint: Studio not connected")
    : "Checkpoint saved" + (run ? " · Undo this run is in the run's menu, at the top of this chat" : "");
  const btn = !(run || !nightOpen(p));
  if (text !== r.text || btn !== r.btn) { r.text = text; r.btn = btn; touch(r); }
}
function nightTag(p: any) {
  const tl = tlOf(p);
  if (p.nightRow) { p.nightRow.old = true; touch(p.nightRow); }
  for (const r of tl.rows.filter((x) => x.k === "nightask")) drop(tl, r);
  p.nightRow = put(tl, mk("night", { p, text: "", btn: false, old: false }));
  paintNightTag(p);
}
export function askNight(p: any) {
  if (!nightOpen(p)) { paintNightTag(p); return; }
  const tl = tlOf(p);
  for (const r of tl.rows.filter((x) => x.k === "nightask")) drop(tl, r);
  put(tl, mk("nightask", { p, busy: "", said: "", files: false }));
  if (p.id === H.current) toLatest(tl);
}

function studioWaitLine(p: any, on: boolean) {
  const was = p.studioWaiting; p.studioWaiting = on;
  if (on) p.last = "Waiting for you";
  if (on && !was && p.project?.path) H.loadReview(p.project.path);
}
function waitingChat(path: string): any {
  const r = store.get().review[path], lead = (r as any)?.run?.lead;
  if (lead && H.agents.has(lead)) return H.agents.get(lead);
  for (const it of r?.items || []) { const by = (it as any).by_chat; if (it.status === "waiting" && by && H.agents.has(by)) return H.agents.get(by); }
  const chats = H.projectChats(path) as any[];
  return chats.length ? chats[chats.length - 1] : null;
}
export function placeWaiting() {
  const s = store.get(), want = new Map<any, { path: string; born: number }>(), keep = new Set<string>();
  for (const path of Object.keys(s.review)) {
    const list = things(path, s.review[path], s.reviewDone);
    const p = list.length ? waitingChat(path) : null;
    const born = markReview(path, list, !p?.waitRow);
    if (!list.length) continue;
    for (const t of list) keep.add(t.key);
    if (p && !want.has(p)) want.set(p, { path, born });
  }
  forget(keep);
  for (const p of H.agents.values()) {
    const target = want.get(p);
    if (!target) {
      const row = p.waitRow;
      if (!row || row.exit) continue;
      const remove = () => { drop(tlOf(p), row); p.waitRow = null; };
      const el: HTMLElement = row.el;
      if (!el?.isConnected || !el.animate || still()) remove();
      else {
        row.exit = el.animate([
          { height: el.offsetHeight + "px", opacity: 1, transform: "none" },
          { height: "0px", opacity: 0, transform: "translateY(-6px)" },
        ], { duration: 180, easing: "ease-in", fill: "forwards" });
        row.exit.onfinish = remove;
      }
      continue;
    }
    const { path, born } = target;
    if (p.waitRow?.exit) { p.waitRow.exit.onfinish = null; p.waitRow.exit.cancel(); p.waitRow.exit = null; }
    if (!p.waitRow) p.waitRow = mk("wait", { p, path, born });
    else if (p.waitRow.path !== path) { p.waitRow.path = path; touch(p.waitRow); }
    toEnd(tlOf(p), p.waitRow);
  }
}
export function goWaiting(path: string, id?: string) {
  placeWaiting();
  const p = path ? waitingChat(path) : null;
  if (!p) { if (path) H.showProject(path, "chat"); return; }
  H.openChatById(p.id); toLatest(tlOf(p));
  store.set({ reviewJump: { path, id, n: ++jumps } });
}

function paintQueue(p: any, items: any[], paused: boolean, kept: boolean) {
  const tl = tlOf(p);
  if (!items.length) {
    if (p.q) { Object.assign(p.q, { items: [], paused: false, kept: false }); touch(p.q); changed(tl); }
    return;
  }
  if (!p.q) p.q = mk("queue", { p, items: [], paused: false, kept: false });
  Object.assign(p.q, { items, paused, kept, born: performance.now() });
  toEnd(tl, p.q); touch(p.q); changed(tl);
}
export const leadLine = (p: any, text: string, go: string, press: () => void, shorts = false) => add(p, part("line", { text, go, press, shorts }));

function resetPane(p: any) {
  Object.assign(p, {
    turn: null, lastTurn: null, userN: 0, lastYou: null, sentModel: null, changes: [], compacts: {}, asks: {},
    appCalls: Object.create(null), questions: {}, asking: false, since: 0, q: null, ctx: null, xps: {},
    compacting: false, lastCompacted: false, nightRow: null, undoRow: null,
  });
}

function pushThinking(p: any, live: boolean, chunk: string, tokens: number) {
  closeStreaming(p, "prose");
  const t = turnOf(p); calmSteps(t);
  const last = t.parts[t.parts.length - 1];
  const steady = !!(chunk && p.busy && p.now === "Thinking" && !p.startLabel && last?.k === "thinking" && last.streaming);
  if (last?.k === "thinking" && last.streaming) {
    if (chunk) last.text = (last.text || "") + chunk;
    if (tokens > 0) last.tokens = tokens;
    partChanged(t, last);
  } else add(p, part("thinking", { text: chunk, tokens, streaming: true, open: live, userToggled: false, startedAt: live ? Date.now() : 0, durationMs: 0 }));
  p.startLabel = ""; p.now = "Thinking"; p.busy = true;
  if (!steady) statusTick(p);
  return steady;
}

const STATUS_TICK_KINDS = new Set([
  "busy", "done", "user", "queued", "starting", "compact", "moved",
  "rollover", "woke", "account", "handed_back", "rewound", "error", "agent_new",
]);

/** What the user sent with a message, as its row shows it. */
function filesOf(p: any, e: any) {
  // The host stores attachment IDs in original order, but labels only for non-images.
  const images = new Set((Array.isArray(e.images) ? e.images : []).map((u: string) => u.split("/").pop()));
  const spoken = new Set((Array.isArray(e.voice) ? e.voice : []).map((u: string) => u.split("/").pop()));
  const downloads = (Array.isArray(e.att) ? e.att : []).filter((id: unknown) => typeof id === "string" && !images.has(id) && !spoken.has(id))
    .map((id: string) => machinePath(machineOf(p.id), "/att/" + encodeURIComponent(id)));
  const voice = [...spoken].map((id) => machinePath(machineOf(p.id), "/att/" + encodeURIComponent(id as string)));
  return { downloads, images: e.images?.length ? e.images : null, files: e.files?.length ? e.files : null, voice: voice.length ? voice : null };
}

function handleUser(p: any, e: any, tl: Timeline): string | void {
  if (e.steered) {
    p.lastCompacted = false;
    put(tl, mk("you", { text: e.text, ...filesOf(p, e) })); put(tl, mk("tag", { text: "Given to it at its next step" }));
    settle(p); p.turn = null;
    // the step that is running may take long: what the AI does now stays in view, under the message
    if (p.busy) newTurn(p);
    return;
  }
  drop(tl, tl.rows.find((r) => r.k === "hello"));
  const keptOpt = p.turn?.optimistic && !p.turn.parts.length && !e.auto ? p.turn : null;
  if (!keptOpt && p.turn?.optimistic && !p.turn.parts.length) drop(tl, p.turn);
  if (e.model || e.effort) p.sentModel = { ai: e.ai || H.chatAi(p), model: e.model, effort: e.effort };
  p.suggest = "";
  Object.assign(p, {
    turn: null, replyModel: null, started: true, autopilot: !!e.autopilot, overnight: e.overnight && e.until ? e.until : 0,
    lastCompacted: false, studio: !!e.studio, carried: e.auto ? (p.carried || 0) + 1 : 0,
  });
  studioWaitLine(p, !!e.studio_waiting);
  if (e.auto) { if (e.agent === H.current) poke(); return "auto"; }
  p.lastAsk = e.text || "";
  let you: Row | null = null;
  for (let i = p.historyOnly ? -1 : tl.rows.length - 1; i >= 0; i--) {
    const r = tl.rows[i];
    if (r.k === "you" && r.optimistic && ((r.text || "").trim() === (e.text || "").trim() || !you)) {
      you = r; if ((r.text || "").trim() === (e.text || "").trim()) break;
    }
  }
  const uFields = { p, n: p.userN - 1, typed: !e.app, text: e.text, ...filesOf(p, e) };
  if (you) { Object.assign(you, uFields, { optimistic: false }); touch(you); }
  else you = put(tl, mk("you", uFields));
  p.lastYou = you;
  if (e.fallback) put(tl, mk("tag", { text: e.fallback }));
  if (e.model_note) put(tl, mk("tag", { text: e.model_note }));
  if (keptOpt) { keptOpt.optimistic = false; keptOpt.label = H.aiName(H.chatAi(p)); keptOpt.nUser = p.userN || 0; toEnd(tl, keptOpt); p.turn = p.lastTurn = keptOpt; touch(keptOpt); }
}

function handleText(p: any, e: any) {
  closeStreaming(p, "thinking");
  p.lastCompacted = false;
  const raw = String(e.text || "");
  // a Bot's widget; it changes where it stands (`widget`, below)
  if (e.widget?.root && e.widget.id) {
    const pt = add(p, part("widget", { text: raw, widget: e.widget }));
    pt.row = p.turn; (p.widgets ||= {})[e.widget.id] = pt;
    calmSteps(p.turn);
    p.now = "Writing";
    return;
  }
  if (e.grok && typeof e.grok === "object") {
    add(p, part("grok", { text: raw, card: e.grok }));
    calmSteps(p.turn);
    p.now = "Writing";
    return;
  }
  const cleaned = stripGoalComments(raw).trimEnd();
  const { text, plain, last: lastStatus } = parseStatusText(raw);
  if (lastStatus) p.last = lastStatus;
  const tcur = p.turn as Row | null, last = tcur?.parts[tcur.parts.length - 1];
  const pics = e.pics && typeof e.pics === "object" ? e.pics : null;
  if (pics && indexDeliveries(p.project, p.id, pics, p.historyOnly)) syncDrafts();
  if (last?.k === "prose" && last.streaming) {
    if (text) { Object.assign(last, { text, rawText: undefined, pics, html: "", streaming: false, unfinalized: false, wasStreaming: true, v: (last.v || 0) + 1 }); touch(tcur!); }
    else { tcur!.parts.pop(); touch(tcur!); }
    if (plain) { const t = turnOf(p); t.parts.push(part("tag", { text: plain })); touch(t); }
  } else {
    let matchedIdx = -1;
    if (tcur?.parts.length) {
      for (let i = tcur.parts.length - 1; i >= 0; i--) {
        const pt = tcur.parts[i];
        if (pt.k === "prose" && pt.unfinalized && matchesStreamedProse(pt, cleaned, text)) { matchedIdx = i; break; }
      }
    }
    if (matchedIdx >= 0 && tcur) {
      if (text) Object.assign(tcur.parts[matchedIdx], { text, rawText: undefined, pics, html: "", streaming: false, unfinalized: false, wasStreaming: true, v: (tcur.parts[matchedIdx].v || 0) + 1 });
      else tcur.parts.splice(matchedIdx, 1);
      touch(tcur);
      if (plain) { const t = turnOf(p); t.parts.push(part("tag", { text: plain })); touch(t); }
    } else if (text || plain) {
      const dupLast = !!(text && last?.k === "prose" && !last.streaming && last.text === text);
      if (text && !dupLast) add(p, part("prose", { text, pics }));
      if (plain) { const t = turnOf(p); t.parts.push(part("tag", { text: plain })); touch(t); }
    }
  }
  if (p.turn) { calmSteps(p.turn); touch(p.turn); }
  p.now = "Writing";
}

// Keep the same row during a quick A → B → A → B. Shrinking its entire
// box lets the browser lower the scroll limit gradually for bottom readers.
function providerNotice(tl: Timeline, from: string, to: string) {
  const tail = tl.rows[tl.rows.length - 1];
  const last = tail?.k === "queue" ? tl.rows[tl.rows.length - 2] : tail;
  const row = last?.aiFrom ? last : null;
  const origin = row?.aiFrom || from;
  if (origin === to) {
    if (!row) return;
    if (row.exit) {
      if (row.exit.playbackRate < 0) row.exit.reverse();
      return;
    }
    const el: HTMLElement | undefined = row.el;
    if (!el?.isConnected || !el.animate || still()) {
      drop(tl, row);
      return;
    }
    const exit = el.animate([
      { height: el.offsetHeight + "px", opacity: 1 },
      { height: "0px", opacity: 0 },
    ], { duration: 230, easing: "ease-in-out", fill: "forwards" });
    row.exit = exit;
    exit.onfinish = () => {
      row.exit = null;
      if (exit.playbackRate > 0) drop(tl, row);
      else exit.cancel(); // Release the fixed height after a reversal.
    };
    return;
  }
  const text = `Switched from ${H.aiName(origin)} to ${H.aiName(to)}. It gets the chat so far with your next message.`;
  if (!row) {
    put(tl, mk("tag", { aiFrom: origin, text }));
    return;
  }
  if (row.exit?.playbackRate > 0) row.exit.reverse();
  row.text = text;
  touch(row);
}

// Replay an older page in its own pane. The active turn, queue, composer and
// live call handles must survive even when a response arrives during the fetch.
export async function loadOlder(row: Row): Promise<Row | undefined> {
  const p = row.p, tl = tlOf(p);
  if (row.loading || !tl.rows.includes(row)) return;
  row.loading = true; row.failed = false; touch(row);
  try {
    const r = await api("/api/chat-page?chat=" + encodeURIComponent(p.id) + "&before=" + row.before + "&users=" + row.users);
    if (!r?.ok || !Array.isArray(r.events) || !r.events.length) throw new Error("No earlier messages");
    const index = tl.rows.indexOf(row);
    if (tlOf(p) !== tl || index < 0 || H.agents.get(p.id) !== p) return;
    const past: any = { id: p.id, ai: p.ai, project: p.project, replay: true, historyOnly: true };
    resetPane(past);
    const m = machineOf(p.id);
    for (const raw of r.events) {
      const e = m ? eventFrom(m, raw, false) : raw;
      if (e) event(past, { ...e, agent: p.id, id: 0 });
    }
    // A crash or a mid-turn switch can leave the final turn without a done event.
    if (past.turn) event(past, { kind: "done", id: 0, agent: p.id });
    const older = tlOf(past).rows, next = tl.rows[index + 1];
    for (const item of older) if (item.p === past) item.p = p;
    if (past.changes.length) p.changes = [...past.changes, ...(p.changes || [])];
    tl.rows.splice(index, 1, ...older);
    calm(); changed(tl); poke();
    return next;
  } catch {
    row.failed = true; row.loading = false; touch(row); changed(tl);
  }
}

export function event(p: any, e: any): string | void {
  const tl = tlOf(p), live = e.id > H.bootMark;
  let queueGrew = false;
  if (e.kind === "user") p.userN = (p.userN || 0) + 1;

  switch (e.kind) {
    case "history_before":
      if (!p.historyOnly) {
        rememberEarlier(p.project, p.id, e);
        if (H.view === "promos") void backfill(syncDrafts);
      }
      drop(tl, tl.rows.find((r) => r.k === "hello"));
      p.userN = e.users;
      put(tl, mk("earlier", { p, before: e.before, users: e.users }));
      break;
    case "agent_new":
      if (e.restored) p.replay = true;
      p.name = e.name;
      for (const [ek, pk] of [["ai", "ai"], ["role", "role"], ["parent", "parent"], ["expert", "expert"], ["team", "team"], ["runs_on", "runsOn"]] as const) if (e[ek]) p[pk] = e[ek];
      if (e.persistent !== undefined) p.persistent = !!e.persistent;
      if (e.agent_owner !== undefined) p.agentOwner = typeof e.agent_owner === "string" ? e.agent_owner : "";
      if (H.isHelper(p)) { drop(tl, tl.rows.find((r) => r.k === "hello")); p.start = null; }
      break;
    case "agent_cleared":
      tl.rows.length = 0; resetPane(p);
      Object.assign(p, { btw: { open: false, items: [] }, started: false, busy: false, now: "", last: "Idle", replay: false });
      opened(p); statusTick(p); if (e.agent === H.current) poke(); return;
    case "agent_persistent":
    case "agent_owner":
      if (e.kind === "agent_persistent") p.persistent = !!e.persistent;
      else p.agentOwner = typeof e.agent_owner === "string" ? e.agent_owner : "";
      statusTick(p); if (e.agent === H.current) poke(); return;
    case "helper_started": {
      const x = xpLink(p, e.helper, e.name, e.expert, e.runs_on);
      if (x.row) { if (x.part) { x.row.parts = x.row.parts.filter((q: Part) => q !== x.part); touch(x.row); } else drop(tl, x.row); }
      if (p.turn) { x.part = add(p, part("xp", { x })); x.row = p.turn; }
      else { x.part = null; x.row = put(tl, mk("xp", { p, x })); }
      break;
    }
    case "ai":
      p.ai = e.ai;
      if (e.from) {
        p.accountPick = 0; p.accountPickName = undefined;
        p.ctx = null; p.lastCompacted = false;
        if (live && !p.replay) providerNotice(tl, e.from, e.ai);
        p.turn = null;
      }
      break;
    case "project":
      p.project = e; p.projectId = e.projectId || ""; if (!p.historyOnly) H.tied(p);
      if (p.start) { p.start.step = H.startStep(e) === "ready" ? "ready" : (p.start.step === "folder" || p.start.step === "new" ? "kind" : p.start.step); p.start.paint(); }
      break;
    case "model":
      p.model = e.name;
      if (e.reported && e.name !== H.aiName(H.chatAi(p))) {
        p.replyModel = e.name;
        if (p.turn) { p.turn.label = e.name; touch(p.turn); }
      }
      break;
    case "texrequest": { const pt = add(p, part("tex", { req: e.req, name: e.name || "texture", prompt: e.prompt, said: "", copied: false })); pt.row = p.turn; (p.asks ||= {})[e.req] = pt; p.now = "Waiting for your image"; break; }
    case "texdone": { const pt = p.asks?.[e.req]; if (pt) { pt.said = e.ok ? "Image received" : "Texture skipped"; partChanged(pt.row, pt); delete p.asks[e.req]; } break; }
    case "night": p.night = e; p.nightUndone = false; nightTag(p); break;
    case "night_undone":
    case "run_undone":
      if (e.kind === "night_undone") p.nightUndone = true;
      put(tl, mk("card", { title: e.kind === "night_undone" ? "The night was undone" : "The run was undone", text: e.text || "" }));
      break;
    case "studio_waiting": studioWaitLine(p, !!e.value); break;
    case "suggest": p.suggest = typeof e.text === "string" ? e.text : ""; break;
    case "changes": {
      // a turn whose files could not be read in time: the Changes view says so instead of "nothing changed"
      if (e.missed) { p.changesMissed = e.missed; break; }
      const t = { turn: e.turn, before: e.before, after: e.after, files: Array.isArray(e.files) ? e.files : [], more: e.more || 0, ask: p.lastAsk || "" };
      if (t.files.length && /^[0-9a-f]{40}$/.test(t.before || "") && /^[0-9a-f]{40}$/.test(t.after || "")) { (p.changes ||= []).push(t); if (live && !p.replay) changesPeek(p.id); }
      break;
    }
    case "renamed": p.name = e.name; break;
    case "tree": p.tree = { wanted: !!e.wanted, method:e.method, tree: e.tree || null, borrowed: !!e.borrowed, pull: e.pull || null }; if (e.agent === H.current) poke(); break;
    /* (older lines began with a label in brackets: only the name and what came of it are shown) */
    case "job_result": put(tl, mk("tag", { cls: "tag ai-tag", text: String(e.text || "").replace(/^\[[^:\]]+: (.+) \(\w+\)\]\n/, "$1: ") })); break;
    case "tree_note": put(tl, mk("tag", { cls: "tag ai-tag", text: e.text || "" })); p.turn = null; break;
    case "account":
      p.account = e.account; p.accountPick = 0; p.accountPickName = undefined;
      if (e.picked) {
        put(tl, mk("tag", { cls: "tag ai-tag", text: `On ${e.account >= 2 ? `${H.aiName(H.chatAi(p))} account ${e.account}` : `your own ${H.aiName(H.chatAi(p))} account`} from here, as you picked.` }));
        p.turn = null;
      }
      break;
    case "account_pick": p.accountPick = e.account; p.accountPickName = e.name; break;
    case "moved": case "rollover": case "woke": put(tl, mk("tag", { cls: "tag ai-tag", text: e.text || "" })); p.turn = null; break;
    case "learned": learnedEvent(p, e); break;
    case "learned_item": learnedItem(p, e); break;
    case "btw": btwEvent(p, e, live && !p.replay); break;
    case "queued": {
      const prevQ = p.q && Array.isArray(p.q.items) ? p.q.items.length : 0;
      const nextItems = Array.isArray(e.items) ? e.items : [];
      queueGrew = nextItems.length > prevQ;
      paintQueue(p, nextItems, !!e.paused, !!e.kept);
      break;
    }
    case "context":
      if (typeof e.used === "number") { p.ctx = { used: e.used, max: e.max ?? null, threshold: e.threshold ?? null, cache_until: e.cache_until ?? null, at: e.at || Date.now() / 1000 }; }
      break;
    case "compact": {
      p.compacts ||= {};
      const was = p.compacts[e.cid], more = { state: e.state || "running", why: e.why || "manual", before: e.before ?? null, after: e.after ?? null, error: e.error || null };
      p.compacting = more.state === "running" && !p.replay;
      const inTurn = was ? was.row !== was : (more.why === "auto" && !!p.turn);
      if (more.state === "done" && !inTurn) { p.lastCompacted = true; if (typeof more.after === "number" && p.ctx) p.ctx = { ...p.ctx, used: more.after, at: Date.now() / 1000 }; }
      if (was?.row) { Object.assign(was, more); if (was.row === was) touch(was); else partChanged(was.row, was); }
      else if (more.why === "auto" && p.turn) { const pt = add(p, part("compact", more)); pt.row = p.turn; p.compacts[e.cid] = pt; }
      else { const r = put(tl, mk("compact", { p, ...more })); r.row = r; p.compacts[e.cid] = r; p.turn = null; }
      break;
    }
    case "user": { const res = handleUser(p, e, tl); if (res) return res; break; }
    case "appcard": {
      const pt = add(p, part("appcard", { card: e.card, title: e.title || "", text: e.text || "", allow: e.allow || "Allow", private: e.private || null, said: "", sent: false, shut: !!p.replay && !e.outside, last: p.last, now: p.now }));
      pt.row = p.turn; (p.asks ||= {})[e.card] = pt;
      if (!pt.shut) { p.now = "Waiting for you"; p.last = "Needs you"; }
      retouchCards(p); break;
    }
    case "appcard_done": {
      const pt = p.asks?.[e.card];
      if (pt) { pt.said = e.outcome || "cancelled"; partChanged(pt.row, pt); delete p.asks[e.card]; if (p.last === "Needs you") p.last = pt.last; if (p.now === "Waiting for you") p.now = pt.now; }
      retouchCards(p); break;
    }
    case "widget": {
      const pt = p.widgets?.[e.wid];
      if (pt && e.root) { pt.widget = { id: e.wid, root: e.root, rev: e.rev || 0, settled: e.settled || null }; partChanged(pt.row, pt); }
      break;
    }
    case "question": {
      p.questions ||= {};
      const was = p.questions[e.card], more = { qid: e.card, question: e.question || "", why: e.why || "", options: Array.isArray(e.options) ? e.options : [], other: e.other !== false, plain: !!e.plain, hand: !!e.hand, state: e.state || "open", answer: e.answer || "", by: e.by || "", inChat: !!e.in_chat };
      if (was?.row) { Object.assign(was, more); partChanged(was.row, was); }
      else { const pt = add(p, part("question", more)); pt.row = p.turn; p.questions[e.card] = pt; }
      retouchCards(p); break;
    }
    case "apptool": {
      const calls = p.appCalls ||= Object.create(null);
      const was = Object.hasOwn(calls, e.call) ? calls[e.call] : null;
      const more = { tool: e.tool, status: e.status, label: e.label || "", summary: e.summary || null, links: Array.isArray(e.links) ? e.links : [], repeat: e.repeat || 1 };
      const pt = was || add(p, part("apptool", { call: e.call, ...more }));
      if (was) Object.assign(pt, more);
      else pt.row = p.turn;
      if (e.status === "running") {
        calls[e.call] = pt; p.now = e.label || p.now;
      } else {
        delete calls[e.call];
        const parts = pt.row.parts, prev = parts.at(-2);
        if (e.status === "done") foldNoteRead(parts, pt, part);
        if (e.status === "failed" && parts.at(-1) === pt && prev?.k === "apptool" &&
            prev.status === "failed" && prev.tool === pt.tool && prev.label === pt.label &&
            !prev.links.length && !pt.links.length && JSON.stringify(prev.summary) === JSON.stringify(pt.summary)) {
          parts.pop();
          prev.repeat = (prev.repeat || 1) + pt.repeat;
          partChanged(pt.row, prev);
        }
      }
      if (was) partChanged(pt.row, pt);
      break;
    }
    case "tool": {
      closeStreaming(p, "thinking"); closeStreaming(p, "prose");
      const s = steps(p); s.list.push({ t: e.label, born: performance.now(), d: e.detail || "", say: e.say || "", call: e.call || "", out: "", app: e.app === true });
      s.live = true; partChanged(p.turn, s); p.now = e.label; p.appNow = e.app === true ? e.label : "";
      break;
    }
    case "tool_out":
      if (e.end) p.saysEnd = true;
      if (e.call) stepOut(p, e);
      break;
    case "thinking_delta": { const chunk = typeof e.text === "string" ? e.text : ""; if (!chunk || pushThinking(p, live, chunk, 0)) return; break; }
    case "thinking_meta": {
      if (!live) break;
      const tokens = typeof e.tokens === "number" && Number.isFinite(e.tokens) ? Math.max(0, Math.round(e.tokens)) : 0;
      const tcur = p.turn as Row | null;
      if (tokens > 0) {
        let attached = false;
        for (let i = (tcur?.parts.length || 0) - 1; i >= 0; i--) {
          const pt = tcur!.parts[i];
          if (pt.k === "thinking") { pt.tokens = tokens; partChanged(tcur, pt); attached = true; break; }
        }
        if (!attached && !tcur?.parts.some((pt: Part) => pt.k === "prose")) pushThinking(p, true, "", tokens);
      } else {
        pushThinking(p, true, "", 0);
      }
      break;
    }
    case "thinking": {
      const text = typeof e.text === "string" ? e.text.trimEnd() : "";
      if (!text.trim()) return;
      closeStreaming(p, "prose");
      const tcur = p.turn as Row | null, last = tcur?.parts[tcur.parts.length - 1];
      if (last?.k === "thinking" && last.streaming) {
        last.text = text; last.streaming = false; last.wasStreaming = true;
        if (last.startedAt && !last.durationMs) last.durationMs = Math.max(100, Date.now() - last.startedAt);
        if (!last.userToggled) last.open = false;
        partChanged(tcur, last);
      } else add(p, part("thinking", { text, tokens: 0, streaming: false, open: false, userToggled: false, startedAt: 0, durationMs: 0 }));
      break;
    }
    case "rewound": tl.rows.splice(0, tl.rows.length, ...tl.rows.filter((r) => r.k === "wait")); resetPane(p); p.replay = true; toLatest(tl); break;
    case "text_delta": {
      closeStreaming(p, "thinking");
      const chunk = typeof e.text === "string" ? e.text : "";
      if (!chunk) return;
      const t = turnOf(p), last = t.parts[t.parts.length - 1], mounted = tl.subs.size > 0;
      const steady = !!(p.busy && p.now === "Writing" && !p.startLabel && last?.k === "prose" && last.streaming);
      if (last?.k === "prose" && last.streaming) {
        last.rawText = (last.rawText ?? last.text ?? "") + chunk;
        const nextText = cleanStreamingText(last.rawText);
        if (nextText !== last.text) {
          last.text = nextText; last.html = "";
          if (!mounted) last.shownLen = nextText.length;
          partChanged(t, last);
        }
      } else {
        const nextText = cleanStreamingText(chunk);
        add(p, part("prose", { text: nextText, rawText: chunk, pics: null, streaming: true, shownLen: mounted ? 0 : nextText.length }));
      }
      calmSteps(t); p.startLabel = ""; p.now = "Writing"; p.busy = true;
      if (!steady) statusTick(p); else return;
      break;
    }
    case "text": handleText(p, e); break;
    case "images": closeStreaming(p, "prose"); add(p, part("shots", { urls: e.urls || [] })); break;
    // fridae has no ask-me mode: every chat runs Full auto, so a refused command never asks the user (an older
    // chat's "Allow X and carry on" card is not shown again)
    case "blocked": case "refused": break;
    case "error":
      closeStreaming(p, "prose");
      add(p, part("err", { text: e.text, ai: H.chatAi(p), signIn: e.sign_in || "", cut: !!e.cut }));
      p.last = e.text === "Stopped." || e.cut ? "Stopped" : "Needs attention"; break;
    case "handed_back": p.last = p.last === "Stopped" ? "Stopped" : "Done"; break;
    case "starting": {
      const was = p.now === p.startLabel, isApp = !!p.appNow && p.now === p.appNow;
      // (what a Bot that lives elsewhere is doing now, in its words)
      if (e.say) { p.startLabel = p.now = e.say; p.appNow = ""; }
      else if (e.phase) { p.startLabel = startWords(p, e.phase); if (was || isApp || !p.now) { p.now = p.startLabel; p.appNow = ""; } }
      else { if (was) p.now = "Working"; p.startLabel = ""; }
      break;
    }
    case "busy":
      p.busy = !!e.value; p.startLabel = p.busy ? startWords(p, "start") : ""; p.now = p.startLabel || "Starting";
      if (p.busy) {
        // `elapsed`: this page came into a turn that was already running. A turn that says it is busy again goes on counting.
        Object.assign(p, { last: "Done", replay: false, since: typeof e.elapsed === "number" ? Date.now() - Math.max(0, e.elapsed) * 1000 : p.since || Date.now() });
        if (live && !p.turn) newTurn(p);
      }
      break;
    case "done": {
      if (live) replyOver(p.id);
      const t = p.turn as Row | null;
      if (t && !H.isHelper(p) && live && H.status.plugin?.connected && H.isGameProj(p.project) && t.parts.some((x: Part) => x.k === "steps" && x.list.length)) {
        if (p.undoRow?.undo && !p.undoRow.undo.said) { p.undoRow.undo = null; touch(p.undoRow); }
        t.undo = { text: "Undo this turn in Studio", said: false }; p.undoRow = t;
      }
      if (t) { const folded = foldAppTools(t.parts, part); if (folded.length !== t.parts.length) { t.parts = folded; t.steps = null; } }
      if (t) t.over = true;
      settle(p);
      const voice = tts.get();
      if (live && !p.replay && t && H.current === p.id && H.view === "chat" && voiceReady(voice, defaultVoiceOptions(voice).voice) &&
          voice?.settings.speak_replies && !t.parts.some(x => x.k === "err")) {
        const text = replyText(t.parts);
        if (text) speak(t, text);
      }
      if (t && !t.parts.length && !t.undo && !t.learned) { drop(tl, t); if (p.lastTurn === t) p.lastTurn = null; }
      Object.assign(p, { busy: false, since: 0, now: "", turn: null, replyModel: null, appCalls: Object.create(null), compacting: false });
      if (t?.parts.length) touch(t);
      break;
    }
  }

  if (p.historyOnly) return;
  if (p.q?.items.length && tl.rows[tl.rows.length - 1] !== p.q) toEnd(tl, p.q);
  if (H.isHelper(p)) paintExpert(p);
  if (p.nightRow) paintNightTag(p);
  if (STATUS_TICK_KINDS.has(e.kind)) statusTick(p);
  const goEnd = e.kind === "user" || (e.kind === "queued" && queueGrew);
  if (e.agent === H.current) { poke(); if (goEnd) toLatest(tl); }
  else if (live && tl.subs.size > 0 && goEnd) toLatest(tl);
}

function openCards(p: any): Part[] {
  return [
    ...Object.values(p.questions || {}).filter((q: any) => q.state === "open"),
    ...Object.values(p.asks || {}).filter((a: any) => a.k === "appcard" && !a.said && !a.shut),
  ].sort((a: any, b: any) => a.id - b.id) as Part[];
}
export function frontCard(p: any): Part | null { const all = openCards(p); return all.length ? all[all.length - 1] : null; }
/* a card came or was answered: the ones still open are drawn again, and the chat needs the user while there are any */
const retouchCards = (p: any) => { const all = openCards(p); p.asking = all.length > 0; for (const c of all) partChanged(c.row, c); };
export function closed(p: any) { if (H.isHelper(p)) paintExpert(p); }
