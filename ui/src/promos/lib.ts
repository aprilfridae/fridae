/* Promos state: finished promo library, in-progress promo chats, form state, and sidebar selection. */
import { api, TOKEN } from "../api";
import { cell, store, type Chat } from "../store";
import { baseName } from "../project/kind";

export type Card = { id: string; agent?: string; folder?: string; style?: string; duration?: number; created?: string; mtime?: number; caption_text?: string; check?: any };
export const lib = cell(new Map<string, Card>());
export function upsert(card: Card | null | undefined) {
  if (!card?.id) return false;
  const had = lib.get().get(card.id);
  if (had && (had.mtime || 0) >= (card.mtime || 0)) return false;
  lib.get().set(card.id, card); lib.poke();
  return true;
}
export async function loadPromos() { try { const r = await api("/api/promos"); (r.cards || []).forEach(upsert); } catch {} }

type PromoChat = { agent: string; title: string; at: number };
let first: PromoChat[] = [];
try { first = JSON.parse(localStorage.getItem("promo-chats") || "[]").filter((x: any) => typeof x?.agent === "string"); } catch {}
export const prChats = cell(first);
export function setChats(list: PromoChat[]) { try { localStorage.setItem("promo-chats", JSON.stringify(list.slice(-30))); } catch {} prChats.set(list); }

export function promoProj(agent?: string): string | null {
  if (!agent) return null;
  const s = store.get(), p = s.chats.find((x) => x.id === agent);
  if (p) return p.project;
  const c = (s.saved.chats || []).find((x: any) => x.id === agent);
  return c ? c.project || "" : null;
}
const promoHere = (agent?: string) => { const k = promoProj(agent); return k === null || k === "" || k === (store.get().nav.proj || ""); };
export const chatKnown = (id?: string) => promoProj(id) !== null;

export const styleName = (s?: string) => { const t = String(s || "").replace(/-/g, " "); return t ? t.charAt(0).toUpperCase() + t.slice(1) : t; };
export const promoLen = (secs?: number) => { const s = Math.round(Number(secs) || 0); return s ? `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}` : ""; };
export const promoWhen = (c: Card) => Date.parse(c.created || "") || (c.mtime || 0) * 1000;

const VIDEO = ["mp4", "mov", "mkv", "webm"], AUDIO = ["mp3", "wav", "m4a", "ogg"];
const ext = (p: string) => (/\.([A-Za-z0-9]+)$/.exec(p) || ["", ""])[1].toLowerCase();
export const form = cell({ clips: [] as string[], music: "", reference: "", style: "", length: 30, project: null as string | null, forProj: null as string | null, brief: "", voice: "", mute: false, msg: "", msgUntil: 0 });
export const setForm = (patch: Partial<ReturnType<typeof form.get>>) => form.set({ ...form.get(), ...patch });
export function prNote(text: string) { setForm({ msg: text, msgUntil: Date.now() + 5000 }); setTimeout(() => form.poke(), 5100); }

export function addPaths(paths: string[]) {
  if (paths.length) promoPick.set("new");
  const f = form.get(), clips = f.clips.slice(); let music = f.music, skipped = 0;
  document.getElementById("pr-form")?.classList.remove("drop");
  for (const p of paths) {
    const x = ext(p);
    if (VIDEO.includes(x)) { if (!clips.includes(p)) clips.push(p); }
    else if (AUDIO.includes(x) && !music) music = p;
    else skipped++;
  }
  setForm({ clips, music });
  if (skipped) prNote(`${skipped === 1 ? "One file was" : skipped + " files were"} left out: only videos can be clips, and one music file.`);
}

export const promoPick = cell("");
export const herePromos = (): Card[] => [...lib.get().values()].filter((c) => promoHere(c.agent)).sort((a, b) => promoWhen(b) - promoWhen(a) || (b.mtime || 0) - (a.mtime || 0));

export function dayGroups(cards: Card[], now: number): [string, Card[]][] {
  const day = (t: number) => { const d = new Date(t); d.setHours(0, 0, 0, 0); return d.getTime(); }, today = day(now), groups: [string, Card[]][] = [];
  for (const c of cards) {
    const t = promoWhen(c), d = t ? day(t) : 0;
    const label = !d ? "Earlier" : d === today ? "Today" : Math.round((today - d) / 86400000) === 1 ? "Yesterday"
      : new Date(d).toLocaleDateString([], { weekday: "short", day: "numeric", month: "short", year: new Date(d).getFullYear() === new Date(now).getFullYear() ? undefined : "numeric" });
    if (!groups.length || groups[groups.length - 1][0] !== label) groups.push([label, []]);
    groups[groups.length - 1][1].push(c);
  }
  return groups;
}
export function makingNow(): PromoChat[] {
  const madeBy = new Set([...lib.get().values()].map((c) => c.agent).filter(Boolean));
  return prChats.get().filter((x) => !madeBy.has(x.agent) && promoHere(x.agent)).reverse();
}
export function chatState(p?: Chat) {
  if (!p) return "Closed";
  if (p.busy) return "Working" + (p.now ? " · " + p.now : "");
  return p.last === "Needs you" || p.last === "Needs attention" || p.last === "Stopped" ? p.last : p.started ? "Finished without a promo" : "Starting";
}
export function pickNow(): string {
  const k = promoPick.get();
  if (k === "new" || (k.startsWith("chat:") && makingNow().some((x) => "chat:" + x.agent === k))) return k;
  const cards = herePromos();
  return k && cards.some((c) => c.id === k) ? k : cards.length ? cards[0].id : "new";
}
export const promoName = (c: Card) => (c.folder ? baseName(c.folder) : c.id || "Promo");
export function promoTitle(): string {
  const k = pickNow();
  if (k === "new") return "New promo";
  if (k.startsWith("chat:")) {
    const id = k.slice(5);
    return store.get().chats.find((c) => c.id === id)?.name || prChats.get().find((y) => y.agent === id)?.title || "Promo";
  }
  const c = lib.get().get(k);
  return c ? promoName(c) : "Promo";
}
export const promoSrc = (c: Card, what: string) => `/media/promo/${encodeURIComponent(c.id || "")}/${what}?t=${TOKEN}&v=${encodeURIComponent(String(c.mtime || c.created || ""))}`;
