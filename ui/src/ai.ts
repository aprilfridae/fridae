import { setupBusy } from "./providerSetup";
/* AI providers and sign-in flows shared by Settings › Connections and the composer model picker (window.fridae.ai). */
import { cell, store } from "./store";
import { host } from "./host";
import { quiet } from "./util";
import { at, nameOf } from "./remote/route";

const ai = () => (store.get().status || {}).ai || {};
const endDot = (s: string) => (/[.!?]$/.test(s) ? "" : ".");

const AI_FALLBACK: Record<string, string> = { chatgpt: "ChatGPT", grokbot: "Grok Bot" };
export function aiName(id: string) {
  return store.get().ais.find((x) => x[0] === id)?.[1] || AI_FALLBACK[id] || "Claude";
}
export function defaultAi() {
  const d = ai().default;
  return store.get().ais.some((a) => a[0] === d) ? d : "claude";
}
export function caps(id: string) { return (ai().caps || {})[id] || {}; }

type Line = { text: string; buttons: [string, string][] };
/* What went wrong with a press here, for as long as it is news. */
const sgError: Record<string, { text: string; at: number }> = {};
const FRESH = 60000;
const errorOf = (id: string) => { const e = sgError[id]; return e?.text && Date.now() - e.at < FRESH ? e.text : ""; };
const setError = (id: string, text: string) => { sgError[id] = { text, at: Date.now() }; };
const sgConfirm: Record<string, { text: string; at: number } | null> = {};

export function signInOf(id: string) { return (ai().sign_in || {})[id] || {}; }
export function signInConfirm(id: string) { const c = sgConfirm[id]; return c && Date.now() - c.at < FRESH ? c.text : ""; }

/* `from`: another computer's AI status, for its notice. What went wrong here is only said about this computer. */
export function signInLine(id: string, from?: any): Line {
  const s = (from || ai()).sign_in?.[id] || {}, login = s.login || {}, sure = from ? "" : signInConfirm(id);
  if (!s.offered) return { text: "", buttons: [] };
  if (login.state === "waiting" && login.link) return { text: linkLine(id, login), buttons: (login.url ? [["Open the sign-in page", "open"]] as [string, string][] : []).concat([["Cancel", "cancel"]]) };
  if (login.state === "waiting") return { text: waitLine(login), buttons: (login.url ? [["Open the sign-in page", "open"]] as [string, string][] : []).concat([["Cancel", "cancel"]]) };
  if (sure) return { text: sure, buttons: [["Sign in anyway", "sure"]] };
  if (s.verify) return { text: "Google wants this account verified before Gemini will work on it. Sign in to it at accounts.google.com and finish Google's check. fridae looks again every few minutes.", buttons: [] };
  const why = login.message ? `: ${login.message}${endDot(login.message)}` : ".", wrong = from ? "" : errorOf(id);
  if (s.state === "in" && !s.expired) {
    const kept = login.state === "failed" ? `The sign-in did not finish${why} ${s.who || "The account from before"} is still signed in.` : wrong;
    return { text: kept, buttons: kept ? [["Sign in", "login"]] : [] };
  }
  const text = wrong ? wrong
    : login.state === "failed" ? `The sign-in did not finish${why} Try again.`
    : s.expired ? "This sign-in has run out. Sign in again to go on."
    : s.state !== "out" ? ""
    : s.kept_key ? 'Not signed in. If you use an API key, turn on "Use API keys from my environment" in Settings, Connections.'
    : "Not signed in.";
  return { text, buttons: text ? [["Sign in", "login"]] : [] };
}

export async function pressSignIn(id: string, action: string): Promise<void> {
  if (action === "open") return openLink(signInOf(id).login?.url);
  const sure = action === "sure";
  const r = await quiet("/api/signin", action === "cancel" ? { ai: id, action } : { ai: id, action: "login", sure });
  const asked = !!r?.confirm;
  sgConfirm[id] = asked ? { text: r.error, at: Date.now() } : null;
  setError(id, action === "cancel" || asked ? "" : !r ? "Could not reach the app. Try again." : r.ok === false ? (r.error || "The sign-in could not start.") + " Try again." : "");
  if (action !== "cancel" && r?.login?.link && r?.login?.url) await openLink(r.login.url);
  await host.refresh();
  watchSignIns();
}

