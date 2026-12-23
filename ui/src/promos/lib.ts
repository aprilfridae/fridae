/* The Shorts library: every finished short the server knows, and how each one is named, dated and played. */
import { api, TOKEN, withToken } from "../api";
import { at } from "../remote/route";
import { eligibleDrafts, pairedCard, restoreDrafts, type Delivery } from "./drafts";
import { cell, store } from "../store";
import type { Schedule } from "./model";
import { baseName } from "../project/kind";
import { quiet } from "../util";

type Quality = { passed?: boolean; ok?: boolean; notes?: string[]; problems?: string[] };
export type CardBeat = { id?: string; time: number; label: string };
export type CardVersion = { revision: number; created?: string; summary?: string };
export type Card = {
  delivery?: Delivery; remote?: {machine:string; id:string}; poster?: string;
  id: string; project?: string; title?: string; guide_name?: string; guide_id?: string;
  video?: string; learned_note?: string; caption?: string; checks?: Quality;
  voice_model?: string; voice_tone?: string; agent?: string; folder?: string; style?: string;
  duration?: number; created?: string; mtime?: number; caption_text?: string; check?: Quality;
  source?: string; clips?: string[]; revision?: number; production_id?: string;
  summary?: string; user_note?: string; beats?: CardBeat[]; versions?: CardVersion[];
  review?: Record<string, string>;
};
export function qualityPassed(c: Card): boolean {
  const check = c.check || c.checks;
  return check?.passed ?? check?.ok ?? false;
}
export const lib = cell(new Map<string, Card>());
export const libRev = cell(0);
// Old desktop builds can retain cards after their source folder disappears.
// A broken thumbnail alone proves nothing. Probe only failed covers and retry
// missing pairs on the next library load. Never modify the files or schedule.
const missing = new WeakSet<Card>();
export async function checkMissing(c: Card) {
  const gone = async (part: string) => {
    try { return (await fetch(promoSrc(c, part), { method: "HEAD", cache: "no-store" })).status === 404; }
    catch { return false; }
  };
  const absent = await gone("cover") && await gone("video");
  if (lib.get().get(c.id) !== c || absent === missing.has(c)) return;
  if (absent) missing.add(c); else missing.delete(c);
  lib.poke();
}

// A legacy server without Delete can still remove an unscheduled revision
// from this device. A new render, or any post on the schedule, takes priority.
const hidden = new WeakSet<Card>();
const hideKey = (c: Card) => "shorts-hidden:" + c.id;
const version = (c: Card) => c.delivery?.url || JSON.stringify([c.created, c.mtime, c.revision]);
export function hideLocal(c: Card, hide: boolean) {
  if (lib.get().get(c.id) !== c) return false;
  try {
    if (hide) { localStorage.setItem(hideKey(c), version(c)); hidden.add(c); }
    else { localStorage.removeItem(hideKey(c)); hidden.delete(c); }
    lib.poke();
    return true;
  } catch { return false; }
}

export function useGallery(items: Schedule[]) {
  const cards = lib.use();
  let shown = cards;
  for (const [id, c] of cards) {
    if (!(missing.has(c) || hidden.has(c)) || items.some(x => x.short_id === id)) continue;
    if (shown === cards) shown = new Map(cards);
    shown.delete(id);
  }
  return shown;
}

export function upsert(card: Card | null | undefined, batch=false) {
  if (!card?.id) return false;
  const had = lib.get().get(card.id);
  if (had && (card.delivery ? had.delivery?.url === card.delivery.url : (had.mtime || 0) >= (card.mtime || 0))) return false;
  try { if (localStorage.getItem(hideKey(card)) === version(card)) hidden.add(card); } catch {}
  lib.get().set(card.id, card);
  if (!batch && !card.delivery) syncDrafts();
  libRev.set(libRev.get() + 1);
  lib.poke();
  return true;
}
export const libraryError = cell(""), libraryLoading = cell(false);
// Native cards win over chat links to the same file. Drafts never become
// schedule targets; changes to chat history do not replace the native library.
export function syncDrafts() {
  const projects=store.get().projects;
  const drafts=eligibleDrafts(projects,lib.get().values());
  const keep=new Set(drafts.map(d=>d.id));
  for (const c of drafts) upsert(c);
  for (const c of lib.get().values()) if (c.delivery && !keep.has(c.id)) {
    lib.get().delete(c.id); libRev.set(libRev.get()+1); lib.poke();
  }
}

