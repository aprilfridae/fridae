/* The user's Grok Bot, connected once for the whole app (app-rs/src/grok_bot): the page's copy of how that stands. */
import { api } from "../api";
import { cell } from "../store";

export type Bot = { address: string; hook: string; hook_key: string; key: boolean; ready: boolean; sent: number; heard: number; error: string; door: string; chat: string; manages: boolean;
  /** the main Bot's name, which makes the others */ main?: string; /** a Bot for every project */ each?: boolean };
/** null until it was asked for, false when this computer's app is older than this page. */
export const grokBot = cell<Bot | null | false>(null);

export async function askBot(body?: Record<string, unknown>): Promise<any> {
  const r: any = await (body ? api("/api/grok-bot", body) : api("/api/grok-bot")).catch(() => null);
  if (r?.bot) grokBot.set(r.bot); else if (!body) grokBot.set(false);
  return r || { ok: false, error: "The app did not answer." };
}

/** Whether the Bot itself answers in this chat: its own one, while it is connected. */
export const botChat = (b: Bot | null | false, chat: string) => !!b && b.ready && !!chat && b.chat === chat;

/** What the user's Bot is asked to do, so that they need not: add this app, and make the routine that listens to it.
    (At most 1,000 characters: longer ones do not fit the link that opens Grok Bot.) */
export const setupMessage = (address: string) => [
  "Connect my app Fridae, so you can run it for me and it can hand you work.",
  `1. Add a custom connector named Fridae: ${address.replace(/\/+$/, "")}/bot/mcp . It takes a bearer token. Ask me for it with your secure secret card, never in this chat.`,
  '2. Make a routine named "Fridae" that starts with a webhook. Its instruction: "Fridae sent you a message. Read it, do what it asks, and always end by calling the Fridae tool fridae_reply with the turn it came with."',
  "3. Tell me when both are there, so I can copy the routine's webhook URL and key into Fridae.",
].join("\n");
export const botLink = (text: string) => "grokbot://app/v1/prompt?text=" + encodeURIComponent(text);

/** How it stands, in a line. `now` in seconds. */
export function botSays(b: Bot, now: number): { text: string; bad?: boolean; live?: boolean } {
  if (b.error) return { text: b.error, bad: true };
  if (!b.ready) return { text: "Not connected. It has its own computer, a fast browser and the accounts you connected to it. Once it is connected, each of your projects gets a Bot of its own there, which runs its chats." };
  if (b.sent > b.heard) return now - b.sent < 300 ? { text: "Grok Bot has a message and is working on it.", live: true } : { text: b.heard ? "Connected. It has yet to answer the last message." : "Grok Bot took the message but has never answered. Check that the Fridae connector and its key are in Grok Bot." };
  return { text: b.heard ? "Connected." : "Connected, but not tried yet." };
}
