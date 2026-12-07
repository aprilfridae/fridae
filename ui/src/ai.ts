/* The AIs, and signing in to them: what the app's status says about each (status.ai), worded as one plain line and its
   buttons, and the presses. Settings, Connections draws these; so does the old page's model picker, through
   window.fridae.ai, so both say the same thing from the same state. */
import { cell, store } from "./store";
import { host } from "./host";
import { quiet } from "./util";
import { at, nameOf } from "./remote/route";

const st = () => store.get().status || {};
const ai = () => st().ai || {};
export function aiName(id: string) { const a = store.get().ais.find((x) => x[0] === id); return a ? a[1] : id === "chatgpt" ? "ChatGPT" : "Claude"; }
export function defaultAi() { const d = ai().default; return store.get().ais.some((a) => a[0] === d) ? d : "claude"; }
/* what an AI can do, from the app's table (status.ai.caps): the page asks it instead of naming AIs */
export function caps(id: string) { return (ai().caps || {})[id] || {}; }

export type Line = { text: string; buttons: [string, string][] };
/* Your own sign-in to Claude Code, Cursor and Gemini, as the app has it from each tool (status.ai.sign_in: state "in",
   "out" or "unknown", who, and the sign-in started here). What it needs from you now, as one plain line and its
   buttons; nothing to say (signed in, not known yet, or no sign-in offered on this computer): no text. There is no
   signing out here: these are your own tools' sign-ins, which Fridae only ever asks about and starts. */
const sgError: Record<string, string> = {}, sgConfirm: Record<string, { text: string; at: number } | null> = {};
export function signInOf(id: string) { return (ai().sign_in || {})[id] || {}; }
/* the app's line that says what a new sign-in does to one that is there: it stands for a minute, for the second press */
export function signInConfirm(id: string) { const c = sgConfirm[id]; return c && Date.now() - c.at < 60000 ? c.text : ""; }
export function signInLine(id: string): Line {
  const s = signInOf(id), login = s.login || {};
  if (!s.offered) return { text: "", buttons: [] };
  /* one that waits is said first, whatever the tool says about who is signed in (it may have been started beside a
     failed message while the tool still said "signed in") */
  if (login.state === "waiting" && login.link) return { text: linkLine(id, login), buttons: (login.url ? [["Open the sign-in page", "open"]] as [string, string][] : []).concat([["Cancel", "cancel"]]) };
  if (login.state === "waiting") return { text: "Sign in on the page that opened in your browser. If none opened, cancel and try again.", buttons: [["Cancel", "cancel"]] };
  if (signInConfirm(id)) return { text: signInConfirm(id), buttons: [["Sign in anyway", "sure"]] };
  /* Google holds the account back until it is verified: nothing to press here, it is done in the browser */
  if (s.verify) return { text: "Google wants this account verified before Gemini will work on it. Sign in to it at accounts.google.com and finish Google's check. Fridae looks again every few minutes.", buttons: [] };
  if (s.state === "in") return { text: "", buttons: [] };
  const why = login.message ? ": " + login.message + (/[.!?]$/.test(login.message) ? "" : ".") : ".";
  const text = sgError[id] ? sgError[id]
    : s.state !== "out" ? ""
    : login.state === "failed" ? "The sign-in did not finish" + why + " Try again."
    /* a key on this computer that Fridae keeps from this AI: the switch may be all that is missing */
    : s.kept_key ? "Not signed in. If you use an API key, turn on \"Use API keys from my environment\" in Settings, Connections."
    : "Not signed in.";
  return { text, buttons: text ? [["Sign in", "login"]] : [] };
}
/* Sign in starts the tool's own sign-in, which opens its page in your browser; the app then asks the tool who is
   signed in. The app first asks the tool again: when it does not say "nobody is signed in", the answer is a line that
   says what a new sign-in does, and only a second press ("sure") starts it. A start that fails says why, in the same
   line. `fromChat`: pressed beside a failed message, where no notice is in view, so what comes next is handed back
   to be said over the message box, and the second press is on the same button. */