let peerLoad=0;
export async function loadPaired() {
  const seq=++peerLoad;
  const active=store.get().machines.filter(m=>m.online &&
    !store.get().projects.some(p=>p.machine===m.id && p.plugin_access?.shorts===false));
  const keep=new Set(active.map(m=>m.id));
  const prune=(drop:(c:Card)=>boolean)=>{
    let removed=false;
    for (const c of lib.get().values()) if(c.remote && drop(c)) { lib.get().delete(c.id);removed=true; }
    if (removed) { libRev.set(libRev.get()+1);lib.poke(); }
  };
  prune(c=>!keep.has(c.remote!.machine));
  syncDrafts();
  await Promise.all(active.map(async m=>{
    const result=await quiet(at(m.id,"/api/shorts"));
    if (seq!==peerLoad || !Array.isArray(result?.cards)) return;
    const ids=new Set<string>();
    for (const raw of result.cards) {
      const c=pairedCard(m.id,raw);
      if (!c) continue;
      ids.add(c.id); upsert(c,true);
      const current=lib.get().get(c.id);
      if (current && missing.has(current)) void checkMissing(current);
    }
    prune(c=>c.remote!.machine===m.id && !ids.has(c.id));
    syncDrafts();
  }));
}

export async function loadPromos() {
  if (libraryLoading.get()) return;
  libraryLoading.set(true);
  restoreDrafts(store.get().projects);
  syncDrafts();
  try {
    const r = await api("/api/shorts");
    if (!Array.isArray(r.cards)) throw Error("Could not load shorts.");
    const keep = new Set<string>();
    for (const c of r.cards) { if (c?.id) keep.add(c.id); upsert(c,true); }
    for (const c of lib.get().values()) if (missing.has(c) && keep.has(c.id)) void checkMissing(c);
    let removed = false;
    for (const id of [...lib.get().keys()]) {
      const c=lib.get().get(id);
      if (!c?.remote && !c?.delivery && !keep.has(id)) { lib.get().delete(id); removed = true; }
    }
    if (removed) { libRev.set(libRev.get() + 1); lib.poke(); }
    syncDrafts();
    libraryError.set("");
  } catch { libraryError.set("Could not load shorts."); }
  finally { libraryLoading.set(false); }
}

function promoProj(agent?: string): string | null {
  if (!agent) return null;
  const s = store.get(), p = s.chats.find((x) => x.id === agent);
  if (p) return p.project;
  const c = (s.saved.chats || []).find((x: any) => x.id === agent);
  return c ? c.project || "" : null;
}
export const chatKnown = (id?: string) => promoProj(id) !== null;

export const styleName = (s?: string) => { const t = String(s || "").replace(/-/g, " "); return t ? t.charAt(0).toUpperCase() + t.slice(1) : t; };
export const promoLen = (secs?: number) => { const s = Math.round(Number(secs) || 0); return s ? `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}` : ""; };
export const formatTimestamp = (secs: number) => {
  const s = Math.max(0, Math.floor(Number(secs) || 0));
  return `${String(Math.floor(s / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
};
export const cardSourceLabel = (c: Card) =>
  c.guide_name || (c.source === "original" || c.production_id ? "Original" : styleName(c.style) || "Short");
export const promoWhen = (c: Card) => Date.parse(c.created || "") || (c.mtime || 0) * 1000;

export const promoName = (c: Card) => c.title || (c.folder ? baseName(c.folder) : c.id || "Short");
export function promoSrc(c: Card, what: string) {
  if (c.delivery) return what === "video" ? withToken(c.delivery.url) : c.poster || "";
  const path=at(c.remote?.machine || "", "/media/promo/" + encodeURIComponent(c.remote?.id || c.id || "") + "/" + what);
  return path + "?t=" + TOKEN + "&v=" + encodeURIComponent(String(c.mtime || c.created || ""));
}
