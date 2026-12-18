/* Shorts library, in-progress chats and composition drafts. */
import { api, TOKEN } from "../api";
import { cell, store, type Chat } from "../store";
import { baseName } from "../project/kind";
import { inScope, type Scope, type Voice } from "./model";

type Quality = { passed?: boolean; ok?: boolean; notes?: string[]; problems?: string[] };
export type Card = {
  id: string; project?: string; title?: string; guide_name?: string; guide_id?: string;
  video?: string; learned_note?: string; caption?: string; checks?: Quality;
  voice_model?: string; voice_tone?: string; agent?: string; folder?: string; style?: string;
  duration?: number; created?: string; mtime?: number; caption_text?: string; check?: Quality;
};
export function qualityPassed(c: Card): boolean {
  const check = c.check || c.checks;
  return check?.passed ?? check?.ok ?? false;
}
export const lib = cell(new Map<string, Card>());
export function upsert(card: Card | null | undefined) {
  if (!card?.id) return false;
  const had = lib.get().get(card.id);
  if (had && (had.mtime || 0) >= (card.mtime || 0)) return false;
  lib.get().set(card.id, card); lib.poke();
  return true;
}
export const libraryError = cell(""), libraryLoading = cell(false);
export async function loadPromos() {
  if (libraryLoading.get()) return;
  libraryLoading.set(true);
  try {
    const r = await api("/api/shorts");
    if (!Array.isArray(r.cards)) throw Error("Could not load shorts.");
    r.cards.forEach(upsert);
    libraryError.set("");
  } catch { libraryError.set("Could not load shorts."); }
  finally { libraryLoading.set(false); }
}

type PromoChat = { agent: string; title: string; at: number; project?: string; previous?: string[] };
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
export const scope = cell<Scope>("all");
const visible = (x: {agent?: string; project?: string}) => inScope(scope.get(), store.get().nav, x.agent, x.project || promoProj(x.agent));
export const chatKnown = (id?: string) => promoProj(id) !== null;

export const styleName = (s?: string) => { const t = String(s || "").replace(/-/g, " "); return t ? t.charAt(0).toUpperCase() + t.slice(1) : t; };
export const promoLen = (secs?: number) => { const s = Math.round(Number(secs) || 0); return s ? `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}` : ""; };
export const promoWhen = (c: Card) => Date.parse(c.created || "") || (c.mtime || 0) * 1000;

const VIDEO = ["mp4", "mov", "mkv", "webm"], AUDIO = ["mp3", "wav", "m4a", "ogg"];
const ext = (p: string) => (/\.([A-Za-z0-9]+)$/.exec(p) || ["", ""])[1].toLowerCase();
export const form = cell({
  clips: [] as string[], music: "", references: [] as string[], guide: "", learn: true, length: 30,
  target: null as string | null, options: null as Voice | null, brief: "", voice: "", mute: false, msg: "", msgUntil: 0,
});
export const setForm = (patch: Partial<ReturnType<typeof form.get>>) => form.set({ ...form.get(), ...patch });
export function prNote(text: string) { setForm({ msg: text, msgUntil: Date.now() + 5000 }); setTimeout(() => form.poke(), 5100); }

export const guideDraft = cell({ text: "", references: [] as string[], name: "", learn: true });
export function addPaths(paths: string[], source?: "new") {
  if (!source && promoPick.get() === "guides" && document.getElementById("pr-form")) {
    const draft = guideDraft.get();
    guideDraft.set({ ...draft, references: [...new Set([...draft.references, ...paths.filter(p => VIDEO.includes(ext(p)))])] });
    document.getElementById("pr-form")?.classList.remove("drop");
    return;
  }
  if (!source && paths.length) promoPick.set("new");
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
export const herePromos = (): Card[] => [...lib.get().values()].filter(visible).sort((a, b) => promoWhen(b) - promoWhen(a) || (b.mtime || 0) - (a.mtime || 0));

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
export const completed = (x: PromoChat) => [...lib.get().values()].find(c => c.agent === x.agent && !x.previous?.includes(c.id));
export function makingNow(): PromoChat[] {
  return prChats.get().filter(x => !completed(x) && visible(x)).reverse();
}
export function chatState(p: Chat | undefined, at: number) {
  // The start response can arrive before the chat's first live event. An existing
  // target can still have last turn's "Done" or "Stopped" status here.
  if (!p?.busy && Date.now() - at < 10000) return "Starting";
  if (!p) return "Closed";
  if (p.busy) return "Working" + (p.now ? " · " + p.now : "");
  return p.last === "Needs you" || p.last === "Needs attention" || p.last === "Stopped" ? p.last : p.started ? "Waiting" : "Starting";
}
export function pickNow(): string {
  const k = promoPick.get();
  if (k === "guides" || k === "publish" || k === "new" || (k.startsWith("chat:") && makingNow().some((x) => "chat:" + x.agent === k))) return k;
  const cards = herePromos();
  return k && cards.some((c) => c.id === k) ? k : "new";
}
export const promoName = (c: Card) => c.title || (c.folder ? baseName(c.folder) : c.id || "Short");
export function promoTitle(): string {
  const k = pickNow();
  if (k === "new") return "New short";
  if (k === "guides") return "Style guides";
  if (k === "publish") return "Publish & schedule";
  if (k.startsWith("chat:")) {
    const id = k.slice(5);
    return store.get().chats.find((c) => c.id === id)?.name || prChats.get().find((y) => y.agent === id)?.title || "Short";
  }
  const c = lib.get().get(k);
  return c ? promoName(c) : "Short";
}
export const promoSrc = (c: Card, what: string) => `/media/promo/${encodeURIComponent(c.id || "")}/${what}?t=${TOKEN}&v=${encodeURIComponent(String(c.mtime || c.created || ""))}`;
