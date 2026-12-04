/* Live AI & model catalog for a target server (local web UI when machine === "",
   or a paired headless Linux server via /r/<machine>/api/status). */
import { useEffect, useState } from "preact/hooks";
import { aiName } from "../ai";
import { api } from "../api";
import { MODELS } from "../chat/compose";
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
  };
}

export function useServerAiCatalog(machine: string): ServerAiCatalog | null {
  useStore((h) => (machine === "" ? h.status?.ai : null));
  const localCat = machine === "" ? parseAiStatus(H.status?.ai) : null;
  const [remoteCat, setRemoteCat] = useState<ServerAiCatalog | null>(() => cache.get(machine) || null);

  useEffect(() => {
    if (machine === "") return;
    let alive = true;
    const cached = cache.get(machine) || null;
    setRemoteCat(cached);
    void api(at(machine, "/api/status"))
      .then((res) => {
        if (!alive || !res) return;
        const parsed = parseAiStatus(res.ai);
        if (parsed) {
          cache.set(machine, parsed);
          setRemoteCat(parsed);
        }
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [machine]);

  return machine === "" ? localCat : remoteCat;
}

export function serverAis(cat: ServerAiCatalog | null): [string, string][] {
  if (!cat) return ALL_AIS;
  const known = new Set<string>([...cat.offered, ...Object.keys(cat.installed).filter((k) => cat.installed[k])]);
  const filtered = ALL_AIS.filter(([id]) => known.size === 0 || known.has(id));
  return filtered.length ? filtered : ALL_AIS;
}

export function serverModelsFor(cat: ServerAiCatalog | null, ai: string): [string, string][] {
  if (ai === "claude") return CLAUDE_MODELS;
  const list = cat?.models[ai] || [];
  if (list.length > 0) return list;
  const dflt = cat?.defaultModels[ai];
  if (dflt) return [[dflt, dflt]];
  return [];
}

export function modelLabelFor(cat: ServerAiCatalog | null, ai: string, modelId: string | null | undefined): string {
  const id = (modelId || "").trim();
  if (!id) return "";
  const hit = serverModelsFor(cat, ai).find(([m]) => m === id);
  return hit ? hit[1] : id;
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
