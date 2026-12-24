/* What the chat's bar needs of the changes sheet: whether it shows, for which chat, and the diffs asked for ahead. */
import { cell } from "../store";
import { api } from "../api";
import { H } from "../chat/host";
import { findClose } from "../chat/finder";
import { head } from "../chat/Head";
import { isHome } from "../remote/route";
import { later } from "../ui/later";

export const ChangesSheet = later(() => import("./Changes").then((m) => m.ChangesSheet));
export type FileStat = { path: string; old?: string; status: string; add: number | null; del: number | null };
export type TurnChanges = { turn: number; before: string; after: string; files: FileStat[]; more?: number; ask?: string };
export type FileDiff = FileStat & { binary?: boolean; big?: boolean; diff: string };
export type Range = { chat: string; before: string; after: string; whole: boolean };

export const sheet = cell({ open: false, chat: "", pick: 0, n: 0 });
export const listOf = (id: string): TurnChanges[] => (id && H.agents?.get(id)?.changes) || [];
export const chatHasChanges = (id: string) => listOf(id).length > 0;
/** Why a chat with no recorded changes may still have changed files: a turn its project folder was too slow to read. */
export const missedNote = (id: string) => {
  const why = H.agents?.get(id)?.changesMissed;
  return why === "slow" ? "This chat's changes weren't recorded: its project folder took too long to read."
    : why ? "This chat's changes couldn't be recorded." : "";
};

const CACHE_TTL = 120_000, CACHE_MAX_ITEMS = 8, CACHE_MAX_BYTES = 2_000_000;
const diffCache = new Map<string, { files: FileDiff[]; until: number; bytes: number }>();
const inflight = new Map<string, Promise<FileDiff[]>>();
let cacheBytes = 0;

export function cacheUrl(chat: string, before: string, after: string) {
  return `/api/changes?chat=${encodeURIComponent(chat)}&before=${before}&after=${after}`;
}
export function cacheGet(url: string): FileDiff[] | undefined {
  const hit = diffCache.get(url);
  if (!hit) return undefined;
  if (hit.until <= Date.now()) { diffCache.delete(url); cacheBytes -= hit.bytes; return undefined; }
  // Refresh LRU order.
  diffCache.delete(url); diffCache.set(url, hit);
  return hit.files;
}
function cachePut(url: string, files: FileDiff[]) {
  const bytes = files.reduce((n, f) => n + (f.diff?.length || 0), 0);
  if (bytes > CACHE_MAX_BYTES) return;
  const old = diffCache.get(url);
  if (old) { diffCache.delete(url); cacheBytes -= old.bytes; }
  while (diffCache.size >= CACHE_MAX_ITEMS || (diffCache.size > 0 && cacheBytes + bytes > CACHE_MAX_BYTES)) {
    const oldest = diffCache.keys().next().value;
    if (!oldest) break;
    const entry = diffCache.get(oldest)!;
    diffCache.delete(oldest); cacheBytes -= entry.bytes;
  }
  diffCache.set(url, { files, until: Date.now() + CACHE_TTL, bytes });
  cacheBytes += bytes;
}
export function fetchDiff(url: string): Promise<FileDiff[]> {
  const hit = cacheGet(url);
  if (hit) return Promise.resolve(hit);
  const existing = inflight.get(url);
  if (existing) return existing;
  const req = api(url).then((r) => {
    inflight.delete(url);
    if (!r?.ok) throw new Error(r?.error || "The changes couldn't be read.");
    const files: FileDiff[] = r.files || [];
    cachePut(url, files);
    return files;
  }, (err) => {
    inflight.delete(url);
    throw err instanceof Error ? err : new Error("The app didn't answer.");
  });
  inflight.set(url, req);
  return req;
}

export function changesPrefetch(chat: string, pick?: number) {
  const list = listOf(chat);
  if (!list.length) return;
  const idx = pick !== undefined ? (pick >= list.length ? list.length - 1 : pick) : list.length - 1;
  const range = idx < 0 ? { before: list[0].before, after: list[list.length - 1].after } : list[idx] ? { before: list[idx].before, after: list[idx].after } : null;
  if (!range) return;
  const url = cacheUrl(chat, range.before, range.after);
  if (cacheGet(url) || inflight.has(url)) return;
  fetchDiff(url).catch(() => {});
}

function changesOpen(chat: string) {
  const pick = listOf(chat).length - 1, s = sheet.get();
  changesPrefetch(chat, pick);
  findClose(); head.closeConv(); peekGone();
  ChangesSheet.first(() => sheet.set({ open: true, chat, pick, n: s.n + 1 }));
}
export const projectPath = () => H.curProj && !isHome(H.curProj) ? H.curProj : "";
export const changesShown = (s: { open: boolean; chat: string }) => s.open && s.chat === (H.current || "") && (!!projectPath() || chatHasChanges(s.chat));

export const peek = cell({ chat: "", n: 0 });
const PEEK_MS = 5000;
let peekT = 0;
export function changesPeek(chat: string) {
  const s = sheet.get();
  if (chat !== H.current || (s.open && s.chat === chat)) return;
  clearTimeout(peekT);
  const n = peek.get().n + 1;
  peek.set({ chat, n });
  changesPrefetch(chat);
  peekT = window.setTimeout(() => { if (peek.get().n === n) peek.set({ chat: "", n }); }, PEEK_MS);
}
export const peekShown = (k: { chat: string }) => !!k.chat && k.chat === H.current && listOf(k.chat).length > 0;
function peekGone() { clearTimeout(peekT); const k = peek.get(); if (k.chat) peek.set({ chat: "", n: k.n }); }
export function SeeChanges() {
  const k = peek.use();
  return <div class="hf-peek"><button class="see-changes" title="Show what this turn changed" onPointerEnter={() => k.chat && changesPrefetch(k.chat)} onFocus={() => k.chat && changesPrefetch(k.chat)} onClick={() => { const c = k.chat; peekGone(); if (c) changesOpen(c); }}>See changes?</button></div>;
}
export function changesClose(): boolean { const s = sheet.get(); if (s.open) sheet.set({ ...s, open: false }); return s.open; }
export function changesToggle() {
  const s = sheet.get(), id = H.current || "";
  if (s.open && s.chat === id) { changesClose(); return; }
  if (!projectPath() && !chatHasChanges(id)) { H.sayTop?.(missedNote(id) || "This chat hasn't changed any files yet."); return; }
  changesOpen(id);
}
