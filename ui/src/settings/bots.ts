/* The user's bots: the services they live on, each connected once (app-rs/src/bots). This is the page's copy of how that
   stands, and what each kind needs from the user. That is Grok Bot, ChatGPT dots, any other bot that can open a link, and any
   program on this computer that speaks the Agent Client Protocol. */
import { api } from "../api";
import { hasEngine } from "../bots/page";
import { machineOf } from "../remote/route";
import { cell } from "../store";

/** One way to sign in to a program: a `command` for a terminal, `keys` to fill in, or a page that it opens by itself. */
export type Way = { id: string; name: string; says: string; command: string; keys: string[] };
/** A Bot that is a program on this computer. `command`: one the user named; `mark`: its drawing; `page`: where they sign in, while it waits; `has`: the keys it got */
export type Program = { id: string; version: string; mark: string | null; command: string; busy: boolean; page: { url: string; says: string } | null; how: Way[]; has: string[] };
/** One that can be connected. `needs`: what has to be on this computer first */
export type Offer = { id: string; name: string; about: string; mark: string | null; needs: string; have: boolean };
/** The user's Muse. `pairing`: Bluetooth that is open for their phone, `on` a computer of theirs ("" for this one) */
export type MuseOwn = { token: boolean; paired: boolean; up: boolean; pairing: { state: "opening" | "open" | "phone" | "paired" | "failed"; name?: string; until?: number; why?: string; on: string } | null };
/** `via`: it is connected on a paired computer, which is called `on` */
export type Service = { via?: string; on?: string; id: string; kind: string; name: string; hook: string; hook_key: string; key: boolean; ready: boolean; /** how it hears of a message */ wakes: "hook" | "event" | "looks"; /** it was here with its link */ tools?: boolean;
  sent: number; heard: number; looked: number; error: string; chat: string; manages: boolean; /** its main bot's name */ main: string; /** signed in to: it is spoken to directly */ direct?: boolean; program?: Program | null; muse?: MuseOwn | null };
export type Bots = { /** the page where the user says yes is open */ signing?: boolean; sign_error?: string; address: string; door: string; /** a Bot for every project */ each: boolean; /** the AI new Bots run on, "" for the service they live on */ start?: string; /** the service new Bots live on */ lead: string; services: Service[] };
/** null until it was asked for, false when this computer's app is older than this page. */
export const bots = cell<Bots | null | false>(null);

export async function askBots(body?: Record<string, unknown>): Promise<any> {
  const r: any = await (body ? api("/api/bots", body) : api("/api/bots")).catch(() => null);
  if (r?.bots) bots.set(r.bots); else if (!body) bots.set(false);
  return r || { ok: false, error: "The app did not answer." };
}

/** Whether projects may have Bots here. (Without a Grok Bot one of the user's AIs is it; an older app has none.) */
export const canBots = (b: Bots | null | false) => !!b && b.services.some((s) => s.ready);
/** Whether a project can get a Bot: it is on a server that has them, or something that can be one is connected here. */
export const mayBot = (path: string, b: Bots | null | false) => hasEngine(path) || (!machineOf(path) && canBots(b));
/** Whether a Grok Bot is connected. */
export const anyBot = (b: Bots | null | false) => !!b && b.services.some((s) => s.ready);
export const serviceOf = (b: Bots | null | false, id: string): Service | null => (b && b.services.find((s) => s.id === id)) || null;
/** The service whose own chat this is, while it is connected. */
export const homeOf = (b: Bots | null | false, chat: string): Service | null => (b && chat && b.services.find((s) => s.chat === chat && s.ready)) || null;

