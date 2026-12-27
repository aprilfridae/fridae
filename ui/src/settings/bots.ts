/* The user's bots: the services they live on, each connected once (app-rs/src/bots). This is the page's copy of how that
   stands, and what each kind needs from the user. For now that is Grok Bot; others are on the branch fridae/more-bots. */
import { api } from "../api";
import { cell } from "../store";

export type Service = { id: string; kind: string; name: string; hook: string; hook_key: string; key: boolean; ready: boolean; /** how it hears of a message */ wakes: "hook" | "looks";
  sent: number; heard: number; looked: number; error: string; chat: string; manages: boolean; /** its main bot's name */ main: string };
export type Bots = { address: string; door: string; /** a Bot for every project */ each: boolean; /** the service new Bots live on */ lead: string; services: Service[] };
/** null until it was asked for, false when this computer's app is older than this page. */
export const bots = cell<Bots | null | false>(null);

export async function askBots(body?: Record<string, unknown>): Promise<any> {
  const r: any = await (body ? api("/api/bots", body) : api("/api/bots")).catch(() => null);
  if (r?.bots) bots.set(r.bots); else if (!body) bots.set(false);
  return r || { ok: false, error: "The app did not answer." };
}

export const serviceOf = (b: Bots | null | false, id: string): Service | null => (b && b.services.find((s) => s.id === id)) || null;
/** The service whose own chat this is, while it is connected. */
export const homeOf = (b: Bots | null | false, chat: string): Service | null => (b && chat && b.services.find((s) => s.chat === chat && s.ready)) || null;

type Step = { say: string; copy?: "message"; open?: (text: string) => string; hook?: boolean };
export type Kind = { id: string; name: string; /** what to know first */ note: string; steps: Step[]; /** at most 1,000 characters: a longer one does not fit the link that opens Grok Bot */ message: (address: string) => string };

/** What the user can connect. */
export const KINDS: Kind[] = [
  { id: "grok", name: "Grok Bot", note: "Your main Bot there makes the projects' Bots, and passes them what is theirs.", steps: [
      { say: "Send your main Bot this message. It adds fridae, makes the routine, and asks you for the key.", copy: "message", open: (t) => "grokbot://app/v1/prompt?text=" + encodeURIComponent(t) },
      { say: "Open the routine it made and copy its webhook here.", hook: true }],
    message: (address) => `Connect my app Fridae, so you can run it for me and it can hand you work.\n1. Add a custom connector named Fridae: ${address.replace(/\/+$/, "")}/bot/mcp . It takes a bearer token. Ask me for it with your secure secret card, never in this chat.\n2. Make a routine named "Fridae" that starts with a webhook. Its instruction: "Fridae sent you a message. If it has a "to", hand it unchanged to my Bot of that name, and create that Bot first when there is none, with its "brief" as its job. Else do what it asks. Whoever does it always ends by calling the Fridae tool fridae_reply with its turn."\n3. Tell me when both are there, so I can copy the routine's webhook URL and key into Fridae.` },
];
export const kindOf = (id: string): Kind => KINDS.find((k) => k.id === id) || KINDS[0];

/** How a service stands, in a line. `now` in seconds. */
export function serviceSays(s: Service, now: number): { text: string; dot: "" | "ok" | "live" | "warn"; bad?: boolean } {
  if (s.error) return { text: s.error, dot: "warn", bad: true };
  if (!s.ready) return { text: "Waiting to hear from it. Do the steps below.", dot: "" };
  const how = s.wakes === "looks" ? " It looks in by itself." : "";
  if (s.wakes !== "looks" && s.sent > s.heard) return now - s.sent < 300 ? { text: "Working on a message.", dot: "live" } : { text: s.heard ? "Connected. It has yet to answer the last message." : "It took the message but has never answered. Check that fridae is connected there.", dot: s.heard ? "ok" : "warn" };
  return { text: (s.heard ? "Connected." : "Connected, but not tried yet.") + how, dot: "ok" };
}
