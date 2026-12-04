/* What the message box knows and does: the AI's model and effort, how it works (Full auto or
   Studio and the two extras), the files waiting to go with the next message, and sending. */
import { api, reqId, TOKEN } from "../api";
import { store, type FollowUp } from "../store";
import { H } from "./host";
import { poke } from "./chatStore";
import { HERE, at, troubleOf, troubleSaid } from "../remote/route";
import { openPair } from "../remote/Pair";
import { dropChipNote, sayChip } from "../remote/notice";
import { boxMachine } from "../remote/remote";
import { compactNow, idleDue, keeps, setKeep } from "./compact";
import { askBtw } from "./Btw";
import { openRoutines } from "../windows";

/* Claude's models by name alone: people know them */
export const MODELS: [string, string, string][] = [["fable", "Fable", ""], ["opus", "Opus", ""], ["sonnet", "Sonnet", ""], ["haiku", "Haiku", ""]];
export const EFFORTS: [string, string][] = [["low", "Low"], ["medium", "Medium"], ["high", "High"], ["xhigh", "Extra"], ["max", "Max"]];
export const EFFORT_NAMES: Record<string, string> = { low: "low effort", medium: "medium effort", high: "high effort", xhigh: "extra-high effort", max: "max effort" };
// Project chats stay simple and back-and-forth in Full auto; swarms and orchestration are triggered anytime in plain English or via /swarm.
/* [id, name, the one line its row in the menu says, the whole of it (the row's tooltip)] */
export const RUN_MODES: [string, string, string, string][] = [
  ["full", "Full auto", "Never asks, and keeps going until done.", "Never asks permission: every tool and command just runs, and it keeps going until the job is done. It still won't spend money, publish or delete your work unless you ask."],
];
export type Att = { image: boolean; label: string; preview: string; name: string | null; failed: boolean };
const get = (k: string) => { try { return localStorage.getItem(k); } catch (e) { return null; } };
const keep = (k: string, v: string) => { try { localStorage.setItem(k, v); } catch (e) {} };
const json = (k: string) => { try { return JSON.parse(localStorage.getItem(k) || "{}"); } catch (e) { return {}; } };

export const C = {
  runMode: get("runmode") || "full",
  autoPilot: false, overNight: false, fullAuto: false,
  selfTest: get("selftest") === "1", geminiMode: get("gemini") === "1",
  chosenModel: json("models") as Record<string, string>, chosenEffort: json("efforts") as Record<string, string>,
  pending: [] as Att[],
  pop: "",               /* the menu of the message box that is open: "add", "model", "account", "mode" or none */
  draftAccount: null as { ai: string; name: string } | null,   /* the account picked on the empty page (AccountChip) */
  startingRun: "",       /* the chat a studio run is being started from, until its first event or an error */
  followUp: (get("followup") === "steer" ? "steer" : "queue") as FollowUp,
  box: null as HTMLTextAreaElement | null,
};
/* migrate any saved legacy Studio/Ask me/Overnight choice to Full auto */
if (!RUN_MODES.some((m) => m[0] === C.runMode)) { C.runMode = "full"; keep("runmode", "full"); }
/* Studio sends its own way (see studioSend); other messages go in full auto */
export function applyMode() { C.fullAuto = true; C.overNight = false; C.autoPilot = false; }
applyMode();
export function setRunMode(id: string) { C.runMode = id; applyMode(); keep("runmode", id); }
export function setSelfTest(v: boolean) { C.selfTest = v; keep("selftest", v ? "1" : "0"); poke(); }
export function setGeminiMode(v: boolean) { C.geminiMode = !!v; keep("gemini", C.geminiMode ? "1" : "0"); poke(); }
export function setFollowUp(mode: FollowUp) { C.followUp = mode; keep("followup", mode); store.set({ followUp: mode }); poke(); }
export async function steerOldestQueued(p: any): Promise<boolean> {
  if (!p || !p.q || !Array.isArray(p.q.items) || !p.q.items.length || p.q.paused) return false;
  try {
    const r = await api("/api/send-now", { agent: p.id, qid: p.q.items[0].qid });
    if (r && !r.ok) note("Could not steer that queued message.");
    return !!(r && r.ok);
  } catch (e) { note("Could not reach the app."); return false; }
}
export async function editNewestQueued(p: any): Promise<boolean> {
  if (!p || !p.q || !Array.isArray(p.q.items) || !p.q.items.length || !C.box) return false;
  const last = p.q.items[p.q.items.length - 1];
  try {
    const r = await api("/api/unqueue", { agent: p.id, qid: last.qid });
    if (r && r.ok) {
      const curText = text().trim();
      setText(curText ? last.text + "\n\n" + curText : last.text, true);
      return true;
    }
    return false;
  } catch (e) { return false; }
}
export const MAX_ATTACH = 10, MAX_BYTES = 30 * 1024 * 1024;
const cur = () => H.agents.get(H.current);
export const note = (text: string) => H.say(text);

/* ---------- the three menus in the message box: one open at a time ---------- */
/* (the computer chip's note lives in its menu, remote/notice.ts: it goes when that menu does) */
export function closePops(but?: string) { if (C.pop && C.pop !== but) { C.pop = ""; dropChipNote(); poke(); } }
export function togglePop(name: string) { C.pop = C.pop === name ? "" : name; if (C.pop !== "machine") dropChipNote(); poke(); return C.pop === name; }

