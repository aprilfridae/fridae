/* Settings, Knowledge, Change history: last 50 changes to notes, rules, About you, and skills with Open & Undo. */
import { useEffect } from "preact/hooks";
import { api } from "../api";
import { cell } from "../store";
import { ago, quiet } from "../util";
import { Group } from "../ui/Group";
import { whenShown } from "./state";

export type Change = {
  id: string; at: number; by: string; chat?: string | null; chat_name?: string; chat_ai?: string;
  kind: string; action: string; path: string; flag?: string[] | null; undoes?: string; to?: string;
};
const PAGE = 50;
let changes: Change[] = [], loaded = false, more = true, err = "", note: Record<string, string> = {}, busy = "", asked = false;
const changed = cell(0), paint = () => changed.poke();

async function load() {
  const r = await quiet("/api/learning/history?limit=" + PAGE);
  if (r && Array.isArray(r.changes) && r.ok !== false) { changes = r.changes; more = r.changes.length >= PAGE; err = ""; loaded = true; }
  else if (!loaded) err = r?.error || "The change history could not be read.";
  paint();
}
whenShown(["knowledge"], load);

async function older() {
  const last = changes[changes.length - 1]; if (!last) return;
  busy = "older"; paint();
  const r = await quiet(`/api/learning/history?limit=${PAGE}&before=${encodeURIComponent(last.id)}`);
  busy = "";
  if (r && Array.isArray(r.changes)) { changes = changes.concat(r.changes); more = r.changes.length >= PAGE; }
  else err = "Older changes could not be read.";
  paint();
}
async function undo(c: Change) {
  busy = c.id; delete note[c.id]; paint();
  let r: any = null; try { r = await api("/api/learning/undo", { id: c.id }); } catch {}
  busy = "";
  if (!r?.ok) note[c.id] = r?.why || "The change could not be undone.";
  await load();
}
async function open(c: Change) {
  let r = await quiet("/api/knowledge-open", { path: c.path.endsWith(".md") ? c.path : c.path + "/SKILL.md" });
  if (!r?.ok) r = await quiet("/api/reveal", { path: c.path });
  if (!r?.ok) { note[c.id] = "That file isn't there any more."; paint(); }
}

const base = (p: string) => p.split(/[\\/]/).filter(Boolean).pop() || p;
export function title(c: Change) {
  if (c.kind === "profile") return "About you";
  const parts = c.path.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] === "SKILL.md" ? parts[parts.length - 2] || "Skill" : base(c.path).replace(/\.md$/i, "");
}
const NOUN: Record<string, string> = { note: "note", rule: "rule", skill: "skill", profile: "About you" };
const DID: Record<string, string> = { edit: "edited", patch: "patched", archive: "put away", restore: "restored", trash: "moved to the Trash", undo: "undone" };
export function what(c: Change) {
  const n = NOUN[c.kind] || "file";
  if (c.kind === "profile") return c.action === "undo" ? "Undone" : "Edited";
  if (c.action === "create") return "New " + n;
  return `${n[0].toUpperCase() + n.slice(1)} ${DID[c.action] || c.action}`;
}
export function who(c: Change) {
  const chat = c.chat_name ? `“${c.chat_name}”` : "";
  if (c.by === "reviewer") return chat ? "Fridae's reviewer, from " + chat : "Fridae's reviewer";
  if (c.by === "user") return "You";
  if (c.by === "cleanup") return "Skills cleanup";
  if (c.by.startsWith("ai:") || c.by === "ai") return chat ? `${c.chat_ai || "An AI"} in ${chat}` : "An AI in a chat";
  return c.by;
}
const FOUND: Record<string, string> = { secret: "it may hold a secret", injection: "it reads like instructions to an AI", exfil: "it sends data to a web address" };

export function History() {
  changed.use();
  useEffect(() => { if (!asked) { asked = true; load(); } }, []);
  const undone = new Set(changes.map((c) => c.undoes).filter(Boolean) as string[]);
  return (
    <Group id="set-history" find="history undo changes ledger" title="Change history" act={<span class="hi-sub">Every change to your notes, rules and skills</span>}>
      {loaded && !changes.length && <div class="sr"><p class="sub hi-none">Nothing has changed yet. When Fridae or an AI saves a note, rule or skill, it shows here with a way to undo it.</p></div>}
      {changes.length > 0 && <div class="sg-list hi-list">
        {changes.map((c) => {
          const f = (Array.isArray(c.flag) ? c.flag : []).filter((k) => FOUND[k]), gone = undone.has(c.id);
          const canUndo = c.action !== "undo" && !gone, canOpen = c.kind !== "profile" && c.action !== "trash" && !(gone && c.action === "create");
          return (
            <div class={"sk-row hi-row" + (gone ? " undone" : "")} data-id={c.id} key={c.id}>
              <b><span>{title(c)}</span></b>
              <div class="hi-acts">{canOpen && <button class="pill sm" title="Open it" onClick={() => open(c)}>Open</button>}{canUndo && <button class="pill sm" disabled={busy === c.id} title="Put back what was there before" onClick={() => undo(c)}>Undo</button>}</div>
              <small>{f.length > 0 && <span class="hi-flag">Fridae flagged this</span>}{[what(c), who(c), ...f.map((k) => FOUND[k]), gone ? "undone" : "", ago(c.at)].filter(Boolean).join(" · ")}</small>
              {note[c.id] && <p class="hi-note" role="status">{note[c.id]}</p>}
            </div>
          );
        })}
      </div>}
      {changes.length > 0 && more && <div class="sr hi-more-row"><button class="linkish hi-more" disabled={busy === "older"} onClick={older}>Show older changes</button></div>}
      <div class="sr" hidden={!err}><p class="sub sk-err" role="status">{err}</p></div>
    </Group>
  );
}
