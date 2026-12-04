/* What the Skills and Knowledge pages of Settings know, and every press on them. The two pages are one thing: the
   library and its decisions, Fridae's vault, sharing, and (for the vault's maintainer) the submissions.

   GET /api/skills gives the library's index and the open decisions. A decision is about two skills (kind "skill") or
   two of the user's notes (kind "note"): a is the one in use, b the newcomer waiting beside it, with their folders,
   why it was asked (reason: "update" when the user's edited copy's source changed, else an overlap), the newcomer's
   source folder, and a cheap AI's recommendation once written ({choice: keep|replace|merge|null, why, merged, by}).
   It also carries `sorted` ({message, at} | null): the line saying how the skills and notes were sorted into
   categories, shown once on Skills (POST {action: "sorted_seen"} once it has been shown) until the user closes it,
   and `left` ([{path, reason}]): what that move could not move, listed on Skills for as long as it stays.
   A note decision has the two notes' titles and files (a the older), relation ("duplicate" | "conflict") and lines
   ({a, b}: the sentences that differ, or each note's first). Every change is the user's click: POST {action: decide |
   accept_all | import | check_notes}. Replace and Merge are never offered on one of Fridae's own skills (owner app;
   the app refuses them too), and Merge only with the merged text.

   GET /api/vault/status: the vault's {downloaded, release, checked_at, running, last}, where last is the newest
   Download or Pull newest: the vault-apply report ({added, updated, merged, clashes, incoming, errors}; vault paths
   "Skills/<skill>/<file>" for skills and "Roblox/..." for guides; clashes the units now waiting for Keep the vault's /
   Keep mine, a skill as "Skills/<skill>"; incoming the new skills waiting for a decision), {release: null, note},
   {current: true} or {ok: false, error}; merged with Share's {mode: off|review|auto, asked, agreed, agreed_knowledge,
   connected, login, shareable, ready [{id, scripts}], held [{id, why}], sent [{id, pr, at}], knowledge {ready [{unit,
   kind, title, new}], held [{unit, title, why}], sent [{unit, title, pr, at}]}, batch?, last_sent, held_masked} and
   role {connected, login, maintainer, repo_exists}. It runs the skills tool, so it is read when Skills opens and after
   a click, and every few seconds only while an update runs.
   GET /api/vault/clashes: {ok, clashes: [{unit, kind: file|binary|skill, title, release, made, both_new, files,
   mine {path, changed, size, modified}, vault {changed, size}, show {mine, vault}}]}. Every POST is the user's click:
   download, check, clash {unit, choice: vault|mine}, share_mode {mode, agree}, prepare, send {batch, drop: units},
   reveal {path, which: mine|vault}.
   GET /api/vault/inbox: {prs: [{n, url, author, title, error?, not_skill, skills: [{unit, name, files: [{path, text,
   script, note?}], not_skill, same_name, closest {id, score}|null, diff, recommendation|null, decided|null}], notes:
   [{unit, path, title, text, note?, binary, in_vault, diff|null, decided|null}]}]}. Everything in a submission is a
   stranger's: it reaches the page only as text, and its pull request opens through the app by number, never by an
   address. Every POST there is the maintainer's click: inbox_decide {pr, unit, choice: add | edit | reject, text?,
   why?}; publish and create_repo only from their confirm card's button, with confirm: true. */
import { api } from "../api";
import { cell } from "../store";
import { post } from "../util";
import { resolvePage, shown, whenOpened, whenShown } from "./state";

/* everything below is drawn again when this is poked */
export const changed = cell(0);
const paint = () => changed.poke();
/* the count of open decisions: Settings' Skills button and the Overview's totals line */
export const skillsWaiting = cell(0);
const visible = () => shown("skills", "knowledge");

