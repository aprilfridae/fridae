import { workspaceFor } from "./treePref";
import { api, apiRaw, reqId, TOKEN } from "../api";
import { store, type FollowUp } from "../store";
import { H } from "./host";
import { ComposerDrafts } from "./composerDrafts";
import { markDrafts, NEW } from "./draftMarks";
import { readKept, writeKept } from "./keptDrafts";
import { draft as newChat, optimisticUser, poke, rollbackOptimistic, tlOf, toLatest } from "./chatStore";
import { HERE, at, bare, nameOf, troubleOf, troubleSaid } from "../remote/route";
import { openPair } from "../remote/Pair";
import { dropChipNote, sayChip } from "../remote/notice";
import { boxMachine, boxStatus, draftTargetFor, isDraftCopying } from "../remote/remote";
import { compactNow, idleDue, keeps, setKeep } from "./compact";
import { askBtw, submitBtwFromComposer } from "./Btw";
import { clearQuotes, formatQuotesForMessage, quotesOf, restoreQuotes, setQuoteChatKey, type ReplyQuote } from "./quotes";
import { openRoutines, openSetup } from "../windows";
import { onComposerSentOrCleared } from "./voice";
import { canMultiModel, clearMultiTargets, multiTargets, setCompareMode } from "./multiModel";
import { shortsSendOpts } from "./shortsPicks";

export const MODELS: [string, string, string][] = [["fable", "Fable", ""], ["opus", "Opus", ""], ["sonnet", "Sonnet", ""], ["haiku", "Haiku", ""]];
const EFFORTS: [string, string][] = [["low", "Low"], ["medium", "Medium"], ["high", "High"], ["xhigh", "Extra"], ["max", "Max"]];
const ALL_EFFORTS: [string, string][] = [...EFFORTS, ["ultra", "Ultra"], ["persistent", "Persistent"]];
const ALL_LEVELS = ALL_EFFORTS.map(([id]) => id);
export const EFFORT_NAMES: Record<string, string> = {
  low: "low effort", medium: "medium effort", high: "high effort", xhigh: "extra-high effort",
  max: "max effort", ultra: "ultra effort", persistent: "persistent reasoning",
};
export type Att = {
  file?: File; target?: string; image: boolean; label: string; preview: string;
  name: string | null; failed: boolean; progress?: number; blobUrl?: boolean;
  abort?: AbortController; uploadId?: string;
};

const get = (k: string) => { try { return localStorage.getItem(k); } catch { return null; } };
const keep = (k: string, v: string) => { try { localStorage.setItem(k, v); } catch {} };
const json = (k: string) => { try { return JSON.parse(localStorage.getItem(k) || "{}"); } catch { return {}; } };

export type AgentPick = { ai?: string; model?: string | null; effort?: string | null; account?: string | null };
export type AgentComposer = {
  chatId: string; machine: string; name: string; serverName: string;
  ai: string; model: string; effort: string; account?: string | null; saving: boolean;
  onMachine?: () => void; onNewChat: () => void; onFork?: (id: string) => void;
  onPick: (choice: AgentPick) => void;
};

/* Which conversation the message box is for. A new chat has no id yet: it goes by the project its page was opened for,
   which stays put while that project is being copied to another computer. */
export const mainDraftKey = () => H.current ?? NEW + (newChat.p?.key ?? "");
export const draftKey = () => C.agent?.chatId ?? mainDraftKey();
const stopTurn = (p: any) => { api("/api/stop", { agent: p.id }); };
/* Escape is easy to press by accident, so it only stops the turn when it is pressed again right away. */
const STOP_AGAIN = 2000;
let stopAsked = { id: "", at: 0 };
export function pressStop() {
  const p = cur();
  if (!p?.busy) return;
  const now = performance.now();
  if (stopAsked.id === p.id && now - stopAsked.at < STOP_AGAIN) { stopAsked = { id: "", at: 0 }; stopTurn(p); return; }
  stopAsked = { id: p.id, at: now };
  H.say("Press Esc again to stop.");
}
export const drafts = new ComposerDrafts<Att>(() => { markDrafts(drafts.waiting()); keepSoon(); });
drafts.restore(readKept());
markDrafts(drafts.waiting());
let keepT: any = 0;
export function keepDrafts() { clearTimeout(keepT); keepT = 0; writeKept(drafts.texts()); }
export function keepSoon() { if (!keepT) keepT = setTimeout(keepDrafts, 400); }

/* The box follows the chat in front. Everything that reads or writes the box comes through C, so it can never reach
   the conversation that was in front a moment ago, whether or not the page has been drawn again since. */
function ofFront() {
  if (drafts.box && drafts.open(draftKey())) poke();
  return drafts;
}
/** Runs `go`, which opens another conversation, and takes what was typed along to it. */
export function carryDraft(go: () => void) { const from = draftKey(); go(); moveDraft(from); }
export function moveDraft(from: string, to = draftKey()) {
  ofFront().move(from, to);
  const quotes = from === to ? [] : clearQuotes(from);
  if (quotes.length) restoreQuotes(quotes, to);
  poke();
}
export const C = {
  runMode: "full", autoPilot: false, overNight: false, fullAuto: true,
  selfTest: get("selftest") === "1", geminiMode: get("gemini") === "1",
  chosenModel: json("models") as Record<string, string>, chosenEffort: json("efforts") as Record<string, string>,
  agent: null as AgentComposer | null,
  get pending() { return ofFront().current.pending; },
  set pending(list: Att[]) { ofFront().current.pending = list; },
  pop: "", draftAccount: null as { ai: string; name: string } | null,
  followUp: (get("followup") === "steer" ? "steer" : "queue") as FollowUp,
  get box() { return ofFront().box; },
};
export function setSelfTest(v: boolean) { C.selfTest = v; keep("selftest", v ? "1" : "0"); poke(); }
export function setGeminiMode(v: boolean) { C.geminiMode = !!v; keep("gemini", C.geminiMode ? "1" : "0"); poke(); }
export function setFollowUp(mode: FollowUp) { C.followUp = mode; keep("followup", mode); store.set({ followUp: mode }); poke(); }

