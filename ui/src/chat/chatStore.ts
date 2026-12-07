/* The chat's own store: every chat's conversation as a list of rows (what the old page kept as DOM in a column per
   chat), and the agent events that build it. A chat (the old page's `pane`, one per agent, still made and listed by
   ui/index.html because the sidebar and the Overview read it) keeps its conversation in `p.tl`.

   A row is one thing in the column: a message of yours, a line of the app's, a turn of the agent's (its steps, its
   words, its cards: the turn's `parts`). The list on screen draws only the rows in view (Timeline.tsx), and a row is
   drawn again only when `touch(row)` says it changed, so an agent at work repaints its own turn and nothing else.
   What the bar over the chat and the message box read is not kept here twice: they read the page's own state through
   `H` and are drawn again on `poke()`. */
import { changesPeek } from "../changes/Changes";
import { btwEvent } from "./Btw";
import { useEffect, useReducer } from "preact/hooks";
import { H } from "./host";
import { cap } from "./md";
import { C } from "./compose";
import { replyOver } from "../remote/move";
import { accountWord } from "./AccountChip";
import { foldAppTools } from "./appTools";
import { store } from "../store";
import { forget, things } from "../review/model";
import { learnedEvent, learnedItem } from "./Learned";

/* The step an AI is at while it starts, in T3 Code's words (MIT; see THIRD_PARTY.md: client-runtime threadExecution.ts):
   the app says only the steps the AI's own output or its launch shows ("resume", "connecting"; "start" is the plain one) */
export function startLabel(phase: string, ai: string) {
  switch (phase) {
    case "plugins": return "Loading " + ai + " plugins";
    case "mcp": return "Starting " + ai + " MCP servers";
    case "hooks": return "Loading " + ai + " hooks";
    case "skills": return "Loading " + ai + " rules and skills";
    case "resume": return "Resuming " + ai + " session";
    case "connecting": return "Connecting to " + ai;
    case "thinking": return "Thinking";
    default: return "Starting " + ai;
  }
}

export type Part = { id: number; k: string; v: number; born: number; [more: string]: any };
export type Row = { id: number; k: string; v: number; born: number; on?: () => void; h?: number; [more: string]: any };
export type Timeline = {
  id: number; rows: Row[]; subs: Set<() => void>;
  follow: boolean;                              /* the reader is at the end, and stays there as it grows */
  anchor: { row: Row; dy: number } | null;      /* else: the row at the top of what is seen, and how far down it sits */
  snapSeq: number;                              /* bumped on explicit go-to-bottom actions (send, queue, steer) */
};

let ids = 0;
const mk = (k: string, more?: Record<string, any>) => Object.assign({ id: ++ids, k, v: 0, born: performance.now() }, more) as Row;
export function newTl(): Timeline { return { id: ++ids, rows: [], subs: new Set(), follow: true, anchor: null, snapSeq: 0 }; }
export const tlOf = (p: any): Timeline => p.tl || (p.tl = newTl());
const changed = (tl: Timeline) => tl.subs.forEach((f) => f());
/* this row is drawn again (and only it) */
export function touch(row: Row | null | undefined) { if (!row) return; row.v++; if (row.on) row.on(); }
export function putRow(p: any, k: string, more?: Record<string, any>): Row {
  const tl = tlOf(p);
  const row = mk(k, Object.assign({ p }, more));
  const last = tl.rows[tl.rows.length - 1];
  if (last && last.k === "queue") tl.rows.splice(tl.rows.length - 1, 0, row);
  else tl.rows.push(row);
  changed(tl);
  toLatest(tl);
  return row;
}
function put(tl: Timeline, row: Row) { tl.rows.push(row); changed(tl); return row; }
export function drop(tl: Timeline, row: Row | null | undefined) { const i = row ? tl.rows.indexOf(row) : -1; if (i >= 0) { tl.rows.splice(i, 1); changed(tl); } }
function toEnd(tl: Timeline, row: Row) { const i = tl.rows.indexOf(row); if (i === tl.rows.length - 1 && i >= 0) return; if (i >= 0) tl.rows.splice(i, 1); tl.rows.push(row); changed(tl); }
/* the reader is taken to the end of this conversation */
export function toLatest(tl: Timeline) { tl.follow = true; tl.anchor = null; tl.snapSeq = (tl.snapSeq || 0) + 1; changed(tl); }

/* Things fade in once, as they arrive. A chat put back from its log, or shown again, is simply there. */
let calmAt = 0;
export function calm() { calmAt = performance.now(); }
export const fresh = (born: number) => born > calmAt && performance.now() - born < 320;

/* the bar over the chat, the message box and the bar over the tabs are drawn again (coalesced per microtask) */
const ticks = new Set<() => void>();
let pokeQueued = false;
export function poke() {
  if (pokeQueued) return;
  pokeQueued = true;
  queueMicrotask(() => {
    pokeQueued = false;
    ticks.forEach((f) => f());
  });
}
export function useTick() {
  const again = useReducer((n: number) => n + 1, 0)[1] as unknown as () => void;
  useEffect(() => { ticks.add(again); return () => { ticks.delete(again); }; }, []);
}
/* targeted per-chat status subscribers (EmptyTurn, TurnActs, YouActs) notified only when turn/busy status changes */
function statusTick(p: any) {
  const subs: Set<() => void> | undefined = p && p._statusSubs;
  if (subs) subs.forEach((f) => f());
}
export function useChatStatusTick(p: any) {
  const again = useReducer((n: number) => n + 1, 0)[1] as unknown as () => void;
  useEffect(() => {
    if (!p) return;
    const subs: Set<() => void> = p._statusSubs || (p._statusSubs = new Set());
    subs.add(again);
    return () => { subs.delete(again); };
  }, [p]);
}

/* ---------- a chat is made: its welcome and its start card ---------- */
export function startState(p: any, row: Row) {
  p.start = { step: p.project ? "ready" : "folder", name: "", parent: "", git: true, kind: "plain", msg: "", focus: false, paint: () => touch(row) };
}
export function opened(p: any) {
  const row = mk("hello", { p, lede: "" });
  startState(p, row); const tl = tlOf(p); tl.rows.push(row); changed(tl);
}
/* A project with no chat yet (or New chat): an empty page and the message box. No chat is made until the first
   message is sent or a start button is pressed; the card's buttons make the chat first (`draft`). */
