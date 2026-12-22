/* The project's open pull requests, first in the Git tab of Changes. Nothing shows while there are none. */
import { useEffect, useState } from "preact/hooks";
import { api } from "../api";
import { known } from "../chat/appTools";
import { H } from "../chat/host";
import { mergeOf, openPage, plural, sayOf, sizeOf, toneOf, unsettled, type Pull } from "../chat/pull";
import { cell } from "../store";

/* Counts up when the server says a project's requests changed (events.ts). */
const told = cell({ project: "", n: 0 });
export const pullsChanged = (project: string) => told.set({ project, n: told.get().n + 1 });

export function Pulls({ path, merged }: { path: string; merged(): void }) {
  const news = told.use(), [all, setAll] = useState<Pull[]>([]), [more, setMore] = useState(0);
  const [doing, setDoing] = useState(0), [note, setNote] = useState<{ bad: boolean; text: string } | null>(null);
  const open = all.filter((x) => x.state === "open"), waiting = open.some(unsettled);
  const mine = news.project === path ? news.n : 0;
  useEffect(() => {
    let live = true;
    const look = () => api("/api/pulls", { project: path, action: "list" }).then((r) => {
      if (live && r?.ok) { setAll(r.pulls || []); setMore(r.more || 0); }
    }, () => {});
    void look();
    const again = waiting ? setInterval(look, 15_000) : 0;
    return () => { live = false; clearInterval(again); };
  }, [path, mine, waiting]);
  if (!open.length && !note) return null;

  const act = async (x: Pull, action: "merge" | "close" | "wait_no_more", send?: object) => {
    setDoing(x.number); setNote(null);
    const r = await api("/api/pulls", { project: path, action, number: x.number, repo: x.repo, ...send }).catch(() => null);
    setDoing(0);
    setNote(r?.ok ? { bad: false, text: [r.pull?.said, r.pull?.note].filter(Boolean).join(" ") } : { bad: true, text: r?.error || "Could not reach the app. Try again." });
    if (!r?.ok) return;
    setAll((list) => list.map((y) => (y.number === x.number && y.repo === x.repo ? { ...y, ...r.pull } : y)));
    if (r.pull?.state === "merged") merged();
  };
  return (
    <section class="repo-pulls" aria-label="Pull requests">
      <div class="repo-caption"><h3>Pull requests</h3><span>{open.length ? plural(open.length + more, "open", "open") : ""}</span></div>
      {note && <p class={"repo-pull-note" + (note.bad ? " bad" : "")} role={note.bad ? "alert" : "status"}>{note.text}</p>}
      <ul>
        {open.map((x) => {
          const go = mergeOf(x), chat = x.chat && known("chat", x.chat, "") ? x.chat : "";
          const visit = () => (chat ? H.openChatById(chat) : openPage(x.url));
          return (
            <li key={x.repo + x.number}>
              <button class="repo-pull" disabled={!chat && !x.url} title={chat ? "Open its chat" : x.url ? "Open on GitHub" : x.title} onClick={visit}>
                <b>{x.title}</b>
                <small>#{x.number} · <span class={"tr-say " + toneOf(x)}>{sayOf(x)}</span>{sizeOf(x) && " · " + sizeOf(x)}{x.author && !chat ? " · " + x.author : ""}</small>
              </button>
              {/* its chat is gone and it has no page of its own: nowhere else to close it */}
              {!chat && !x.url && <button class="pd-btn sm quiet" disabled={!!doing} onClick={() => void act(x, "close")}>Close</button>}
              {x.auto && <button class="pd-btn sm quiet" disabled={!!doing} onClick={() => void act(x, "wait_no_more")}>Don’t merge</button>}
              {go && <button class="pd-btn sm" disabled={!!doing} onClick={() => void act(x, "merge", go.send)}>
                {doing === x.number ? "Merging…" : x.step === "ready" ? "Merge" : go.name}
              </button>}
            </li>
          );
        })}
      </ul>
    </section>
  );
}
