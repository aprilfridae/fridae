/* The user's bots: the services they live on, each connected once (app-rs/src/bots). This is the page's copy of how that
   stands, and what each kind needs from the user. For now that is Grok Bot; others are on the branch fridae/more-bots. */
import { api } from "../api";
import { cell } from "../store";

/** `via`: it is connected on a paired computer, which is called `on` */
export type Service = { via?: string; on?: string; id: string; kind: string; name: string; hook: string; hook_key: string; key: boolean; ready: boolean; /** how it hears of a message */ wakes: "hook" | "looks";
  sent: number; heard: number; looked: number; error: string; chat: string; manages: boolean; /** its main bot's name */ main: string };
export type Bots = { address: string; door: string; /** a Bot for every project */ each: boolean; /** the service new Bots live on */ lead: string; services: Service[] };
/** null until it was asked for, false when this computer's app is older than this page. */
export const bots = cell<Bots | null | false>(null);

export async function askBots(body?: Record<string, unknown>): Promise<any> {
  const r: any = await (body ? api("/api/bots", body) : api("/api/bots")).catch(() => null);
  if (r?.bots) bots.set(r.bots); else if (!body) bots.set(false);
  return r || { ok: false, error: "The app did not answer." };
}

/** Whether a Grok Bot is connected: without one the page has no Bots, but for the row in Settings that connects it. */
export const anyBot = (b: Bots | null | false) => !!b && b.services.some((s) => s.ready);
export const serviceOf = (b: Bots | null | false, id: string): Service | null => (b && b.services.find((s) => s.id === id)) || null;
/** The service whose own chat this is, while it is connected. */
export const homeOf = (b: Bots | null | false, chat: string): Service | null => (b && chat && b.services.find((s) => s.chat === chat && s.ready)) || null;

type Step = { say: string; copy?: "message"; open?: (text: string) => string; hook?: boolean };
export type Kind = { id: string; name: string; /** what to know first */ note: string; steps: Step[]; /** at most 1,000 characters: a longer one does not fit the link that opens Grok Bot */ message: (address: string) => string };

/** What the user can connect. */
export const KINDS: Kind[] = [
  { id: "grok", name: "Grok Bot", note: "Two steps, once. Your other computers can then use it with one press.", steps: [
      { say: "Send your main Bot this message. It makes a routine that fridae can start.", copy: "message", open: (t) => "grokbot://app/v1/prompt?text=" + encodeURIComponent(t) },
      { say: "Open that routine in Grok Bot and copy its webhook URL and key here.", hook: true }],
    message: () => `Make a new routine named "Fridae" that starts with a webhook. Its instruction, word for word: "My app Fridae sent you work in the message that started you. Do what it asks yourself, now and in the quickest way. Then answer the way its "then" says." Don't run it yet, and don't write the webhook's key in this chat: I copy it from the routine. Tell me when it is there.` },
];
export const kindOf = (id: string): Kind => KINDS.find((k) => k.id === id) || KINDS[0];

/** How a service stands, in a line. `now` in seconds. */
export function serviceSays(s: Service, now: number): { text: string; dot: "" | "ok" | "live" | "warn"; bad?: boolean } {
  if (s.via && !s.error) return { text: s.ready ? `Connected on ${s.on}, and used from here.` : `${s.on} is no longer paired with this computer.`, dot: s.ready ? "ok" : "warn", bad: !s.ready };
  if (s.error) return { text: s.error, dot: "warn", bad: true };
  if (!s.ready) return { text: "Waiting to hear from it. Do the steps below.", dot: "" };
  const how = s.wakes === "looks" ? " It looks in by itself." : "";
  if (s.wakes !== "looks" && s.sent > s.heard) return now - s.sent < 300 ? { text: "Working on a message.", dot: "live" } : { text: s.heard ? "Connected. It has yet to answer the last message." : "It took the message but has never answered. Check that fridae is connected there.", dot: s.heard ? "ok" : "warn" };
  return { text: (s.heard ? "Connected." : "Connected, but not tried yet.") + how, dot: "ok" };
}

/** For who also wants to run fridae from Grok Bot itself: that takes a web address of their own that leads here. */
export const connectorMessage = (address: string) => `Add a custom connector named Fridae: ${address.replace(/\/+$/, "")}/bot/mcp . It takes a bearer token: ask me for it with your secure secret card, never in this chat. With it you can run my app Fridae for me when I ask you to here.`;