export const draft: { tl: Timeline | null; p: any } = { tl: null, p: null };
export function showDraft(key: string, pr: any) {
  const proxy: any = { draft: true, key, id: null, project: pr || null, seed: null };
  const tl = newTl(), row = mk("hello", { p: proxy, lede: pr ? "A new chat for " + pr.name + "." : "" });
  startState(proxy, row);
  if (pr) proxy.start.step = H.startStep(pr);
  tl.rows.push(row); draft.tl = tl; draft.p = proxy; calm(); poke();
}
/* the conversation in front: a chat's, the empty page's, or none */
export function frontTl(): Timeline | null { const p = H.agents.get(H.current); return p ? tlOf(p) : H.draftOn ? draft.tl : null; }

/* ---------- a turn and what goes into it ---------- */
function newTurn(p: any) {
  /* which account the reply runs on, named only for a chat whose AI has more than one (the app says "account" then) */
  /* nUser: how many messages came before it, so Retry and Fork know which of the chat's messages it answers */
  const prev = p.lastTurn;
  if (prev) touch(prev);
  p.turn = put(tlOf(p), mk("turn", { p, label: p.model || H.aiName(H.chatAi(p)), acct: p.account ? accountWord(p.account) : "", parts: [] as Part[], steps: null, undo: null, nUser: p.userN || 0 }));
  p.lastTurn = p.turn;
  return p.turn as Row;
}
const turnOf = (p: any): Row => p.turn || newTurn(p);
const part = (k: string, more?: Record<string, any>) => mk(k, more) as Part;
/* into the chat's turn; whatever comes after it starts a new list of steps */
function add(p: any, pt: Part) { closeStreamingProse(p); const t = turnOf(p); t.parts.push(pt); t.steps = null; touch(t); return pt; }
export function partChanged(row: Row | null | undefined, pt: Part) { pt.v++; touch(row); }
function steps(p: any): Part {
  const t = turnOf(p);
  if (!t.steps || t.parts[t.parts.length - 1] !== t.steps) { t.steps = part("steps", { list: [] as { t: string; born: number }[], live: false, done: false, open: false, userToggled: false }); t.parts.push(t.steps); }
  return t.steps;
}
function calmSteps(t: Row | null) {
  if (!t) return;
  for (const s of t.parts) if (s.k === "steps" && s.live) { s.live = false; if (!s.userToggled) s.open = false; s.v++; }
}
function closeStreamingThinking(p: any) {
  const t = p.turn as Row | null;
  if (!t || !t.parts.length) return;
  let changedAny = false;
  for (const s of t.parts) {
    if (s.k === "thinking" && s.streaming) {
      s.streaming = false;
      s.wasStreaming = true;
      s.v = (s.v || 0) + 1;
      changedAny = true;
    }
  }
  if (changedAny) touch(t);
}
function settle(p: any) {
  const t = p.turn as Row | null; if (!t) return;
  for (const s of t.parts) {
    if (s.k === "steps") { s.live = false; s.done = true; s.v++; }
    else if (s.k === "thinking" && s.streaming) { s.streaming = false; s.wasStreaming = true; s.v++; }
    else if (s.k === "prose" && s.streaming) { s.streaming = false; s.wasStreaming = true; s.v++; }
  }
  touch(t);
}
function closeStreamingProse(p: any) {
  const t = p.turn as Row | null;
  if (!t || !t.parts.length) return;
  let changedAny = false;
  for (const s of t.parts) {
    if (s.k === "prose" && s.streaming) {
      s.streaming = false;
      s.wasStreaming = true;
      s.v = (s.v || 0) + 1;
      changedAny = true;
    }
  }
  if (changedAny) touch(t);
}
/* Snaps all active streaming prose parts in a timeline to their full text length so returning to a chat never replays settled text as fresh tokens. */
export function snapStreamingProse(tl: Timeline | null) {
  if (!tl) return;
  for (const row of tl.rows) {
    if (row.k !== "turn" || !Array.isArray(row.parts)) continue;
    for (const pt of row.parts) {
      if (pt.k === "prose" && pt.streaming) pt.shownLen = (pt.text || "").length;
    }
  }
}
/* Optimistically appends the user's message and mounts the active turn immediately on Enter before /api/send completes. */
export function optimisticUser(id: string, text: string): boolean {
  const p = H.agents && H.agents.get(id);
  if (!p || p.busy || !text.trim()) return false;
  const tl = tlOf(p);
  drop(tl, tl.rows.find((r) => r.k === "hello"));
  put(tl, mk("you", { p, n: p.userN || 0, typed: true, text, images: null, files: null, optimistic: true }));
  p.started = true;
  p.busy = true;
  p.last = "Done";
  p.since = Date.now();
  p.startLabel = startLabel("start", H.aiName(H.chatAi(p)));
  p.now = p.startLabel || "Starting";
  const t = newTurn(p);
  t.optimistic = true;
  toLatest(tl);
  statusTick(p);
  poke();
  return true;
}
/* Reverts an unconfirmed optimistic user/turn row if /api/send failed before the backend accepted the turn. */
export function rollbackOptimistic(id: string) {
  const p = H.agents && H.agents.get(id);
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
  if (removed) {
    changed(tl);
    if (!p.turn) { p.busy = false; p.startLabel = ""; p.now = ""; }
    statusTick(p);
    poke();
  }
}

/* ---------- experts: the line for expert `hid` in chat `p`'s conversation, put where the chat's log says the expert
   was started. The experts a chat started are kept with it (p.xps), in order: the sidebar lists them. ---------- */