export async function pressSignIn(id: string, action: string, fromChat?: boolean): Promise<string> {
  if (action === "open") { await openLink((signInOf(id).login || {}).url); return ""; }
  const sure = action === "sure" || !!(fromChat && signInConfirm(id));
  const body = action === "cancel" ? { ai: id, action } : { ai: id, action: "login", sure };
  const r = await quiet("/api/signin", body);
  const asked = !!(r && r.confirm);
  sgConfirm[id] = asked ? { text: r.error, at: Date.now() } : null;
  sgError[id] = action === "cancel" || asked ? "" : !r ? "Could not reach the app. Try again." : r.ok === false ? (r.error || "The sign-in could not start.") + " Try again." : "";
  /* the link way (ChatGPT's, or this computer has no window): its page opens in your browser from here */
  if (action !== "cancel" && r && r.login && r.login.url) await openLink(r.login.url);
  const said = asked ? r.error : sgError[id] || "Sign in on the page that opened in your browser, then send your message again.";
  if (fromChat) { host.refresh().then(watchSignIns); return said; }
  await host.refresh(); watchSignIns();
  return said;
}
/* The link way (signin.rs): a sign-in started from another computer, or on one with no window, cannot open a browser
   where you are, so the tool prints a link (and a code) instead. This computer's browser opens the link (only the AIs'
   own sign-in pages, which the app checks); where the tool wants it, what the page shows is pasted back here. The
   line that says what to do on that page: */
export function linkLine(id: string, login: any, codeBeside?: boolean): string {
  if (!login.url) return "Starting the sign-in...";
  if (login.pasted) return "Checking the code...";
  if (login.code) return codeBeside ? "On the sign-in page, enter this code:" : "On the sign-in page, enter the code " + login.code + ".";
  if (login.paste) return id.startsWith("gemini") ? "Sign in with Google on the sign-in page. Then copy the code it shows, or the address of the page you end on, and paste it here."
    : "Sign in on the sign-in page, then copy the code it shows and paste it here.";
  return "Sign in on the sign-in page. Fridae carries on by itself once you have.";
}
/* open a sign-in's link in this computer's browser (never in Fridae's own window); in headless Linux web mode, open
   directly in a new browser tab instead of trying xdg-open on the server */
