/* Live AI & model catalog for a target server (local web UI when machine === "",
   or a paired headless Linux server via /m/<machine>/api/status).
   Uses the exact same model-parsing and OpenCode/family grouping logic as the main chat composer. */
import { useEffect, useState } from "preact/hooks";
import { aiName, linkLine, openLink, pressOpenCode, pressSignIn, pressSignInAt, type Line } from "../ai";
import { api } from "../api";
import { MODELS, modelParts, modelRows, modelsFor, rowOf, type ModelRow } from "../chat/compose";
import { at } from "../remote/route";
import { H } from "../chat/host";
import { useStore } from "../store";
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
const subs = new Set<() => void>();

function notifyCatalogSubs() {
  subs.forEach((fn) => fn());
}

if (typeof window !== "undefined") {
  window.addEventListener("fridae-remote-status", (ev: Event) => {
    const detail = (ev as CustomEvent<{ machine?: string; status?: any }>).detail;
    if (!detail?.machine || !detail.status?.ai) return;
    const parsed = parseAiStatus(detail.status.ai);
    if (parsed) {
      cache.set(detail.machine, parsed);
      notifyCatalogSubs();
    }
  });
}

function parseAiStatus(aiObj: any): ServerAiCatalog | null {
  if (!aiObj || typeof aiObj !== "object") return null;
  const modelsRaw = aiObj.models && typeof aiObj.models === "object" ? aiObj.models : {};
  const models: Record<string, [string, string][]> = { claude: CLAUDE_MODELS };
  for (const [k, v] of Object.entries(modelsRaw)) {
    if (Array.isArray(v)) {
      models[k] = v
        .filter((item): item is [string, string] => Array.isArray(item) && typeof item[0] === "string")
        .map(([id, label]) => [id, typeof label === "string" && label.trim() ? label : id]);
    }
  }
  const offered = Array.isArray(aiObj.offered)
    ? aiObj.offered.filter((x: unknown): x is string => typeof x === "string")
    : [];
  const installed: Record<string, boolean> = {};
  if (aiObj.installed && typeof aiObj.installed === "object") {
    for (const [k, v] of Object.entries(aiObj.installed)) installed[k] = !!v;
  }
  const defaultModels: Record<string, string | null> = {};
  if (aiObj.default_models && typeof aiObj.default_models === "object") {
    for (const [k, v] of Object.entries(aiObj.default_models)) {
      defaultModels[k] = typeof v === "string" && v.trim() ? v : null;
    }
  }
  const effortSupported: Record<string, boolean> = {};
  if (aiObj.caps && typeof aiObj.caps === "object") {
    for (const [k, v] of Object.entries(aiObj.caps)) {
      effortSupported[k] = !!(v && typeof v === "object" && (v as any).effort);
    }
  }
  return {
    defaultAi: typeof aiObj.default === "string" && aiObj.default ? aiObj.default : "claude",
    offered,
    installed,
    defaultModels,
    models,
    effortSupported,
    rawAi: aiObj,
  };
}

function needsModelRetry(cat: ServerAiCatalog | null): boolean {
  if (!cat) return true;
  const oc = cat.rawAi?.opencode;
  if (cat.installed.opencode && (!cat.models.opencode?.length || oc?.login?.state === "waiting")) return true;
  if (cat.installed.gemini && !cat.models.gemini?.length) return true;
  if (cat.installed.chatgpt && !cat.models.chatgpt?.length) return true;
  if (Object.values(cat.rawAi?.sign_in || {}).some((x: any) => x?.login?.state === "waiting")) return true;
  return false;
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
      notifyCatalogSubs();
    }
    return parsed;
  } catch {
    return cache.get(machine) || null;
  }
}

