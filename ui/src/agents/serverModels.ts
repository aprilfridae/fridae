/* Live AI & model catalog for a target server (local web UI when machine === "",
   or a paired headless Linux server via /m/<machine>/api/status).
   Uses the exact same model-parsing and OpenCode/family grouping logic as the main chat composer. */
import { linkLine, openLink, pressOpenCode, pressSignIn, pressSignInAt, type Line } from "../ai";
import { api } from "../api";
import { MODELS } from "../chat/compose";
import { H } from "../chat/host";
import { at } from "../remote/route";
import type { ServerAgent } from "./agents";

export type ServerAiCatalog = {
  defaultAi: string;
  offered: string[];
  installed: Record<string, boolean>;
  defaultModels: Record<string, string | null>;
  models: Record<string, [string, string][]>;
  effortSupported: Record<string, boolean>;
  rawAi: any;
};

const ALL_AIS: [string, string][] = [
  ["claude", "Claude"],
  ["gemini", "Gemini"],
  ["chatgpt", "ChatGPT"],
  ["cursor", "Cursor"],
  ["opencode", "OpenCode"],
];

const CLAUDE_MODELS: [string, string][] = MODELS.map(([id, label]) => [id, label]);
const cache = new Map<string, ServerAiCatalog>();
if (typeof window !== "undefined") {
  window.addEventListener("fridae-remote-status", (ev: Event) => {
    const detail = (ev as CustomEvent<{ machine?: string; status?: any }>).detail;
    const parsed = detail?.machine && detail.status?.ai ? parseAiStatus(detail.status.ai) : null;
    if (parsed && detail?.machine) {
      cache.set(detail.machine, parsed);
    }
  });
}

function mapObj<T>(src: unknown, fn: (v: unknown) => T): Record<string, T> {
  const out: Record<string, T> = {};
  if (src && typeof src === "object") {
    for (const [k, v] of Object.entries(src)) out[k] = fn(v);
  }
  return out;
}

function parseAiStatus(aiObj: any): ServerAiCatalog | null {
  if (!aiObj || typeof aiObj !== "object") return null;
  const models: Record<string, [string, string][]> = { claude: CLAUDE_MODELS };
  if (aiObj.models && typeof aiObj.models === "object") {
    for (const [k, v] of Object.entries(aiObj.models)) {
      if (Array.isArray(v)) {
        models[k] = v
          .filter((item): item is [string, string] => Array.isArray(item) && typeof item[0] === "string")
          .map(([id, label]) => [id, typeof label === "string" && label.trim() ? label : id]);
      }
    }
  }
  return {
    defaultAi: typeof aiObj.default === "string" && aiObj.default ? aiObj.default : "claude",
    offered: Array.isArray(aiObj.offered) ? aiObj.offered.filter((x: unknown): x is string => typeof x === "string") : [],
    installed: mapObj(aiObj.installed, (v) => !!v),
    defaultModels: mapObj(aiObj.default_models, (v) => (typeof v === "string" && v.trim() ? v : null)),
    models,
    effortSupported: mapObj(aiObj.caps, (v) => !!(v && typeof v === "object" && (v as any).effort)),
    rawAi: aiObj,
  };
}

function needsModelRetry(cat: ServerAiCatalog | null): boolean {
  if (!cat) return true;
  if (cat.installed.opencode && (!cat.models.opencode?.length || cat.rawAi?.opencode?.login?.state === "waiting")) return true;
  if ((cat.installed.gemini && !cat.models.gemini?.length) || (cat.installed.chatgpt && !cat.models.chatgpt?.length)) return true;
  return Object.values(cat.rawAi?.sign_in || {}).some((x: any) => x?.login?.state === "waiting");
}

export async function refreshServerAiCatalog(machine: string): Promise<ServerAiCatalog | null> {
  if (machine === "") {
    await H.refresh().catch(() => {});
    return parseAiStatus(H.status?.ai);
  }
  try {
    const res = await api(at(machine, "/api/status"));
    if (!res) return cache.get(machine) || null;
    const parsed = parseAiStatus(res.ai);
    if (parsed) {
      cache.set(machine, parsed);
    }
    return parsed;
  } catch {
    return cache.get(machine) || null;
  }
}

const fmtFail = (msg?: string) =>
  "The sign-in did not finish" + (msg ? ": " + msg + (/[.!?]$/.test(msg) ? "" : ".") : ".") + " Try again.";

const waitingButtons = (url?: string): [string, string][] =>
  (url ? [["Open the sign-in page", "open"]] as [string, string][] : []).concat([["Cancel", "cancel"]]);

/* Sign-in / free-only notice for an AI on `machine` (works identically for local web UI and remote servers). */
export function serverAiNotice(ai: string, cat: ServerAiCatalog | null): Line | null {
  const raw = cat?.rawAi;
  if (!raw || !(raw.installed || {})[ai]) return null;
  if (ai === "opencode") {
    const oc = raw.opencode || {}, login = oc.login || {}, signed: string[] = oc.signed_in || [], waiting = login.state === "waiting";
    const pending = !!oc.pending && !waiting;
    const text = waiting
      ? (login.code ? "On the page that opens, sign in and enter the code " + login.code + "." : "Starting the sign-in…")
      : pending ? "Signed in. Paid models start once running work has finished."
      : signed.length ? ""
      : login.state === "failed" ? fmtFail(login.message)
      : oc.free_only ? "Free models only. Sign in to use a paid plan."
      : "";
    if (!text) return null;
    const buttons: [string, string][] = waiting ? waitingButtons(login.url) : (pending || signed.length ? [] : [["Sign in", "login"]]);
    return { text, buttons };
  }
  const s = (raw.sign_in || {})[ai] || {}, login = s.login || {};
  if (!s.offered) return null;
  if (login.state === "waiting") {
    return login.link
      ? { text: linkLine(ai, login), buttons: waitingButtons(login.url) }
      : { text: "Sign in on the page that opened in your browser. If none opened, cancel and try again.", buttons: waitingButtons(login.url) };
  }
  if (s.verify) {
    return { text: "Google wants this account verified before Gemini will work on it. Sign in at accounts.google.com and finish Google's check.", buttons: [] };
  }
  if (s.state !== "out") return null;
  const text = login.state === "failed"
    ? fmtFail(login.message)
    : s.kept_key
      ? "Not signed in. If you use an API key, turn on \"Use API keys from my environment\" in Settings, Connections."
      : "Not signed in.";
  return { text, buttons: [["Sign in", "login"]] };
}

export async function pressServerAiNotice(machine: string, ai: string, action: string, cat: ServerAiCatalog | null) {
  if (action === "open") {
    const raw = cat?.rawAi;
    const url = ai === "opencode" ? raw?.opencode?.login?.url : raw?.sign_in?.[ai]?.login?.url;
    if (url) await openLink(url);
    return;
  }
  if (!machine) {
    await (ai === "opencode" ? pressOpenCode(action) : pressSignIn(ai, action));
  } else {
    await pressSignInAt(machine, ai, action);
  }
  await refreshServerAiCatalog(machine);
}