/* ---------- the AI's model and effort ---------- */
/* Each AI has its own models: Claude's are fixed, Gemini's, ChatGPT's, Cursor's and OpenCode's are whatever their tools list on this computer. */
export function modelsFor(ai: string): [string, string, string][] {
  if (ai === "claude") return MODELS;
  const listed: [string, string][] = placeModels(ai) || (((H.status.ai || {}).models || {})[ai]) || [];
  if (ai === "opencode") return openCodeModels(listed);
  return listed.map(([id, name]) => [id, name.replace(/^Gemini /, ""), id]);
}
/* A Gemini chat's menu is its own account's (Google offers an account whose allowance is used up Gemini 4 Hydrogen
   alone): the account the open chat runs on, or the one picked for the next new chat. Nothing known: the app's list,
   which is the account a new chat starts on. */
function placeModels(ai: string): [string, string][] | null {
  const by = (((H.status.ai || {}).models_by_place || {})[ai]) as Record<string, [string, string][]> | undefined;
  if (!by) return null;
  const p = cur();
  let n: number = p && H.chatAi(p) === ai ? (p.accountPick || p.account || 0) : 0;
  if (!n && !p && C.draftAccount && C.draftAccount.ai === ai) {
    const accts: any[] = ((((H.status.ai || {}).accounts || {})[ai]) || {}).accounts || [];
    n = C.draftAccount.name ? (accts.find((a) => a.name === C.draftAccount!.name) || {}).n || 0 : 1;
  }
  const list = n ? by[String(n)] : null;
  return list && list.length ? list : null;
}
/* OpenCode's models: with an OpenCode Go plan only the plan's (OpenCode Zen's others are billed per use, or not open to
   this account), and the one in use whatever it is. Each under who makes it ("GLM · GLM 5.3 Flash"), in OpenCode's
   order, which is the alphabet's. Without the plan, all it lists, as it names them. */
const MAKERS: Record<string, string> = { claude: "Claude", deepseek: "DeepSeek", gemini: "Gemini", glm: "GLM", gpt: "GPT", grok: "Grok", hy4: "Hunyuan", kimi: "Kimi", minimax: "MiniMax", qwen: "Qwen", qwen3: "Qwen", qwen4: "Qwen", mimo: "MiMo", nemotron: "Nemotron" };
const UPPER = /^(glm|gpt|hy\d.*|[kmv]\d.*|vl)$/i;
export function prettyModel(m: string): string {
  const free = /-free$/.test(m), parts = m.replace(/-free$/, "").split("-"), out: string[] = [];
  for (const w of parts) {
    /* "5-5" is version 5.5 */
    if (/^\d+$/.test(w) && out.length && /^\d+(\.\d+)?$/.test(out[out.length - 1])) out[out.length - 1] += "." + w;
    else out.push(UPPER.test(w) ? w.toUpperCase() : w === "deepseek" ? "DeepSeek" : w === "minimax" ? "MiniMax" : w.charAt(0).toUpperCase() + w.slice(1));
  }
  return out.join(" ") + (free ? " (free)" : "");
}
function openCodeModels(listed: [string, string][]): [string, string, string][] {
  const go = listed.some(([id]) => id.startsWith("opencode-go/")), using = ((H.status.ai || {}).default_models || {}).opencode;
  if (!go) return listed.map(([id, name]) => [id, name, id]);
  return listed
    .filter(([id]) => !go || id.startsWith("opencode-go/") || id === using)
    .map(([id, name]) => {
      const m = id.slice(id.indexOf("/") + 1), first = m.split("-")[0].replace(/[\d.]+$/, ""), maker = MAKERS[m.split("-")[0]] || MAKERS[first];
      /* a model on another provider than the plan keeps its provider's name, so it is not mistaken for the plan's */
      return [id, !id.startsWith("opencode-go/") ? name : (maker || "Other") + " · " + prettyModel(m), id] as [string, string, string];
    })
    /* each maker's together (a heading comes once), by name; "Other" and another provider's model last */
    .map((r, i) => ({ r, i, rank: !r[0].startsWith("opencode-go/") ? 2 : r[1].startsWith("Other · ") ? 1 : 0, k: r[1].split(" · ")[0] }))
    .sort((a, b) => a.rank - b.rank || a.k.localeCompare(b.k) || a.i - b.i)
    .map((x) => x.r);
}
/* The model the next message asks for: the one picked for this AI, else the AI's set default (Opus, Gemini 4 Carbon,
   the newest GPT Astra, Cursor's Auto). There is no "whatever the program is set to". */