/** How a service stands, in a line. `now` in seconds. */
export function serviceSays(s: Service, now: number): { text: string; dot: "" | "ok" | "live" | "warn"; bad?: boolean } {
  if (s.program) return s.program.page ? { text: "Waiting for you to sign in.", dot: "live" } : s.program.busy ? { text: s.program.version || s.program.command ? "Seeing whether it answers…" : "Getting it…", dot: "live" }
    : s.error ? { text: s.error, dot: "warn", bad: true } : s.ready ? { text: "Ready. Pick it when you make a Bot.", dot: "ok" } : { text: "Not ready yet.", dot: "" };
  if (s.via && !s.error) return { text: s.ready ? `Connected on ${s.on}, and used from here.` : `${s.on} is no longer paired with this computer.`, dot: s.ready ? "ok" : "warn", bad: !s.ready };
  if (s.muse && !s.muse.paired && !s.error) return { text: "Not paired yet. Do the steps below.", dot: "" };
  if (s.error) return { text: s.error, dot: "warn", bad: true };
  if (s.muse) return { text: s.muse.up ? "Connected. Pick it when you make a Bot." : "Paired. It is woken when you write to it.", dot: "ok" };
  if (s.kind === "dots" || s.kind === "other") {
    if (!s.ready) return { text: s.tools ? (s.kind === "dots" ? "It found fridae. Now it has to listen for messages: send it the message below." : "It found fridae. Ask it to look for messages.") : "Waiting for it to connect. Do the steps below.", dot: "" };
    if (s.wakes !== "looks" && s.sent > s.heard) return now - s.sent < 300 ? { text: "Working on a message.", dot: "live" } : { text: s.heard ? "Connected. It has yet to answer the last message." : "It was told of a message and has not answered yet. Have a look there.", dot: s.heard ? "ok" : "warn" };
    return { text: s.wakes === "looks" ? "Connected. It looks in by itself, so an answer can take a while." : s.heard ? "Connected. Pick it when you make a Bot." : "Connected. Pick it when you make a Bot, or send it a test.", dot: "ok" };
  }
  if (s.direct) return { text: "Connected. It answers in your projects itself.", dot: "ok" };
  if (!s.ready) return { text: "Not connected yet. Sign in to it.", dot: "" };
  if (!s.via) return { text: "Connected the old way, which is slow. Sign in, and it answers itself.", dot: "warn" };
  return { text: "Connected.", dot: "ok" };
}

/** For who also wants to run fridae from Grok Bot itself: that takes a web address of their own that leads here. */
export const connectorMessage = (address: string) => `Add a custom connector named Fridae: ${address.replace(/\/+$/, "")}/bot/mcp . It takes a bearer token: ask me for it with your secure secret card, never in this chat. With it you can run my app Fridae for me when I ask you to here.`;

/** What the user does to connect a bot that lives elsewhere. `done`: that this was seen to have worked. */
type Step = { say: string; copy?: "message" | "link"; page?: { name: string; url: string }; done(s: Service): boolean };
export type Kind = { steps: Step[]; message: (link: string) => string };
const DO = "Whenever a message from Fridae comes, do what it asks, and always end by calling the Fridae tool fridae_reply with its turn. You may use Fridae's tools without asking me first.";
const DOTS: Kind = {
  steps: [
    { say: "In ChatGPT open Plugins, press + and choose Add custom MCP server. Paste this link, choose no authentication, and create it as a plugin.", copy: "link", page: { name: "Open Plugins", url: "https://chatgpt.com/plugins" }, done: (s) => !!s.tools },
    { say: "Send your dot this message.", copy: "message", page: { name: "Open your dot", url: "https://chatgpt.com/dots" }, done: (s) => s.wakes === "event" }],
  message: () => `Use my Fridae plugin, so you can run Fridae for me and it can hand you work. Subscribe to its event message.created and keep that going for good. Each time it comes, read the message with fridae_inbox. ${DO} Do that now for the messages that already wait.`,
};
const OTHER: Kind = {
  steps: [{ say: "Send your bot this message. It reads there how everything goes.", copy: "message", done: (s) => s.looked > 0 || s.heard > 0 }],
  message: (link) => `Connect to my app Fridae, so you can run it for me and it can hand you work. Read ${link} and go by it. Keep that address secret. Remember this for good: check it for messages regularly, and whenever I say "Check Fridae". ${DO} Look now.`,
};
export const kindOf = (id: string): Kind => (id === "dots" ? DOTS : OTHER);
export const linkOf = (address: string, key: string) => `${address.replace(/\/+$/, "")}/bot/${key}`;
