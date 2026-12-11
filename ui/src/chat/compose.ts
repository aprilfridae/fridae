import { api, reqId, TOKEN } from "../api";
import { store, type FollowUp } from "../store";
import { H } from "./host";
import { optimisticUser, poke, rollbackOptimistic, tlOf, toLatest } from "./chatStore";
import { HERE, at, nameOf, troubleOf, troubleSaid } from "../remote/route";
import { openPair } from "../remote/Pair";
import { dropChipNote, sayChip } from "../remote/notice";
import { boxMachine, boxStatus, draftTargetFor, isDraftCopying } from "../remote/remote";
import { compactNow, idleDue, keeps, setKeep } from "./compact";
import { askBtw } from "./Btw";
import { dispatchDirectorMention, hasDirectorMention } from "./directorMention";
import { openRoutines, openSetup } from "../windows";
import { isAutonomousAgentsEnabled } from "../agents/servers";

export const MODELS: [string, string, string][] = [["fable", "Fable", ""], ["opus", "Opus", ""], ["sonnet", "Sonnet", ""], ["haiku", "Haiku", ""]];
const EFFORTS: [string, string][] = [["low", "Low"], ["medium", "Medium"], ["high", "High"], ["xhigh", "Extra"], ["max", "Max"]];
export const EFFORT_NAMES: Record<string, string> = { low: "low effort", medium: "medium effort", high: "high effort", xhigh: "extra-high effort", max: "max effort" };
export type Att = { image: boolean; label: string; preview: string; name: string | null; failed: boolean };

const get = (k: string) => { try { return localStorage.getItem(k); } catch { return null; } };
const keep = (k: string, v: string) => { try { localStorage.setItem(k, v); } catch {} };
const json = (k: string) => { try { return JSON.parse(localStorage.getItem(k) || "{}"); } catch { return {}; } };

export const C = {
  runMode: "full", autoPilot: false, overNight: false, fullAuto: true,
  selfTest: get("selftest") === "1", geminiMode: get("gemini") === "1",
  chosenModel: json("models") as Record<string, string>, chosenEffort: json("efforts") as Record<string, string>,
  pending: [] as Att[], pop: "", draftAccount: null as { ai: string; name: string } | null, startingRun: "",
  followUp: (get("followup") === "steer" ? "steer" : "queue") as FollowUp,
  box: null as HTMLTextAreaElement | null,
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
  const curText = text().trim();
  setText(curText ? `${last.text}\n\n${curText}` : last.text, true);
  return true;
}

export const MAX_ATTACH = 10, MAX_BYTES = 30 * 1024 * 1024;
const cur = () => H.agents.get(H.current);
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
  return listed.map(([id, name]) => [id, name.replace(/^Gemini /, ""), id]);
}

