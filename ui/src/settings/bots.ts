/* The user's bots: the services they live on, each connected once (app-rs/src/bots). This is the page's copy of how that
   stands, and what each kind needs from the user. */
import { api } from "../api";
import { cell } from "../store";

export type Service = { id: string; kind: string; name: string; hook: string; hook_key: string; key: boolean; ready: boolean; /** how it hears of a message */ wakes: "hook" | "event" | "looks";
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

type Step = { say: string; copy?: "message" | "link"; open?: (text: string) => string; hook?: boolean };
export type Kind = { id: string; name: string; /** what it gives, or what to know first */ note: string; steps: Step[]; message: (link: string, address: string) => string };

const DO = "Whenever a message from Fridae comes, do what it asks and always end by calling the Fridae tool fridae_reply with its turn.";
/** What the user can connect. The links go in this order: the ones that are woken at once first. */
export const KINDS: Kind[] = [
  { id: "grok", name: "Grok Bot", note: "Woken at once. It makes the projects' Bots itself.", steps: [
      { say: "Send your Bot this message. It adds fridae and makes the routine.", copy: "message", open: (t) => "grokbot://app/v1/prompt?text=" + encodeURIComponent(t) },
      { say: "Open the routine it made and copy its webhook here.", hook: true }],
    /* (at most 1,000 characters: a longer one does not fit the link that opens Grok Bot) */
    message: (link) => `Connect my app Fridae, so you can run it for me and it can hand you work.\n1. Add a custom connector named Fridae, without sign-in: ${link}/mcp . Keep that address secret.\n2. Make a routine named "Fridae" that starts with a webhook. Its instruction: "Fridae sent you a message. ${DO} If the message has a "to", hand it unchanged to your Bot of that name, and create that Bot first when there is none."\n3. Tell me when both are there, so I can copy the routine's webhook URL and key into Fridae.` },
  { id: "dots", name: "ChatGPT dots", note: "Woken at once, once your dot listens for messages.", steps: [
      { say: "In ChatGPT open Plugins, press +, then Add custom MCP server. Paste this link, choose no sign-in, and create it as a plugin.", copy: "link" },
      { say: "Send your dot this message.", copy: "message" }],
    message: () => `Use my Fridae plugin, so you can run it for me and it can hand you work. Subscribe to its event message.created and keep that going for good. Each time it comes, read the message with fridae_inbox. ${DO} Do that now for the messages that already wait.` },
  { id: "duet", name: "Claude Duet", note: "Claude has no way to wake Duet yet. It looks in every few hours, or when you tell it \"Check Fridae\".", steps: [
      { say: "In Claude open Settings, Connectors, press +, then Add custom connector. Paste this link and choose No sign-in.", copy: "link" },
      { say: "Send Duet this message.", copy: "message" }],
    message: () => `Use my Fridae connector, so you can run it for me and it can hand you work. Remember this for good: each time you check on my apps, and whenever I say "Check Fridae", look for messages with fridae_inbox. ${DO} Look now.` },
  { id: "muse", name: "Muse", note: "Muse makes its own connector from a link. It looks in when it checks on things, or when you tell it \"Check Fridae\".", steps: [
      { say: "Send Muse this message.", copy: "message" }],
    message: (link) => `Make a custom connector for my app Fridae, so you can run it for me and it can hand you work. All about it is at ${link} (read that page; ${link}/openapi.json describes it for a program). Keep that address secret. Remember this for good: check it for messages every hour, and whenever I say "Check Fridae". ${DO} Look now.` },
  { id: "other", name: "Another bot", note: "Any bot that can open a link: it reads there how everything goes. With MCP it can take the link ending in /mcp instead.", steps: [
      { say: "Send your bot this message.", copy: "message" },
      { say: "If it can be started by a webhook, put that here, and it is woken at once. Else leave this.", hook: true }],
    message: (link) => `Connect to my app Fridae, so you can run it for me and it can hand you work. Read ${link} and go by it. Keep that address secret. Remember this for good: check it for messages regularly, and whenever I say "Check Fridae". ${DO} Look now.` },
];
export const kindOf = (id: string): Kind => KINDS.find((k) => k.id === id) || KINDS[KINDS.length - 1];
export const linkOf = (address: string, key: string) => `${address.replace(/\/+$/, "")}/bot/${key}`;

/** How a service stands, in a line. `now` in seconds. */
export function serviceSays(s: Service, now: number): { text: string; dot: "" | "ok" | "live" | "warn"; bad?: boolean } {
  if (s.error) return { text: s.error, dot: "warn", bad: true };
  if (!s.ready) return { text: "Waiting to hear from it. Do the steps below.", dot: "" };
  const how = s.wakes === "looks" ? " It looks in by itself." : "";
  if (s.wakes !== "looks" && s.sent > s.heard) return now - s.sent < 300 ? { text: "Working on a message.", dot: "live" } : { text: s.heard ? "Connected. It has yet to answer the last message." : "It took the message but has never answered. Check that fridae is connected there.", dot: s.heard ? "ok" : "warn" };
  return { text: (s.heard ? "Connected." : "Connected, but not tried yet.") + how, dot: "ok" };
}
