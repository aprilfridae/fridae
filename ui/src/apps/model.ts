/* The apps that Bots may use (app-rs/src/openmausbot/apps.rs): what the server says of them, and how the page reads it. */
import { api } from "../api";
import { at } from "../remote/route";
import { cell } from "../store";

export type Account = { id: string; label: string; /** `out`: its sign-in ran out */ state: "on" | "waiting" | "out" };
export type App = { slug: string; name: string; line: string; kinds?: string[] };
export type BotRow = { id: string; name: string; project: string; chief: boolean };
/** What a Bot may do in an app: only look, or also act. One that is not named may do nothing. */
export type May = Record<string, "look" | "act">;
/** `new`: nobody signed in to Composio yet. `choose`: they did, and have several places there. `off`: the Bots' engine isn't running.
 *  `no`: this server can't keep connected apps safe, and `error` says why. */
export type State = {
  ok: boolean; has?: boolean; state?: "off" | "no" | "new" | "signing" | "choose" | "ready"; error?: string; /** signing in again helps */ again?: boolean;
  url?: string; places?: { id: string; name: string }[]; place?: string; services?: Record<string, Account[]>; /** false: not all of them could be read */ whole?: boolean; bots?: BotRow[]; /** by app */ may?: Record<string, May>; /** by app, the Bot that asked for it */ asked?: Record<string, string>;
};
export type Said = { ok: boolean; error?: string; url?: string; account?: string; state?: string };

/** The app whose connect dialog is open. `old`: the account that is signed in to again. */
export const connecting = cell<{ app: App; old?: Account } | null>(null);

const LOST = "The server can't be reached right now.";
/** One without this page's part answers nothing that is known. */
export const OLD = "Update fridae on your server to connect apps.";
export async function load(m: string): Promise<State> {
  const r: any = await api(at(m, "/api/bot-apps")).catch(() => null);
  return !r ? { ok: false, error: LOST } : r.has === undefined ? { ok: false, error: r.offline ? r.error || LOST : OLD } : r;
}
export async function loadCatalog(m: string): Promise<App[]> { const r: any = await api(at(m, "/api/bot-apps/catalog")).catch(() => null); return Array.isArray(r?.apps) ? r.apps : []; }
export async function tell(m: string, body: Record<string, unknown>): Promise<Said> { const r: any = await api(at(m, "/api/bot-apps"), body).catch(() => null); return r?.ok ? r : { ok: false, error: r?.error || LOST }; }
/** How one sign-in goes on. */
export async function look(m: string, app: string, account: string): Promise<string> {
  const r: any = await api(at(m, `/api/bot-apps?app=${encodeURIComponent(app)}&account=${encodeURIComponent(account)}`)).catch(() => null);
  return r?.ok ? r.state || "waiting" : "waiting";
}

/** An app that the list doesn't name, by what it is called there. */
export const named = (slug: string, all: App[]): App => all.find((a) => a.slug === slug) || { slug, name: slug.split(/[-_]+/).map((w) => w.charAt(0).toUpperCase() + w.slice(1)).join(" "), line: "" };
/** Those that are connected, what needs a hand first. */
export function mine(services: Record<string, Account[]>, all: App[]): { app: App; accounts: Account[] }[] {
  const need = (l: Account[]) => (l.some((a) => a.state === "out") ? 0 : l.some((a) => a.state === "waiting") ? 1 : 2);
  return Object.entries(services).filter(([, l]) => l.length).map(([slug, accounts]) => ({ app: named(slug, all), accounts })).sort((a, b) => need(a.accounts) - need(b.accounts) || a.app.name.localeCompare(b.app.name));
}
/** What can be added: the list's own order (the most used first), or what a search finds, names before what they are for. */
export function offered(all: App[], services: Record<string, Account[]>, query: string): App[] {
  const q = query.trim().toLowerCase(), flat = q.replace(/\s+/g, ""), left = all.filter((a) => !services[a.slug]?.length);
  if (!q) return left;
  const rank = (a: App) => { const n = a.name.toLowerCase(); return n.startsWith(q) ? 0 : n.replace(/\s+/g, "").includes(flat) ? 1 : (a.line + " " + (a.kinds || []).join(" ")).toLowerCase().includes(q) ? 2 : 3; };
  return left.map((a, i) => ({ a, i, r: rank(a) })).filter((x) => x.r < 3).sort((x, y) => x.r - y.r || x.i - y.i).map((x) => x.a);
}
/** One line about an app's accounts. */
export function says(l: Account[]): { text: string; bad: boolean } {
  const out = l.filter((a) => a.state === "out").length, waits = l.some((a) => a.state === "waiting");
  if (l.length === 1) return out ? { text: "Signed out. Your Bots can't use it until you sign in again.", bad: true } : waits ? { text: "Waiting for you to sign in", bad: false } : { text: l[0].label ? `Connected · ${l[0].label}` : "Connected", bad: false };
  return out ? { text: `${out} of ${l.length} accounts signed out`, bad: true } : { text: `${l.length} accounts`, bad: false };
}
/** Who may use it, in a few words. A Bot that is gone is not counted. */
export function whoMay(may: May | undefined, bots: BotRow[]): string {
  const l = bots.filter((b) => may?.[b.id]);
  return !l.length ? "No Bot may use it yet" : l.length > 2 ? `${l.length} Bots` : l.map((b) => b.name).join(" and ");
}