function placeModels(ai: string): [string, string][] | null {
  const rootAi = boxStatus()?.ai || H.status.ai || {}, by = rootAi.models_by_place?.[ai] as Record<string, [string, string][]> | undefined;
  if (!by) return null;
  const p = cur();
  let n: number = p && H.chatAi(p) === ai ? (p.accountPick || p.account || 0) : 0;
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

export function modelOf(p: any): string {
  const ai = H.chatAi(p), list = modelsFor(ai), pick = ai === "opencode" ? "" : C.chosenModel[ai];
  if (list.some((m) => m[0] === pick)) return pick;
  const dflt = ai === "claude" ? "opus" : H.status.ai?.default_models?.[ai] || "";
  if (ai === "opencode") return list.some((m) => m[0] === dflt) ? dflt : "";
  return list.some((m) => m[0] === dflt) ? dflt : list[0]?.[0] || "";
}
export const effortOf = (p: any): string => C.chosenEffort[H.chatAi(p)] || "high";
export function pickModel(ai: string, id: string) { C.chosenModel[ai] = id; keep("models", JSON.stringify(C.chosenModel)); poke(); }
export function pickEffort(ai: string, id: string) { C.chosenEffort[ai] = id; keep("efforts", JSON.stringify(C.chosenEffort)); poke(); }

export async function pickOpenCodeModel(id: string) {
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
export function tellPick(p?: any) { p = p || cur(); if (p?.started) api("/api/chat-model", { agent: p.id, model: modelOf(p) || null, effort: effortOf(p) }).catch(() => {}); }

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
  !way ? "Standard" : way.split("-").map((w) => EFFORTS.find((e) => e[0] === w)?.[1] ?? (w.charAt(0).toUpperCase() + w.slice(1))).join(" ");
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
export function pickRow(ai: string, r: ModelRow, effort: string, model: string) {
  const picked = resolveRowPick(r, effort, model);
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
  return { levels: EFFORTS, on: effort, pick: onPickEffort };
}
export const effortChoice = (ai: string, model: string, effort: string) =>
  effortChoiceFor(ai, model, effort, undefined, (id, way) => chooseModel(ai, id, way), (id) => pickEffort(ai, id));

export function modelParts(ai: string, name: string, aiStatus?: any): [string, string] {
  const caps = aiStatus !== undefined ? (aiStatus?.caps?.[ai] || {}) : H.caps(ai);
  const at = (caps.grouped_models ?? ai === "opencode") ? name.indexOf(" · ") : -1;
  return at < 0 ? ["", name] : [name.slice(0, at), name.slice(at + 3)];
}

export async function switchAi(id: string, focusModel: () => void) {
  const p = cur();
  if (!p) { H.setDraftAi(id); poke(); H.paintNeeds(); return; }
  if (H.chatAi(p) === id) return;
  const refuse = (why: string) => { closePops(); focusModel(); note(why); };
  if (p.busy) { refuse("Wait until it finishes, or stop it, then switch."); return; }
  const r = await api("/api/ai", { agent: p.id, choice: id }).catch(() => ({ ok: false, error: "Could not reach the app." }));
  if (!r.ok) { refuse(r.error || "Could not switch."); return; }
  p.ai = id; poke(); H.paintNeeds(); tellPick(p);
}

export const text = () => C.box?.value || "";

let typedWas = "";
export function fit() { const b = C.box; if (b) { b.style.height = "auto"; b.style.height = Math.min(b.scrollHeight, 168) + "px"; } typedWas = ""; poke(); }
export function typed(slashOn: boolean) {
  const b = C.box;
  if (!b) return;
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

export const sendOpts = (p: any, overrides?: Record<string, unknown>) => ({
  selftest: C.selfTest, gemini: C.geminiMode, autopilot: C.autoPilot, overnight: C.overNight, full: C.fullAuto,
  model: modelOf(p) || null, effort: effortOf(p), ...overrides,
});

export function kickoffChat(p: any, kind: string) {
  if (!p) return;
  const said = kind === "new" ? "This is a new game. Interview me about the idea before building anything." : "This is a game I am already working on. Read through it and get up to speed.";
  api("/api/send", { agent: p.id, text: said, kickoff: kind, model: modelOf(p) || null, effort: effortOf(p), selftest: false, gemini: false, attachments: [], client_request_id: reqId() });
}
export function sendApp(p: any, said: string) {
  api("/api/send", { agent: p.id, text: said, app: true, studio: !!p.studio, ...sendOpts(p, { overnight: C.overNight || !!p.studio, full: C.fullAuto || !!p.studio }), attachments: [], client_request_id: reqId() });
}

function offline() {
  const m = boxMachine(), t = troubleOf(m);
  if (t) {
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
  if (isDraftCopying()) return;
  const p = cur(), saidPre = text().trim(), autoOn = isAutonomousAgentsEnabled();
  if (autoOn && /^\/(director|agents)$/i.test(saidPre)) { C.box!.value = ""; fit(); openRoutines(saidPre.toLowerCase() === "/director" ? "overview" : undefined); return; }
  if (/^\/skills$/i.test(saidPre)) { C.box!.value = ""; fit(); if (autoOn) openRoutines("skills"); else openSetup("skills"); return; }
  if (autoOn && hasDirectorMention(saidPre) && !C.pending.some((a) => a.name)) {
    const draftProj = !p && typeof H.curProj === "string" ? H.curProj : "";
    C.box!.value = ""; fit();
    void dispatchDirectorMention(p || null, saidPre, draftProj).then((ok) => { if (!ok && !text().trim() && C.box) { C.box.value = saidPre; fit(); } });
    return;
  }
  if (offline()) return;
  if (!p) { void sendFromDraft(); return; }
  if (H.isHelper(p)) return;
  const said = text().trim(), btw = /^\/btw(?:\s+([\s\S]*))?$/i.exec(said), learn = /^\/learn(?:\s+([\s\S]*))?$/i.exec(said);
  if (btw) { askBtw(p, (btw[1] || "").trim(), (q) => { if (cur() === p && !text().trim() && C.box) { C.box.value = "/btw " + q; fit(); } }); C.box!.value = ""; fit(); return; }
  if (learn && !C.pending.some((a) => a.name)) { learnNow(p, (learn[1] || "").trim()); return; }
  if (p.busy && !said && !C.pending.some((a) => a.name)) { api("/api/stop", { agent: p.id }); return; }
  const ready = C.pending.filter((a) => a.name);
  if ((!said && !ready.length) || C.pending.some((a) => !a.name && !a.failed)) return;
  if (said === "/compact" && !ready.length) { compactNow(p).then((ok) => { if (ok && text().trim() === "/compact") { C.box!.value = ""; fit(); } }); return; }
  const steer = !p.busy ? undefined : overrideSteer !== undefined ? overrideSteer : C.followUp === "steer" ? true : undefined;
  if (H.leadsRun(p)) { void studioSend(p, said, ready, false, steer); return; }
  const first = idleDue(p) && !keeps(p);
  C.box!.value = ""; C.pending = []; fit(); setKeep(p, false);
  plainSend(p, said, ready, first, steer);
}

async function sendFromDraft() {
  if (H.curProj === null || !H.draftOn) return;
  const raw = text().trim();
  if ((!raw && !C.pending.some((a) => a.name)) || C.pending.some((a) => !a.name && !a.failed)) return;
  if (raw === "/compact") { note("Start a conversation before compacting this chat."); return; }
  if (/^\/btw(\s|$)/i.test(raw)) { note("Start a conversation first: a side question is about what a chat is doing."); return; }
  if (/^\/learn$/i.test(raw)) { note("Start a conversation first: /learn reviews what a chat taught Fridae."); return; }
  const acct = C.draftAccount; C.draftAccount = null;
  const id = await H.ensureChat(H.curProj, false, acct?.name);
  if (!id) return;
  const pane = H.agents.get(id);
  if (acct && pane && acct.ai === H.chatAi(pane) && !pane.account) void api("/api/chat-account", { agent: id, account: acct.name }).catch(() => {});
  if (H.current === id && pane) send();
}

function learnNow(p: any, source: string) {
  const said = text(); C.box!.value = ""; fit();
  const back = (why: string) => { if (!text().trim() && C.box) { C.box.value = said; fit(); } note(why); };
  api("/api/learning/run", { chat: p.id, source, ...(source ? { studio: false, ...sendOpts(p), attachments: [] } : {}) }).then(
    (r) => { if (!r?.ok) back(r?.error || "Fridae could not start the review."); else if (!source && !r.now) note(r.running ? "Fridae is reviewing this chat already." : "Fridae will review this chat when this turn ends."); },
    () => back("Could not reach the app."),
  );
}

function plainSend(p: any, said: string, ready: Att[], compactFirst?: boolean, steer?: boolean) {
  const hadOpt = !compactFirst && typeof steer !== "boolean" ? optimisticUser(p.id, said) : false;
  if (!hadOpt) toLatest(tlOf(p));
  const revert = () => { if (hadOpt) rollbackOptimistic(p.id); unsent(p, said, ready); };
  api("/api/send", {
    agent: p.id, text: said, ...sendOpts(p), attachments: ready.map((a) => a.name), client_request_id: reqId(),
    ...(compactFirst ? { compact_first: true } : {}), ...(typeof steer === "boolean" ? { steer } : {}),
  }).then((r) => { if (!r?.ok) revert(); }, revert);
}

function unsent(p: any, said: string, ready: Att[]) {
  const files = ready.length ? ` (${ready.length} ${ready.length > 1 ? "files" : "file"} not sent)` : "";
  if (cur() !== p) { note(`Your message to ${p.name || "that chat"} did not go through: ${said}${files}`); return; }
  C.pending = !C.pending.length ? ready : ready.length ? ready.concat(C.pending) : C.pending;
  if (!text().trim() && C.box) { C.box.value = said; fit(); note("Your message did not go through. The words are back in the box."); }
  else { fit(); note("Your message did not go through, and you have typed something new, so it is not in the box. It said: " + said); }
}

async function studioSend(p: any, said: string, ready: Att[], chosen: boolean, steer?: boolean) {
  const names = ready.map((a) => a.name);
  C.box!.value = ""; C.pending = []; fit();
  const back = (why: string, link?: string) => {
    if (!text().trim()) C.box!.value = said;
    if (!C.pending.length) C.pending = ready;
    fit();
    if (link) {
      const b = document.createElement("button"); b.className = "linkish"; b.textContent = "Open its chat";
      b.onclick = () => { b.parentElement?.classList.remove("on"); H.openWaiting(link); };
      H.say(why, b);
    } else note(why);
  };
  const pr = p.project;
  if (!pr) { plainSend(p, said, ready, false, steer); return; }
  const r = await api("/api/review?path=" + encodeURIComponent(pr.path)).catch(() => null);
  if (!r?.ok) return back(r?.error || "Could not reach the app.");
  H.rvAll[pr.path] = r;
  const full = p.seed ? `${said}\n\n${p.seed}` : said;
  if (H.runActive(r.run) && r.run.lead === p.id) {
    p.seed = null; toLatest(tlOf(p));
    api("/api/send", {
      agent: p.id, text: full, studio: true, ...sendOpts(p, { autopilot: false, overnight: true, full: true }),
      attachments: names, client_request_id: reqId(), ...(typeof steer === "boolean" ? { steer } : {}),
    }).then((x: any) => { if (!x?.ok) unsent(p, said, ready); }, () => unsent(p, said, ready));
    return;
  }
  if (!chosen) { poke(); plainSend(p, said, ready, false, steer); return; }
  if (H.runActive(r.run)) return back("This project's studio run is led by another chat.", pr.path);
  if (names.length) return back("Send files once the run has started: the message that starts it is words only.");
  if (!said) return back("Say what to make, then send.");
  C.startingRun = p.id; poke();
  const res = await api("/api/studio-run", { action: "start", path: pr.path, idea: full, agent: p.id }).catch(() => ({ ok: false, error: "Could not reach the app." }));
  if (!res.ok) { C.startingRun = ""; return back(res.error || "Could not start the studio run."); }
  if (res.agent && res.agent !== p.id) C.startingRun = "";
  p.seed = null;
  if (res.warning) note(res.warning);
  H.loadReview(pr.path);
}

const waitingAsk = () => { const p = cur(); return p?.asks ? Object.keys(p.asks).find((k) => p.asks[k]?.k === "tex") || null : null; };
const sendTextureBlob = (ask: string, blob: Blob) => { const r = new FileReader(); r.onload = () => api("/api/texture", { id: ask, action: "image", data: r.result }); r.readAsDataURL(blob); };

export function removeAtt(a: Att) { C.pending = C.pending.filter((b) => b !== a); poke(); }
export function addFile(file: File | null) {
  if (!file) return;
  if (H.view === "chat" && H.isHelper(cur())) { note("An expert's chat is read only. Open the chat that started it to send it a file."); return; }
  if (/^(video|audio)\//.test(file.type || "")) { note("For videos and music, press + and pick Video clips: they are used where they are, not copied."); return; }
  const image = !!file.type?.startsWith("image/"), ask = image ? waitingAsk() : null;
  if (ask) { sendTextureBlob(ask, file); return; }
  if (C.pending.length >= MAX_ATTACH) { note(`Up to ${MAX_ATTACH} files per message.`); return; }
  if (file.size > MAX_BYTES) { note(`${file.name || "That file"} is over 30 MB.`); return; }
  const a: Att = { image, label: file.name || "pasted image", preview: "", name: null, failed: false }, to = boxMachine();
  C.pending.push(a); poke();
  const reader = new FileReader();
  reader.onload = async () => {
    if (image) { a.preview = reader.result as string; poke(); }
    const r = await api(at(to, "/api/attach"), { data: reader.result, filename: file.name || "" }).catch(() => null);
    if (r?.ok) { a.name = r.name; a.image = r.kind === "image"; }
    else { a.failed = true; C.pending = C.pending.filter((b) => b !== a); note(`Could not attach ${a.label}.`); }
    poke();
  };
  reader.onerror = () => { C.pending = C.pending.filter((b) => b !== a); poke(); note(`Could not read ${a.label}.`); };
  reader.readAsDataURL(file);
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
  if (boxMachine()) { note(`Files dropped with videos can only go to chats on this ${HERE}. Use + to add them here.`); return; }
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