export async function steerOldestQueued(p: any): Promise<boolean> {
  if (!p?.q?.items?.length || p.q.paused) return false;
  toLatest(tlOf(p));
  try {
    const r = await api("/api/send-now", { agent: p.id, qid: p.q.items[0].qid });
    if (r && !r.ok) note("Could not steer that queued message.");
    return !!r?.ok;
  } catch { note("Could not reach the app."); return false; }
}

export async function editNewestQueued(p: any): Promise<boolean> {
  if (!p?.q?.items?.length || !C.box) return false;
  const last = p.q.items[p.q.items.length - 1];
  const r = await api("/api/unqueue", { agent: p.id, qid: last.qid }).catch(() => null);
  if (!r?.ok) return false;
  if (cur() !== p || !C.box) { note("Removed a queued message from " + p.name + ": " + last.text); return false; }
  const curText = text().trim();
  setText(curText ? `${last.text}\n\n${curText}` : last.text, true);
  return true;
}

export const MAX_ATTACH = 10, MAX_BYTES = 10_000_000_000;
const CHUNK_FALLBACK_BYTES = 8 * 1024 * 1024, VISION_PREVIEW_THRESHOLD = 4 * 1024 * 1024, VISION_MAX_DIM = 2048;
// The main Chat selection stays put while the Agents panel owns the dock.
export const composerId = () => C.agent?.chatId ?? H.current;
setQuoteChatKey(() => draftKey());
const cur = () => H.agents.get(composerId());
export const note = (text: string) => H.say(text);

export function closePops(but?: string) { if (C.pop && C.pop !== but) { C.pop = ""; dropChipNote(); poke(); } }
export function togglePop(name: string) { C.pop = C.pop === name ? "" : name; if (C.pop !== "machine") dropChipNote(); poke(); return C.pop === name; }

export function modelsFor(ai: string, aiStatus?: any): [string, string, string][] {
  const st = aiStatus !== undefined ? (aiStatus || {}) : (boxStatus()?.ai || H.status.ai || {});
  const listed: [string, string][] = (aiStatus === undefined ? placeModels(ai) : null) || st.models?.[ai] || [];
  if (ai === "claude") {
    if (!listed.length) return MODELS;
    return [...listed.map(([id, label]): [string, string, string] => [id, label, id]),
      ...MODELS.filter(([id]) => !listed.some(([found]) => found === id))
        .map(([id, label]): [string, string, string] => [id, label + " (auto)", ""])];
  }
  if (ai === "opencode") return openCodeModels(listed, st);
  return listed.map(([id, name]): [string,string,string] => [id, name.replace(/^Gemini /, ""), id]);
}

function placeModels(ai: string): [string, string][] | null {
  const rootAi = boxStatus()?.ai || H.status.ai || {}, by = rootAi.models_by_place?.[ai] as Record<string, [string, string][]> | undefined;
  if (!by) return null;
  const p = pickerChat(cur());
  let n: number = p && H.chatAi(p) === ai ? (p.accountPick || p.account || (p.started ? 1 : 0)) : 0;
  if (!n && !p && C.draftAccount?.ai === ai) {
    const accts: any[] = rootAi.accounts?.[ai]?.accounts || [];
    n = C.draftAccount.name ? accts.find((a) => a.name === C.draftAccount!.name)?.n || 0 : 1;
  }
  const list = n ? by[String(n)] : null;
  return list?.length ? list : null;
}

const MAKERS: Record<string, string> = {
  claude: "Claude", deepseek: "DeepSeek", gemini: "Gemini", glm: "GLM", gpt: "GPT", grok: "Grok",
  hy4: "Hunyuan", kimi: "Kimi", minimax: "MiniMax", qwen: "Qwen", qwen3: "Qwen", qwen4: "Qwen", mimo: "MiMo", nemotron: "Nemotron",
};
const UPPER = /^(glm|gpt|hy\d.*|[kmv]\d.*|vl)$/i;

function prettyModel(m: string): string {
  const free = /-free$/.test(m), out: string[] = [];
  for (const w of m.replace(/-free$/, "").split("-")) {
    if (/^\d+$/.test(w) && out.length && /^\d+(\.\d+)?$/.test(out[out.length - 1])) out[out.length - 1] += "." + w;
    else out.push(UPPER.test(w) ? w.toUpperCase() : w === "deepseek" ? "DeepSeek" : w === "minimax" ? "MiniMax" : w.charAt(0).toUpperCase() + w.slice(1));
  }
  return out.join(" ") + (free ? " (free)" : "");
}

function openCodeModels(listed: [string, string][], aiStatus?: any): [string, string, string][] {
  const st = aiStatus !== undefined ? (aiStatus || {}) : (H.status.ai || {});
  const using = st.default_models?.opencode;
  if (!listed.some(([id]) => id.startsWith("opencode-go/"))) return listed.map(([id, name]) => [id, name, id]);
  return listed
    .filter(([id]) => id.startsWith("opencode-go/") || id === using)
    .map(([id, name]) => {
      const m = id.slice(id.indexOf("/") + 1), w0 = m.split("-")[0], maker = MAKERS[w0] || MAKERS[w0.replace(/[\d.]+$/, "")];
      return [id, !id.startsWith("opencode-go/") ? name : `${maker || "Other"} · ${prettyModel(m)}`, id] as [string, string, string];
    })
    .map((r, i) => ({ r, i, rank: !r[0].startsWith("opencode-go/") ? 2 : r[1].startsWith("Other · ") ? 1 : 0, k: r[1].split(" · ")[0] }))
    .sort((a, b) => a.rank - b.rank || a.k.localeCompare(b.k) || a.i - b.i)
    .map((x) => x.r);
}