export function modelOf(p: any): string {
  /* OpenCode's pick is kept by the app (status.ai.default_models.opencode is that pick, or the app's choice while
     there is none: a model of your plan, else a free one), so experts follow it too. With no such model the app
     names none and OpenCode chooses: never the first one listed, which may be billed per use */
  const ai = H.chatAi(p), list = modelsFor(ai), pick = ai === "opencode" ? "" : C.chosenModel[ai];
  if (list.some((m) => m[0] === pick)) return pick;
  const dflt = ai === "claude" ? "opus" : (((H.status.ai || {}).default_models || {})[ai]) || "";
  if (ai === "opencode") return list.some((m) => m[0] === dflt) ? dflt : "";
  return list.some((m) => m[0] === dflt) ? dflt : list.length ? list[0][0] : "";
}
export function effortOf(p: any): string { return C.chosenEffort[H.chatAi(p)] || "high"; }
export function pickModel(ai: string, id: string) { C.chosenModel[ai] = id; keep("models", JSON.stringify(C.chosenModel)); poke(); }
export function pickEffort(ai: string, id: string) { C.chosenEffort[ai] = id; keep("efforts", JSON.stringify(C.chosenEffort)); poke(); }
/* The model picked for OpenCode goes to the app's settings: shown at once, then confirmed by the next status. */
export async function pickOpenCodeModel(id: string) {
  const st = H.status;
  if (st.ai && st.ai.default_models) st.ai.default_models.opencode = id;
  poke();
  let r = null; try { r = await api("/api/opencode", { action: "model", model: id }); } catch (e) {}
  if (!r || !r.ok) note((r && r.error) || "Could not save that pick. Try again.");
  H.refresh();
}
/* A pick this window kept for OpenCode before the app did is handed to the app, and dropped here only when the app
   has taken it, has one already, or no longer lists it. */
let ocPickMoving = false;
export async function moveOpenCodePick() {
  const old = C.chosenModel.opencode, oc = (H.status.ai || {}).opencode, list = modelsFor("opencode");
  if (ocPickMoving || !old || !oc || !list.length) return;
  ocPickMoving = true;
  let settled = !!oc.pick || !list.some((m) => m[0] === old), sent = false;
  if (!settled) { try { const r = await api("/api/opencode", { action: "model", model: old }); settled = !!(r && r.ok); sent = settled; } catch (e) {} }
  if (settled) { delete C.chosenModel.opencode; keep("models", JSON.stringify(C.chosenModel)); }
  ocPickMoving = false;
  if (sent) H.refresh();
}
/* the app is told the chat in front's model and effort when either is picked or its AI is switched, so the app's own
   messages to it (a run's wakes, board news) and its waiting messages use them at once (/api/chat-model) */
export function tellPick(p?: any) { p = p || cur(); if (!p || !p.started) return; api("/api/chat-model", { agent: p.id, model: modelOf(p) || null, effort: effortOf(p) }).catch(() => {}); }
/* A model offered as several, each its id plus how it works (Antigravity's "gemini-4-neon-high"; Cursor's
   "gpt-5.3-codex-low-fast", "claude-opus-5-5-thinking", "composer-2.5" beside "composer-2.5-fast"), is one family: the
   picker lists it once ("4 Neon", "Codex 5.3") and its ways go under Effort, as Claude's efforts do ("High",
   "Low Fast", "Thinking"). Picking one picks that model. Only a name with a twin is a family (OpenCode's "qwen4-max"
   alone is a model called that), save Gemini's, which always name their level. */
const LEVELS = ["low", "medium", "high", "xhigh", "max"];
const WAY_WORDS = /(?:\s*\(?\b(?:low|medium|high|x-?high|extra(?:[- ]high)?|max|thinking|fast)\b\)?)+$/i;
/* how a model works, from its id: [the model it is a way of, the way ("high-fast", "thinking", "" for the plain one)] */
export function splitWay(id: string): [string, string] {
  const parts = (id || "").split("-");
  let lv = "", think = false, fast = false;
  while (parts.length > 1) {
    const w = parts[parts.length - 1];
    if (w === "fast" && !fast) fast = true; else if (w === "thinking" && !think) think = true; else if (LEVELS.includes(w) && !lv) lv = w; else break;
    parts.pop();
  }
  return [parts.join("-"), [lv, think ? "thinking" : "", fast ? "fast" : ""].filter(Boolean).join("-")];
}
export const levelOf = (model: string) => splitWay(model)[1];
/* a way as its row says it: "High", "Low Fast", "Thinking", "Standard" */
export function wayName(way: string): string {
  if (!way) return "Standard";
  return way.split("-").map((w) => (EFFORTS.find((e) => e[0] === w) || [w, w.charAt(0).toUpperCase() + w.slice(1)])[1]).join(" ");
}
/* the order of a family's ways: by effort (the plain one in the middle), thinking after, each before its fast one */
const wayRank = (way: string) => {
  const [lv] = way.split("-").filter((w) => LEVELS.includes(w)), i = lv ? LEVELS.indexOf(lv) : 1.5;
  return i * 4 + (way.includes("thinking") ? 2 : 0) + (way.includes("fast") ? 1 : 0);
};
/* a row of the picker: a model, or a family (`levels`: each way it has, to the model that is it) */
export type ModelRow = { id: string; name: string; note: string; levels: Record<string, string> | null };
export function modelRows(ai: string): ModelRow[] {
  const list = modelsFor(ai), count: Record<string, number> = {};
  for (const [id] of list) { const b = splitWay(id)[0]; count[b] = (count[b] || 0) + 1; }
  const out: ModelRow[] = [], fam: Record<string, ModelRow> = {};
  for (const [id, name, note] of list) {
    const [base, way] = splitWay(id);
    if (count[base] < 2 && !(ai === "gemini" && way)) { out.push({ id, name, note, levels: null }); continue; }
    if (!fam[base]) out.push(fam[base] = { id: base, name: name.replace(WAY_WORDS, "").trim() || name, note: base, levels: {} });
    /* the plain one's name is the family's */
    if (!way) fam[base].name = name;
    fam[base].levels![way] = id;
  }
  return out;
}
/* the row `model` is on */
export function rowOf(ai: string, model: string): ModelRow | undefined {
  return modelRows(ai).find((r) => (r.levels ? Object.values(r.levels).includes(model) : r.id === model));
}
/* picks a model, and with a way that names an effort, that effort (so the button and the next model keep it) */
export function chooseModel(ai: string, id: string, way?: string): Promise<void> | void {
  const lv = (way || "").split("-").find((w) => LEVELS.includes(w));
  if (lv) pickEffort(ai, lv);
  if (ai === "opencode") return pickOpenCodeModel(id);
  pickModel(ai, id);
}
/* a family's row picks its model the way the one in use works (its effort, thinking and speed), else the nearest way it
   has: the same thinking and speed first, then the nearest effort, the higher on a tie */
