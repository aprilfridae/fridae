/* Skills & notes state and actions for Settings › Skills and Overview. */
import { api } from "../api";
import { cell } from "../store";
import { post } from "../util";
import { resolvePage, shown, whenOpened, whenShown } from "./state";

export const changed = cell(0);
const paint = () => changed.poke();
export const skillsWaiting = cell(0);
const visible = () => shown("skills", "knowledge");

export const sk = {
  data: null as any, err: "", busy: false,
  importNote: "", notesNote: "", allErr: "", importing: false, checking: false,
  sorted: "", sortedTold: false, sortedClosed: false,
  left: [] as { path: string; reason: string }[],
  done: new Map<string, { said: string; d: any }>(),
  cardErr: new Map<string, string>(),
};
let skLoading: Promise<void> | null = null, skAgain = false, skAt = 0, skPollT = 0, skPollUntil = 0;

export const SK_OWNER: Record<string, string> = { app: "fridae's own", shipped: "Shipped with fridae", community: "Community", user: "Yours" };
export const SK_APPLIES: Record<string, string> = { game: "Roblox games", plain: "Projects", both: "Any project" };
const SK_DONE: Record<string, string> = { keep: "Kept", replace: "Using the new one", merge: "Merged", keep_both: "Kept both" };
const SK_DONE_NOTE: Record<string, string> = { keep: "Kept the first", replace: "Kept the second", merge: "Merged", keep_both: "Kept both" };
const FROM_MAP: [RegExp, string][] = [
  [/\/\.claude\/plugins\/synced\//, "a plugin synced from Claude"], [/\/\.claude\/skills\/synced\//, "synced from Claude"],
  [/\/\.claude\/plugins\//, "a Claude Code plugin"], [/\/\.claude\/skills\//, "Claude Code"],
  [/\/\.codex\//, "Codex"], [/\/\.cursor\//, "Cursor"], [/\/opencode\//, "OpenCode"], [/\/\.gemini\//, "Gemini"], [/\/\.agents\//, "another AI tool"],
];

export const skOpen = (): any[] => ((sk.data?.pending) || []).filter((d: any) => !sk.done.has(d.id));
export const skPinned = (s: any) => !!(s.pinned || s.core);
export const skFrom = (path: string) => { const p = (path || "").replace(/\\/g, "/"); return FROM_MAP.find(([re]) => re.test(p))?.[1] || ""; };
export const skHome = (p: string) => (p || "").replace(/^\/(Users|home)\/[^/]+\//, "~/");

function skEntry(name: string, dir: string, byName: boolean) {
  const list: any[] = sk.data?.skills || [];
  return list.find((s) => dir && s.dir === dir) || (byName && name ? list.find((s) => (s.id || "").toLowerCase() === name.toLowerCase()) : null) || null;
}
export function skSideInfo(d: any, side: "a" | "b") {
  const e = side === "a" ? skEntry(d.a, d.a_dir, true) : skEntry(d.b, d.b_dir, false);
  return Object.assign({ owner: "", description: "", licence: "", source: "", scripts: false, origin: "" }, e || {}, d[side + "_meta"] || {});
}
const skNow = (d: any, choice: string) => (choice === "replace" ? d.b : d.a);
export function skLabels(d: any, a: any): Record<string, string> {
  if (d.kind === "note") return { keep: "Keep the first", replace: "Keep the second", merge: "Merge them", keep_both: "Keep both" };
  const o = a?.owner;
  return { keep: o === "app" || o === "shipped" ? "Keep fridae's" : o === "community" ? "Keep the one in use" : "Keep yours", replace: "Use the new one", merge: "Merge them", keep_both: "Keep both" };
}
export function skHeadline(d: any) {
  if (d.kind === "note") return d.relation === "conflict" ? "Two notes disagree" : "Two notes say much the same";
  if (d.reason === "update") return `“${d.b}” has a new version, and you changed your copy`;
  return (d.a || "").toLowerCase() === (d.b || "").toLowerCase() ? `Two skills called “${d.a}”` : `“${d.b}” covers much the same as “${d.a}”`;
}
const skFold = (d: any, said: string) => sk.done.set(d.id, { said, d });
function skPainted() {
  const n = skOpen().length;
  if (skillsWaiting.get() !== n) skillsWaiting.set(n);
  clearTimeout(skPollT);
  if (skOpen().some((d) => !d.recommendation) && Date.now() < skPollUntil) skPollT = setTimeout(() => { if (visible()) loadSkills(); }, 15000) as unknown as number;
  paint();
}
export async function skDecide(d: any, choice: string) {
  if (sk.busy) return;
  const said = `${(d.kind === "note" ? SK_DONE_NOTE : SK_DONE)[choice]}: “${skNow(d, choice)}”`;
  sk.busy = true; sk.cardErr.delete(d.id); paint();
  const body: any = { action: "decide", id: d.id, choice, ...(choice === "merge" ? { merged: d.recommendation.merged } : {}) };
  const r = await post("/api/skills", body);
  sk.busy = false;
  if (!r?.ok) {
    const msg = r?.error || "That did not work.";
    sk.cardErr.set(d.id, msg); paint();
    if (choice === "merge") { await loadSkills(); sk.cardErr.set(d.id, msg); paint(); }
    return;
  }
  skFold(d, said); skPainted(); loadSkills();
}
export async function skAcceptAll() {
  if (sk.busy) return;
  const open = skOpen();
  sk.busy = true; sk.allErr = ""; paint();
  const r = await post("/api/skills", { action: "accept_all" });
  sk.busy = false;
  if (!r?.ok) { sk.allErr = r?.error || "Could not accept them."; paint(); return; }
  const byId = new Map(open.map((d) => [d.id, d]));
  (r.done || []).forEach((id: string) => {
    const d = byId.get(id), c = d?.recommendation?.choice;
    if (d) skFold(d, `Suggestion taken: ${skLabels(d, d.kind === "note" ? null : skSideInfo(d, "a"))[c] || c} (now “${skNow(d, c)}”)`);
  });
  const failed = (r.failed || []).map((f: any) => { const d = byId.get(f.id); return `${d ? `“${d.a}”` : f.id}: ${f.error || "It could not be settled."}`; });
  if (failed.length) sk.allErr = `${failed.length === 1 ? "One was not settled:" : `${failed.length} were not settled:`}\n${failed.join("\n")}`;
  else if (!(r.done || []).length) sk.allErr = "There are no suggestions to take yet.";
  skPainted(); loadSkills();
}
/** Runs one of the slow actions, whose button and line say how it goes; nothing when it failed. */
async function skRun(on: "importing" | "checking", note: "importNote" | "notesNote", action: string, doing: string, failed: string) {
  sk[on] = true; sk[note] = doing; sk.err = ""; paint();
  const r = await post("/api/skills", { action });
  sk[on] = false;
  if (r?.ok) return r;
  sk[note] = ""; sk.err = r?.error || failed; paint();
}
export async function skImport() {
  const r = await skRun("importing", "importNote", "import", "Looking in your other AI tools...", "The import could not run.");
  if (!r) return;
  const f = r.import || {}, n = (k: string) => (Array.isArray(f[k]) ? f[k].length : 0);
  const parts = [n("added") && `${n("added")} new`, n("refreshed") && `${n("refreshed")} updated`, n("pending") && `${n("pending")} ${n("pending") === 1 ? "waits" : "wait"} for your decision`].filter(Boolean);
  sk.importNote = parts.length ? parts.join(", ") + "." : "Nothing new: your library is up to date.";
  paint(); loadSkills();
}
export async function skCheckNotes() {
  const r = await skRun("checking", "notesNote", "check_notes", "Reading your notes...", "Your notes could not be checked.");
  if (!r) return;
  const added = r.notes?.added || 0, open = r.notes?.open || 0;
  sk.notesNote = added ? `${added} new ${added === 1 ? "question" : "questions"} about your notes, below.`
    : open ? `Nothing new. ${open} ${open === 1 ? "question" : "questions"} about your notes still ${open === 1 ? "waits" : "wait"} below.`
    : "Your notes look fine: nothing says the same twice or disagrees.";
  skPollUntil = Date.now() + 180000;
  paint(); loadSkills();
}
export async function loadSkills(fresh?: boolean) {
  if (fresh) { sk.done.clear(); skPollUntil = Date.now() + 180000; sk.importNote = ""; sk.notesNote = ""; sk.allErr = ""; }
  if (skLoading) { skAgain = true; return skLoading; }
  skLoading = (async () => {
    do {
      skAgain = false; skAt = Date.now();
      let r; try { r = await api("/api/skills"); } catch { r = null; }
      if (r && Array.isArray(r.skills) && Array.isArray(r.pending)) sk.data = r;
      if (r?.sorted && typeof r.sorted.message === "string" && r.sorted.message && !sk.sortedClosed && !sk.sortedTold) sk.sorted = r.sorted.message;
      if (r) sk.left = Array.isArray(r.left) ? r.left.filter((x: any) => typeof x?.path === "string").map((x: any) => ({ path: x.path, reason: String(x.reason || "") })) : [];
      sk.err = !r ? "Could not reach the app." : r.error || "";
      skPainted();
    } while (skAgain);
  })();
  try { await skLoading; } finally { skLoading = null; }
}
export function skSortedShown() { if (sk.sortedTold || !sk.sorted) return; sk.sortedTold = true; post("/api/skills", { action: "sorted_seen" }).catch(() => {}); }
export function skSortedClose() { sk.sortedClosed = true; sk.sorted = ""; paint(); }
export function skCount() { if (!skLoading && Date.now() - skAt > 300000) loadSkills(); }
whenShown(["skills", "knowledge"], () => loadSkills(true));
whenOpened((page, asked) => { const p = resolvePage(page); if (p !== "skills" && p !== "memory") skCount(); else if (!asked) loadSkills(true); });
export { paint as poke };
