/* The last "Project folder" / "New worktree" choice for each project (see Tree.tsx), so a project worked on in
   worktrees keeps starting chats in one. Kept apart so the new-chat code can read it without the composer. */
const KEY = "fridae.worktree";

function prefs(): Record<string, boolean> {
  try { const v = JSON.parse(localStorage.getItem(KEY) || "{}"); return v && typeof v === "object" ? v : {}; } catch { return {}; }
}

export const wantsTree = (proj: string) => !!proj && prefs()[proj] === true;

export function setTreePref(proj: string, on: boolean) {
  const all = prefs();
  if (on) all[proj] = true; else delete all[proj];
  try { localStorage.setItem(KEY, JSON.stringify(all)); } catch {}
}