function xpLink(p: any, hid: string, name: string, expert: string, runsOn: string) {
  let x = p.xps[hid];
  if (!x) x = p.xps[hid] = { id: hid, name: "", expert: "", runsOn: "", at: Object.keys(p.xps).length, row: null, part: null };
  if (name) x.name = name;
  if (expert) x.expert = expert;
  if (runsOn) x.runsOn = runsOn;   /* "Cursor · Auto": only when it runs on another AI or model than the chat that started it */
  return x;
}
/* an expert's state changed: the dot on its line in the chat that started it */
export function paintExpert(h: any) {
  const of = H.agents.get(h.parent), x = of && of.xps[h.id];
  if (x && x.row) { if (x.part) x.part.v++; touch(x.row); }
}

/* ---------- cards in an expert's chat that ask to allow a program, or to run a command once, are live only while
   the expert is stopped on them: in a log put back from a saved chat, or once the expert has gone on, has stopped or
   has handed its result back, the card stays as what was asked, without its buttons. ---------- */
function approval(p: any, pt: Part) {
  if (!H.isHelper(p)) return pt;
  pt.approval = true; (p.approvals = p.approvals || []).push(pt);
  if (p.replay || p.handedBack) pt.shut = true;
  return pt;
}
function pastApprovals(p: any) {
  if (!H.isHelper(p) || !p.approvals) return;
  for (const pt of p.approvals) if (!pt.shut && !pt.said) { pt.shut = true; pt.v++; touch(pt.row); }
}

/* ---------- the night: an overnight run's checkpoint, taken back from the chat itself ---------- */
/* the night began with something saved to go back to: the project's files (a commit), Studio's steps, or both */
export function nightSaved(p: any) { return !!(p && p.night && (p.night.commit || p.night.studio)); }
/* This chat's overnight run can be undone now: a checkpoint was saved, it is not undone, the chat is not at work, and
   no undo of it is on its way (a studio run has its own undo, in the run's menu). */
export function nightOpen(p: any) { return nightSaved(p) && !p.nightUndone && !p.nightUndoing && !p.busy && !p.studio && !p.night.run; }
/* The chat's own line where the night began. With a checkpoint it says where the undo is; with none it says so. */
export function paintNightTag(p: any) {
  const r = p.nightRow as Row | null; if (!r) return;
  const run = !!(p.studio || (p.night && p.night.run)), game = !!p.project, rbx = H.isGameProj(p.project);
  const text = !nightSaved(p) ? (game ? (rbx ? "No checkpoint: no git in the project and Studio not connected" : "No checkpoint: the project has no git") : "No checkpoint: Studio not connected")
    : "Checkpoint saved" + (run ? " · Undo this run is in the run's menu, at the top of this chat" : "");
  const btn = !(run || !nightOpen(p));
  if (text !== r.text || btn !== r.btn) { r.text = text; r.btn = btn; touch(r); }
}
/* a night begins: its line goes into the chat, and anything left open about the night before it goes */
function nightTag(p: any) {
  const tl = tlOf(p);
  if (p.nightRow) { p.nightRow.old = true; touch(p.nightRow); }
  for (const r of tl.rows.filter((x) => x.k === "nightask")) drop(tl, r);
  p.nightRow = put(tl, mk("night", { p, text: "", btn: false, old: false }));
  paintNightTag(p);
}
/* the line's own link: the card that asks before undoing */
export function askNight(p: any) {
  if (!nightOpen(p)) { paintNightTag(p); return; }
  const tl = tlOf(p);
  for (const r of tl.rows.filter((x) => x.k === "nightask")) drop(tl, r);
  put(tl, mk("nightask", { p, busy: "", said: "", files: false }));
  if (p.id === H.current) toLatest(tl);
}

/* a Lead's run waits for the user at a gate: what it waits for is asked for now, so its box comes at once */
function studioWaitLine(p: any, on: boolean) {
  const was = p.studioWaiting;
  p.studioWaiting = on;
  if (on) p.last = "Waiting for you";
  if (on && !was && p.project && p.project.path) H.loadReview(p.project.path);
}

/* ---------- what waits for the user on a project: one box (ui/src/review/Waiting.tsx) at the end of one chat ---------- */
/* the chat that holds it: the project's Lead, else the chat that filed the first thing, else its latest chat */
function waitingChat(path: string): any {
  const r = store.get().review[path], lead = r && (r as any).run && (r as any).run.lead;
  if (lead && H.agents.has(lead)) return H.agents.get(lead);
  for (const it of (r && r.items) || []) { const by = (it as any).by_chat; if (it.status === "waiting" && by && H.agents.has(by)) return H.agents.get(by); }
  const chats = H.projectChats(path) as any[];
  return chats.length ? chats[chats.length - 1] : null;
}
/* after each look at what waits (ui/index.html loadReview): each project's box is put at the end of its chat, and
   goes from a chat that no longer holds one */
export function placeWaiting() {
  const s = store.get(), want = new Map<any, string>(), keep = new Set<string>();
  for (const path of Object.keys(s.review)) {
    const list = things(path, s.review[path], s.reviewDone);
    if (!list.length) continue;
    for (const t of list) keep.add(t.key);
    const p = waitingChat(path);
    if (p && !want.has(p)) want.set(p, path);
  }
  forget(keep);
  for (const p of H.agents.values()) {
    const path = want.get(p);
    if (!path) { if (p.waitRow) { drop(tlOf(p), p.waitRow); p.waitRow = null; } continue; }
    if (!p.waitRow) p.waitRow = mk("wait", { p, path });
    else if (p.waitRow.path !== path) { p.waitRow.path = path; touch(p.waitRow); }
    toEnd(tlOf(p), p.waitRow);
  }
}
/* to what waits on a project (and, with `id`, to one thing in it): its chat opens at the end, and the thing is marked */
let jumps = 0;
export function goWaiting(path: string, id?: string) {
  placeWaiting();
  const p = path ? waitingChat(path) : null;
  if (!p) { if (path) H.showProject(path, "chat"); return; }
  H.openChatById(p.id);
  toLatest(tlOf(p));
  store.set({ reviewJump: { path, id, n: ++jumps } });
}
/* Messages sent while the chat was working: shown under the conversation until they go. */
function paintQueue(p: any, items: any[], paused: boolean, kept: boolean) {
  const tl = tlOf(p);
  if (!items.length) {
    if (p.q) { p.q.items = []; p.q.paused = false; p.q.kept = false; touch(p.q); changed(tl); }
    return;
  }
  if (!p.q) p.q = mk("queue", { p, items: [], paused: false, kept: false });
  p.q.items = items; p.q.paused = paused; p.q.kept = kept; p.q.born = performance.now();
  toEnd(tl, p.q); touch(p.q); changed(tl);
}
/* one line in the chat's turn that leads somewhere else: a promo that is ready, a thing filed for review */
export function leadLine(p: any, text: string, go: string, press: () => void) {
  add(p, part("line", { text, go, press }));
}