/* ---------- the library and its decisions ---------- */
export const sk = {
  data: null as any, err: "", busy: false,            /* busy: a decide or Accept all is on its way; every other decision control waits */
  importNote: "", notesNote: "", allErr: "", importing: false, checking: false,
  sorted: "", sortedTold: false, sortedClosed: false,   /* the one-time "Sorted ..." line, whether the app was told it was shown, and whether it was closed */
  left: [] as { path: string; reason: string }[],      /* what the move into Knowledge could not move: tried again at every start */
  done: new Map<string, { said: string; d: any }>(),   /* what was decided, folded to one line until Skills is opened again */
  cardErr: new Map<string, string>(),
};
let skLoading: Promise<void> | null = null, skAgain = false, skAt = 0, skPollT = 0, skPollUntil = 0;
export const SK_OWNER: Record<string, string> = { app: "Fridae's own", shipped: "Shipped with Fridae", community: "Community", user: "Yours" };
export const SK_APPLIES: Record<string, string> = { game: "Roblox games", plain: "Projects", both: "Any project" };
const SK_DONE: Record<string, string> = { keep: "Kept", replace: "Using the new one", merge: "Merged", keep_both: "Kept both" };
const SK_DONE_NOTE: Record<string, string> = { keep: "Kept the first", replace: "Kept the second", merge: "Merged", keep_both: "Kept both" };
export const skOpen = (): any[] => ((sk.data && sk.data.pending) || []).filter((d: any) => !sk.done.has(d.id));
export const skPinned = (s: any) => !!(s.pinned || s.core);
/* where a newcomer came from, told by its source folder (the folders rbxskills._roots looks in) */
export function skFrom(path: string) {
  const p = (path || "").replace(/\\/g, "/");
  if (/\/\.claude\/plugins\/synced\//.test(p)) return "a plugin synced from Claude";
  if (/\/\.claude\/skills\/synced\//.test(p)) return "synced from Claude";
  if (/\/\.claude\/plugins\//.test(p)) return "a Claude Code plugin";
  if (/\/\.claude\/skills\//.test(p)) return "Claude Code";
  if (/\/\.codex\//.test(p)) return "Codex";
  if (/\/\.cursor\//.test(p)) return "Cursor";
  if (/\/opencode\//.test(p)) return "OpenCode";
  if (/\/\.gemini\//.test(p)) return "Gemini";
  if (/\/\.agents\//.test(p)) return "another AI tool";
  return "";
}
export const skHome = (p: string) => (p || "").replace(/^\/(Users|home)\/[^/]+\//, "~/");
/* the library's entry for a side: the one in use by its folder or its name; the newcomer only by its folder (an update
   has the same name as the copy in use) */
function skEntry(name: string, dir: string, byName: boolean) {
  const list: any[] = (sk.data && sk.data.skills) || [];
  return list.find((s) => dir && s.dir === dir) || (byName && name ? list.find((s) => (s.id || "").toLowerCase() === name.toLowerCase()) : null) || null;
}
/* what a side of a skill decision shows: read from its own folder by the skills tool (a_meta / b_meta), else the
   library's entry for it, else nothing more than its name */
export function skSideInfo(d: any, side: "a" | "b") {
  const e = side === "a" ? skEntry(d.a, d.a_dir, true) : skEntry(d.b, d.b_dir, false);
  return Object.assign({ owner: "", description: "", licence: "", source: "", scripts: false, origin: "" }, e || {}, d[side + "_meta"] || {});
}
/* the skill in use once a choice is made: the newcomer after a replace, else the one in use (a merge keeps its name) */
const skNow = (d: any, choice: string) => (choice === "replace" ? d.b : d.a);
export function skLabels(d: any, a: any): Record<string, string> {
  if (d.kind === "note") return { keep: "Keep the first", replace: "Keep the second", merge: "Merge them", keep_both: "Keep both" };
  const owner = a && a.owner;
  return { keep: owner === "app" || owner === "shipped" ? "Keep Fridae's" : owner === "community" ? "Keep the one in use" : "Keep yours", replace: "Use the new one", merge: "Merge them", keep_both: "Keep both" };
}
export function skHeadline(d: any) {
  if (d.kind === "note") return d.relation === "conflict" ? "Two notes disagree" : "Two notes say much the same";
  if (d.reason === "update") return "“" + d.b + "” has a new version, and you changed your copy";
  return (d.a || "").toLowerCase() === (d.b || "").toLowerCase() ? "Two skills called “" + d.a + "”" : "“" + d.b + "” covers much the same as “" + d.a + "”";
}
function skFold(d: any, said: string) { sk.done.set(d.id, { said, d }); }
/* after anything changed: the counts, and a suggestion still being written is looked for again in a while, as long as
   Skills is open */
function skPainted() {
  const n = skOpen().length;
  if (skillsWaiting.get() !== n) skillsWaiting.set(n);
  clearTimeout(skPollT);
  if (skOpen().some((d) => !d.recommendation) && Date.now() < skPollUntil) skPollT = setTimeout(() => { if (visible()) loadSkills(); }, 15000) as unknown as number;
  paint();
}
export async function skDecide(d: any, choice: string) {
  if (sk.busy) return;
  const said = (d.kind === "note" ? SK_DONE_NOTE : SK_DONE)[choice] + ": “" + skNow(d, choice) + "”";
  sk.busy = true; sk.cardErr.delete(d.id); paint();
  const body: any = { action: "decide", id: d.id, choice };
  if (choice === "merge") body.merged = d.recommendation.merged;
  const r = await post("/api/skills", body);
  sk.busy = false;
  if (!r || !r.ok) {
    /* a refused merge (a side changed since the suggestion) clears the suggestion: show the card as it is now, so its
       old merge is not offered again, and keep the reason on it */
    const msg = (r && r.error) || "That did not work.";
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
  if (!r || !r.ok) { sk.allErr = (r && r.error) || "Could not accept them."; paint(); return; }
  const byId = new Map(open.map((d) => [d.id, d]));
  (r.done || []).forEach((id: string) => {
    const d = byId.get(id), c = d && d.recommendation && d.recommendation.choice;
    if (d) skFold(d, "Suggestion taken: " + (skLabels(d, d.kind === "note" ? null : skSideInfo(d, "a"))[c] || c) + " (now “" + skNow(d, c) + "”)");
  });
  const failed = (r.failed || []).map((f: any) => { const d = byId.get(f.id); return (d ? "“" + d.a + "”" : f.id) + ": " + (f.error || "It could not be settled."); });
  if (failed.length) sk.allErr = (failed.length === 1 ? "One was not settled:" : failed.length + " were not settled:") + "\n" + failed.join("\n");
  else if (!(r.done || []).length) sk.allErr = "There are no suggestions to take yet.";
  skPainted(); loadSkills();
}
export async function skImport() {
  sk.importing = true; sk.importNote = "Looking in your other AI tools..."; sk.err = ""; paint();
  const r = await post("/api/skills", { action: "import" });
  sk.importing = false;
  if (!r || !r.ok) { sk.importNote = ""; sk.err = (r && r.error) || "The import could not run."; paint(); return; }
  const f = r.import || {}, n = (k: string) => (Array.isArray(f[k]) ? f[k].length : 0);
  const parts = [n("added") ? n("added") + " new" : "", n("refreshed") ? n("refreshed") + " updated" : "", n("pending") ? n("pending") + (n("pending") === 1 ? " waits for your decision" : " wait for your decision") : ""].filter(Boolean);
  sk.importNote = parts.length ? parts.join(", ") + "." : "Nothing new: your library is up to date.";
  paint(); loadSkills();
}
export async function skCheckNotes() {
  sk.checking = true; sk.notesNote = "Reading your notes..."; sk.err = ""; paint();
  const r = await post("/api/skills", { action: "check_notes" });
  sk.checking = false;
  if (!r || !r.ok) { sk.notesNote = ""; sk.err = (r && r.error) || "Your notes could not be checked."; paint(); return; }
  const added = (r.notes && r.notes.added) || 0, open = (r.notes && r.notes.open) || 0;
  sk.notesNote = added ? added + (added === 1 ? " new question about your notes, below." : " new questions about your notes, below.")
    : open ? "Nothing new. " + open + (open === 1 ? " question about your notes still waits below." : " questions about your notes still wait below.")
    : "Your notes look fine: nothing says the same twice or disagrees.";
  skPollUntil = Date.now() + 180000;
  paint(); loadSkills();
}
/* fresh: Skills was just opened, so the lines of what was decided before go, and suggestions are looked for again */
export async function loadSkills(fresh?: boolean) {
  if (fresh) { sk.done.clear(); skPollUntil = Date.now() + 180000; sk.importNote = ""; sk.notesNote = ""; sk.allErr = ""; }
  if (skLoading) { skAgain = true; return skLoading; }
  skLoading = (async () => {
    do {
      skAgain = false; skAt = Date.now();
      let r; try { r = await api("/api/skills"); } catch (e) { r = null; }
      if (r && Array.isArray(r.skills) && Array.isArray(r.pending)) sk.data = r;
      if (r && r.sorted && typeof r.sorted.message === "string" && r.sorted.message && !sk.sortedClosed && !sk.sortedTold) sk.sorted = r.sorted.message;
      if (r) sk.left = Array.isArray(r.left) ? r.left.filter((x: any) => x && typeof x.path === "string").map((x: any) => ({ path: x.path, reason: String(x.reason || "") })) : [];
      sk.err = !r ? "Could not reach the app." : r.error || "";
      skPainted();
    } while (skAgain);
  })();
  try { await skLoading; } finally { skLoading = null; }
}
/* the "Sorted ..." line was shown on Skills: the app is told once, so it is not shown again another time */
export function skSortedShown() { if (sk.sortedTold || !sk.sorted) return; sk.sortedTold = true; post("/api/skills", { action: "sorted_seen" }).catch(() => {}); }
/* the user closed it */
export function skSortedClose() { sk.sortedClosed = true; sk.sorted = ""; paint(); }
/* the Overview and Settings ask for the count now and then (it runs the skills tool, so not on every repaint) */
export function skCount() { if (!skLoading && Date.now() - skAt > 300000) loadSkills(); }
whenShown(["skills", "knowledge"], () => loadSkills(true));
whenOpened((page, asked) => { const p = resolvePage(page); if (p !== "skills" && p !== "memory") skCount(); else if (!asked) loadSkills(true); });
export { paint as poke };
