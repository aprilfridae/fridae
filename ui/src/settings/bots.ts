/* The user's bots: the services they live on, each connected once (app-rs/src/bots). This is the page's copy of how that
   stands, and what each kind needs from the user. For now that is Grok Bot; others are on the branch fridae/more-bots. */
import { api } from "../api";
import { cell } from "../store";

/** `via`: it is connected on a paired computer, which is called `on` */
export type Service = { via?: string; on?: string; id: string; kind: string; name: string; hook: string; hook_key: string; key: boolean; ready: boolean; /** how it hears of a message */ wakes: "hook" | "looks";
  sent: number; heard: number; looked: number; error: string; chat: string; manages: boolean; /** its main bot's name */ main: string; /** signed in to: it is spoken to directly */ direct?: boolean };
export type Bots = { /** the page where the user says yes is open */ signing?: boolean; sign_error?: string; address: string; door: string; /** a Bot for every project */ each: boolean; /** the AI new Bots run on, "" for the service they live on */ start?: string; /** the service new Bots live on */ lead: string; services: Service[] };
/** null until it was asked for, false when this computer's app is older than this page. */
export const bots = cell<Bots | null | false>(null);

export async function askBots(body?: Record<string, unknown>): Promise<any> {
  const r: any = await (body ? api("/api/bots", body) : api("/api/bots")).catch(() => null);
  if (r?.bots) bots.set(r.bots); else if (!body) bots.set(false);
  return r || { ok: false, error: "The app did not answer." };
}

/** Whether projects may have Bots here. (Without a Grok Bot one of the user's AIs is it; an older app has none.) */
export const canBots = (b: Bots | null | false) => !!b;
/** Whether a Grok Bot is connected. */
export const anyBot = (b: Bots | null | false) => !!b && b.services.some((s) => s.ready);
export const serviceOf = (b: Bots | null | false, id: string): Service | null => (b && b.services.find((s) => s.id === id)) || null;
/** The service whose own chat this is, while it is connected. */
export const homeOf = (b: Bots | null | false, chat: string): Service | null => (b && chat && b.services.find((s) => s.chat === chat && s.ready)) || null;

/** How a service stands, in a line. `now` in seconds. */
export function serviceSays(s: Service, now: number): { text: string; dot: "" | "ok" | "live" | "warn"; bad?: boolean } {
  if (s.via && !s.error) return { text: s.ready ? `Connected on ${s.on}, and used from here.` : `${s.on} is no longer paired with this computer.`, dot: s.ready ? "ok" : "warn", bad: !s.ready };
  if (s.error) return { text: s.error, dot: "warn", bad: true };
  if (s.direct) return { text: "Connected. It answers in your projects itself.", dot: "ok" };
  if (!s.ready) return { text: "Not connected yet. Sign in to it.", dot: "" };
  if (!s.via) return { text: "Connected the old way, which is slow. Sign in, and it answers itself.", dot: "warn" };
  return { text: "Connected.", dot: "ok" };
}

/** For who also wants to run fridae from Grok Bot itself: that takes a web address of their own that leads here. */
export const connectorMessage = (address: string) => `Add a custom connector named Fridae: ${address.replace(/\/+$/, "")}/bot/mcp . It takes a bearer token: ask me for it with your secure secret card, never in this chat. With it you can run my app Fridae for me when I ask you to here.`;
