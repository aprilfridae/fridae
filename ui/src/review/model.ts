/* What waits for the user on each project (shown at the end of its Lead's chat: Waiting.tsx), worked out from what
   the store holds. */
import { useReducer } from "preact/hooks";
import { TOKEN } from "../api";
import type { Answered, NeedCard, ReviewItem, ReviewReply } from "../store";

/* the Lead's own board cards say the run waits for the user; the box leaves them out (the app writes these words) */
const LEAD_CARDS = ["Waiting for your answer in the Lead's chat", "The studio run is paused. Resume it in the Lead's chat",
  "Waiting for your answer in Review", "The studio run is paused. Resume it in Review"];

type Done = Record<string, Answered>;
/* told to the page when something is answered, so the counts follow */
export type Answer = (id: string, said: string) => void;
/* one thing on the page: finished work to approve (`item`) or a to-do only the user can do (`need`) */
export type Thing = { key: string; id: string; path: string; item?: ReviewItem; need?: NeedCard; media: string[]; pics: string[]; said: string | null };

/* A chat's own card (`auto`: the one the app moves as the chat works, app-rs/src/board.rs track) is never a to-do: it
   is titled with the user's own last message, and when it goes to needs (the reply ended "STATUS: NEEDS YOU: ...", or
   the turn failed) the chat itself already asks, or shows the error with Retry. Only cards put on the board on purpose
   (by an AI with rbx_board, or by the user) are to-dos. */
const needCards = (r?: ReviewReply) => ((r && r.needs) || []).filter((c) => !c.auto && !LEAD_CARDS.includes(c.note || ""));
const shown = (done: Done, id: string) => !done[id] || !done[id].gone;
export const isClip = (file: string) => /\.(mp4|mov)$/i.test(file);
/* a project on another of the user's computers has its pictures there too (`via`: ui/src/remote/route.ts) */
export const mediaUrl = (r: ReviewReply, id: string, file: string) =>
  (r.via || "") + "/media/review/" + encodeURIComponent(r.key) + "/" + encodeURIComponent(id) + "/" + encodeURIComponent(file) + "?t=" + TOKEN;

/* how many things need the user on a project: what its run waits for, and its to-dos. The number on its sidebar row. */
export function needsCount(r: ReviewReply | undefined, done: Done) {
  const waiting = ((r && r.items) || []).filter((i) => i.status === "waiting" && !done[i.id] && i.blocking);
  return waiting.length + needCards(r).filter((c) => !done[c.id]).length;
}

/* a run is stopped until the user answers, or a to-do waits: the sidebar says so on the count */
export function needsStrong(r: ReviewReply | undefined, done: Done) {
  return needCards(r).some((c) => !done[c.id]) || ((r && r.items) || []).some((i) => i.status === "waiting" && !done[i.id] && !!i.blocking);
}
/* a run that is going: started and not through its last stage */
export function runActive(run: any) {
  const done = !!(run && run.stages && run.stages.length && run.stages.every((s: any) => s.status === "done"));
  return !!(run && run.on && !done);
}
/* what a project has on the page: what its run waits for, the to-dos only the user can do, then finished work to
   look at. Something just answered stays as one line until the next refresh after it. */
export function things(path: string, r: ReviewReply | undefined, done: Done): Thing[] {
  if (!r) return [];
  const said = (id: string) => (done[id] ? done[id].said || "" : null);
  const item = (i: ReviewItem): Thing => {
    const media = i.media || [];
    return { key: path + "\n" + [i.id, i.created, media.join("/"), i.title].join("|"), id: i.id, path, item: i, media, pics: media.filter((f) => !isClip(f)).map((f) => mediaUrl(r, i.id, f)), said: said(i.id) };
  };
  const need = (c: NeedCard): Thing => ({ key: path + "\n" + [c.id, c.title, c.note].join("|"), id: c.id, path, need: c, media: [], pics: [], said: said(c.id) });
  const items = (r.items || []).filter((i) => (i.status === "waiting" || done[i.id]) && shown(done, i.id));
  return items.filter((i) => i.blocking).map(item).concat(needCards(r).filter((c) => shown(done, c.id)).map(need), items.filter((i) => !i.blocking).map(item));
}

/* What a thing's box remembers while it is shown, whichever chat is in front: whether it has been shown (its
   entrance plays once), and a change note being written. */
export type Kept = { entered: boolean; open: boolean; note: string; err: string; busy: boolean };
const kept = new Map<string, Kept>();
export function useKept(key: string): [Kept, (patch: Partial<Kept>) => void] {
  const [, again] = useReducer((n: number) => n + 1, 0);
  if (!kept.has(key)) kept.set(key, { entered: false, open: false, note: "", err: "", busy: false });
  const set = (patch: Partial<Kept>) => { const now = kept.get(key); if (now) { kept.set(key, { ...now, ...patch }); again(0); } };
  return [kept.get(key)!, set];
}
export function forget(keep: Set<string>) { for (const k of [...kept.keys()]) if (!keep.has(k)) kept.delete(k); }