export async function openLink(url: string) {
  if (!url) return;
  const r = await quiet("/api/open-link", { url });
  if (r && r.headless && /^https?:\/\//i.test(url)) window.open(url, "_blank", "noopener,noreferrer");
}
/* Signing in on another computer, from here: the press goes to that computer's app (/m/<machine>/api/signin) saying
   `elsewhere`, so its tool prints a link instead of opening a browser over there, and that link opens here. The
   "already signed in, press again" rule is the same as here. What a press said (the line before a second press, or
   why it did not start) is kept per computer and AI until the next press. */
export const elsewhereSaid = cell<Record<string, { text: string; confirm: boolean }>>({});
const saidAt = (m: string, id: string, text: string, confirm = false) => elsewhereSaid.set({ ...elsewhereSaid.get(), [m + "|" + id]: { text, confirm } });
export async function pressSignInAt(m: string, id: string, action: string, text?: string) {
  const oc = id === "opencode", path = at(m, oc ? "/api/opencode" : "/api/signin");
  const body = action === "cancel" ? (oc ? { action } : { ai: id, action })
    : action === "paste" ? { ai: id, action, text: text || "" }
    : oc ? { action: "login" } : { ai: id, action: "login", sure: action === "sure", elsewhere: true };
  const r = await quiet(path, body);
  const said = !r ? "Couldn't reach " + nameOf(m) + ". Try again." : r.ok === false && !r.confirm ? (r.error || "The sign-in could not start.") + (action === "paste" ? "" : " Try again.") : "";
  saidAt(m, id, r && r.confirm ? r.error : said, !!(r && r.confirm));
  /* started: its page opens in your browser here */
  const url = r && r.ok !== false && action !== "cancel" && action !== "paste" ? (oc ? r.url : (r.login || {}).url) : "";
  if (url) await openLink(url);
}
/* Sign out on an AI's own account (here, or on another computer through /m/<that one>/): the tool's own sign-out runs
   there, so everything on that computer that uses the AI is signed out of it too. "" when it worked, else what to say. */
export async function signOutAt(m: string, id: string): Promise<string> {
  const r = await quiet(m ? at(m, "/api/signin") : "/api/signin", { ai: id, action: "logout" });
  if (!r) return m ? "Couldn't reach " + nameOf(m) + ". Try again." : "Could not reach the app. Try again.";
  return r.ok === false ? (r.error || "The sign-out did not work.") + (/[.!?]$/.test(r.error || ".") ? "" : ".") : "";
}
/* More accounts on another computer, from here: Add makes that computer's folder for one more account and starts its
   sign-in the link way (`elsewhere`), so its link opens here, as Sign in's does; Remove deletes that account's folder
   there. What a press said is kept as Sign in's is (under the AI's own name for Add, the account's for its sign-in). */
export async function pressAccountAt(m: string, id: string, action: string, name: string) {
  const r = await quiet(at(m, "/api/accounts"), action === "add" ? { ai: id, action, name: "", elsewhere: true } : { ai: id, action, name });
  if (!r) return saidAt(m, id, "Couldn't reach " + nameOf(m) + ". Try again.");
  if (action === "remove" && r.ok === false) return saidAt(m, id, (r.error || "Could not remove this account.") + " Try again.");
  if (action === "add" && r.ok === false && !r.id) return saidAt(m, id, (r.error || "The account could not be added.") + " Try again.");
  if (action === "add" && r.ok === false && r.id && !r.confirm) saidAt(m, r.id, (r.error || "The sign-in could not start.") + " Try again.");
  else if (r.id && r.confirm) saidAt(m, r.id, r.error, true);
  saidAt(m, id, "");
  if (action === "add" && r.ok !== false && r.login && r.login.url) await openLink(r.login.url);
}
/* Fridae's own OpenCode sign-in: Fridae keeps OpenCode apart from yours (its own chats and settings), so it signs in
   on its own, once, with OpenCode's device sign-in: a code here, approved on opencode.ai. Free models work without.
   What it needs from you now, as one plain line and its buttons. Nothing to say (signed in, or not known yet): no text. */
let ocError = "";
export function openCodeSignIn() {
  const oc = ai().opencode || {}, login = oc.login || {}, signed: string[] = oc.signed_in || [], waiting = login.state === "waiting";
  /* signed in while work was running: Fridae's OpenCode starts again when that work has finished, with the plan's models */
  const pending = !!oc.pending && !waiting;
  const text: string = waiting ? (login.code ? "On the page that opens, sign in and enter the code " + login.code + "." : "Starting the sign-in...")
    : pending ? "Signed in. Paid models start once running work has finished."
    : signed.length ? ""
    : ocError ? ocError
    : login.state === "failed" ? "The sign-in did not finish" + (login.message ? ": " + login.message + (/[.!?]$/.test(login.message) ? "" : ".") : ".") + " Try again."
    : oc.free_only ? "Free models only. Sign in to use a paid plan." : "";
  const buttons: [string, string][] = waiting ? ((login.url ? [["Open the sign-in page", "open"]] : []) as [string, string][]).concat([["Cancel", "cancel"]]) : pending || signed.length ? [] : [["Sign in", "login"]];
  return { text, buttons, signed, pending, known: !!oc.known };
}
/* Sign in starts OpenCode's device sign-in and opens its page; the code to enter there shows in the notice. A start
   that fails says why, in the same line. */
export async function pressOpenCode(action: string) {
  const r = await quiet("/api/opencode", { action });
  /* only a sign-in that could not start: a page that did not open leaves the sign-in's own line in place */
  ocError = action !== "login" ? "" : !r ? "Could not reach the app. Try again." : r.ok === false ? (r.error || "The sign-in could not start.") + " Try again." : "";
  if (action === "login" && r && r.state === "waiting" && r.url) await quiet("/api/opencode", { action: "open" });
  await host.refresh(); watchSignIns();
}
/* what an AI needs from you now: OpenCode's own sign-in, or the tool's; null when there is nothing to say */
export function noticeOf(id: string): Line | null {
  if (!(ai().installed || {})[id]) return null;
  const s = id === "opencode" ? openCodeSignIn() : signInLine(id);
  return s.text ? { text: s.text, buttons: s.buttons } : null;
}
/* More accounts for an AI (status.ai.accounts, for Claude and for Gemini): each is a sign-in of Fridae's own for the
   same tool, in a folder of Fridae's own. A chat moves to the next one that has usage left when its account runs out,
   in the order of this list (your own account first). */
export function accountOf(id: string) { return (ai().accounts || {})[id] || {}; }
export function accountsOf(id: string): any[] { return accountOf(id).accounts || []; }
export const accError: Record<string, string> = {};
/* Add account makes the app's folder for one more account and starts the tool's sign-in for it (its page opens in
   your browser); Remove deletes that account's folder. */
export async function pressAccount(id: string, action: string, name: string) {
  const r = await quiet("/api/accounts", { ai: id, action, name });
  if (r && r.id) sgConfirm[r.id] = null;
  accError[id] = !r ? "Could not reach the app. Try again." : r.ok === false && action === "add" && !r.id ? (r.error || "The account could not be added.") + " Try again." : "";
  if (action === "add" && r && r.ok !== false && r.login && r.login.url) await openLink(r.login.url);
  try { await host.refresh(); } catch (e) {}
  watchSignIns();
}
/* while a sign-in waits (OpenCode's, or one of your own tools'), the page follows it */
let poll = 0;
export function watchSignIns() {
  clearTimeout(poll);
  const waiting = ((ai().opencode || {}).login || {}).state === "waiting" || Object.values(ai().sign_in || {}).some((x: any) => x && x.login && x.login.state === "waiting");
  if (waiting) poll = setTimeout(async () => { await host.refresh(); watchSignIns(); }, 2000) as unknown as number;
}
