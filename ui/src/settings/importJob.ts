/* Import chats: what the page says about the computer it looks at, and about an import that has ended. */
export type Source = { id: string; name: string; there: boolean };
export type Job = { running: boolean; source: string; total: number; done: number; now: string; chats: { id: string; chat: string }[]; failed: { name: string; error: string }[]; stopped: boolean };

export const plural = (n: number, one: string) => `${n.toLocaleString("en-US")} ${n === 1 ? one : one + "s"}`;

/* This page reaches a computer through the UI update before its own update does. The app there then answers "not found". */
export function opened(r: any): { sources: Source[]; why: string } {
  if (Array.isArray(r?.sources)) return { sources: r.sources, why: "" };
  return { sources: [], why: r?.error === "not found" ? "Update fridae on this computer to import chats." : r?.error || "Could not look for chats on this computer." };
}

/* The sidebar holds the newest chats; search finds every one. */
export function ended(job: Job): string {
  const n = job.chats.length;
  if (!n) return "Nothing was imported." + (job.stopped ? " You stopped it." : "");
  return `${plural(n, "chat")} imported. Find ${n === 1 ? "it" : "them"} in the sidebar or with search.` + (job.stopped ? " You stopped the rest." : "");
}