export function useServerAiCatalog(machine: string): ServerAiCatalog | null {
  useStore((h) => (machine === "" ? h.status?.ai : null));
  const localCat = machine === "" ? parseAiStatus(H.status?.ai) : null;
  const [, bump] = useState(0);

  useEffect(() => {
    if (machine === "") return;
    const fn = () => bump((n) => n + 1);
    subs.add(fn);
    return () => { subs.delete(fn); };
  }, [machine]);

  useEffect(() => {
    if (machine === "") return;
    let alive = true;
    let timer = 0;
    let tries = 0;

    const poll = async () => {
      const cat = await refreshServerAiCatalog(machine);
      if (!alive) return;
      if (needsModelRetry(cat) && tries < 6) {
        tries++;
        timer = window.setTimeout(() => { if (alive) void poll(); }, 4000);
      }
    };
    void poll();
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [machine]);

  return machine === "" ? localCat : (cache.get(machine) || null);
}

export function serverAis(cat: ServerAiCatalog | null): [string, string][] {
  if (!cat) return ALL_AIS;
  const known = new Set<string>([...cat.offered, ...Object.keys(cat.installed).filter((k) => cat.installed[k])]);
  const filtered = ALL_AIS.filter(([id]) => known.size === 0 || known.has(id));
  return filtered.length ? filtered : ALL_AIS;
}

export function serverModelsFor(cat: ServerAiCatalog | null, ai: string): [string, string][] {
  if (ai === "claude") return CLAUDE_MODELS;
  const list = modelsFor(ai, cat?.rawAi || {});
  if (list.length > 0) return list.map(([id, label]) => [id, label]);
  const dflt = cat?.defaultModels[ai];
  if (dflt) return [[dflt, dflt]];
  return [];
}

export function serverModelRowsFor(cat: ServerAiCatalog | null, ai: string): ModelRow[] {
  return modelRows(ai, cat?.rawAi || {});
}

export function modelLabelFor(cat: ServerAiCatalog | null, ai: string, modelId: string | null | undefined): string {
  const id = (modelId || "").trim();
  if (!id) return "";
  const r = rowOf(ai, id, cat?.rawAi || {});
  if (r) return modelParts(ai, r.name, cat?.rawAi || {})[1];
  const hit = serverModelsFor(cat, ai).find(([m]) => m === id);
  return hit ? modelParts(ai, hit[1], cat?.rawAi || {})[1] : id;
}

export function defaultModelFor(cat: ServerAiCatalog | null, ai: string): { id: string; label: string } {
  const id = (cat?.defaultModels[ai] || (ai === "claude" ? "opus" : "") || "").trim();
  if (!id) return { id: "", label: "" };
  return { id, label: modelLabelFor(cat, ai, id) };
}

export function resolveAgentAiModel(
  agent: ServerAgent | null | undefined,
  liveChatAi: string | null | undefined,
  cat: ServerAiCatalog | null,
): {
  effectiveAi: string;
  effectiveAiLabel: string;
  effectiveModelId: string;
  effectiveModelLabel: string;
  defaultModelLabel: string;
} {
  const effectiveAi = (agent?.ai || liveChatAi || cat?.defaultAi || "claude").trim() || "claude";
  const dflt = defaultModelFor(cat, effectiveAi);
  const effectiveModelId = (agent?.model || "").trim() || dflt.id;
  const effectiveModelLabel = effectiveModelId ? modelLabelFor(cat, effectiveAi, effectiveModelId) : "";
  return {
    effectiveAi,
    effectiveAiLabel: aiName(effectiveAi),
    effectiveModelId,
    effectiveModelLabel,
    defaultModelLabel: dflt.label,
  };
}

/* Sign-in / free-only notice for an AI on `machine` (works identically for local web UI and remote servers). */
export function serverAiNotice(ai: string, cat: ServerAiCatalog | null): Line | null {
  const raw = cat?.rawAi;
  if (!raw || !(raw.installed || {})[ai]) return null;
  if (ai === "opencode") {
    const oc = raw.opencode || {}, login = oc.login || {}, signed: string[] = oc.signed_in || [], waiting = login.state === "waiting";
    const pending = !!oc.pending && !waiting;
    const text: string = waiting
      ? (login.code ? "On the page that opens, sign in and enter the code " + login.code + "." : "Starting the sign-in…")
      : pending ? "Signed in. Paid models start once running work has finished."
      : signed.length ? ""
      : login.state === "failed" ? "The sign-in did not finish" + (login.message ? ": " + login.message + (/[.!?]$/.test(login.message) ? "" : ".") : ".") + " Try again."
      : oc.free_only ? "Free models only. Sign in to use a paid plan."
      : "";
    if (!text) return null;
    const buttons: [string, string][] = waiting
      ? ((login.url ? [["Open the sign-in page", "open"]] : []) as [string, string][]).concat([["Cancel", "cancel"]])
      : pending || signed.length ? [] : [["Sign in", "login"]];
    return { text, buttons };
  }
  const s = (raw.sign_in || {})[ai] || {}, login = s.login || {};
  if (!s.offered) return null;
  if (login.state === "waiting" && login.link) {
    return {
      text: linkLine(ai, login),
      buttons: (login.url ? [["Open the sign-in page", "open"]] as [string, string][] : []).concat([["Cancel", "cancel"]]),
    };
  }
  if (login.state === "waiting") {
    return { text: "Sign in on the page that opened in your browser. If none opened, cancel and try again.", buttons: [["Cancel", "cancel"]] };
  }
  if (s.verify) {
    return { text: "Google wants this account verified before Gemini will work on it. Sign in at accounts.google.com and finish Google's check.", buttons: [] };
  }
  if (s.state === "in") return null;
  if (s.state !== "out") return null;
  const why = login.message ? ": " + login.message + (/[.!?]$/.test(login.message) ? "" : ".") : ".";
  const text = login.state === "failed"
    ? "The sign-in did not finish" + why + " Try again."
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
    if (ai === "opencode") await pressOpenCode(action);
    else await pressSignIn(ai, action);
  } else {
    await pressSignInAt(machine, ai, action);
  }
  await refreshServerAiCatalog(machine);
}