// Each chat keeps its own model and effort. The app-wide pick (C.chosenModel) is only the default for chats
// that have not picked one; a chat that has sent before falls back to the model its last message ran on.
type ChatPick = { ai: string; model?: string; effort?: string; at: number };
const chatPicks: Record<string, ChatPick> = json("chatPicks");
const MAX_CHAT_PICKS = 400;
function keepChatPicks() {
  const ids = Object.keys(chatPicks);
  if (ids.length > MAX_CHAT_PICKS) ids.sort((a, b) => chatPicks[a].at - chatPicks[b].at).slice(0, ids.length - MAX_CHAT_PICKS).forEach((id) => delete chatPicks[id]);
  keep("chatPicks", JSON.stringify(chatPicks));
}
export function chatPickOf(p: any, ai: string): ChatPick | null {
  const own = p?.id ? chatPicks[p.id] : null;
  return own && own.ai === ai ? own : null;
}
function setChatPick(ai: string, patch: { model?: string; effort?: string }) {
  const p = cur();
  if (!p?.id) return;
  const own = chatPickOf(p, ai);
  chatPicks[p.id] = { ...(own || {}), ...patch, ai, at: Date.now() };
  keepChatPicks();
}
// A chat keeps what it was sent with (a chat started from a draft, or one that never picked), so a later pick
// elsewhere does not move it.
function holdChatPick(p: any, model: string | null, effort: string) {
  if (!p?.id) return;
  const ai = H.chatAi(p), own = chatPickOf(p, ai);
  if (own && own.model === (model || undefined) && own.effort === effort) return;
  chatPicks[p.id] = { ai, ...(model ? { model } : {}), effort, at: Date.now() };
  keepChatPicks();
}
export function modelOf(p: any): string {
  const ai = H.chatAi(p), list = modelsFor(ai), has = (id?: string) => !!id && list.some((m) => m[0] === id);
  const own = chatPickOf(p, ai)?.model, sent = p?.sentModel?.ai === ai ? p.sentModel.model : undefined;
  if (has(own)) return own!;
  if (has(sent)) return sent;
  const pick = ai === "opencode" ? "" : C.chosenModel[ai];
  if (list.some((m) => m[0] === pick)) return pick;
  const dflt = ai === "claude" ? "opus" : H.status.ai?.default_models?.[ai] || "";
  if (ai === "opencode") return list.some((m) => m[0] === dflt) ? dflt : "";
  return list.some((m) => m[0] === dflt) ? dflt : list[0]?.[0] || "";
}
export const effortOf = (p: any): string => { const ai = H.chatAi(p); return chatPickOf(p, ai)?.effort || C.chosenEffort[ai] || "high"; };
export function pickModel(ai: string, id: string) { setChatPick(ai, { model: id }); C.chosenModel[ai] = id; keep("models", JSON.stringify(C.chosenModel)); poke(); }
export function pickEffort(ai: string, id: string) { setChatPick(ai, { effort: id }); C.chosenEffort[ai] = id; keep("efforts", JSON.stringify(C.chosenEffort)); poke(); }

export async function pickOpenCodeModel(id: string) {
  setChatPick("opencode", { model: id });
  if (H.status.ai?.default_models) H.status.ai.default_models.opencode = id;
  poke();
  const r = await api("/api/opencode", { action: "model", model: id }).catch(() => null);
  if (!r?.ok) note(r?.error || "Could not save that pick. Try again.");
  H.refresh();
}

let ocPickMoving = false;
export async function moveOpenCodePick() {
  const old = C.chosenModel.opencode, oc = H.status.ai?.opencode, list = modelsFor("opencode");
  if (ocPickMoving || !old || !oc || !list.length) return;
  ocPickMoving = true;
  let settled = !!oc.pick || !list.some((m) => m[0] === old), sent = false;
  if (!settled) { const r = await api("/api/opencode", { action: "model", model: old }).catch(() => null); settled = sent = !!r?.ok; }
  if (settled) { delete C.chosenModel.opencode; keep("models", JSON.stringify(C.chosenModel)); }
  ocPickMoving = false;
  if (sent) H.refresh();
}
export function tellPick(p?: any) { p = p || cur(); if (p?.started && !switches.has(p.id)) api("/api/chat-model", { agent: p.id, model: modelOf(p) || null, effort: effortOf(p) }).catch(() => {}); }

const LEVELS = ["low", "medium", "high", "xhigh", "max"];
const WAY_WORDS = /(?:\s*\(?\b(?:low|medium|high|x-?high|extra(?:[- ]high)?|max|thinking|fast)\b\)?)+$/i;

function splitWay(id: string): [string, string] {
  const parts = (id || "").split("-");
  let lv = "", think = false, fast = false;
  while (parts.length > 1) {
    const w = parts[parts.length - 1];
    if (w === "fast" && !fast) fast = true;
    else if (w === "thinking" && !think) think = true;
    else if (LEVELS.includes(w) && !lv) lv = w;
    else break;
    parts.pop();
  }
  return [parts.join("-"), [lv, think ? "thinking" : "", fast ? "fast" : ""].filter(Boolean).join("-")];
}
export const wayName = (way: string) =>
  !way ? "Standard" : way.split("-").map((w) => ALL_EFFORTS.find((e) => e[0] === w)?.[1] ?? (w.charAt(0).toUpperCase() + w.slice(1))).join(" ");
const wayRank = (way: string) => {
  const lv = way.split("-").find((w) => LEVELS.includes(w));
  return (lv ? LEVELS.indexOf(lv) : 1.5) * 4 + (way.includes("thinking") ? 2 : 0) + (way.includes("fast") ? 1 : 0);
};

export type ModelRow = { id: string; name: string; note: string; levels: Record<string, string> | null };
export function modelRows(ai: string, aiStatus?: any): ModelRow[] {
  const list = modelsFor(ai, aiStatus), count: Record<string, number> = {};
  for (const [id] of list) { const b = splitWay(id)[0]; count[b] = (count[b] || 0) + 1; }
  const out: ModelRow[] = [], fam: Record<string, ModelRow> = {};
  for (const [id, name, note] of list) {
    const [base, way] = splitWay(id);
    if (count[base] < 2 && !(ai === "gemini" && way)) { out.push({ id, name, note, levels: null }); continue; }
    if (!fam[base]) out.push(fam[base] = { id: base, name: name.replace(WAY_WORDS, "").trim() || name, note: base, levels: {} });
    if (!way) fam[base].name = name;
    fam[base].levels![way] = id;
  }
  return out;
}
export const rowOf = (ai: string, model: string, aiStatus?: any) =>
  modelRows(ai, aiStatus).find((r) => (r.levels ? Object.values(r.levels).includes(model) : r.id === model));