/* ---------- an agent's event: the chat's own state and its conversation. What the rest of the page does about it
   (the sidebar, the Overview, the list of saved chats) stays in ui/index.html's onEvent, which calls this first.
   Returns "auto" for a message the app sent itself (the page then repaints the sidebar and nothing else). ---------- */
export function event(p: any, e: any): string | void {
  const tl = tlOf(p), live = e.id > H.bootMark;
  let queueGrew = false;
  /* every message counts, as the app counts them in the chat's log (agents.rs user_at): Edit and resend, Retry and
     Fork name a message by its place */
  if (e.kind === "user") p.userN = (p.userN || 0) + 1;
  if (C.startingRun && e.agent === C.startingRun && ["user", "busy", "error", "done"].includes(e.kind)) C.startingRun = "";
  if (e.kind === "agent_new") {
    if (e.restored) p.replay = true;   /* put back from a saved chat: what follows is its log, until it works again */
    p.name = e.name; if (e.ai) p.ai = e.ai; if (e.role) p.role = e.role; if (e.parent) p.parent = e.parent; if (e.expert) p.expert = e.expert; if (e.team) p.team = e.team; if (e.runs_on) p.runsOn = e.runs_on;
    if (e.persistent !== undefined) p.persistent = !!e.persistent;
    if (e.agent_owner !== undefined) p.agentOwner = typeof e.agent_owner === "string" ? e.agent_owner : "";
    /* an expert's chat has no welcome */
    if (H.isHelper(p)) { drop(tl, tl.rows.find((r) => r.k === "hello")); p.start = null; }
  } else if (e.kind === "agent_cleared") {
    /* Standing chat cleared in place: wipe messages while keeping the same chat id & pane intact. */
    tl.rows.splice(0, tl.rows.length);
    p.turn = null; p.lastTurn = null; p.userN = 0; p.lastYou = null; p.changes = []; p.compacts = {}; p.asks = {};
    p.appCalls = {}; p.questions = {}; p.asking = false; p.q = null; p.ctx = null; p.xps = {}; p.btw = { open: false, items: [] };
    p.keepHistory = false; p.compacting = false; p.lastCompacted = false; p.nightRow = null; p.undoRow = null;
    p.started = false; p.busy = false; p.now = ""; p.last = "Idle"; p.replay = false;
    opened(p);
    statusTick(p);
    if (e.agent === H.current) poke();
    return;
  } else if (e.kind === "agent_persistent") {
    p.persistent = !!e.persistent;
    statusTick(p);
    if (e.agent === H.current) poke();
    return;
  } else if (e.kind === "agent_owner") {
    p.agentOwner = typeof e.agent_owner === "string" ? e.agent_owner : "";
    statusTick(p);
    if (e.agent === H.current) poke();
    return;
  } else if (e.kind === "helper_started") {
    /* this chat started an expert here: one line at this point of the conversation leads to the expert's own chat */
    const x = xpLink(p, e.helper, e.name, e.expert, e.runs_on);
    if (x.row) { if (x.part) { x.row.parts = x.row.parts.filter((q: Part) => q !== x.part); touch(x.row); } else drop(tl, x.row); }
    if (p.turn) { x.part = add(p, part("xp", { x })); x.row = p.turn; }
    else { x.part = null; x.row = put(tl, mk("xp", { p, x })); }
  } else if (e.kind === "ai") {
    p.ai = e.ai;
    if (e.from) {
      p.ctx = null; p.lastCompacted = false;
      const last = tl.rows[tl.rows.length - 1];
      if (last && last.k === "tag" && last.cls === "tag ai-tag" && last.aiFrom) {
        if (last.aiFrom === e.ai) drop(tl, last);
        else {
          last.aiTo = e.ai;
          last.text = "Switched from " + H.aiName(last.aiFrom) + " to " + H.aiName(e.ai) + ". It gets the chat so far with your next message.";
          touch(last);
        }
      } else {
        put(tl, mk("tag", {
          cls: "tag ai-tag",
          aiFrom: e.from,
          aiTo: e.ai,
          text: "Switched from " + H.aiName(e.from) + " to " + H.aiName(e.ai) + ". It gets the chat so far with your next message.",
        }));
      }
      p.turn = null;
    }
  } else if (e.kind === "project") {
    /* the event's own `id` is its number on the event list: the project's id comes as projectId */
    p.project = e; p.projectId = e.projectId || ""; H.tied(p);
    if (p.start) { p.start.step = H.startStep(e) === "ready" ? "ready" : (p.start.step === "folder" || p.start.step === "new" ? "kind" : p.start.step); p.start.paint(); }
  } else if (e.kind === "model") {
    p.model = e.name;
    if (p.turn) { p.turn.label = e.name; touch(p.turn); }
  } else if (e.kind === "texrequest") {
    const pt = add(p, part("tex", { req: e.req, name: e.name || "texture", prompt: e.prompt, said: "", copied: false }));
    pt.row = p.turn; p.asks = p.asks || {}; p.asks[e.req] = pt; p.now = "Waiting for your image";
  } else if (e.kind === "texdone") {
    const pt = p.asks && p.asks[e.req];
    if (pt) { pt.said = e.ok ? "Image received" : "Texture skipped"; partChanged(pt.row, pt); delete p.asks[e.req]; }
  } else if (e.kind === "night") {
    p.night = e; p.nightUndone = false; nightTag(p);
  } else if (e.kind === "night_undone") {
    p.nightUndone = true; put(tl, mk("card", { title: "The night was undone", text: e.text || "" }));
  } else if (e.kind === "run_undone") {
    put(tl, mk("card", { title: "The run was undone", text: e.text || "" }));
  } else if (e.kind === "studio_waiting") {
    studioWaitLine(p, !!e.value);
  } else if (e.kind === "changes") {
    /* the files this turn changed (the app's copies of the project before and after it): kept on the chat for the
       Changes sheet, which the top bar's "See changes?" opens; nothing is added to the conversation itself */
    const t = { turn: e.turn, before: e.before, after: e.after, files: Array.isArray(e.files) ? e.files : [], more: e.more || 0, ask: p.lastAsk || "" };
    if (t.files.length && /^[0-9a-f]{40}$/.test(t.before || "") && /^[0-9a-f]{40}$/.test(t.after || "")) { (p.changes = p.changes || []).push(t); if (live && !p.replay) changesPeek(p.id); }
  } else if (e.kind === "renamed") {
    p.name = e.name;
  } else if (e.kind === "account") {
    /* which of its AI's accounts this chat runs on (the account chip, and each reply's label, while the AI has more
       than one). A pick by hand is in use from here (or came to nothing): the chip no longer shows it as waiting */
    p.account = e.account; p.accountPick = 0;
    if (e.picked) { put(tl, mk("tag", { cls: "tag ai-tag", text: "On " + (e.account >= 2 ? H.aiName(H.chatAi(p)) + " account " + e.account : "your own " + H.aiName(H.chatAi(p)) + " account") + " from here, as you picked." })); p.turn = null; }
  } else if (e.kind === "account_pick") {
    /* an account picked in the chip, for the chat's next message */
    p.accountPick = e.account;
  } else if (e.kind === "moved") {
    /* switched to another of the user's computers (ui/src/remote/move.ts) and its AI isn't set up there: the line
       that says which AI carries it on */
    put(tl, mk("tag", { cls: "tag ai-tag", text: e.text || "" })); p.turn = null;
  } else if (e.kind === "rollover") {
    /* one of the AI's two accounts ran out of usage and the chat carries on with the other: the app's one line about
       it. The same message goes again there, so what follows is a turn of its own */
    put(tl, mk("tag", { cls: "tag ai-tag", text: e.text || "" })); p.turn = null;
  } else if (e.kind === "woke") {
    /* the AI's tasks left running in the background ended and it carries on by itself to say what came of them
       (agents.rs Agent::woke): the app's one line about why it is working again with no message of the user's */
    put(tl, mk("tag", { cls: "tag ai-tag", text: e.text || "" })); p.turn = null;
  } else if (e.kind === "learned") {
    /* what the learning reviewer saved or wants to: the Learned chip under the reply it followed (Learned.tsx) */
    learnedEvent(p, e);
  } else if (e.kind === "learned_item") {
    learnedItem(p, e);
  } else if (e.kind === "btw") {
    btwEvent(p, e, live && !p.replay);
  } else if (e.kind === "queued") {
    const prevQ = p.q && Array.isArray(p.q.items) ? p.q.items.length : 0;
    const nextItems = Array.isArray(e.items) ? e.items : [];
    queueGrew = nextItems.length > prevQ;
    paintQueue(p, nextItems, !!e.paused, !!e.kept);
  } else if (e.kind === "context") {
    /* how full the AI's context is, as it last said (the meter under the message box: compact.ts); the newest wins */
    if (typeof e.used === "number") { p.ctx = { used: e.used, max: e.max ?? null, threshold: e.threshold ?? null, cache_until: e.cache_until ?? null, at: e.at || Date.now() / 1000 }; p.keepHistory = false; }
  } else if (e.kind === "compact") {
    /* One centred line per compaction (T3 Code's divider), changed in place as it goes on. The AI's own compaction in
       the middle of a reply is a line inside that reply; any other is a line of its own between messages. */
    p.compacts = p.compacts || {};
    const was = p.compacts[e.cid], more = { state: e.state || "running", why: e.why || "manual", before: e.before ?? null, after: e.after ?? null, error: e.error || null };
    p.compacting = more.state === "running" && !p.replay;
    const inTurn = was ? was.row !== was : (more.why === "auto" && !!p.turn);
    if (more.state === "done" && !inTurn) {
      p.lastCompacted = true;
      if (typeof more.after === "number" && p.ctx) p.ctx = { ...p.ctx, used: more.after, at: Date.now() / 1000 };
    }
    if (was && was.row) { Object.assign(was, more); if (was.row === was) touch(was); else partChanged(was.row, was); }
    else if (more.why === "auto" && p.turn) { const pt = add(p, part("compact", more)); pt.row = p.turn; p.compacts[e.cid] = pt; }
    else { const r = put(tl, mk("compact", { p, ...more })); r.row = r; p.compacts[e.cid] = r; p.turn = null; }
  } else if (e.kind === "user" && e.steered) {
    /* written to a Lead while it works: given to it at its next step, so the turn it is on carries on */
    p.lastCompacted = false;
    put(tl, mk("you", { text: e.text })); put(tl, mk("tag", { text: "Given to it at its next step" }));
    p.turn = null;
  } else if (e.kind === "user") {
    drop(tl, tl.rows.find((r) => r.k === "hello"));
    const keptOptimistic = p.turn && p.turn.optimistic && !p.turn.parts.length && !e.auto ? p.turn : null;
    if (!keptOptimistic && p.turn && p.turn.optimistic && !p.turn.parts.length) drop(tl, p.turn);
    p.turn = null; p.started = true; p.autopilot = !!e.autopilot; p.overnight = e.overnight && e.until ? e.until : 0; p.lastCompacted = false;
    p.studio = !!e.studio; studioWaitLine(p, !!e.studio_waiting);
    p.carried = e.auto ? (p.carried || 0) + 1 : 0;
    if (e.auto) {
      if (e.agent === H.current) poke();
      return "auto";
    }
    p.lastAsk = e.text || "";   /* what the next turn's changes are named by */
    /* n: its place among the chat's messages; only one the user typed can be edited and sent again */
    let you: Row | null = null;
    for (let i = tl.rows.length - 1; i >= 0; i--) {
      const r = tl.rows[i];
      if (r.k === "you" && r.optimistic && ((r.text || "").trim() === (e.text || "").trim() || !you)) {
        you = r;
        if ((r.text || "").trim() === (e.text || "").trim()) break;
      }
    }
    if (you) {
      you.optimistic = false; you.p = p; you.n = p.userN - 1; you.typed = !e.app; you.text = e.text;
      you.images = e.images && e.images.length ? e.images : null;
      you.files = e.files && e.files.length ? e.files : null;
      touch(you);
    } else {
      you = put(tl, mk("you", { p, n: p.userN - 1, typed: !e.app, text: e.text, images: e.images && e.images.length ? e.images : null, files: e.files && e.files.length ? e.files : null }));
    }
    p.lastYou = you;
    /* (no line of what model and mode it went with under each message: the reply's own label names the model) */
    if (e.fallback) put(tl, mk("tag", { text: e.fallback }));
    /* which model ran and why, when that is not what was set (from the app: one line, two short sentences at most) */
    if (e.model_note) put(tl, mk("tag", { text: e.model_note }));
    if (keptOptimistic) {
      keptOptimistic.optimistic = false;
      keptOptimistic.nUser = p.userN || 0;
      toEnd(tl, keptOptimistic);
      p.turn = keptOptimistic;
      p.lastTurn = keptOptimistic;
      touch(keptOptimistic);
    }
  } else if (e.kind === "appcard") {
    /* the app toolbox asks before an AI changes something of the app's (app-rs/src/app_mcp/card.rs): a card that
       holds the AI's call until it is answered here. In a chat put back from its log nobody is waiting on it any more */
    const pt = add(p, part("appcard", { card: e.card, title: e.title || "", text: e.text || "", allow: e.allow || "Allow", said: "", sent: false, shut: !!p.replay, last: p.last, now: p.now }));
    pt.row = p.turn; p.asks = p.asks || {}; p.asks[e.card] = pt;
    if (!pt.shut) { p.now = "Waiting for you"; p.last = "Needs you"; }
    retouchCards(p);
  } else if (e.kind === "appcard_done") {
    const pt = p.asks && p.asks[e.card];
    if (pt) {
      pt.said = e.outcome || "cancelled"; partChanged(pt.row, pt); delete p.asks[e.card];
      if (p.last === "Needs you") p.last = pt.last;
      if (p.now === "Waiting for you") p.now = pt.now;
    }
    retouchCards(p);
  } else if (e.kind === "question") {
    /* an AI's question (ask_user: Question.tsx). Answered, skipped or answered in the chat, the app sends it again
       with the same `card` (its id) and it folds where it was asked */
    p.questions = p.questions || {};
    const was = p.questions[e.card], more = { qid: e.card, question: e.question || "", why: e.why || "", options: Array.isArray(e.options) ? e.options : [],
      other: e.other !== false, state: e.state || "open", answer: e.answer || "", inChat: !!e.in_chat };
    if (was && was.row) { Object.assign(was, more); partChanged(was.row, was); }
    else { const pt = add(p, part("question", more)); pt.row = p.turn; p.questions[e.card] = pt; }
    p.asking = Object.values(p.questions).some((q: any) => q.state === "open");
    retouchCards(p);
  } else if (e.kind === "apptool") {
    /* a call to the app toolbox: one line, put where it began and changed in place as it goes on */
    p.appCalls = p.appCalls || {};
    const was = p.appCalls[e.call], more = { status: e.status, label: e.label || "", summary: e.summary || null, links: Array.isArray(e.links) ? e.links : [] };
    if (was && was.row && was.row.parts.includes(was)) { Object.assign(was, more); partChanged(was.row, was); }
    else { const pt = add(p, part("apptool", { call: e.call, ...more })); pt.row = p.turn; p.appCalls[e.call] = pt; }
    if (e.status === "running") p.now = e.label || p.now;
  } else if (e.kind === "tool") {
    closeStreamingThinking(p);
    closeStreamingProse(p);
    const s = steps(p), t = p.turn as Row;
    /* d: what the step was asked (a command, a file), call: the AI's id for it, which its output (tool_out) names */
    s.list.push({ t: e.label, born: performance.now(), d: e.detail || "", call: e.call || "", out: "", open: false }); s.live = true; s.v++; touch(t);
    p.now = e.label; p.appNow = e.app === true ? e.label : "";   /* the app's own step: a start step that follows replaces it */
  } else if (e.kind === "tool_out") {
    /* the end of what a step printed: kept on the step, shown when it is opened */
    const t = p.turn as Row | null;
    for (const s of t ? t.parts : []) {
      const it = s.k === "steps" && e.call ? s.list.find((x: any) => x.call === e.call) : null;
      if (it) { it.out = e.tail || ""; it.bad = !!e.error; partChanged(t, s); break; }
    }
  } else if (e.kind === "thinking_delta") {
    const chunk = typeof e.text === "string" ? e.text : "";
    if (!chunk) return;
    closeStreamingProse(p);
    const t = turnOf(p);
    calmSteps(t);
    const last = t.parts.length ? t.parts[t.parts.length - 1] : null;
    const steady = !!(p.busy && p.now === "Thinking" && !p.startLabel && last && last.k === "thinking" && last.streaming);
    if (last && last.k === "thinking" && last.streaming) {
      last.text = (last.text || "") + chunk;
      last.v = (last.v || 0) + 1;
      touch(t);
    } else {
      add(p, part("thinking", { text: chunk, tokens: 0, streaming: true, open: live, userToggled: false, startedAt: live ? Date.now() : 0, durationMs: 0 }));
    }
    p.startLabel = "";
    p.now = "Thinking";
    p.busy = true;
    if (!steady) statusTick(p);
    if (steady) return;
  } else if (e.kind === "thinking_meta") {
    const tokens = typeof e.tokens === "number" && Number.isFinite(e.tokens) ? Math.max(0, Math.round(e.tokens)) : 0;
    if (live) {
      closeStreamingProse(p);
      const t = turnOf(p);
      calmSteps(t);
      const last = t.parts.length ? t.parts[t.parts.length - 1] : null;
      if (last && last.k === "thinking" && last.streaming) {
        if (tokens > 0) last.tokens = tokens;
        last.v = (last.v || 0) + 1;
        touch(t);
      } else {
        add(p, part("thinking", { text: "", tokens, streaming: true, open: true, userToggled: false, startedAt: Date.now(), durationMs: 0 }));
      }
      p.startLabel = "";
      p.now = "Thinking";
      p.busy = true;
      statusTick(p);
    }
  } else if (e.kind === "thinking") {
    const text = typeof e.text === "string" ? e.text.trimEnd() : "";
    if (!text.trim()) return;
    closeStreamingProse(p);
    const tcur = p.turn as Row | null;
    const last = tcur && tcur.parts.length ? tcur.parts[tcur.parts.length - 1] : null;
    if (last && last.k === "thinking" && last.streaming) {
      last.text = text;
      last.streaming = false;
      last.wasStreaming = true;
      if (last.startedAt && !last.durationMs) last.durationMs = Math.max(100, Date.now() - last.startedAt);
      if (!last.userToggled) last.open = false;
      last.v = (last.v || 0) + 1;
      touch(tcur!);
    } else {
      add(p, part("thinking", { text, tokens: 0, streaming: false, open: false, userToggled: false, startedAt: 0, durationMs: 0 }));
    }
  } else if (e.kind === "rewound") {
    /* The chat went back to one of its messages (Edit and resend, Retry): everything is drawn again from its log,
       which the app sends next, as for a chat opened again. What waits at its end is put back by its own events. */
    const kept = tl.rows.filter((r) => r.k === "wait");
    tl.rows.splice(0, tl.rows.length, ...kept);
    p.turn = null; p.lastTurn = null; p.userN = 0; p.lastYou = null; p.changes = []; p.compacts = {}; p.asks = {}; p.appCalls = {}; p.questions = {}; p.asking = false;
    p.q = null; p.ctx = null; p.xps = {}; p.keepHistory = false; p.compacting = false; p.lastCompacted = false;
    p.nightRow = null; p.undoRow = null; p.replay = true;
    toLatest(tl);
  } else if (e.kind === "text_delta") {
    closeStreamingThinking(p);
    const chunk = typeof e.text === "string" ? e.text : "";
    if (!chunk) return;
    const t = turnOf(p);
    const last = t.parts.length ? t.parts[t.parts.length - 1] : null;
    const wasWriting = !!(p.busy && p.now === "Writing" && !p.startLabel);
    const steady = wasWriting && !!(last && last.k === "prose" && last.streaming);
    const mounted = tl.subs.size > 0;
    if (last && last.k === "prose" && last.streaming) {
      last.text = (last.text || "") + chunk;
      last.html = "";
      if (!mounted) last.shownLen = last.text.length;
      last.v = (last.v || 0) + 1;
      touch(t);
    } else {
      add(p, part("prose", { text: chunk, pics: null, streaming: true, shownLen: mounted ? 0 : chunk.length }));
    }
    calmSteps(t);
    p.startLabel = "";
    p.now = "Writing";
    p.busy = true;
    if (!steady) statusTick(p);
    if (steady) return;
  } else if (e.kind === "text") {
    closeStreamingThinking(p);
    p.lastCompacted = false;
    /* The agent's last line "STATUS: <WORD>" is for the app, not the reader: it is never shown as written (the saved
       chat keeps it). DONE, CONTINUE, and bare WAITING stay hidden from the turn body/tags, while NEEDS YOU and any
       custom status word or reason ("WAITING: ...", "BLOCKED: ...") are shown as plain-word tags so nothing the agent
       communicated is lost. */
    const cleaned = String(e.text || "")
      .replace(/^[ \t]*<!--\s*GOAL_(?:COMPLETE|CANCELLED)\s*-->[ \t]*(?:\r?\n|$)/gim, "")
      .trimEnd();
    const said = /(?:^|\n)[ \t]*STATUS:[ \t]*(CONTINUE|DONE|NEEDS YOU[^\n]*)\s*$/i.exec(cleaned) || /(?:^|\n)[ \t]*STATUS:[ \t]*([A-Z][A-Z _-]*(?::[^\n]*)?)\.?\s*$/.exec(cleaned);
    const text = said ? cleaned.slice(0, said.index).trimEnd() : cleaned;
    let plain = "";
    if (said) {
      const st = said[1].trim(), up = st.toUpperCase(), colon = st.indexOf(":");
      const word = (colon < 0 ? st : st.slice(0, colon)).trim().toUpperCase(), why = colon < 0 ? "" : st.slice(colon + 1).trim();
      const needs = /^NEEDS YOU/.test(up);
      plain = needs ? st.replace(/^needs you:?\s*/i, "Needs you: ")
        : (word === "DONE" || word === "CONTINUE") ? ""
        : word === "WAITING" ? (why ? "Waiting: " + why : "")
        : cap(word.toLowerCase()) + (why ? ": " + why : "");
      p.last = needs ? "Needs you" : word === "DONE" ? "Finished" : word === "CONTINUE" ? "Carrying on" : word === "WAITING" ? "Waiting for you" : p.last;
    }
    /* a message that was only the STATUS line, with nothing to say in its place, starts no turn */
    const tcur = p.turn as Row | null;
    const last = tcur && tcur.parts.length ? tcur.parts[tcur.parts.length - 1] : null;
    if (last && last.k === "prose" && last.streaming) {
      if (text) {
        last.text = text;
        last.pics = e.pics && typeof e.pics === "object" ? e.pics : null;
        last.html = "";
        last.streaming = false;
        last.wasStreaming = true;
        last.v = (last.v || 0) + 1;
        touch(tcur!);
      } else {
        tcur!.parts.pop();
        touch(tcur!);
      }
      if (plain) { const t = turnOf(p); t.parts.push(part("tag", { text: plain })); touch(t); }
    } else if (text || plain) {
      /* (`pics`: where the app keeps the pictures its words show, md.ts) */
      if (text) add(p, part("prose", { text, pics: e.pics && typeof e.pics === "object" ? e.pics : null }));
      if (plain) { const t = turnOf(p); t.parts.push(part("tag", { text: plain })); touch(t); }
    }
    if (p.turn) { calmSteps(p.turn); touch(p.turn); }
    p.now = "Writing";
  } else if (e.kind === "images") {
    closeStreamingProse(p);
    add(p, part("shots", { urls: e.urls || [] }));
  } else if (e.kind === "blocked" || e.kind === "refused") {
    const commands = e.commands || [], names = commands.map((c: any) => c.name);
    const pt = add(p, part(e.kind, { commands, said: "", shut: false }));
    pt.row = p.turn;
    if (e.kind === "blocked" && names.every((n: string) => H.allowed().includes(n))) pt.said = "Allowed: " + names.join(", ");
    approval(p, pt);
    p.last = "Needs you";
  } else if (e.kind === "error") {
    closeStreamingProse(p);
    /* the turn failed because nobody is signed in to this chat's AI: the same Sign in as in the picker, beside the
       line (not on lines from before the app was opened: they are history) */
    add(p, part("err", { text: e.text, signIn: e.sign_in && live ? e.sign_in : "" }));
    p.last = e.text === "Stopped." ? "Stopped" : "Needs attention";
    pastApprovals(p);
  } else if (e.kind === "handed_back") {
    /* a helper's result went back to the chat that started it: it is finished, whatever it last asked for */
    p.last = p.last === "Stopped" ? "Stopped" : "Done";
    p.handedBack = true; pastApprovals(p);
  } else if (e.kind === "starting") {
    /* a start step (the line in the message box, with the AI's logo); none: the reply has begun */
    const was = p.now === p.startLabel;
    const app = !!p.appNow && p.now === p.appNow;   /* the app's own step ("Summarising the earlier chat ..."): over now */
    if (e.phase) { p.startLabel = startLabel(e.phase, H.aiName(H.chatAi(p))); if (was || app || !p.now) { p.now = p.startLabel; p.appNow = ""; } }
    else { if (was) p.now = "Working"; p.startLabel = ""; }
  } else if (e.kind === "busy") {
    p.busy = !!e.value; p.startLabel = p.busy ? startLabel("start", H.aiName(H.chatAi(p))) : ""; p.now = p.startLabel || "Starting";
    if (p.busy) {
      p.last = "Done"; p.since = Date.now(); p.replay = false; p.handedBack = false; pastApprovals(p);
      if (live && !p.turn) newTurn(p);
    }
  } else if (e.kind === "done") {
    if (live) replyOver(p.id);   /* a move to another computer that waited for this reply goes now */
    const t = p.turn as Row | null, st = H.status;
    if (t && !H.isHelper(p) && live && st.plugin && st.plugin.connected && H.isGameProj(p.project) && t.parts.some((x: Part) => x.k === "steps" && x.list.length)) {
      /* one turn can be undone in Studio: the newest; an offer nobody took goes when the next one comes */
      if (p.undoRow && p.undoRow.undo && !p.undoRow.undo.said) { p.undoRow.undo = null; touch(p.undoRow); }
      t.undo = { text: "Undo this turn in Studio", said: false }; p.undoRow = t;
    }
    if (t) { const folded = foldAppTools(t.parts, part); if (folded.length !== t.parts.length) { t.parts = folded; t.steps = null; } }
    settle(p);
    if (t && !t.parts.length && !t.undo && !t.learned) {
      drop(tl, t);
      if (p.lastTurn === t) p.lastTurn = null;
    }
    p.busy = false; p.now = ""; p.turn = null; p.appCalls = {}; p.compacting = false;
    if (t && t.parts.length) touch(t);
  }
  if (p.q && p.q.items.length && tl.rows[tl.rows.length - 1] !== p.q) toEnd(tl, p.q);   /* waiting messages stay last */
  /* an expert: the dot on its line in the chat that started it */
  if (H.isHelper(p)) paintExpert(p);
  if (p.nightRow) paintNightTag(p);   /* where its undo is depends on its project, and on whether it is at work */
  if (e.kind === "busy" || e.kind === "done" || e.kind === "user" || e.kind === "queued" || e.kind === "starting" || e.kind === "compact" || e.kind === "moved" || e.kind === "rollover" || e.kind === "woke" || e.kind === "account" || e.kind === "handed_back" || e.kind === "rewound" || e.kind === "error" || e.kind === "agent_new") statusTick(p);
  const goEnd = e.kind === "user" || (e.kind === "queued" && queueGrew);
  if (e.agent === H.current) { poke(); if (goEnd) toLatest(tl); }
  else if (live && tl.subs.size > 0 && goEnd) { toLatest(tl); }
}
/* ---------- one card at a time in a chat (spec §14): of the cards still waiting for an answer (an AI's question, the
   app toolbox's ask), only the newest shows; the others wait as a line, in order, and show when it is answered ---------- */
function openCards(p: any): Part[] {
  const qs = Object.values(p.questions || {}).filter((q: any) => q.state === "open") as Part[];
  const asks = Object.values(p.asks || {}).filter((a: any) => a.k === "appcard" && !a.said && !a.shut) as Part[];
  return qs.concat(asks).sort((a, b) => a.id - b.id);
}
/* the card that shows in chat `p` now (null: none waits) */
export function frontCard(p: any): Part | null { const all = openCards(p); return all.length ? all[all.length - 1] : null; }
/* a card came or went: the waiting ones are drawn again, since which of them shows may have changed */
function retouchCards(p: any) { for (const c of openCards(p)) partChanged(c.row, c); }

/* an expert's line stays in the chat that started it when the expert's chat is closed: its dot goes plain */
export function closed(p: any) { if (H.isHelper(p)) paintExpert(p); }
