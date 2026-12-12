/* Project review & user-action items derived from store state. */
import { useReducer } from "preact/hooks";
import { TOKEN } from "../api";
import type { Answered, NeedCard, ReviewItem, ReviewReply } from "../store";

const LEAD_CARDS = [
  "Waiting for your answer in the Lead's chat", "The studio run is paused. Resume it in the Lead's chat",
  "Waiting for your answer in Review", "The studio run is paused. Resume it in Review",
];

type Done = Record<string, Answered>;
export type Answer = (id: string, said: string) => void;
export type Thing = { key: string; id: string; path: string; item?: ReviewItem; need?: NeedCard; media: string[]; pics: string[]; said: string | null };

const needCards = (r?: ReviewReply) => (r?.needs || []).filter((c) => !c.auto && !LEAD_CARDS.includes(c.note || ""));
const shown = (done: Done, id: string) => !done[id]?.gone;
export const isClip = (file: string) => /\.(mp4|mov)$/i.test(file);
export const mediaUrl = (r: ReviewReply, id: string, file: string) =>
  `${r.via || ""}/media/review/${encodeURIComponent(r.key)}/${encodeURIComponent(id)}/${encodeURIComponent(file)}?t=${TOKEN}`;

export function needsCount(r: ReviewReply | undefined, done: Done) {
  return (r?.items || []).filter((i) => i.status === "waiting" && !done[i.id] && i.blocking).length + needCards(r).filter((c) => !done[c.id]).length;
}
export function needsStrong(r: ReviewReply | undefined, done: Done) {
  return needCards(r).some((c) => !done[c.id]) || (r?.items || []).some((i) => i.status === "waiting" && !done[i.id] && !!i.blocking);
}
export function runActive(run: any) {
  const done = !!(run?.stages?.length && run.stages.every((s: any) => s.status === "done"));
  return !!(run?.on && !done);
}

export function things(path: string, r: ReviewReply | undefined, done: Done): Thing[] {
  if (!r) return [];
  const said = (id: string) => (done[id] ? done[id].said || "" : null);
  const item = (i: ReviewItem): Thing => {
    const media = i.media || [];
    return { key: `${path}\n${[i.id, i.created, media.join("/"), i.title].join("|")}`, id: i.id, path, item: i, media, pics: media.filter((f) => !isClip(f)).map((f) => mediaUrl(r, i.id, f)), said: said(i.id) };
  };
  const need = (c: NeedCard): Thing => ({ key: `${path}\n${[c.id, c.title, c.note].join("|")}`, id: c.id, path, need: c, media: [], pics: [], said: said(c.id) });
  const items = (r.items || []).filter((i) => (i.status === "waiting" || done[i.id]) && shown(done, i.id));
  return items.filter((i) => i.blocking).map(item).concat(needCards(r).filter((c) => shown(done, c.id)).map(need), items.filter((i) => !i.blocking).map(item));
}

export type Kept = { born: number; open: boolean; note: string; err: string; busy: boolean };
const kept = new Map<string, Kept>();
// The first review snapshot for a project is history. Stamp later additions
// when received, not when the virtual timeline first mounts them.
const loaded = new Set<string>();
export function markReview(path: string, list: Thing[], whole: boolean) {
  const born = loaded.has(path) ? performance.now() : 0;
  loaded.add(path);
  for (const { key } of list) {
    // The box rises as one on first appearance. Only later additions rise separately.
    if (!kept.has(key)) kept.set(key, { born: whole ? 0 : born, open: false, note: "", err: "", busy: false });
  }
  return born;
}
export function useKept(key: string): [Kept, (patch: Partial<Kept>) => void] {
  const [, again] = useReducer((n: number) => n + 1, 0);
  if (!kept.has(key)) kept.set(key, { born: 0, open: false, note: "", err: "", busy: false });
  const set = (patch: Partial<Kept>) => { const now = kept.get(key); if (now) { kept.set(key, { ...now, ...patch }); again(0); } };
  return [kept.get(key)!, set];
}
export function forget(keep: Set<string>) { for (const k of [...kept.keys()]) if (!keep.has(k)) kept.delete(k); }