function chooseModel(ai: string, id: string, way?: string): Promise<void> | void {
  const lv = (way || "").split("-").find((w) => LEVELS.includes(w));
  if (lv) pickEffort(ai, lv);
  return ai === "opencode" ? pickOpenCodeModel(id) : pickModel(ai, id);
}

export function resolveRowPick(r: ModelRow, effort: string, model: string): { id: string; way?: string; effort?: string } {
  if (!r.levels) return { id: r.id };
  const now = splitWay(model)[1], lv = now.split("-").find((w) => LEVELS.includes(w)) || effort;
  const want = LEVELS.indexOf(lv) < 0 ? 2 : LEVELS.indexOf(lv), think = now.includes("thinking"), fast = now.includes("fast");
  const cost = (w: string) => {
    const l = w.split("-").find((x) => LEVELS.includes(x)), i = l ? LEVELS.indexOf(l) : 1.5;
    return (w.includes("thinking") !== think ? 20 : 0) + (w.includes("fast") !== fast ? 10 : 0) + Math.abs(i - want) - i / 100;
  };
  const best = Object.keys(r.levels).sort((a, b) => cost(a) - cost(b))[0];
  return { id: r.levels[best], way: best, effort: best.split("-").find((w) => LEVELS.includes(w)) };
}
export function effortLevelsFor(ai: string, model: string, aiStatus?: any): [string, string][] {
  const src = aiStatus !== undefined ? (aiStatus || {}) : (boxStatus()?.ai || H.status.ai || {});
  const allowed: unknown = src?.model_efforts?.[ai]?.[model];
  if (Array.isArray(allowed) && allowed.length) {
    const out: [string, string][] = [];
    for (const raw of allowed) {
      if (typeof raw !== "string" || !raw) continue;
      const found = ALL_EFFORTS.find(([id]) => id === raw);
      out.push(found || [raw, raw.charAt(0).toUpperCase() + raw.slice(1)]);
    }
    if (out.length) return out;
  }
  return EFFORTS;
}

export function clampEffort(effort: string, levels: [string, string][]): string {
  if (levels.some(([id]) => id === effort)) return effort;
  const idx = ALL_LEVELS.indexOf(effort);
  if (idx >= 0) {
    for (let i = idx - 1; i >= 0; i--) {
      if (levels.some(([id]) => id === ALL_LEVELS[i])) return ALL_LEVELS[i];
    }
  }
  return levels[levels.length - 1]?.[0] || "high";
}

export function pickRow(ai: string, r: ModelRow, effort: string, model: string) {
  const picked = resolveRowPick(r, effort, model);
  if (!r.levels && C.chosenEffort[ai]) {
    const levels = effortLevelsFor(ai, picked.id);
    const clamped = clampEffort(C.chosenEffort[ai], levels);
    if (clamped !== C.chosenEffort[ai]) pickEffort(ai, clamped);
  }
  return chooseModel(ai, picked.id, picked.way);
}

export type EffortChoice = { levels: [string, string][]; on: string; pick(id: string): Promise<void> | void };
export function effortChoiceFor(
  ai: string, model: string, effort: string, aiStatus: any,
  onPickModel: (id: string, way: string) => Promise<void> | void,
  onPickEffort: (id: string) => Promise<void> | void,
): EffortChoice | null {
  const r = rowOf(ai, model, aiStatus);
  if (r?.levels) {
    const ways = Object.keys(r.levels).sort((a, b) => wayRank(a) - wayRank(b));
    return { levels: ways.map((w) => [w, wayName(w)] as [string, string]), on: splitWay(model)[1], pick: (id) => onPickModel(r.levels![id], id) };
  }
  const caps = aiStatus !== undefined ? (aiStatus?.caps?.[ai] || {}) : H.caps(ai);
  if (caps.effort === false || (aiStatus !== undefined && ai !== "claude" && caps.effort !== true)) return null;
  if (ai === "gemini" && /orchestrator/i.test(model)) return null;
  const levels = effortLevelsFor(ai, model, aiStatus);
  return { levels, on: clampEffort(effort, levels), pick: onPickEffort };
}
export const effortChoice = (ai: string, model: string, effort: string) =>
  effortChoiceFor(ai, model, effort, undefined, (id, way) => chooseModel(ai, id, way), (id) => pickEffort(ai, id));

export function modelParts(ai: string, name: string, aiStatus?: any): [string, string] {
  const caps = aiStatus !== undefined ? (aiStatus?.caps?.[ai] || {}) : H.caps(ai);
  const at = (caps.grouped_models ?? ai === "opencode") ? name.indexOf(" · ") : -1;
  return at < 0 ? ["", name] : [name.slice(0, at), name.slice(at + 3)];
}

// Preview only in the picker. Keep the chat on its confirmed provider.
const switches = new Map<string, { target: string }>();
export function pickerChat(p: any) {
  const pending = p && switches.get(p.id);
  return pending ? { ...p, ai: pending.target } : p;
}

export async function switchAi(id: string, focusModel: () => void, selectingModel = false) {
  const p = cur();
  if (!p) { H.setDraftAi(id); poke(); H.paintNeeds(); return; }
  const pending = switches.get(p.id);
  if (pending) { pending.target = id; poke(); return; }
  if (H.chatAi(p) === id) return;
  const refuse = (why: string) => { if (cur() === p) { closePops(); focusModel(); note(why); } };
  if (p.busy) { refuse("Wait until it finishes, or stop it, then switch."); return; }
  const state = { target: id };
  switches.set(p.id, state);
  poke();
  try {
    while (state.target !== H.chatAi(p)) {
      const choice = state.target;
      const r = await api("/api/ai", { agent: p.id, choice }).catch(() => ({ ok: false, error: "Could not reach the app." }));
      if (r.ok) p.ai = choice;
      else if (choice === state.target) { refuse(r.error || "Could not switch."); return; }
    }
  } finally {
    switches.delete(p.id);
    poke(); H.paintNeeds();
  }
  if (!selectingModel || state.target !== id) tellPick(p);
}