export function pickRow(ai: string, r: ModelRow, effort: string, model: string): Promise<void> | void {
  if (!r.levels) return chooseModel(ai, r.id);
  const now = splitWay(model)[1], lv = now.split("-").find((w) => LEVELS.includes(w)) || effort;
  const want = LEVELS.indexOf(lv) < 0 ? 2 : LEVELS.indexOf(lv), think = now.includes("thinking"), fast = now.includes("fast");
  const cost = (w: string) => {
    const l = w.split("-").find((x) => LEVELS.includes(x)), i = l ? LEVELS.indexOf(l) : 1.5;
    return (w.includes("thinking") !== think ? 20 : 0) + (w.includes("fast") !== fast ? 10 : 0) + Math.abs(i - want) - i / 100;
  };
  const best = Object.keys(r.levels).sort((a, b) => cost(a) - cost(b))[0];
  return chooseModel(ai, r.levels[best], best);
}
/* the Effort column for this model: the family's own ways, else every effort where the AI takes one, else none (an
   AI whose models carry their own) */
export function effortChoice(ai: string, model: string, effort: string): { levels: [string, string][]; on: string; pick(id: string): Promise<void> | void } | null {
  const r = rowOf(ai, model);
  if (r && r.levels) {
    const ways = Object.keys(r.levels).sort((a, b) => wayRank(a) - wayRank(b));
    return { levels: ways.map((w) => [w, wayName(w)] as [string, string]), on: levelOf(model), pick: (id) => chooseModel(ai, r.levels![id], id) };
  }
  if (H.caps(ai).effort === false) return null;
  /* Gemini's orchestrators think as hard as they choose: no effort is picked for them (antigravity.rs takes_effort) */
  if (ai === "gemini" && /orchestrator/i.test(model)) return null;
  return { levels: EFFORTS, on: effort, pick: (id) => pickEffort(ai, id) };
}
/* OpenCode's models come from several providers ("OpenCode Go · glm-5.3"): [the provider, the model], or ["", name] */
export function modelParts(ai: string, name: string): [string, string] {
  const at = H.caps(ai).grouped_models ? name.indexOf(" · ") : -1;
  return at < 0 ? ["", name] : [name.slice(0, at), name.slice(at + 3)];
}
/* The picker's left side: a chat that has started carries on with the other AI, handed the chat so far. */
export async function switchAi(id: string, focusModel: () => void) {
  const p = cur();
  if (!p) { H.setDraftAi(id); poke(); H.paintNeeds(); return; }
  if (H.chatAi(p) === id) return;
  /* a switch that is refused says why where it can be seen: the picker closes and the keyboard is back on its button */
  const refuse = (why: string) => { closePops(); focusModel(); note(why); };
  if (p.busy) { refuse("Wait until it finishes, or stop it, then switch."); return; }
  let r; try { r = await api("/api/ai", { agent: p.id, choice: id }); } catch (e) { r = { ok: false, error: "Could not reach the app." }; }
  if (!r.ok) { refuse(r.error || "Could not switch."); return; }
  p.ai = id; poke(); H.paintNeeds(); tellPick(p);
}

/* ---------- how it works ---------- */
/* the project the next message belongs to: the chat's own, or on a project's empty page (a chat not made yet) that project */
export function gameInFront() {
  const p = cur();
  if (p) return p.project || null;
  return H.curProj && H.draftOn ? H.frontProj() : null;
}
/* Studio needs a project folder, and helper agents on the chat's AI; "" when it can be used */
export function studioWhy() {
  const g = gameInFront();
  if (!g) return "Needs a project folder: start one first.";
  const r = H.rvAll[g.path];
  return r && r.helpers === false ? "Needs helper agents, and they don't work on this chat's AI." : "";
}
/* what Studio's row says for the chat in front: what its next message will do */
export function studioLine(p: any) {
  const g = gameInFront(); if (!g) return "";
  const r = H.rvAll[g.path], run = r && r.run;
  if (H.runActive(run)) return p && run.lead === p.id ? "This chat leads " + g.name + "'s run. What waits for you is at the end of it." : "Another chat leads " + g.name + "'s run.";
  return C.runMode === "studio" ? "Your next message starts a studio run for " + g.name + "." : "";
}
/* the mode button and its menu: the four ways it works, one line each */
export function modeRows() {
  const p = cur(), ai = H.chatAi(p);
  // a Studio this chat's AI cannot keep to is never left selected (a saved choice, or the chat's AI switched): Full auto
  if (ai && C.runMode === "studio" && !H.modeKept(ai, "studio")) { C.runMode = "full"; applyMode(); }
  const why = studioWhy(), lead = H.leadsRun(p), noGame = !gameInFront();
  /* with no project folder a message goes in Full auto whatever is chosen, so that is what the button says */
  const shown = lead ? "studio" : C.runMode === "studio" && noGame ? "full" : C.runMode;
  const rows = RUN_MODES.map(([id, name, line, whole]) => {
    let title = lead && id !== "studio" ? "This chat leads the studio run, so what you send here goes in Studio mode." : whole, off = "";
    /* a mode that cannot be used says why on its own row */
    if (id === "studio" && why) { off = why; title = "Studio: " + why; }
    if (!H.modeKept(ai, id)) { off = "Not offered: " + H.aiName(ai) + " cannot keep to it here."; title = H.aiName(ai) + " cannot keep to this mode by its own rules here, so it is not offered. Messages here ask before running programs instead."; }
    return { id, name, line: off || (id === "studio" && studioLine(p)) || line, title, off: !!off, on: id === shown };
  });
  return { rows, lead, noGame };
}