/* Gives a waiting sign-in what its page showed. Answers what was wrong with it, or nothing. */
export async function sendCode(m: string, id: string, text: string): Promise<string> {
  const r = await quiet(m ? at(m, "/api/signin") : "/api/signin", { ai: id, action: "paste", text });
  if (!r) return m ? `Couldn't reach ${nameOf(m)}. Try again.` : "Could not reach the app. Try again.";
  if (r.ok === false) return r.error || "The code wasn't taken. Try again.";
  if (!m) { await host.refresh(); watchSignIns(); }
  return "";
}

/* The computer's own browser way: its page opens by itself, and a link and a box stand by for when it did not. */
export function waitLine(login: any): string {
  if (login.pasted) return "Checking the code...";
  const again = login.message ? login.message + endDot(login.message) + " " : "";
  if (!login.url) return "Sign in on the page that opened in your browser. If none opened, cancel and try again.";
  return again + (login.paste ? "Sign in on the page that opened in your browser. If it shows a code, paste it here." : "Sign in on the page that opened in your browser. If none opened, open it here.");
}

export function linkLine(id: string, login: any, codeBeside?: boolean): string {
  if (!login.url && !login.code) return "Starting the sign-in...";
  if (login.pasted) return "Checking the code...";
  if (login.code) return codeBeside ? "On the sign-in page, enter this code:" : `On the sign-in page, enter the code ${login.code}.`;
  if (login.paste) return (login.message ? login.message + endDot(login.message) + " " : "") + (id.startsWith("gemini")
    ? "Sign in with Google on the sign-in page. Then copy the code it shows, or the address of the page you end on, and paste it here."
    : "Sign in on the sign-in page, then copy the code it shows and paste it here.");
  return "Sign in on the sign-in page. fridae carries on by itself once you have.";
}