export const text = () => C.box?.value || "";

let typedWas = "";
export function fit() { const b = C.box; if (b) { b.style.height = "auto"; b.style.height = Math.min(b.scrollHeight, 168) + "px"; } typedWas = ""; keepSoon(); poke(); }
export function typed(slashOn: boolean) {
  const b = C.box;
  if (!b) return;
  keepSoon();
  const before = b.style.height;
  b.style.height = "auto";
  const h = Math.min(b.scrollHeight, 168) + "px";
  b.style.height = h;
  const v = b.value, at = slashOn ? mentionAt() : null;
  const key = `${h}|${v.trim() ? 1 : 0}|${slashOn && SLASH.test(v) ? v.toLowerCase() : ""}|${at ? `${at.from}:${at.q}` : ""}`;
  if (key !== typedWas || before !== h) { typedWas = key; poke(); }
}

export const SLASH = /^\/[\w:.-]*$/i;
export function mentionAt(): { from: number; q: string } | null {
  const b = C.box;
  if (!b || b.selectionStart !== b.selectionEnd) return null;
  const m = /(^|\s)@([^\s@"]*)$/.exec(b.value.slice(0, b.selectionStart));
  return m ? { from: m.index + m[1].length, q: m[2] } : null;
}

export function fuzzy(q: string, s: string): number {
  q = q.toLowerCase(); const t = s.toLowerCase();
  if (!q) return 0;
  let score = 0, at = 0, prev = -2;
  for (const ch of q) {
    const i = t.indexOf(ch, at);
    if (i < 0) return -1;
    score += 1 + (i === prev + 1 ? 3 : 0) + (i === 0 || /[\/\s_.:-]/.test(t[i - 1]) ? 2 : 0);
    prev = i; at = i + 1;
  }
  const base = t.slice(t.lastIndexOf("/") + 1);
  return score + (base.startsWith(q) ? 12 : base.includes(q) ? 8 : t.includes(q) ? 5 : 0) - t.length * 0.02;
}

export function putMention(from: number, path: string) {
  const b = C.box;
  if (!b) return;
  const ins = "@" + (/[\s"]/.test(path) ? `"${path.replace(/"/g, "")}"` : path) + " ";
  b.value = b.value.slice(0, from) + ins + b.value.slice(b.selectionStart);
  fit(); b.focus(); b.setSelectionRange(from + ins.length, from + ins.length);
}

/** A chat picked from the "@" list: its link, in the form replies use for chat chips. */
export function putChatLink(from: number, id: string, name: string) {
  const b = C.box;
  if (!b) return;
  const ins = `[${name.replace(/[\[\]\\]/g, " ").replace(/\s+/g, " ").trim() || "Chat"}](fridae://chat/${id}) `;
  b.value = b.value.slice(0, from) + ins + b.value.slice(b.selectionStart);
  fit(); b.focus(); b.setSelectionRange(from + ins.length, from + ins.length);
}

const kept: Record<string, { at: number; v: any; asking: boolean }> = {};
function keptAnswer(key: string, url: string, fresh: (v: any) => number) {
  const k = kept[key];
  if (!k || (!k.asking && Date.now() - k.at > fresh(k.v))) {
    kept[key] = { at: k?.at || 0, v: k?.v || null, asking: true };
    api(url).then((r) => { kept[key] = { at: Date.now(), v: r, asking: false }; poke(); }, () => { kept[key] = { at: Date.now(), v: k?.v || null, asking: false }; });
  }
  return kept[key].v;
}

export type Skill = { id: string; description: string; applies?: string; native?: boolean };
export function skillsFor(project: string): Skill[] {
  const r = keptAnswer("s|" + project, "/api/skill-list?path=" + encodeURIComponent(project), (v) => (v?.skills?.length ? 60_000 : 3_000));
  return Array.isArray(r?.skills) ? r.skills : [];
}
export function mentionsFor(project: string): { files: string[]; notes: { title: string; path: string; category?: string }[] } {
  const r = keptAnswer("m|" + project, "/api/mentions?path=" + encodeURIComponent(project), () => 20_000);
  return { files: r?.files || [], notes: r?.notes || [] };
}
export const projectOf = (p: any) => (p ? p.project?.path || "" : typeof H.curProj === "string" ? H.curProj : "");

export function setText(v: string, caretAtEnd?: boolean) {
  const b = C.box;
  if (!b) return;
  b.value = v; fit();
  if (caretAtEnd) { b.focus(); b.setSelectionRange(v.length, v.length); }
}
export const focusBox = () => C.box?.focus();

export const sendOpts = (p: any, overrides?: Record<string, unknown>) => {
  const agent = C.agent && p?.id === C.agent.chatId ? C.agent : null;
  const model = (agent ? agent.model : modelOf(p)) || null, effort = agent ? agent.effort : effortOf(p);
  if (!agent) holdChatPick(p, model, effort);
  /* a Shorts project's chat also says which voice and style guide its shorts use */
  const shorts = shortsSendOpts(projectOf(p));
  return { selftest: C.selfTest, gemini: C.geminiMode, autopilot: C.autoPilot, overnight: C.overNight, full: C.fullAuto, model, effort, ...shorts, ...overrides };
};

export function kickoffChat(p: any, kind: string) {
  if (!p) return;
  const said = kind === "new" ? "This is a new game. Interview me about the idea before building anything." : "This is a game I am already working on. Read through it and get up to speed.";
  api("/api/send", { agent: p.id, text: said, kickoff: kind, model: modelOf(p) || null, effort: effortOf(p), selftest: false, gemini: false, attachments: [], client_request_id: reqId() });
}
export function sendApp(p: any, said: string) {
  api("/api/send", { agent: p.id, text: said, app: true, ...sendOpts(p), attachments: [], client_request_id: reqId() });
}

function offline() {
  const m = boxMachine(), t = troubleOf(m);
  if (t) {
    if (C.agent) { note(troubleSaid(m)); return true; }
    const x = store.get().machines.find((y) => y.id === m);
    if (x && (t === "unpaired" || t === "changed")) sayChip(troubleSaid(m), { label: "Pair again", run: () => openPair(x) });
    else sayChip(troubleSaid(m));
    return true;
  }
  const dt = !cur() ? draftTargetFor() : null;
  if (dt && dt.from && troubleOf(dt.from)) {
    sayChip(`${nameOf(dt.from)} isn't reachable right now, so ${dt.projectName}'s files can't be copied to ${nameOf(dt.to)}.`);
    return true;
  }
  return false;
}

export function send(overrideSteer?: boolean) {
  if (switches.has(cur()?.id)) { note("Still switching providers. Try sending again in a moment."); return; }
  if (!C.box || (C.agent && !cur())) return;
  if (C.agent?.saving) { note("Wait for the agent settings to finish saving."); return; }
  if (!C.agent && isDraftCopying()) return;
  if (C.pending.some(a => (a.target || "") !== boxMachine())) {
    note("These files belong to another computer. Remove them or switch back before sending.");
    return;
  }
  const p = cur(), saidPre = text().trim();
  if (p && saidPre.toLowerCase() === "/cron") { C.box!.value = ""; fit(); closePops(); openRoutines(); return; }
  if (/^\/skills$/i.test(saidPre)) { C.box!.value = ""; fit(); openSetup("skills"); return; }
  if (offline()) return;
  if (!p) { void sendFromDraft(); return; }
  if (H.isHelper(p)) return;
  if (!p.started && multiTargets().length >= 2 && canMultiModel(p)) { void sendMultiFromDraft(p); return; }
  const said = text().trim();
  if (p.btw?.open) {
    if (!said) return;
    const ok = submitBtwFromComposer(p, said, (q) => { if (cur() === p && !text().trim() && C.box) { C.box.value = q; fit(); } });
    if (ok) { C.box!.value = ""; fit(); onComposerSentOrCleared(); }
    return;
  }
  const btw = /^\/btw(?:\s+([\s\S]*))?$/i.exec(said), learn = /^\/learn(?:\s+([\s\S]*))?$/i.exec(said);
  if (btw) { askBtw(p, (btw[1] || "").trim(), (q) => { if (cur() === p && !text().trim() && C.box) { C.box.value = "/btw " + q; fit(); } }); C.box!.value = ""; fit(); return; }
  if (C.pending.some(a => !a.name && !a.failed)) return;
  if (learn && !C.pending.some((a) => a.name)) { learnNow(p, (learn[1] || "").trim()); return; }
  const hasQuotes = quotesOf().length > 0;
  if (p.busy && !said && !hasQuotes && !C.pending.some((a) => a.name)) { stopTurn(p); return; }
  const ready = C.pending.filter((a) => a.name);
  if (!said && !ready.length && !hasQuotes) return;
  if (said === "/compact" && !ready.length) { compactNow(p).then((ok) => { if (ok && cur() === p && text().trim() === "/compact") { C.box!.value = ""; fit(); } }); return; }
  const steer = !p.busy ? undefined : overrideSteer !== undefined ? overrideSteer : C.followUp === "steer" ? true : undefined;
  const first = idleDue(p) && !keeps(p);
  C.box!.value = ""; C.pending = []; fit(); setKeep(p, false);
  onComposerSentOrCleared();
  const quotes = clearQuotes();
  plainSend(p, formatQuotesForMessage(quotes, said), ready, first, steer, said, quotes);
}

async function sendFromDraft() {
  if (H.curProj === null || !H.draftOn) return;
  const raw = text().trim(), draftQuotes = quotesOf();
  if ((!raw && !draftQuotes.length && !C.pending.some((a) => a.name)) || C.pending.some((a) => !a.name && !a.failed)) return;
  if (raw === "/compact") { note("Start a conversation before compacting this chat."); return; }
  if (/^\/btw(\s|$)/i.test(raw)) { note("Start a conversation first: a side question is about what a chat is doing."); return; }
  if (/^\/learn$/i.test(raw)) { note("Start a conversation first: /learn reviews what a chat taught fridae."); return; }
  if (multiTargets().length >= 2 && canMultiModel(undefined)) { await sendMultiFromDraft(); return; }
  const acct = C.draftAccount?.ai === H.chatAi(null) ? C.draftAccount : null; C.draftAccount = null;
  const id = await H.ensureChat(H.curProj, false, acct?.name);
  if (!id) return;
  const pane = H.agents.get(id);
  if (!C.agent && H.current === id && pane) send();
}

async function sendMultiFromDraft(p?: any) {
  if (H.curProj === null || !C.box) return;
  const targets = multiTargets();
  if (targets.length < 2 || !canMultiModel(p)) return;
  const raw = text().trim();
  const quotes = quotesOf();
  const ready = C.pending.filter((a) => a.name);
  if ((!raw && !quotes.length && !ready.length) || C.pending.some((a) => !a.name && !a.failed)) return;
  const finalText = quotes.length ? formatQuotesForMessage(quotes, raw) : raw;
  const machine = boxMachine(), from = draftKey();
  const r = await api(at(machine, "/api/multi-send"), {
    project: bare(String(H.curProj)), method:workspaceFor(String(H.curProj)),
    text: finalText,
    attachments: ready.map((a) => a.name),
    targets: targets.map((t) => ({ ai: t.ai, model: t.model, effort: t.effort || "", account: t.account || "", label: t.label })),
    self_test: C.selfTest,
    gemini_mode: C.geminiMode,
    client_request_id: reqId(),
  }).catch(() => null);
  if (r?.ok && r.chats?.length) {
    drafts.clear(from); clearQuotes(from); fit();
    for (const a of ready) { if (a.blobUrl && a.preview) { try { URL.revokeObjectURL(a.preview); } catch {} a.blobUrl = false; } }
    clearMultiTargets(); setCompareMode(false);
    onComposerSentOrCleared();
    void H.refresh?.();
    const firstId = r.chats[0]?.id ? (machine ? `${machine}~${r.chats[0].id}` : r.chats[0].id) : "";
    if (firstId) H.openChatById?.(firstId);
    H.sayTop?.(`Started ${r.chats.length} chats in separate worktrees.`);
  } else {
    note(r?.error || "Could not start multi-model run.");
  }
}

function learnNow(p: any, source: string) {
  const said = text(); C.box!.value = ""; fit();
  const back = (why: string) => { if (cur() === p && !text().trim() && C.box) { C.box.value = said; fit(); } note(why); };
  api("/api/learning/run", { chat: p.id, source, ...(source ? { studio: false, ...sendOpts(p), attachments: [] } : {}) }).then(
    (r) => { if (!r?.ok) back(r?.error || "fridae could not start the review."); else if (!source && !r.now) note(r.running ? "fridae is reviewing this chat already." : "fridae will review this chat when this turn ends."); },
    () => back("Could not reach the app."),
  );
}

function plainSend(p: any, said: string, ready: Att[], compactFirst?: boolean, steer?: boolean, restoreText = said, quotes: ReplyQuote[] = []) {
  const hadOpt = !compactFirst && typeof steer !== "boolean" ? optimisticUser(p.id, said) : false;
  if (!hadOpt) toLatest(tlOf(p));
  const revert = () => { if (hadOpt) rollbackOptimistic(p.id); unsent(p, restoreText, ready, quotes); };
  api("/api/send", {
    agent: p.id, text: said, ...sendOpts(p), attachments: ready.map((a) => a.name), client_request_id: reqId(),
    ...(compactFirst ? { compact_first: true } : {}), ...(typeof steer === "boolean" ? { steer } : {}),
  }).then((r) => {
    if (!r?.ok) revert();
    else ready.forEach((a) => { if (a.blobUrl && a.preview) { try { URL.revokeObjectURL(a.preview); } catch {} a.blobUrl = false; } });
  }, revert);
}

function unsent(p: any, said: string, ready: Att[], quotes: ReplyQuote[] = []) {
  const files = ready.length ? ` (${ready.length} ${ready.length > 1 ? "files" : "file"} not sent)` : "";
  const what = said || (quotes.length ? "the quoted passage" : "");
  if (cur() !== p) {
    if (quotes.length) restoreQuotes(quotes, p.id);
    note(`Your message to ${p.name || "that chat"} did not go through: ${what}${files}`);
    return;
  }
  if (quotes.length) restoreQuotes(quotes);
  C.pending = !C.pending.length ? ready : ready.length ? ready.concat(C.pending) : C.pending;
  if (!text().trim() && C.box) {
    if (said) C.box.value = said;
    fit();
    note(quotes.length && !said ? "Your message did not go through. The quoted passage is back in the box." : "Your message did not go through. The words are back in the box.");
  } else { fit(); note("Your message did not go through, and you have typed something new, so it is not in the box. It said: " + what); }
}


const waitingAsk = () => { const p = cur(); return p?.asks ? Object.keys(p.asks).find((k) => p.asks[k]?.k === "tex") || null : null; };
const sendTextureBlob = (ask: string, blob: Blob, to = boxMachine()) => { const r = new FileReader(); r.onload = () => api(at(to, "/api/texture"), { id: ask, action: "image", data: r.result }); r.readAsDataURL(blob); };

function releaseAtt(a: Att, abortRemote = true) {
  a.abort?.abort();
  if (abortRemote && a.uploadId) {
    const id = a.uploadId;
    a.uploadId = undefined;
    void api(at(a.target || "", "/api/attach/abort"), { id }).catch(() => {});
  }
  if (a.blobUrl && a.preview) {
    try { URL.revokeObjectURL(a.preview); } catch {}
    a.blobUrl = false;
  }
}

export function removeAtt(a: Att) { releaseAtt(a, true); C.pending = C.pending.filter((b) => b !== a); poke(); }
export function addFile(file: File | null): boolean {
  if (!file || !C.box) return false;
  if (H.view === "chat" && H.isHelper(cur())) { note("An expert's chat is read only. Open the chat that started it to send it a file."); return false; }
  const image = !!file.type?.startsWith("image/"), ask = image ? waitingAsk() : null;
  if (ask) { sendTextureBlob(ask, file); return true; }
  if (C.pending.length >= MAX_ATTACH) { note(`Up to ${MAX_ATTACH} files per message.`); return false; }
  if (file.size === 0) { note(`${file.name || "That file"} is empty.`); return false; }
  if (file.size > MAX_BYTES) { note(`${file.name || "That file"} is over 10 GB.`); return false; }
  const preview = image ? URL.createObjectURL(file) : "";
  const a: Att = { file, target: boxMachine(), image, label: file.name || "pasted image", preview, blobUrl: !!preview, name: null, failed: false, progress: 0 };
  C.pending.push(a); poke();
  void upload(a, file);
  return true;
}

// A draft can move while a chunked upload is still running. Abort the old target
// and restart on the new destination so stale completions cannot win.
export function moveAttachments(target: string) {
  C.pending = C.pending.map((a) => {
    if (!a.file) return a;
    a.abort?.abort();
    if (a.uploadId) { const oldId = a.uploadId; a.uploadId = undefined; void api(at(a.target || "", "/api/attach/abort"), { id: oldId }).catch(() => {}); }
    const next: Att = { ...a, target, name: null, progress: 0, abort: undefined, uploadId: undefined };
    void upload(next, a.file);
    return next;
  });
}

async function makeVisionPreview(file: File): Promise<string | undefined> {
  if (!file.type?.startsWith("image/") || file.size <= VISION_PREVIEW_THRESHOLD) return undefined;
  try {
    const bmp = typeof createImageBitmap === "function" ? await createImageBitmap(file) : null;
    if (!bmp) return undefined;
    try {
      const max = Math.max(bmp.width, bmp.height);
      const scale = max > VISION_MAX_DIM ? VISION_MAX_DIM / max : 1;
      const w = Math.max(1, Math.round(bmp.width * scale)), h = Math.max(1, Math.round(bmp.height * scale));
      const cv = document.createElement("canvas");
      cv.width = w; cv.height = h;
      const ctx = cv.getContext("2d");
      if (!ctx) return undefined;
      ctx.drawImage(bmp, 0, 0, w, h);
      const jpg = cv.toDataURL("image/jpeg", 0.88);
      return jpg && jpg.length < 10_000_000 ? jpg : cv.toDataURL("image/jpeg", 0.72);
    } finally {
      bmp.close();
    }
  } catch {
    return undefined;
  }
}

async function uploadLegacyJson(a: Att, file: File): Promise<any> {
  return await new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => api(at(a.target || "", "/api/attach"), { data: reader.result, filename: file.name || "" }).then(resolve, reject);
    reader.onerror = () => reject(new Error("read failed"));
    reader.readAsDataURL(file);
  });
}

async function upload(a: Att, file: File) {
  // An upload remains owned by its original draft while another dock is in front.
  const owner = drafts.current;
  const ac = new AbortController();
  a.abort = ac;
  const target = a.target || "";
  const fail = (msg?: string) => {
    if (!owner.pending.includes(a)) return;
    releaseAtt(a, true);
    a.failed = true;
    owner.pending = owner.pending.filter((b) => b !== a);
    note(msg || `Could not attach ${a.label}.`);
    poke();
  };
  try {
    // Generate a crisp <=2048px vision preview in parallel for huge images (>4 MB)
    // while streaming the untouched full-resolution file to disk in 8 MB chunks.
    const previewTask = makeVisionPreview(file);
    const started = await api(at(target, "/api/attach/start"), { filename: file.name || "", size: file.size }).catch(() => null);
    if (!owner.pending.includes(a) || ac.signal.aborted) return;

    let res: any = null;
    if (started?.ok && started.id) {
      const id = String(started.id), chunkBytes = Math.max(256 * 1024, Number(started.chunk_bytes) || CHUNK_FALLBACK_BYTES);
      a.uploadId = id;
      let lastPct = -1;
      for (let offset = 0; offset < file.size; offset += chunkBytes) {
        if (!owner.pending.includes(a) || ac.signal.aborted) { releaseAtt(a, true); return; }
        const slice = file.slice(offset, Math.min(file.size, offset + chunkBytes));
        const cr = await apiRaw(
          at(target, `/api/attach/chunk?id=${encodeURIComponent(id)}&offset=${offset}`),
          slice,
          {
            signal: ac.signal,
            onProgress: (loaded) => {
              const pct = Math.min(99, Math.round(((offset + loaded) / file.size) * 100));
              if (pct !== lastPct) { lastPct = pct; a.progress = pct; poke(); }
            },
          },
        );
        if (!cr?.ok) { fail(cr?.error || `Could not upload ${a.label}.`); return; }
      }
      if (!owner.pending.includes(a) || ac.signal.aborted) { releaseAtt(a, true); return; }
      const preview = await previewTask;
      res = await api(at(target, "/api/attach/finish"), preview ? { id, preview } : { id });
      a.uploadId = undefined;
    } else if (file.size <= 30_000_000) {
      // Backwards-compatible fallback when talking to an older paired machine.
      res = await uploadLegacyJson(a, file);
    } else {
      fail(started?.error || `Could not upload ${a.label}: target machine needs an update for >30 MB files.`);
      return;
    }

    if (!owner.pending.includes(a) || ac.signal.aborted) return;
    if (res?.ok && res.name) {
      a.name = res.name;
      a.image = res.kind === "image";
      a.progress = 100;
      a.abort = undefined;
      poke();
    } else {
      fail(res?.error || `Could not attach ${a.label}.`);
    }
  } catch (err: any) {
    if (err?.name === "AbortError" || ac.signal.aborted) return;
    fail(`Could not attach ${a.label}.`);
  }
}

export function addClips(paths: string[]) {
  const b = C.box;
  if (!b || !paths.length) return;
  if (boxMachine()) { note(`Video clips can only be added to chats on this ${HERE}.`); return; }
  b.value = b.value.replace(/\s+$/, "") + (b.value.trim() ? "\n" : "") + paths.map((p) => `[clip: ${p}]`).join("\n") + "\n";
  fit(); b.focus();
}

export async function attachedHere(e: any) {
  if (!e.ok) { note(e.error || `Could not attach ${e.label || "that file"}.`); return; }
  const target = boxMachine(), to = draftKey();
  if (!C.box) return;
  if (target) {
    try {
      const response = await fetch(`/att/${encodeURIComponent(e.name)}?t=${TOKEN}`);
      if (!response.ok) throw Error();
      const blob = await response.blob();
      if (target !== boxMachine() || !C.box || to !== draftKey()) return note("Chat changed. Drop the file again.");
      addFile(new File([blob], e.label, { type: blob.type }));
    } catch { note("Could not transfer that file."); }
    return;
  }
  const url = `/att/${encodeURIComponent(e.name)}?t=${TOKEN}`, ask = e.kind === "image" ? waitingAsk() : null;
  if (ask) { sendTextureBlob(ask, await (await fetch(url)).blob()); return; }
  if (C.pending.length >= MAX_ATTACH) { note(`Up to ${MAX_ATTACH} files per message.`); return; }
  C.pending.push({ image: e.kind === "image", label: e.label, preview: e.kind === "image" ? url : "", name: e.name, failed: false });
  poke();
}

export async function copyText(said: string) {
  try { await navigator.clipboard.writeText(said); return true; } catch {}
  try { return (await api("/api/copy", { text: said })).ok; } catch { return false; }
}