/* ---------- the message box's words ---------- */
export const text = () => (C.box ? C.box.value : "");
let typedWas = "";
export function fit() { const b = C.box; if (b) { b.style.height = "auto"; b.style.height = Math.min(b.scrollHeight, 168) + "px"; } typedWas = ""; poke(); }
/* A key typed in the box: it grows or shrinks to its words, and the chat is drawn again only when something it shows
   from them changed (the box's height, whether there is anything to send, a command being typed), not on every key:
   drawing the whole chat again for each letter is what made typing lag in a long chat. */
export function typed(slashOn: boolean) {
  const b = C.box; if (!b) return;
  const before = b.style.height;
  b.style.height = "auto"; const h = Math.min(b.scrollHeight, 168) + "px"; b.style.height = h;
  const v = b.value, at = slashOn ? mentionAt() : null;
  const key = h + "|" + (v.trim() ? 1 : 0) + "|" + (slashOn && SLASH.test(v) ? v.toLowerCase() : "") + "|" + (at ? at.from + ":" + at.q : "");
  if (key !== typedWas || before !== h) { typedWas = key; poke(); }
}
/* ---------- the "/" and "@" lists ---------- */
/* the words typed are a command being chosen: "/" and its name so far ("/rev", "/roblox-dev:ui") */
export const SLASH = /^\/[\w:.-]*$/i;
/* "@" and what follows it up to the caret, when it starts a word: where it starts and what is typed after it */
export function mentionAt(): { from: number; q: string } | null {
  const b = C.box;
  if (!b || b.selectionStart !== b.selectionEnd) return null;
  const m = /(^|\s)@([^\s@"]*)$/.exec(b.value.slice(0, b.selectionStart));
  return m ? { from: m.index + m[1].length, q: m[2] } : null;
}
/* How well `q` fits `s`: its letters in order, best when they run together, start words or the file's own name;
   -1 when they are not all there. Empty `q` fits everything a little. */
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
  if (base.startsWith(q)) score += 12; else if (base.includes(q)) score += 8; else if (t.includes(q)) score += 5;
  return score - t.length * 0.02;
}
/* A file or note as the message names it: "@src/main.rs", or in quotes when it has a space in it */
export const mentionOf = (path: string) => "@" + (/[\s"]/.test(path) ? '"' + path.replace(/"/g, "") + '"' : path);
/* the "@" typed so far is replaced with the reference, and the caret goes after it */
export function putMention(from: number, path: string) {
  const b = C.box; if (!b) return;
  const end = b.selectionStart, ins = mentionOf(path) + " ";
  b.value = b.value.slice(0, from) + ins + b.value.slice(end);
  fit(); b.focus(); b.setSelectionRange(from + ins.length, from + ins.length);
}
/* What the lists are made from, asked of the app (of the computer the chat runs on: api() routes it), kept a while
   and asked again behind: the user's skills, and a project's files and the Knowledge notes. */
const kept: Record<string, { at: number; v: any; asking: boolean }> = {};
function keptAnswer(key: string, url: string, fresh: (v: any) => number) {
  const k = kept[key];
  if (!k || (!k.asking && Date.now() - k.at > fresh(k.v))) {
    kept[key] = { at: k ? k.at : 0, v: k ? k.v : null, asking: true };
    api(url).then((r) => { kept[key] = { at: Date.now(), v: r, asking: false }; poke(); }, () => { kept[key] = { at: Date.now(), v: k ? k.v : null, asking: false }; });
  }
  return kept[key].v;
}
export type Skill = { id: string; description: string; applies?: string; native?: boolean };
/* (the app makes its skill list behind the first time: an empty answer is asked again soon) */
export function skillsFor(project: string): Skill[] {
  const r = keptAnswer("s|" + project, "/api/skill-list?path=" + encodeURIComponent(project), (v) => (v && v.skills && v.skills.length ? 60_000 : 3_000));
  return (r && Array.isArray(r.skills)) ? r.skills : [];
}
export function mentionsFor(project: string): { files: string[]; notes: { title: string; path: string; category?: string }[] } {
  const r = keptAnswer("m|" + project, "/api/mentions?path=" + encodeURIComponent(project), () => 20_000);
  return { files: (r && r.files) || [], notes: (r && r.notes) || [] };
}
/* the chat's project folder ("" for none): the chat's own, else the project in front on the empty page */
export const projectOf = (p: any) => (p ? (p.project && p.project.path) || "" : typeof H.curProj === "string" ? H.curProj : "");

export function setText(v: string, caretAtEnd?: boolean) { const b = C.box; if (!b) return; b.value = v; fit(); if (caretAtEnd) { b.focus(); b.setSelectionRange(v.length, v.length); } }
export function focusBox() { if (C.box) C.box.focus(); }

/* ---------- sending ---------- */
/* the first message of a game's chat: a new game is talked through first, an existing one is read */
export function kickoffChat(p: any, kind: string) {
  if (!p) return;
  const said = kind === "new" && p.seed ? "This is a new game, starting from this idea out of market research:\n\n" + p.seed + "\n\nInterview me to sharpen it before building anything."
    : kind === "new" ? "This is a new game. Interview me about the idea before building anything."
    : "This is a game I am already working on. Read through it and get up to speed.";
  api("/api/send", { agent: p.id, text: said, kickoff: kind, model: modelOf(p) || null, effort: effortOf(p), selftest: false, gemini: false, attachments: [], client_request_id: reqId() });
  p.seed = null;
}
/* a message the app writes for the user after a card's press ("You may now run git..."), in the chat's own mode */
export function sendApp(p: any, said: string) {
  api("/api/send", { agent: p.id, text: said, app: true, studio: !!p.studio, selftest: C.selfTest, gemini: C.geminiMode, autopilot: C.autoPilot, overnight: C.overNight || !!p.studio, full: C.fullAuto || !!p.studio, model: modelOf(p) || null, effort: effortOf(p), attachments: [], client_request_id: reqId() });
}
/* a computer that cannot be reached, or needs pairing again, gets nothing: the words stay in the box, and one line
   says why (with the way to pair it again when that is what it needs) */
function offline() {
  const m = boxMachine(), t = troubleOf(m);
  if (!t) return false;
  const x = store.get().machines.find((y) => y.id === m);
  /* (said over the computer chip, out of the box's left end: remote/notice.ts) */
  if (x && (t === "unpaired" || t === "changed")) sayChip(troubleSaid(m), { label: "Pair again", run: () => openPair(x) });
  else sayChip(troubleSaid(m));
  return true;
}
export function send(overrideSteer?: boolean) {
  const p = cur();
  const saidPre = text().trim();
  /* Instant UI feature commands (/director, /agents, /skills) work anywhere without spending a turn */
  if (/^\/(director|agents)$/i.test(saidPre)) { C.box!.value = ""; fit(); openRoutines("overview"); return; }
  if (/^\/skills$/i.test(saidPre)) { C.box!.value = ""; fit(); openRoutines("skills"); return; }
  if (offline()) return;
  if (!p) { sendFromDraft(); return; }
  if (H.isHelper(p)) return;   /* an expert's chat is read only */
  const said = text().trim();
  /* "/btw ..." is a side question, answered aside while the chat goes on (Btw.tsx); it never goes to the chat */
  const btw = /^\/btw(?:\s+([\s\S]*))?$/i.exec(said);
  if (btw) { askBtw(p, (btw[1] || "").trim(), (q) => { if (cur() === p && !text().trim() && C.box) { C.box.value = "/btw " + q; fit(); } }); C.box!.value = ""; fit(); return; }
  /* "/learn" alone: Fridae reviews this chat now (or when the turn ends); "/learn <folder or link>": the chat's AI
     turns that source into one skill (learning/mod.rs) */
  const learn = /^\/learn(?:\s+([\s\S]*))?$/i.exec(said);
  if (learn && !C.pending.some((a) => a.name)) { learnNow(p, (learn[1] || "").trim()); return; }
  if (p.busy && !said && !C.pending.some((a) => a.name)) { api("/api/stop", { agent: p.id }); return; }
  const ready = C.pending.filter((a) => a.name);
  if (!said && !ready.length) return;
  if (C.pending.some((a) => !a.name && !a.failed)) return;  /* an upload is still in flight */
  const names = ready.map((a) => a.name);
  /* "/compact" alone compacts the chat, as the button beside the meter does (compact.ts); the words stay if it can't */
  if (said === "/compact" && !ready.length) { compactNow(p).then((ok) => { if (ok && text().trim() === "/compact") { C.box!.value = ""; fit(); } }); return; }
  /* an explicit intent only when the user asked for one (the Steer setting, or ⌘↵ / the second button): with the
     default Queue nothing is sent, so a plain chat queues and a studio run's Lead still reads it at its next step */
  const steer = !p.busy ? undefined : overrideSteer !== undefined ? overrideSteer : C.followUp === "steer" ? true : undefined;
  if (C.runMode === "studio" || H.leadsRun(p)) { studioSend(p, said, ready, C.runMode === "studio", steer); return; }
  /* When you return: a long chat whose cache has run out is compacted first, unless Keep was pressed */
  const first = idleDue(p) && !keeps(p);
  C.box!.value = ""; C.pending = []; fit();
  setKeep(p, false);
  plainSend(p, said, ready, first, steer);
}
/* the first message on an empty page makes the chat (tied to the project in front), then goes as usual */
async function sendFromDraft() {
  if (H.curProj === null || !H.draftOn) return;
  const rawDraft = text().trim();
  if (!rawDraft && !C.pending.some((a) => a.name)) return;
  if (C.pending.some((a) => !a.name && !a.failed)) return;
  if (rawDraft === "/compact") { note("Start a conversation before compacting this chat."); return; }
  if (/^\/btw(\s|$)/i.test(rawDraft)) { note("Start a conversation first: a side question is about what a chat is doing."); return; }
  if (/^\/learn$/i.test(rawDraft)) { note("Start a conversation first: /learn reviews what a chat taught Fridae."); return; }
  const id = await H.ensureChat(H.curProj);
  if (!id) return;
  /* an account picked on the empty page goes to the new chat before its first message (AccountChip) */
  const acct = C.draftAccount; C.draftAccount = null;
  if (acct && acct.ai === H.chatAi(H.agents.get(id))) await api("/api/chat-account", { agent: id, account: acct.name }).catch(() => {});
  if (H.current === id && H.agents.get(id)) send();
}
/* /learn: a review of this chat (the Learned chip shows what it saved), or with a folder or link, a turn that saves one
   skill from it; the words go back in the box if the app refuses */
function learnNow(p: any, source: string) {
  const said = text();
  C.box!.value = ""; fit();
  const back = (why: string) => { if (!text().trim() && C.box) { C.box.value = said; fit(); } note(why); };
  api("/api/learning/run", Object.assign({ chat: p.id, source }, source ? { studio: false, selftest: C.selfTest, gemini: C.geminiMode, autopilot: C.autoPilot, overnight: C.overNight, full: C.fullAuto, model: modelOf(p) || null, effort: effortOf(p), attachments: [] } : {}))
    .then((r) => {
      if (!r || !r.ok) { back((r && r.error) || "Fridae could not start the review."); return; }
      if (!source && !r.now) note(r.running ? "Fridae is reviewing this chat already." : "Fridae will review this chat when this turn ends.");
    }, () => back("Could not reach the app."));
}
/* a message in the chosen ordinary mode (Full auto) */
function plainSend(p: any, said: string, ready: Att[], compactFirst?: boolean, steer?: boolean) {
  const names = ready.map((a) => a.name);
  /* a chat started from a researched idea carries the idea's details with its first message */
  const full = p.seed ? said + "\n\n" + p.seed : said; p.seed = null;
  api("/api/send", Object.assign({ agent: p.id, text: full, selftest: C.selfTest, gemini: C.geminiMode, autopilot: C.autoPilot, overnight: C.overNight, full: C.fullAuto, model: modelOf(p) || null, effort: effortOf(p), attachments: names, client_request_id: reqId() }, compactFirst ? { compact_first: true } : {}, typeof steer === "boolean" ? { steer } : {}))
    .then((r) => { if (!r || !r.ok) unsent(p, said, ready); }, () => unsent(p, said, ready));
}
/* a message that did not get through (the app, or the other computer, did not answer, or answered that it could not
   take it): its words and files go back in the box for another try. If something new was typed meanwhile, that stays
   and the words are said in the note instead, so nothing is written over */
function unsent(p: any, said: string, ready: Att[]) {
  const files = ready.length ? " (" + ready.length + (ready.length > 1 ? " files" : " file") + " not sent)" : "";
  if (cur() !== p) { note("Your message to " + (p.name || "that chat") + " did not go through: " + said + files); return; }
  if (!C.pending.length) C.pending = ready;
  else if (ready.length) C.pending = ready.concat(C.pending);
  if (!text().trim() && C.box) { C.box.value = said; fit(); note("Your message did not go through. The words are back in the box."); }
  else { fit(); note("Your message did not go through, and you have typed something new, so it is not in the box. It said: " + said); }
}
/* Studio: in the Lead's own chat a message goes to it in Studio mode; in another chat of a project with no run going,
   it starts one with this chat as the Lead and the message as the idea; while another chat leads, nothing is sent.
   `chosen`: Studio is the mode picked under the box. Only then may a message start a run: a chat that only looked like
   the Lead (a run ended a moment ago) sends in the chosen ordinary mode once the fresh run says it leads nothing. */
async function studioSend(p: any, said: string, ready: Att[], chosen: boolean, steer?: boolean) {
  const names = ready.map((a) => a.name);
  C.box!.value = ""; C.pending = []; fit();
  const back = (why: string, link?: string) => {
    if (!text().trim()) C.box!.value = said;
    if (!C.pending.length) C.pending = ready;
    fit();
    if (link) noteLead(why, link); else note(why);
  };
  const pr = p.project;
  /* no project folder: this message goes in Full auto */
  if (!pr) { plainSend(p, said, ready, false, steer); return; }
  let r; try { r = await api("/api/review?path=" + encodeURIComponent(pr.path)); } catch (e) { r = null; }
  if (!r || !r.ok) return back((r && r.error) || "Could not reach the app.");
  H.rvAll[pr.path] = r;
  const full = p.seed ? said + "\n\n" + p.seed : said;
  if (H.runActive(r.run) && r.run.lead === p.id) {
    p.seed = null;
    api("/api/send", Object.assign({ agent: p.id, text: full, studio: true, selftest: C.selfTest, gemini: C.geminiMode, autopilot: false, overnight: true, full: true, model: modelOf(p) || null, effort: effortOf(p), attachments: names, client_request_id: reqId() }, typeof steer === "boolean" ? { steer } : {})).then((r: any) => { if (!r || !r.ok) unsent(p, said, ready); }, () => unsent(p, said, ready));
    return;
  }
  if (!chosen) { poke(); plainSend(p, said, ready, false, steer); return; }
  if (H.runActive(r.run)) return back("This project's studio run is led by another chat.", pr.path);
  if (names.length) return back("Send files once the run has started: the message that starts it is words only.");
  if (!said) return back("Say what to make, then send.");
  C.startingRun = p.id; poke();
  let res; try { res = await api("/api/studio-run", { action: "start", path: pr.path, idea: full, agent: p.id }); } catch (e) { res = { ok: false, error: "Could not reach the app." }; }
  if (!res.ok) { C.startingRun = ""; return back(res.error || "Could not start the studio run."); }
  if (res.agent && res.agent !== p.id) C.startingRun = "";
  p.seed = null;
  if (res.warning) note(res.warning);
  H.loadReview(pr.path);
}
/* a passing word over the message box, with a way to the chat that leads the project's run */
function noteLead(said: string, path: string) {
  const b = document.createElement("button"); b.className = "linkish"; b.textContent = "Open its chat";
  b.onclick = () => { if (b.parentElement) b.parentElement.classList.remove("on"); H.openWaiting(path); };
  H.say(said, b);
}

/* ---------- attachments: paste, drop or pick any file ---------- */
const isImage = (f: File) => !!f.type && f.type.startsWith("image/");
/* the texture the chat in front waits for: a picture given now is its answer */
function waitingAsk() {
  /* (the chat's open asks hold the app's own question cards too: a picture answers only a texture's) */
  const p = cur(), ask = p && p.asks ? Object.keys(p.asks).filter((k) => p.asks[k] && p.asks[k].k === "tex") : [];
  return ask.length ? ask[0] : null;
}
export function removeAtt(a: Att) { C.pending = C.pending.filter((b) => b !== a); poke(); }
export function addFile(file: File | null) {
  if (!file) return;
  if (H.view === "chat" && H.isHelper(cur())) { note("An expert's chat is read only. Open the chat that started it to send it a file."); return; }
  if (/^(video|audio)\//.test(file.type || "")) { note("For videos and music, press + and pick Video clips: they are used where they are, not copied."); return; }
  const image = isImage(file);
  const ask = image ? waitingAsk() : null;
  if (ask) { const r = new FileReader(); r.onload = () => api("/api/texture", { id: ask, action: "image", data: r.result }); r.readAsDataURL(file); return; }
  if (C.pending.length >= MAX_ATTACH) { note("Up to " + MAX_ATTACH + " files per message."); return; }
  if (file.size > MAX_BYTES) { note((file.name || "That file") + " is over 30 MB."); return; }
  const a: Att = { image, label: file.name || "pasted image", preview: "", name: null, failed: false };
  const to = boxMachine();   /* the computer the message goes to now: kept, in case another is picked while the file is read */
  C.pending.push(a); poke();
  const reader = new FileReader();
  reader.onload = async () => {
    if (image) { a.preview = reader.result as string; poke(); }
    try {
      /* the file goes to the computer the message will go to (ui/src/remote) */
      const r = await api(at(to, "/api/attach"), { data: reader.result, filename: file.name || "" });
      if (r.ok) { a.name = r.name; a.image = r.kind === "image"; } else a.failed = true;
    } catch (e) { a.failed = true; }
    if (a.failed) { C.pending = C.pending.filter((b) => b !== a); note("Could not attach " + a.label + "."); }
    poke();
  };
  reader.onerror = () => { C.pending = C.pending.filter((b) => b !== a); poke(); note("Could not read " + a.label + "."); };
  reader.readAsDataURL(file);
}
export const CLIPS_HERE_ONLY = "Video clips can only be added to chats on this " + HERE + ".";
/* Videos and music go in the message as [clip: <path>] lines: the agent uses them where they are, nothing is copied. */
export function addClips(paths: string[]) {
  const b = C.box; if (!b || !paths.length) return;
  /* they are this computer's files: the other computer's AI could not reach them */
  if (boxMachine()) { note(CLIPS_HERE_ONLY); return; }
  const lines = paths.map((p) => "[clip: " + p + "]").join("\n");
  b.value = b.value.replace(/\s+$/, "") + (b.value.trim() ? "\n" : "") + lines + "\n";
  fit(); b.focus();
}
/* A file the app attached itself: it was dropped together with videos, so the page never saw the drop. */
export async function attachedHere(e: any) {
  if (!e.ok) { note(e.error || "Could not attach " + (e.label || "that file") + "."); return; }
  /* the app attached it on this computer: a chat on another computer could not open it */
  if (boxMachine()) { note("Files dropped with videos can only go to chats on this " + HERE + ". Use + to add them here."); return; }
  const url = "/att/" + encodeURIComponent(e.name) + "?t=" + TOKEN, ask = e.kind === "image" ? waitingAsk() : null;
  if (ask) {
    const blob = await (await fetch(url)).blob(), r = new FileReader();
    r.onload = () => api("/api/texture", { id: ask, action: "image", data: r.result }); r.readAsDataURL(blob); return;
  }
  if (C.pending.length >= MAX_ATTACH) { note("Up to " + MAX_ATTACH + " files per message."); return; }
  C.pending.push({ image: e.kind === "image", label: e.label, preview: e.kind === "image" ? url : "", name: e.name, failed: false });
  poke();
}
export async function copyText(said: string) {
  try { await navigator.clipboard.writeText(said); return true; } catch (e) {}
  try { return (await api("/api/copy", { text: said })).ok; } catch (e) { return false; }
}