export async function openLink(url: string) {
  if (!url) return;
  if (store.get().status?.web_mode && /^https:\/\//i.test(url)) {
    window.open(url, "_blank", "noopener,noreferrer");
    return;
  }
  const r = await quiet("/api/open-link", { url });
  if (r?.headless && /^https:\/\//i.test(url)) window.open(url, "_blank", "noopener,noreferrer");
}

export const elsewhereSaid = cell<Record<string, { text: string; confirm: boolean; at: number }>>({});
const saidAt = (m: string, id: string, text: string, confirm = false) => elsewhereSaid.set({ ...elsewhereSaid.get(), [`${m}|${id}`]: { text, confirm, at: Date.now() } });

/* Where a sign-in stands on computer `m` ("" for this one), whose AI status is `from`. */
export function signInView(m: string, id: string, from?: any) {
  const a = (m ? from : from || ai()) || {}, oc = id === "opencode", s = (oc ? a.opencode : a.sign_in?.[id]) || {};
  const login = oc ? { ...s.login, link: true } : s.login || {}, waiting = login.state === "waiting";
  const said = m ? elsewhereSaid.get()[`${m}|${id}`] : null, fresh = !!said?.text && Date.now() - said.at < FRESH;
  const line: Line = !waiting && fresh ? { text: said!.text, buttons: [said!.confirm ? ["Sign in anyway", "sure"] : ["Sign in", "login"]] }
    : oc ? openCodeSignIn(m ? a : undefined) : signInLine(id, m ? a : undefined);
  return { login, waiting, text: line.text, buttons: line.buttons, ok: oc ? !!s.signed_in?.length : s.state === "in" && !s.expired && !s.verify };
}

export const pressAt = (m: string, id: string, action: string) => (m ? pressSignInAt(m, id, action) : id === "opencode" ? pressOpenCode(action) : pressSignIn(id, action));

export async function pressSignInAt(m: string, id: string, action: string) {
  const oc = id === "opencode";
  const body = action === "cancel" ? (oc ? { action } : { ai: id, action })
    : oc ? { action: "login" } : { ai: id, action: "login", sure: action === "sure", elsewhere: true };
  const r = await quiet(at(m, oc ? "/api/opencode" : "/api/signin"), body);
  const said = !r ? `Couldn't reach ${nameOf(m)}. Try again.` : r.ok === false && !r.confirm ? (r.error || "The sign-in could not start.") + " Try again." : "";
  saidAt(m, id, r?.confirm ? r.error : said, !!r?.confirm);
  const url = r && r.ok !== false && action !== "cancel" ? (oc ? r.url : r.login?.url) : "";
  if (url) await openLink(url);
}

export async function signOutAt(m: string, id: string): Promise<string> {
  const r = await quiet(m ? at(m, "/api/signin") : "/api/signin", { ai: id, action: "logout" });
  if (!r) return m ? `Couldn't reach ${nameOf(m)}. Try again.` : "Could not reach the app. Try again.";
  return r.ok === false ? (r.error || "The sign-out did not work.") + endDot(r.error || ".") : "";
}

export async function pressAccountAt(m: string, id: string, action: string, name: string) {
  const r = await quiet(at(m, "/api/accounts"), action === "add" ? { ai: id, action, name: "", elsewhere: true } : { ai: id, action, name });
  if (!r) return saidAt(m, id, `Couldn't reach ${nameOf(m)}. Try again.`);
  if (action === "remove" && r.ok === false) return saidAt(m, id, (r.error || "Could not remove this account.") + " Try again.");
  if (action === "add" && r.ok === false && !r.id) return saidAt(m, id, (r.error || "The account could not be added.") + " Try again.");
  if (action === "add" && r.ok === false && r.id && !r.confirm) saidAt(m, r.id, (r.error || "The sign-in could not start.") + " Try again.");
  else if (r.id && r.confirm) saidAt(m, r.id, r.error, true);
  saidAt(m, id, "");
  if (action === "add" && r.ok !== false && r.login?.url) await openLink(r.login.url);
}

let ocError = "";
export function openCodeSignIn(from?: any) {
  const oc = (from || ai()).opencode || {}, login = oc.login || {}, signed: string[] = oc.signed_in || [], waiting = login.state === "waiting";
  const pending = !!oc.pending && !waiting;
  const text: string = waiting ? (login.code ? `On the page that opens, sign in and enter the code ${login.code}.` : "Starting the sign-in...")
    : pending ? "Signed in. Paid models start once running work has finished."
    : signed.length ? ""
    : !from && ocError ? ocError
    : login.state === "failed" ? `The sign-in did not finish${login.message ? `: ${login.message}${endDot(login.message)}` : "."} Try again.`
    : oc.free_only ? "Free models only. Sign in to use a paid plan." : "";
  const buttons: [string, string][] = waiting ? (login.url ? [["Open the sign-in page", "open"]] as [string, string][] : []).concat([["Cancel", "cancel"]]) : pending || signed.length ? [] : [["Sign in", "login"]];
  return { text, buttons, signed, pending, known: !!oc.known };
}

export async function pressOpenCode(action: string) {
  if (action === "open") return openLink(ai().opencode?.login?.url);
  const r = await quiet("/api/opencode", { action });
  ocError = action !== "login" ? "" : !r ? "Could not reach the app. Try again." : r.ok === false ? (r.error || "The sign-in could not start.") + " Try again." : "";
  if (action === "login" && r?.state === "waiting" && r.url) await openLink(r.url);
  await host.refresh();
  watchSignIns();
}

export function noticeOf(id: string, from?: any): Line | null {
  if (!(from || ai()).installed?.[id.split(":")[0]]) return null;
  const s = id === "opencode" ? openCodeSignIn(from) : signInLine(id, from);
  return s.text ? { text: s.text, buttons: s.buttons } : null;
}

export const accError: Record<string, string> = {};

export async function pressAccount(id: string, action: string, name: string) {
  const r = await quiet("/api/accounts", { ai: id, action, name });
  // (the new account's row is there already: why its sign-in did not start is said on it)
  if (r?.id) { sgConfirm[r.id] = r.confirm ? { text: r.error, at: Date.now() } : null; setError(r.id, r.ok === false && !r.confirm ? (r.error || "The sign-in could not start.") + " Try again." : ""); }
  accError[id] = !r ? "Could not reach the app. Try again." : r.ok === false && action === "add" && !r.id ? (r.error || "The account could not be added.") + " Try again." : "";
  if (action === "add" && r && r.ok !== false && r.login?.link && r.login?.url) await openLink(r.login.url);
  try { await host.refresh(); } catch {}
  watchSignIns();
}

let poll = 0;
export function watchSignIns() {
  clearTimeout(poll);
  if (setupBusy(ai())) poll = window.setTimeout(async () => { await host.refresh(); watchSignIns(); }, 1500);
}
