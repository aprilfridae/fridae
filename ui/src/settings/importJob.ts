/* Import chats: what the page says and works out from what a computer has and how an import is going. */
export type Source = { id: string; name: string; there: boolean };
export type Row = { id: string; name: string; origin: string; ai: string; updated: number; folder: string; imported: string | null };
export type Folder = { path: string; name: string; there: boolean; project: string | null };
export type Listed = { source: string; threads: Row[]; folders: Folder[]; file?: string; file_name?: string };
export type Look = { list?: Listed; busy?: boolean; error?: string };
export type Job = { running: boolean; source: string; total: number; done: number; now: string; chats: { id: string; chat: string }[]; failed: { name: string; error: string }[]; stopped: boolean };
export type Tab = { id: string; label: string; count?: number; title?: string; of: string[] };
export type Place = "own" | "one" | "none";

const TABS = 5; // folders with a tab of their own, before the rest share one
const count = (n: number) => n.toLocaleString("en-US");
export const plural = (n: number, one: string) => `${count(n)} ${n === 1 ? one : one + "s"}`;
export const names = (all: string[]) => all.join(", ").replace(/, ([^,]*)$/, " and $1");
export const fresh = (l?: Listed) => (l?.threads || []).filter((t) => !t.imported);

/* This page reaches a computer through the UI update before its own update does. The app there then answers "not found". */
export function opened(r: any): { sources: Source[]; why: string } {
  if (Array.isArray(r?.sources)) return { sources: r.sources, why: "" };
  return { sources: [], why: r?.error === "not found" ? "Update fridae on this computer to import chats." : r?.error || "Could not look for chats on this computer." };
}

/* What a look came back with. An app that can't be read again keeps what was found before; a newly picked file never does. */
export function landed(was: Look, r: any, picking: boolean): Look {
  if (r?.ok && r.threads) return { list: r };
  if (r?.cancelled) return { list: was.list, error: was.error };
  return was.list && !picking ? { list: was.list, error: undefined } : { error: r?.error || "Those chats could not be read." };
}

/* The sidebar holds the newest chats; search finds every one. */
export function ended(job: Job): string {
  const n = job.chats.length;
  if (!n) return "Nothing was imported." + (job.stopped ? " You stopped it." : "");
  return `${plural(n, "chat")} imported. Find ${n === 1 ? "it" : "them"} in the sidebar or with search.` + (job.stopped ? " You stopped the rest." : "");
}

/* The quiet words at the end of an app's row. */
export function hint(look: Look | undefined, job: Job | null): string {
  if (job?.running) return `${count(job.done)} of ${count(job.total)}`;
  if (look?.error) return "Couldn’t be read";
  if (!look?.list) return "Looking…";
  const n = fresh(look.list).length, all = look.list.threads.length;
  return !all ? "Nothing to import" : !n ? "All imported" : n < all ? `${count(n)} new` : plural(n, "chat");
}

/* A tab for each folder the chats come from, in the order of their newest chat, and one for those without a folder. */
export function tabsOf(rows: Row[], folders: Folder[]): Tab[] {
  const n = new Map<string, number>();
  for (const r of rows) n.set(r.folder, (n.get(r.folder) || 0) + 1);
  if (n.size < 2) return [];
  const all = folders.filter((f) => f.path && n.has(f.path)), loose = n.get("");
  const label = (f: Folder) => {
    const alike = all.some((x) => x !== f && x.name === f.name);
    return alike ? f.path.split(/[\\/]/).filter(Boolean).slice(-2).join("/") : f.name;
  };
  const own = all.length > TABS + 1 ? all.slice(0, TABS) : all, rest = all.slice(own.length);
  const tabs: Tab[] = own.map((f) => ({ id: "f:" + f.path, label: label(f), count: n.get(f.path)!, title: f.path, of: [f.path] }));
  if (rest.length) tabs.push({ id: "rest", label: "Other", count: rest.reduce((t, f) => t + n.get(f.path)!, 0), title: plural(rest.length, "more folder"), of: rest.map((f) => f.path) });
  if (loose) tabs.push({ id: "none", label: "No folder", count: loose, of: [""] });
  return [{ id: "all", label: "All", of: [] }, ...tabs];
}

export function seen(rows: Row[], folders: Folder[], tabs: Tab[], tab: string, query: string): Row[] {
  const of = tabs.find((t) => t.id === tab && t.of.length)?.of, words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  if (!of && !words.length) return rows;
  const by = new Map(folders.map((f) => [f.path, f.name]));
  return rows.filter((r) => (!of || of.includes(r.folder)) && words.every((w) => `${r.name} ${by.get(r.folder) || ""}`.toLowerCase().includes(w)));
}

/* One button: the chats that are ticked, else every chat the list has now. */
export const button = (picked: number, shown: number) =>
  picked ? "Import " + plural(picked, "chat") : shown > 1 ? "Import all " + count(shown) : shown ? "Import 1 chat" : "Import";

export function outcome(rows: Row[], folders: Folder[], place: Place, project = ""): string {
  const one = rows.length === 1;
  if (place === "one") return `${one ? "It goes" : "They all go"} to ${project}.`;
  if (place === "none") return `${one ? "It stays" : "They stay"} outside projects.`;
  const by = new Map(folders.map((f) => [f.path, f])), added = new Map<string, string>();
  let loose = 0;
  for (const r of rows) {
    const f = by.get(r.folder);
    if (!f?.path || !f.there) loose++;
    else if (!f.project) added.set(f.path, f.name);
  }
  const n = added.size, said: string[] = [];
  if (n) said.push(`Adds ${plural(n, "project")}${n > 3 ? "" : ": " + names([...added.values()])}.`);
  if (loose) said.push(`${plural(loose, "chat")} without a folder ${loose === 1 ? "stays" : "stay"} outside projects.`);
  return said.join(" ") || `${one ? "It" : "Each chat"} goes to its folder’s project.`;
}

/* The sentence an error starts with. What the system said after it is for the details. */
export function plainly(error: string): string {
  const end = error.indexOf(": ");
  return end < 0 ? error : error.slice(0, end) + ".";
}

/* Every chat it tried counts as done. One failure more than that is the run itself, and this is why it broke off. */
export const broke = (job: Job): string => (job.chats.length + job.failed.length > job.done ? job.failed[job.failed.length - 1]?.error || "" : "");

export const again = (came: number, lost: number) => (came ? `The others are fine. Try ${lost === 1 ? "this one" : "these"} again.` : "Check the details before trying again.");

/* An export file keeps its chats in any order, so the list says which one is the latest. */
export function newest(job: Job, l?: Listed): string {
  const when = new Map((l?.threads || []).map((t) => [t.id, t.updated]));
  return job.chats.reduce((a, b) => ((when.get(b.id) || 0) > (when.get(a.id) || 0) ? b : a)).chat;
}

/* Without a folder that is still there, or a project to put them in, chats stay outside projects: one is never picked for them. */
export const placeOf = (wish: Place, own: boolean, project: boolean): Place => ((wish === "own" && !own) || (wish === "one" && !project) ? "none" : wish);
