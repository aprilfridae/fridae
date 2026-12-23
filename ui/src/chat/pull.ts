/* A pull request as the server says it (pulls.rs), for the chat's branch menu and the project's list in Changes. */
import { api } from "../api";
import { store } from "../store";

export type Pull = {
  number: number; title: string; url: string; repo: string; branch?: string; base: string; head?: string;
  state: "open" | "merged" | "closed"; step: string; say: string; auto?: boolean; held?: string; chat?: string; author?: string;
  files?: number; add?: number; del?: number; conflicts?: string[]; note?: string; said?: string;
  checks?: { done: number; total: number; failed: string[] };
};

/** good: it can go in. bad: someone has to settle something first. quiet: neither yet. */
export const toneOf = (p: Pull) => (p.held && p.state === "open" ? "bad" : p.step === "ready" || p.step === "merged" ? "good" : /^(failing|conflicts|changes)$/.test(p.step) ? "bad" : "quiet");
/** Where it stands, in words. */
export const sayOf = (p: Pull) => (p.state !== "open" ? p.say : p.auto ? "Merges when its checks pass" : p.held ? `It didn’t merge by itself. ${p.held}` : p.say);
/** GitHub is still at it: worth asking again soon. */
export const unsettled = (p?: Pull | null) => !!p && p.state === "open" && /^(running|waiting|)$/.test(p.step || "");
export const plural = (n: number, one: string, many = one + "s") => `${n.toLocaleString("en-US")} ${n === 1 ? one : many}`;
const lines = (sign: string, n?: number) => (n ? ` ${sign}${n.toLocaleString("en-US")}` : "");
export const sizeOf = (p: Pull) => (p.files ? plural(p.files, "file") + lines("+", p.add) + lines("−", p.del) : "");

/** What Merge does from where the request stands; null when something else has to happen first. */
export function mergeOf(p: Pull): { name: string; send: { when_ready?: boolean; anyway?: boolean } } | null {
  if (p.state !== "open") return null;
  if (p.step === "ready") return { name: `Merge into ${p.base}`, send: {} };
  if (unsettled(p)) return p.auto ? null : { name: "Merge when checks pass", send: { when_ready: true } };
  if (p.step === "failing" || p.step === "changes" || p.step === "review") return { name: "Merge anyway", send: { anyway: true } };
  return null;
}

/** What to ask the chat it is from, when the request needs work first. */
export function askOf(p: Pull): { name: string; hint: string; text: string } | null {
  if (p.state !== "open") return null;
  const failed = p.checks?.failed || [], files = p.conflicts || [];
  if (p.step === "conflicts") return {
    name: "Ask the chat to settle it", hint: files.slice(0, 3).join(", "),
    text: `Pull request #${p.number} conflicts with ${p.base}${files.length ? ` in ${files.join(", ")}` : ""}. Bring ${p.base} into your branch, settle the conflicts, check the result and update the pull request.`,
  };
  if (p.step === "failing") return {
    name: "Ask the chat to fix it", hint: failed.slice(0, 3).join(", "),
    text: `Checks failed on pull request #${p.number}: ${failed.join(", ")}. Find out why, fix it on your branch and update the pull request.`,
  };
  if (p.step === "changes") return {
    name: "Ask the chat to answer it", hint: "",
    text: `The review of pull request #${p.number} asked for changes. Read it on GitHub, make the changes on your branch and update the pull request.`,
  };
  return null;
}

export function openPage(url: string) {
  const tab = () => window.open(url, "_blank", "noopener,noreferrer");
  const own = !store.get().status?.web_mode && /^(127\.0\.0\.1|localhost|\[::1\])$/.test(location.hostname);
  if (!own) { tab(); return; }
  api("/api/open-url", { url }).then((r) => { if (!r?.ok) tab(); }, tab);
}
