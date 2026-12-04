/* Server Integrations & Hooks tab: MCP Servers, Channels & Alerts, and Inbound Webhooks.
   Routes every call through `at(machine, "/api/hooks")` so Desktop controls paired headless
   Linux servers seamlessly and Headless Linux Web UI controls itself when `machine === ""`. */
import { useCallback, useEffect, useMemo, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { at, bare } from "../remote/route";
import { useStore } from "../store";
import { Group } from "../ui/Group";
import { Segmented } from "../ui/Segmented";
import { SettingsRow } from "../ui/SettingsRow";
import { Switch } from "../ui/Switch";
import { ago } from "../util";
import "./agents.css";
import { priorityLabel, type ServerAgent, type TaskPriority } from "./agents";

export type McpTransport = "stdio" | "http";

export type McpIntegration = {
  id: string;
  name: string;
  transport: McpTransport;
  enabled: boolean;
  description?: string;
  command?: string;
  args?: string[];
  env?: Record<string, string>;
  url?: string;
  headers?: Record<string, string>;
  agent_ids?: string[];
  created_at?: number;
  updated_at?: number;
};

export type McpPreset = {
  id?: string;
  key?: string;
  name: string;
  label?: string;
  description?: string;
  transport: McpTransport;
  command?: string;
  args?: string[];
  env?: Record<string, string>;
  env_keys?: string[];
  url?: string;
  headers?: Record<string, string>;
};

export type OutboundKind = "discord" | "slack" | "telegram" | "ntfy" | "webhook";

export type OutboundChannel = {
  id: string;
  name: string;
  kind: OutboundKind;
  enabled: boolean;
  url?: string;
  events?: string[];
  agent_ids?: string[];
  telegram_bot_token?: string;
  telegram_chat_id?: string;
  telegram_inbound?: boolean;
  telegram_allowed_chats?: string[];
  last_sent_at?: number | null;
  last_error?: string | null;
  created_at?: number;
  updated_at?: number;
};

export type InboundWebhook = {
  id: string;
  name: string;
  enabled: boolean;
  secret?: string;
  endpoint_path?: string;
  endpoint?: string;
  agent_id?: string | null;
  priority?: TaskPriority;
  project?: string | null;
  prompt_template?: string;
  verify_mode?: string;
  verify_cmd?: string | null;
  hits?: number;
  hit_count?: number;
  last_hit_at?: number | null;
  created_at?: number;
  updated_at?: number;
};

type HooksReply = {
  ok: boolean;
  capable?: boolean;
  inbound?: InboundWebhook[];
  outbound?: OutboundChannel[];
  mcp_servers?: McpIntegration[];
  mcp_presets?: McpPreset[];
  error?: string;
};

export type IntegrationsTabProps = {
  machine: string;
  agents: ServerAgent[];
};

type SubSection = "mcp" | "channels" | "webhooks";

type TestFeedback = {
  ok: boolean;
  message: string;
};

const ALL_EVENTS: { id: string; label: string; hint: string }[] = [
  { id: "done", label: "done", hint: "Task finished & verified" },
  { id: "failed", label: "failed", hint: "Task failed after retries" },
  { id: "blocked", label: "blocked", hint: "Task waiting on approval or input" },
  { id: "circuit_open", label: "circuit_open", hint: "Agent paused after consecutive failures" },
  { id: "started", label: "started", hint: "Agent claimed and started a task" },
];

const DEFAULT_EVENTS = ["done", "failed", "blocked", "circuit_open"];

const KIND_LABELS: Record<OutboundKind, string> = {
  discord: "Discord",
  slack: "Slack",
  telegram: "Telegram",
  ntfy: "ntfy",
  webhook: "Custom Webhook",
};

const KIND_URL_PLACEHOLDER: Record<OutboundKind, string> = {
  discord: "https://discord.com/api/webhooks/...",
  slack: "https://hooks.slack.com/services/T00000/B00000/XXXXXX",
  telegram: "",
  ntfy: "https://ntfy.sh/fridae-server-alerts",
  webhook: "https://example.com/webhooks/fridae",
};

const FALLBACK_MCP_PRESETS: McpPreset[] = [
  {
    key: "github",
    name: "github",
    label: "GitHub",
    description: "Issues, PRs, code search, and repository automation.",
    transport: "stdio",
    command: "npx",
    args: ["-y", "@modelcontextprotocol/server-github"],
    env: { GITHUB_PERSONAL_ACCESS_TOKEN: "" },
  },
  {
    key: "postgres",
    name: "postgres",
    label: "PostgreSQL",
    description: "Read-only SQL inspection and schema discovery against PostgreSQL.",
    transport: "stdio",
    command: "npx",
    args: ["-y", "@modelcontextprotocol/server-postgres", "postgresql://user:pass@localhost:5432/dbname"],
  },
  {
    key: "docker",
    name: "docker",
    label: "Docker",
    description: "Inspect containers, logs, compose stacks, and images.",
    transport: "stdio",
    command: "npx",
    args: ["-y", "@modelcontextprotocol/server-docker"],
  },
  {
    key: "playwright",
    name: "playwright",
    label: "Playwright",
    description: "Headless browser navigation, screenshots, and E2E checks.",
    transport: "stdio",
    command: "npx",
    args: ["-y", "@playwright/mcp@latest"],
  },
  {
    key: "home-assistant",
    name: "home-assistant",
    label: "Home Assistant",
    description: "Control and query Home Assistant entities over MCP HTTP.",
    transport: "http",
    url: "http://homeassistant.local:8123/mcp_server/sse",
    headers: { Authorization: "Bearer YOUR_LONG_LIVED_TOKEN" },
  },
  {
    key: "notion",
    name: "notion",
    label: "Notion",
    description: "Search pages, databases, and write docs in Notion.",
    transport: "stdio",
    command: "npx",
    args: ["-y", "@notionhq/notion-mcp-server"],
    env: { NOTION_TOKEN: "" },
  },
  {
    key: "linear",
    name: "linear",
    label: "Linear",
    description: "Track issues, cycles, and project updates in Linear.",
    transport: "http",
    url: "https://mcp.linear.app/sse",
    headers: { Authorization: "Bearer YOUR_LINEAR_TOKEN" },
  },
  {
    key: "filesystem",
    name: "filesystem",
    label: "Filesystem",
    description: "Scoped read/write access to specific host directories.",
    transport: "stdio",
    command: "npx",
    args: ["-y", "@modelcontextprotocol/server-filesystem", "/srv/projects"],
  },
];

const I = {
  refresh: (
    <svg width="13" height="13" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M12 7a5 5 0 1 1-1.3-3.4M12 2.5v2.6H9.4" />
    </svg>
  ),
  copy: (
    <svg width="12" height="12" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <rect x="4.5" y="4.5" width="7.5" height="7.5" rx="1.4" />
      <path d="M9.5 4.5V2.8A1.3 1.3 0 0 0 8.2 1.5H2.8A1.3 1.3 0 0 0 1.5 2.8v5.4a1.3 1.3 0 0 0 1.3 1.3h1.7" />
    </svg>
  ),
  check: (
    <svg width="12" height="12" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M2.5 7.3L5.6 10.4L11.5 3.6" />
    </svg>
  ),
  rotate: (
    <svg width="12" height="12" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M11.6 6.2A4.8 4.8 0 1 0 11 9.8" />
      <path d="M12 3v3.3H8.7" />
    </svg>
  ),
  send: (
    <svg width="12" height="12" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M12.5 1.8L6.2 8.1M12.5 1.8L8.4 12.4L6.2 8.1L1.6 5.8L12.5 1.8Z" />
    </svg>
  ),
  plug: (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M6 2v3.5M10 2v3.5M4.5 5.5h7v2.4a3.5 3.5 0 0 1-7 0V5.5ZM8 11.4V14" />
    </svg>
  ),
  bell: (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M4.2 6.8a3.8 3.8 0 1 1 7.6 0c0 3.2 1.2 4.2 1.2 4.2H3s1.2-1 1.2-4.2ZM6.6 13.2a1.6 1.6 0 0 0 2.8 0" />
    </svg>
  ),
  webhook: (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <circle cx="8" cy="4" r="2" />
      <circle cx="4" cy="11.5" r="2" />
      <circle cx="12" cy="11.5" r="2" />
      <path d="M7 5.7L5 9.8M9 5.7l2 4.1M6 11.5h4" />
    </svg>
  ),
};

async function copyText(text: string): Promise<boolean> {
  try {
    if (navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    /* fall back to execCommand */
  }
  try {
    const ta = document.createElement("textarea");
    ta.value = text;
    ta.style.position = "fixed";
    ta.style.opacity = "0";
    document.body.appendChild(ta);
    ta.select();
    const ok = document.execCommand("copy");
    document.body.removeChild(ta);
    return ok;
  } catch {
    return false;
  }
}

/* Split shell-like args while preserving quoted strings */
function parseArgsInput(raw: string): string[] {
  const s = raw.trim();
  if (!s) return [];
  const out: string[] = [];
  let cur = "";
  let quote: '"' | "'" | null = null;
  for (let i = 0; i < s.length; i++) {
    const ch = s[i];
    if (quote) {
      if (ch === quote) quote = null;
      else cur += ch;
    } else if (ch === '"' || ch === "'") {
      quote = ch;
    } else if (/\s/.test(ch)) {
      if (cur) {
        out.push(cur);
        cur = "";
      }
    } else {
      cur += ch;
    }
  }
  if (cur) out.push(cur);
  return out;
}

function formatArgsInput(args?: string[]): string {
  if (!args || !args.length) return "";
  return args.map((a) => (/\s/.test(a) ? `"${a.replace(/"/g, '\\"')}"` : a)).join(" ");
}

function parseKvLines(raw: string, sep: "=" | ":"): Record<string, string> {
  const out: Record<string, string> = {};
  for (const line of raw.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith("#")) continue;
    let idx = trimmed.indexOf(sep);
    if (idx < 0 && sep === ":") idx = trimmed.indexOf("=");
    if (idx <= 0) continue;
    const k = trimmed.slice(0, idx).trim();
    const v = trimmed.slice(idx + 1).trim();
    if (k) out[k] = v;
  }
  return out;
}

function formatKvLines(map?: Record<string, string>, sep: "=" | ":" = "=", keysOnly?: string[]): string {
  const entries = map ? Object.entries(map) : [];
  if (entries.length) {
    return entries.map(([k, v]) => (sep === ":" ? `${k}: ${v}` : `${k}=${v}`)).join("\n");
  }
  if (keysOnly && keysOnly.length) {
    return keysOnly.map((k) => (sep === ":" ? `${k}: ` : `${k}=`)).join("\n");
  }
  return "";
}

function maskUrl(raw?: string): string {
  if (!raw) return "";
  try {
    const u = new URL(raw);
    const parts = u.pathname.split("/").filter(Boolean);
    if (parts.length <= 1) return u.origin + u.pathname;
    const tail = parts[parts.length - 1];
    const maskedTail = tail.length > 8 ? `${tail.slice(0, 4)}…${tail.slice(-4)}` : "••••";
    return `${u.origin}/${parts.slice(0, -1).join("/")}/${maskedTail}`;
  } catch {
    return raw.length > 48 ? raw.slice(0, 44) + "…" : raw;
  }
}

function formatAgentScope(agentIds: string[] | undefined, agentById: Map<string, ServerAgent>): string {
  if (!agentIds || agentIds.length === 0) return "All agents";
  const names = agentIds.map((id) => agentById.get(id)?.name || id);
  if (names.length <= 2) return names.join(", ");
  return `${names[0]}, ${names[1]} +${names.length - 2}`;
}

function webhookEndpoint(hook: InboundWebhook): string {
  return hook.endpoint_path || hook.endpoint || `/api/hooks/in/${hook.id}`;
}

function extractOneTimeSecret(r: any): string {
  const raw = r?.secret || r?.hook?.secret || r?.webhook?.secret || "";
  return typeof raw === "string" ? raw : "";
}

export function IntegrationsTab({ machine, agents }: IntegrationsTabProps) {
  const projects = useStore((s) => s.projects);
  const webMode = useStore((s) => !!s.status?.web_mode);

  const [section, setSection] = useState<SubSection>("mcp");
  const [loading, setLoading] = useState(false);
  const [capable, setCapable] = useState(true);
  const [loadErr, setLoadErr] = useState("");
  const [actionErr, setActionErr] = useState("");
  const [actionNotice, setActionNotice] = useState("");

  const [mcpServers, setMcpServers] = useState<McpIntegration[]>([]);
  const [serverPresets, setServerPresets] = useState<McpPreset[]>([]);
  const [outbound, setOutbound] = useState<OutboundChannel[]>([]);
  const [inbound, setInbound] = useState<InboundWebhook[]>([]);

  const [pendingIds, setPendingIds] = useState<Record<string, boolean>>({});
  const [copiedKey, setCopiedKey] = useState("");
  const [revealedSecrets, setRevealedSecrets] = useState<Record<string, boolean>>({});
  const [oneTimeSecret, setOneTimeSecret] = useState<{
    hookId: string;
    hookName: string;
    endpoint: string;
    secret: string;
  } | null>(null);
  const [testResults, setTestResults] = useState<Record<string, TestFeedback>>({});

  /* --- MCP form state --- */
  const mcpNameRef = useRef<HTMLInputElement>(null);
  const [selectedPreset, setSelectedPreset] = useState("");
  const [mcpName, setMcpName] = useState("");
  const [mcpDesc, setMcpDesc] = useState("");
  const [mcpTransport, setMcpTransport] = useState<McpTransport>("stdio");
  const [mcpCommand, setMcpCommand] = useState("npx");
  const [mcpArgs, setMcpArgs] = useState("");
  const [mcpEnv, setMcpEnv] = useState("");
  const [mcpUrl, setMcpUrl] = useState("");
  const [mcpHeaders, setMcpHeaders] = useState("");
  const [mcpAgentIds, setMcpAgentIds] = useState<string[]>([]);
  const [mcpSaving, setMcpSaving] = useState(false);
  const [mcpErr, setMcpErr] = useState("");

  /* --- Outbound Channel form state --- */
  const [chKind, setChKind] = useState<OutboundKind>("discord");
  const [chName, setChName] = useState("");
  const [chUrl, setChUrl] = useState("");
  const [chTgToken, setChTgToken] = useState("");
  const [chShowTgToken, setChShowTgToken] = useState(false);
  const [chTgChatId, setChTgChatId] = useState("");
  const [chTgInbound, setChTgInbound] = useState(false);
  const [chTgAllowed, setChTgAllowed] = useState("");
  const [chEvents, setChEvents] = useState<string[]>(DEFAULT_EVENTS);
  const [chAgentIds, setChAgentIds] = useState<string[]>([]);
  const [chSaving, setChSaving] = useState(false);
  const [chErr, setChErr] = useState("");

  /* --- Inbound Webhook form state --- */
  const [whName, setWhName] = useState("");
  const [whAgentId, setWhAgentId] = useState("");
  const [whPriority, setWhPriority] = useState<TaskPriority>("normal");
  const [whProject, setWhProject] = useState("");
  const [whCustomProject, setWhCustomProject] = useState("");
  const [whPrompt, setWhPrompt] = useState(
    "Handle incoming webhook event:\n\n{{payload}}"
  );
  const [whVerifyCmd, setWhVerifyCmd] = useState("");
  const [whSaving, setWhSaving] = useState(false);
  const [whErr, setWhErr] = useState("");

  const agentById = useMemo(() => {
    const map = new Map<string, ServerAgent>();
    for (const a of agents) map.set(a.id, a);
    return map;
  }, [agents]);

  const machineProjects = useMemo(() => {
    return projects
      .filter((p) => (machine ? p.machine === machine : !p.machine))
      .map((p) => ({ path: bare(p.path), name: p.name }));
  }, [projects, machine]);

  const allowPathInput = webMode || !!machine;

  /* Merge server-returned presets with built-in catalog so all quick-add presets are always accessible */
  const presets = useMemo(() => {
    const fallbackByKey = new Map<string, McpPreset>();
    for (const p of FALLBACK_MCP_PRESETS) {
      fallbackByKey.set((p.key || p.name).toLowerCase(), p);
    }
    const byKey = new Map<string, McpPreset>();
    for (const p of serverPresets) {
      const k = (p.key || p.id || p.name).toLowerCase();
      const fb = fallbackByKey.get(k);
      byKey.set(k, !p.label && fb?.label ? { ...p, label: fb.label } : p);
    }
    for (const p of FALLBACK_MCP_PRESETS) {
      const k = (p.key || p.name).toLowerCase();
      if (!byKey.has(k)) byKey.set(k, p);
    }
    return Array.from(byKey.values());
  }, [serverPresets]);

  const hasCustomPreset = useMemo(
    () =>
      presets.some(
        (p) =>
          (p.key && p.key.toLowerCase() === "custom") ||
          (p.id && p.id.toLowerCase() === "custom")
      ),
    [presets]
  );

  const loadHooks = useCallback(async () => {
    setLoading(true);
    setLoadErr("");
    try {
      const r = (await api(at(machine, "/api/hooks"))) as HooksReply | null;
      if (!r || r.ok === false) {
        setLoadErr((r && r.error) || "Could not load server integrations.");
        return;
      }
      setCapable(r.capable !== false);
      setMcpServers(Array.isArray(r.mcp_servers) ? r.mcp_servers : []);
      setServerPresets(Array.isArray(r.mcp_presets) ? r.mcp_presets : []);
      setOutbound(Array.isArray(r.outbound) ? r.outbound : []);
      setInbound(Array.isArray(r.inbound) ? r.inbound : []);
    } catch {
      setLoadErr("Could not reach server for integrations.");
    } finally {
      setLoading(false);
    }
  }, [machine]);

  useEffect(() => {
    setActionErr("");
    setActionNotice("");
    setTestResults({});
    setRevealedSecrets({});
    setOneTimeSecret(null);
    void loadHooks();
  }, [machine, loadHooks]);

  useEffect(() => {
    const onRefresh = () => {
      void loadHooks();
    };
    window.addEventListener("fridae-agents-refresh", onRefresh);
    return () => window.removeEventListener("fridae-agents-refresh", onRefresh);
  }, [loadHooks]);

  const postHook = async (payload: Record<string, unknown>): Promise<any> => {
    try {
      const r = await api(at(machine, "/api/hooks"), payload);
      return r || { ok: false, error: "Could not reach server." };
    } catch {
      return { ok: false, error: "Could not reach server." };
    }
  };

  const withPending = async (key: string, fn: () => Promise<void>) => {
    setPendingIds((p) => ({ ...p, [key]: true }));
    setActionErr("");
    setActionNotice("");
    try {
      await fn();
    } finally {
      setPendingIds((p) => {
        const next = { ...p };
        delete next[key];
        return next;
      });
    }
  };

  const doCopy = async (key: string, text: string) => {
    const ok = await copyText(text);
    if (ok) {
      setCopiedKey(key);
      window.setTimeout(() => {
        setCopiedKey((cur) => (cur === key ? "" : cur));
      }, 1800);
    }
  };

  /* --- MCP Handlers --- */
  const applyMcpPreset = (preset: McpPreset | null) => {
    setMcpErr("");
    if (!preset) {
      setSelectedPreset("__custom__");
      setMcpName("");
      setMcpDesc("");
      setMcpTransport("stdio");
      setMcpCommand("");
      setMcpArgs("");
      setMcpEnv("");
      setMcpUrl("");
      setMcpHeaders("");
      window.setTimeout(() => mcpNameRef.current?.focus(), 0);
      return;
    }
    const key = (preset.key || preset.id || preset.name).toLowerCase();
    const isCustom = key === "custom";
    setSelectedPreset(key);
    setMcpName(isCustom && preset.name.toLowerCase() === "custom" ? "" : preset.name);
    setMcpDesc(preset.description || "");
    const tr: McpTransport = preset.transport === "http" ? "http" : "stdio";
    setMcpTransport(tr);
    setMcpCommand(preset.command || (tr === "stdio" && !isCustom ? "npx" : ""));
    setMcpArgs(formatArgsInput(preset.args));
    setMcpEnv(formatKvLines(preset.env, "=", preset.env_keys));
    setMcpUrl(preset.url || "");
    setMcpHeaders(formatKvLines(preset.headers, ":"));
    window.setTimeout(() => mcpNameRef.current?.focus(), 0);
  };

  const toggleScopeAgent = (list: string[], id: string, setter: (v: string[]) => void) => {
    if (list.includes(id)) setter(list.filter((x) => x !== id));
    else setter([...list, id]);
  };

  const handleCreateMcp = async (e: Event) => {
    e.preventDefault();
    setMcpErr("");
    const name = mcpName.trim();
    if (!name) {
      setMcpErr("Enter a name for this MCP server.");
      return;
    }
    if (mcpTransport === "stdio" && !mcpCommand.trim()) {
      setMcpErr("Enter a command to launch the stdio MCP server (e.g. npx, uvx, docker).");
      return;
    }
    if (mcpTransport === "http" && !mcpUrl.trim()) {
      setMcpErr("Enter an HTTP/SSE endpoint URL for this MCP server.");
      return;
    }
    setMcpSaving(true);
    try {
      const payload: Record<string, unknown> = {
        action: "create_mcp",
        name,
        description: mcpDesc.trim(),
        transport: mcpTransport,
        agent_ids: mcpAgentIds,
      };
      if (mcpTransport === "stdio") {
        payload.command = mcpCommand.trim();
        payload.args = parseArgsInput(mcpArgs);
        payload.env = parseKvLines(mcpEnv, "=");
      } else {
        payload.url = mcpUrl.trim();
        payload.headers = parseKvLines(mcpHeaders, ":");
      }
      const r = await postHook(payload);
      if (!r.ok) {
        setMcpErr(r.error || "Failed to add MCP server.");
        return;
      }
      setSelectedPreset("");
      setMcpName("");
      setMcpDesc("");
      setMcpCommand("npx");
      setMcpArgs("");
      setMcpEnv("");
      setMcpUrl("");
      setMcpHeaders("");
      setMcpAgentIds([]);
      setActionNotice(`Added MCP server "${name}".`);
      await loadHooks();
    } finally {
      setMcpSaving(false);
    }
  };

  const handleToggleMcp = (srv: McpIntegration, nextEnabled: boolean) =>
    withPending("mcp:" + srv.id, async () => {
      const r = await postHook({ action: "toggle_mcp", id: srv.id, enabled: nextEnabled });
      if (!r.ok) {
        setActionErr(r.error || "Could not update MCP server.");
        return;
      }
      setMcpServers((cur) => cur.map((x) => (x.id === srv.id ? { ...x, enabled: nextEnabled } : x)));
    });

  const handleDeleteMcp = (srv: McpIntegration) =>
    withPending("mcp-del:" + srv.id, async () => {
      const r = await postHook({ action: "delete_mcp", id: srv.id });
      if (!r.ok) {
        setActionErr(r.error || "Could not delete MCP server.");
        return;
      }
      setMcpServers((cur) => cur.filter((x) => x.id !== srv.id));
      setActionNotice(`Removed MCP server "${srv.name}".`);
    });

  /* --- Outbound Channel Handlers --- */
  const toggleChEvent = (ev: string) => {
    setChEvents((cur) => (cur.includes(ev) ? cur.filter((x) => x !== ev) : [...cur, ev]));
  };

  const handleCreateChannel = async (e: Event) => {
    e.preventDefault();
    setChErr("");
    const name = chName.trim() || `${KIND_LABELS[chKind]} alerts`;
    if (chKind === "telegram") {
      if (!chTgToken.trim()) {
        setChErr("Enter your Telegram bot token from @BotFather.");
        return;
      }
      if (!chTgChatId.trim()) {
        setChErr("Enter a Telegram chat ID to deliver notifications to.");
        return;
      }
    } else if (!chUrl.trim()) {
      setChErr(`Enter a ${KIND_LABELS[chKind]} webhook URL.`);
      return;
    }
    if (chEvents.length === 0 && !(chKind === "telegram" && chTgInbound)) {
      setChErr("Select at least one task event to send alerts for.");
      return;
    }

    const allowedChats = chTgAllowed
      .split(/[,\s]+/)
      .map((s) => s.trim())
      .filter(Boolean);

    setChSaving(true);
    try {
      const payload: Record<string, unknown> = {
        action: "create_outbound",
        name,
        kind: chKind,
        events: chEvents,
        agent_ids: chAgentIds,
      };
      if (chKind === "telegram") {
        payload.telegram_bot_token = chTgToken.trim();
        payload.telegram_chat_id = chTgChatId.trim();
        payload.telegram_inbound = chTgInbound;
        payload.telegram_allowed_chats = allowedChats;
      } else {
        payload.url = chUrl.trim();
      }
      const r = await postHook(payload);
      if (!r.ok) {
        setChErr(r.error || "Failed to add channel.");
        return;
      }
      setChName("");
      setChUrl("");
      setChTgToken("");
      setChTgChatId("");
      setChTgInbound(false);
      setChTgAllowed("");
      setChEvents(DEFAULT_EVENTS);
      setChAgentIds([]);
      setActionNotice(`Added ${KIND_LABELS[chKind]} channel "${name}".`);
      await loadHooks();
    } finally {
      setChSaving(false);
    }
  };

  const handleToggleChannel = (ch: OutboundChannel, nextEnabled: boolean) =>
    withPending("ch:" + ch.id, async () => {
      const r = await postHook({ action: "toggle_outbound", id: ch.id, enabled: nextEnabled });
      if (!r.ok) {
        setActionErr(r.error || "Could not update channel.");
        return;
      }
      setOutbound((cur) => cur.map((x) => (x.id === ch.id ? { ...x, enabled: nextEnabled } : x)));
    });

  const handleTestChannel = (ch: OutboundChannel) =>
    withPending("ch-test:" + ch.id, async () => {
      const r = await postHook({ action: "test_outbound", id: ch.id });
      if (!r.ok) {
        setTestResults((cur) => ({
          ...cur,
          [ch.id]: { ok: false, message: r.error || "Test notification failed." },
        }));
        return;
      }
      setTestResults((cur) => ({
        ...cur,
        [ch.id]: {
          ok: true,
          message: r.message || r.detail || "Test notification delivered.",
        },
      }));
    });

  const handleDeleteChannel = (ch: OutboundChannel) =>
    withPending("ch-del:" + ch.id, async () => {
      const r = await postHook({ action: "delete_outbound", id: ch.id });
      if (!r.ok) {
        setActionErr(r.error || "Could not delete channel.");
        return;
      }
      setOutbound((cur) => cur.filter((x) => x.id !== ch.id));
      setActionNotice(`Removed channel "${ch.name}".`);
    });

  /* --- Inbound Webhook Handlers --- */
  const effWhProject = bare(
    (allowPathInput && machineProjects.length === 0
      ? whCustomProject
      : whProject === "__custom__"
        ? whCustomProject
        : whProject) || ""
  ).trim();

  const handleCreateWebhook = async (e: Event) => {
    e.preventDefault();
    setWhErr("");
    const name = whName.trim();
    if (!name) {
      setWhErr("Enter a name for this inbound webhook.");
      return;
    }
    setWhSaving(true);
    try {
      const verifyCmd = whVerifyCmd.trim();
      const payload: Record<string, unknown> = {
        action: "create_inbound",
        name,
        agent_id: whAgentId || null,
        priority: whPriority,
        project: effWhProject || null,
        prompt_template: whPrompt.trim() || "{{payload}}",
        verify_mode: verifyCmd ? "command" : "none",
        verify_cmd: verifyCmd || null,
      };
      const r = await postHook(payload);
      if (!r.ok) {
        setWhErr(r.error || "Failed to create inbound webhook.");
        return;
      }
      const returnedSecret = extractOneTimeSecret(r);
      const createdId = r.id || r.hook?.id || r.webhook?.id || "";
      const createdEndpoint =
        r.endpoint_path ||
        r.endpoint ||
        r.hook?.endpoint_path ||
        r.hook?.endpoint ||
        r.webhook?.endpoint_path ||
        r.webhook?.endpoint ||
        (createdId ? `/api/hooks/in/${createdId}` : "");
      if (returnedSecret) {
        setOneTimeSecret({
          hookId: createdId,
          hookName: name,
          endpoint: createdEndpoint,
          secret: returnedSecret,
        });
        if (createdId) {
          setRevealedSecrets((cur) => ({ ...cur, [createdId]: true }));
        }
      }
      setWhName("");
      setWhAgentId("");
      setWhPriority("normal");
      setWhProject("");
      setWhCustomProject("");
      setWhPrompt("Handle incoming webhook event:\n\n{{payload}}");
      setWhVerifyCmd("");
      setActionNotice(
        returnedSecret
          ? `Created inbound webhook "${name}". Copy the one-time secret below — it is shown once.`
          : `Created inbound webhook "${name}".`
      );
      await loadHooks();
    } finally {
      setWhSaving(false);
    }
  };

  const handleToggleWebhook = (wh: InboundWebhook, nextEnabled: boolean) =>
    withPending("wh:" + wh.id, async () => {
      const r = await postHook({ action: "toggle_inbound", id: wh.id, enabled: nextEnabled });
      if (!r.ok) {
        setActionErr(r.error || "Could not update webhook.");
        return;
      }
      setInbound((cur) => cur.map((x) => (x.id === wh.id ? { ...x, enabled: nextEnabled } : x)));
    });

  const handleRotateSecret = (wh: InboundWebhook) =>
    withPending("wh-rot:" + wh.id, async () => {
      const r = await postHook({ action: "rotate_secret", id: wh.id });
      if (!r.ok) {
        setActionErr(r.error || "Could not rotate webhook secret.");
        return;
      }
      const nextSecret = extractOneTimeSecret(r);
      const endpoint =
        r.endpoint_path ||
        r.endpoint ||
        r.hook?.endpoint_path ||
        r.hook?.endpoint ||
        r.webhook?.endpoint_path ||
        r.webhook?.endpoint ||
        webhookEndpoint(wh);
      if (nextSecret) {
        setOneTimeSecret({
          hookId: wh.id,
          hookName: wh.name,
          endpoint,
          secret: nextSecret,
        });
        setInbound((cur) => cur.map((x) => (x.id === wh.id ? { ...x, secret: nextSecret } : x)));
        setRevealedSecrets((cur) => ({ ...cur, [wh.id]: true }));
      } else {
        await loadHooks();
      }
      setActionNotice(`Rotated secret for "${wh.name}". Shown once — copy now and update external callers.`);
    });

  const handleDeleteWebhook = (wh: InboundWebhook) =>
    withPending("wh-del:" + wh.id, async () => {
      const r = await postHook({ action: "delete_inbound", id: wh.id });
      if (!r.ok) {
        setActionErr(r.error || "Could not delete webhook.");
        return;
      }
      setInbound((cur) => cur.filter((x) => x.id !== wh.id));
      setOneTimeSecret((cur) => (cur && cur.hookId === wh.id ? null : cur));
      setActionNotice(`Deleted webhook "${wh.name}".`);
    });

  const buildCurlSnippet = (wh: InboundWebhook, secretOverride?: string) => {
    const endpoint = webhookEndpoint(wh);
    const base =
      !machine && typeof window !== "undefined" && /^https?:/.test(window.location.origin)
        ? window.location.origin
        : "http://<server-host>:<port>";
    const secretVal = secretOverride || wh.secret || "<HOOK_SECRET>";
    return [
      `curl -X POST "${base}${endpoint}" \\`,
      `  -H "Content-Type: application/json" \\`,
      `  -H "X-Hook-Secret: ${secretVal}" \\`,
      `  -d '{"event":"alert","title":"Build failed","body":"Details here"}'`,
    ].join("\n");
  };

  return (
    <div class="hk-wrap">
      <div class="ag-head">
        <div class="st-title">
          <h1>Integrations &amp; Hooks</h1>
          <p>
            Connect MCP tool servers, alert channels (Discord, Slack, Telegram, ntfy), and inbound webhooks that queue work directly onto this server.
          </p>
        </div>
        <div class="ag-head-acts">
          <button
            type="button"
            class="pill sm quiet"
            disabled={loading}
            onClick={() => void loadHooks()}
          >
            {I.refresh}
            <span>{loading ? "Refreshing…" : "Refresh"}</span>
          </button>
        </div>
      </div>

      {!capable && (
        <div class="hk-warn-banner" role="status">
          This server does not currently advertise hooks &amp; integrations capability. Upgrade the remote Fridae server to enable MCP integrations, alert channels, and inbound webhooks.
        </div>
      )}
      {loadErr && (
        <div class="ag-err-banner" role="alert">
          {loadErr}
        </div>
      )}
      {actionErr && (
        <div class="ag-err-banner" role="alert">
          {actionErr}
        </div>
      )}
      {actionNotice && (
        <div class="ag-ok-banner" role="status">
          {actionNotice}
        </div>
      )}

      <div class="hk-subnav">
        <Segmented<SubSection>
          label="Integration category"
          pressed
          value={section}
          onPick={setSection}
          options={[
            {
              value: "mcp",
              label: (
                <span class="hk-tab-lbl">
                  <span>MCP Servers</span>
                  <span class="hk-tab-n">{mcpServers.length}</span>
                </span>
              ),
            },
            {
              value: "channels",
              label: (
                <span class="hk-tab-lbl">
                  <span>Channels &amp; Alerts</span>
                  <span class="hk-tab-n">{outbound.length}</span>
                </span>
              ),
            },
            {
              value: "webhooks",
              label: (
                <span class="hk-tab-lbl">
                  <span>Inbound Webhooks</span>
                  <span class="hk-tab-n">{inbound.length}</span>
                </span>
              ),
            },
          ]}
        />
      </div>

      {/* ====================================================================
          SUB-TAB 1: MCP SERVERS
         ==================================================================== */}
      {section === "mcp" && (
        <div class="hk-section">
          <Group title="Quick-add MCP presets" bare>
            <div class="hk-preset-row" role="list" aria-label="MCP server presets">
              {presets.map((p) => {
                const key = (p.key || p.id || p.name).toLowerCase();
                const on = selectedPreset === key;
                const display = p.label || p.name;
                return (
                  <button
                    key={key}
                    type="button"
                    class={"hk-preset-chip" + (on ? " on" : "")}
                    title={p.description || `${display} (${p.transport})`}
                    onClick={() => applyMcpPreset(p)}
                  >
                    <span>{display}</span>
                    {key !== "custom" && <span class="hk-preset-tr">{p.transport}</span>}
                  </button>
                );
              })}
              {!hasCustomPreset && (
                <button
                  type="button"
                  class={"hk-preset-chip" + (selectedPreset === "__custom__" ? " on" : "")}
                  onClick={() => applyMcpPreset(null)}
                >
                  <span>Custom</span>
                </button>
              )}
            </div>
          </Group>

          <form class="sg hk-form-card" onSubmit={handleCreateMcp}>
            <div class="tq-form-head">
              <h3>Add MCP server</h3>
              <Segmented<McpTransport>
                label="MCP transport"
                pressed
                value={mcpTransport}
                onPick={setMcpTransport}
                options={[
                  { value: "stdio", label: "stdio" },
                  { value: "http", label: "http" },
                ]}
              />
            </div>

            {mcpErr && (
              <div class="ag-err-banner" role="alert">
                {mcpErr}
              </div>
            )}

            <div class="tq-form-grid">
              <div class="ag-field">
                <label for="hk-mcp-name">Server name</label>
                <input
                  ref={mcpNameRef}
                  id="hk-mcp-name"
                  type="text"
                  class="field"
                  placeholder="github"
                  value={mcpName}
                  onInput={(e) => setMcpName((e.target as HTMLInputElement).value)}
                />
              </div>
              <div class="ag-field">
                <label for="hk-mcp-desc">Description (optional)</label>
                <input
                  id="hk-mcp-desc"
                  type="text"
                  class="field"
                  placeholder="What tools this server exposes to agents"
                  value={mcpDesc}
                  onInput={(e) => setMcpDesc((e.target as HTMLInputElement).value)}
                />
              </div>
            </div>

            {mcpTransport === "stdio" ? (
              <>
                <div class="tq-form-grid">
                  <div class="ag-field">
                    <label for="hk-mcp-cmd">Command</label>
                    <input
                      id="hk-mcp-cmd"
                      type="text"
                      class="field ag-mono-in"
                      placeholder="npx"
                      value={mcpCommand}
                      onInput={(e) => setMcpCommand((e.target as HTMLInputElement).value)}
                    />
                  </div>
                  <div class="ag-field">
                    <label for="hk-mcp-args">Arguments</label>
                    <input
                      id="hk-mcp-args"
                      type="text"
                      class="field ag-mono-in"
                      placeholder="-y @modelcontextprotocol/server-github"
                      value={mcpArgs}
                      onInput={(e) => setMcpArgs((e.target as HTMLInputElement).value)}
                    />
                  </div>
                </div>
                <div class="ag-field">
                  <label for="hk-mcp-env">Environment variables (KEY=VALUE, one per line)</label>
                  <textarea
                    id="hk-mcp-env"
                    class="field ag-mono-in hk-kv-area"
                    rows={2}
                    placeholder="GITHUB_PERSONAL_ACCESS_TOKEN=ghp_..."
                    value={mcpEnv}
                    onInput={(e) => setMcpEnv((e.target as HTMLTextAreaElement).value)}
                  />
                </div>
              </>
            ) : (
              <>
                <div class="ag-field">
                  <label for="hk-mcp-url">Endpoint URL</label>
                  <input
                    id="hk-mcp-url"
                    type="url"
                    class="field ag-mono-in"
                    placeholder="https://mcp.example.com/sse"
                    value={mcpUrl}
                    onInput={(e) => setMcpUrl((e.target as HTMLInputElement).value)}
                  />
                </div>
                <div class="ag-field">
                  <label for="hk-mcp-headers">HTTP headers (Header: Value, one per line)</label>
                  <textarea
                    id="hk-mcp-headers"
                    class="field ag-mono-in hk-kv-area"
                    rows={2}
                    placeholder="Authorization: Bearer ..."
                    value={mcpHeaders}
                    onInput={(e) => setMcpHeaders((e.target as HTMLTextAreaElement).value)}
                  />
                </div>
              </>
            )}

            <div class="ag-field">
              <div class="ag-field-head">
                <label>Agent scope</label>
                <span class="ag-hint">
                  {mcpAgentIds.length === 0
                    ? "Available to all agents on this server"
                    : `Scoped to ${mcpAgentIds.length} selected agent${mcpAgentIds.length === 1 ? "" : "s"}`}
                </span>
              </div>
              <div class="ag-chips">
                <button
                  type="button"
                  class={"ag-chip" + (mcpAgentIds.length === 0 ? " on" : "")}
                  onClick={() => setMcpAgentIds([])}
                >
                  All agents
                </button>
                {agents.map((a) => {
                  const on = mcpAgentIds.includes(a.id);
                  return (
                    <button
                      key={a.id}
                      type="button"
                      class={"ag-chip" + (on ? " on" : "")}
                      onClick={() => toggleScopeAgent(mcpAgentIds, a.id, setMcpAgentIds)}
                    >
                      {a.name}
                    </button>
                  );
                })}
              </div>
            </div>

            <div class="tq-form-foot">
              <span class="ag-hint">
                MCP servers are mounted on the target server and exposed to scoped agents automatically.
              </span>
              <button type="submit" class="pill sm main" disabled={mcpSaving || !capable}>
                {mcpSaving ? "Adding…" : "Add MCP server"}
              </button>
            </div>
          </form>

          <Group title={`Connected MCP servers (${mcpServers.length})`} bare>
            {mcpServers.length === 0 ? (
              <div class="ag-empty">
                <span class="ag-empty-ico">{I.plug}</span>
                <h2>No MCP servers connected</h2>
                <p>
                  Pick a quick-add preset above (GitHub, Postgres, Docker, Playwright, Linear, and more) or configure any custom stdio/HTTP MCP endpoint.
                </p>
              </div>
            ) : (
              <div class="ag-list">
                {mcpServers.map((srv) => {
                  const busy = !!pendingIds["mcp:" + srv.id] || !!pendingIds["mcp-del:" + srv.id];
                  const envCount = srv.env ? Object.keys(srv.env).length : 0;
                  const hdrCount = srv.headers ? Object.keys(srv.headers).length : 0;
                  const cmdLine =
                    srv.transport === "http"
                      ? srv.url || ""
                      : [srv.command || "", ...(srv.args || [])].filter(Boolean).join(" ");
                  return (
                    <article key={srv.id} class={"ag-card" + (srv.enabled ? "" : " is-paused")}>
                      <div class="ag-card-top">
                        <div class="ag-card-title">
                          <span class={"ag-dot " + (srv.enabled ? "ok" : "paused")} />
                          <h3>{srv.name}</h3>
                          <span class="ag-badge">{srv.transport}</span>
                          <span class="ag-chip-meta">
                            {formatAgentScope(srv.agent_ids, agentById)}
                          </span>
                          {envCount > 0 && (
                            <span class="ag-chip-meta">
                              {envCount} env var{envCount === 1 ? "" : "s"}
                            </span>
                          )}
                          {hdrCount > 0 && (
                            <span class="ag-chip-meta">
                              {hdrCount} header{hdrCount === 1 ? "" : "s"}
                            </span>
                          )}
                        </div>
                        <div class="ag-card-acts">
                          <Switch
                            label={`Enable ${srv.name}`}
                            on={!!srv.enabled}
                            disabled={busy}
                            onChange={(on) => void handleToggleMcp(srv, on)}
                          />
                          <button
                            type="button"
                            class="pill sm ag-danger-btn"
                            disabled={busy}
                            onClick={() => void handleDeleteMcp(srv)}
                          >
                            Delete
                          </button>
                        </div>
                      </div>
                      {srv.description && <p class="ag-card-role">{srv.description}</p>}
                      {cmdLine && <code class="hk-code-line">{cmdLine}</code>}
                    </article>
                  );
                })}
              </div>
            )}
          </Group>
        </div>
      )}

      {/* ====================================================================
          SUB-TAB 2: CHANNELS & ALERTS
         ==================================================================== */}
      {section === "channels" && (
        <div class="hk-section">
          <form class="sg hk-form-card" onSubmit={handleCreateChannel}>
            <div class="tq-form-head">
              <h3>Add alert channel</h3>
              <Segmented<OutboundKind>
                label="Channel provider"
                pressed
                value={chKind}
                onPick={(k) => {
                  setChKind(k);
                  setChErr("");
                }}
                options={[
                  { value: "discord", label: "Discord" },
                  { value: "slack", label: "Slack" },
                  { value: "telegram", label: "Telegram" },
                  { value: "ntfy", label: "ntfy" },
                  { value: "webhook", label: "Custom Webhook" },
                ]}
              />
            </div>

            {chErr && (
              <div class="ag-err-banner" role="alert">
                {chErr}
              </div>
            )}

            <div class="tq-form-grid">
              <div class="ag-field">
                <label for="hk-ch-name">Channel name</label>
                <input
                  id="hk-ch-name"
                  type="text"
                  class="field"
                  placeholder={`${KIND_LABELS[chKind]} alerts`}
                  value={chName}
                  onInput={(e) => setChName((e.target as HTMLInputElement).value)}
                />
              </div>

              {chKind !== "telegram" ? (
                <div class="ag-field">
                  <label for="hk-ch-url">
                    {chKind === "ntfy" ? "ntfy topic URL" : "Webhook URL"}
                  </label>
                  <input
                    id="hk-ch-url"
                    type="url"
                    class="field ag-mono-in"
                    placeholder={KIND_URL_PLACEHOLDER[chKind]}
                    value={chUrl}
                    onInput={(e) => setChUrl((e.target as HTMLInputElement).value)}
                  />
                </div>
              ) : (
                <div class="ag-field">
                  <label for="hk-tg-chat">Telegram Chat ID</label>
                  <input
                    id="hk-tg-chat"
                    type="text"
                    class="field ag-mono-in"
                    placeholder="-1001234567890 or 123456789"
                    value={chTgChatId}
                    onInput={(e) => setChTgChatId((e.target as HTMLInputElement).value)}
                  />
                </div>
              )}
            </div>

            {chKind === "telegram" && (
              <>
                <div class="ag-field">
                  <label for="hk-tg-token">Telegram Bot Token</label>
                  <div class="ag-add-inline">
                    <input
                      id="hk-tg-token"
                      type={(chShowTgToken ? "text" : "password") as "text"}
                      class="field ag-mono-in"
                      placeholder="123456789:AAH..."
                      value={chTgToken}
                      onInput={(e) => setChTgToken((e.target as HTMLInputElement).value)}
                    />
                    <button
                      type="button"
                      class="pill sm quiet"
                      onClick={() => setChShowTgToken((v) => !v)}
                    >
                      {chShowTgToken ? "Hide" : "Show"}
                    </button>
                  </div>
                </div>

                <div class="hk-tg-box">
                  <SettingsRow
                    title="Allow inbound Telegram /task & /status commands"
                    desc="Poll this bot for /task <prompt> and /status commands from allowed chat IDs."
                    labelFor="hk-tg-in"
                    ctl={
                      <Switch
                        id="hk-tg-in"
                        on={chTgInbound}
                        onChange={setChTgInbound}
                      />
                    }
                  />
                  {chTgInbound && (
                    <div class="ag-field hk-tg-allowed">
                      <label for="hk-tg-allowed">Allowed chat IDs (comma-separated)</label>
                      <input
                        id="hk-tg-allowed"
                        type="text"
                        class="field ag-mono-in"
                        placeholder="123456789, -100987654321 (leave blank to allow only the Chat ID above)"
                        value={chTgAllowed}
                        onInput={(e) => setChTgAllowed((e.target as HTMLInputElement).value)}
                      />
                    </div>
                  )}
                </div>
              </>
            )}

            <div class="ag-field">
              <div class="ag-field-head">
                <label>Notify on events</label>
                <span class="ag-hint">Choose which task lifecycle events trigger notifications.</span>
              </div>
              <div class="hk-event-grid">
                {ALL_EVENTS.map((ev) => {
                  const checked = chEvents.includes(ev.id);
                  return (
                    <label key={ev.id} class={"hk-event-opt" + (checked ? " on" : "")} title={ev.hint}>
                      <input
                        type="checkbox"
                        checked={checked}
                        onChange={() => toggleChEvent(ev.id)}
                      />
                      <span class="hk-event-code">{ev.label}</span>
                    </label>
                  );
                })}
              </div>
            </div>

            <div class="ag-field">
              <div class="ag-field-head">
                <label>Agent scope</label>
                <span class="ag-hint">
                  {chAgentIds.length === 0
                    ? "Receives alerts from all agents"
                    : `Filtered to ${chAgentIds.length} agent${chAgentIds.length === 1 ? "" : "s"}`}
                </span>
              </div>
              <div class="ag-chips">
                <button
                  type="button"
                  class={"ag-chip" + (chAgentIds.length === 0 ? " on" : "")}
                  onClick={() => setChAgentIds([])}
                >
                  All agents
                </button>
                {agents.map((a) => {
                  const on = chAgentIds.includes(a.id);
                  return (
                    <button
                      key={a.id}
                      type="button"
                      class={"ag-chip" + (on ? " on" : "")}
                      onClick={() => toggleScopeAgent(chAgentIds, a.id, setChAgentIds)}
                    >
                      {a.name}
                    </button>
                  );
                })}
              </div>
            </div>

            <div class="tq-form-foot">
              <span class="ag-hint">
                Alerts are dispatched directly from the server even when your desktop app is closed.
              </span>
              <button type="submit" class="pill sm main" disabled={chSaving || !capable}>
                {chSaving ? "Adding…" : "Add channel"}
              </button>
            </div>
          </form>

          <Group title={`Configured channels (${outbound.length})`} bare>
            {outbound.length === 0 ? (
              <div class="ag-empty">
                <span class="ag-empty-ico">{I.bell}</span>
                <h2>No alert channels configured</h2>
                <p>
                  Add Discord, Slack, Telegram, ntfy, or a custom webhook to receive instant updates when tasks finish, block, or trip a circuit breaker.
                </p>
              </div>
            ) : (
              <div class="ag-list">
                {outbound.map((ch) => {
                  const busy =
                    !!pendingIds["ch:" + ch.id] ||
                    !!pendingIds["ch-del:" + ch.id] ||
                    !!pendingIds["ch-test:" + ch.id];
                  const testing = !!pendingIds["ch-test:" + ch.id];
                  const fb = testResults[ch.id];
                  return (
                    <article key={ch.id} class={"ag-card" + (ch.enabled ? "" : " is-paused")}>
                      <div class="ag-card-top">
                        <div class="ag-card-title">
                          <span class={"ag-dot " + (ch.enabled ? "ok" : "paused")} />
                          <h3>{ch.name}</h3>
                          <span class="ag-badge">{KIND_LABELS[ch.kind] || ch.kind}</span>
                          {ch.kind === "telegram" && ch.telegram_inbound && (
                            <span class="ag-chip-meta is-accent">Inbound /task &amp; /status</span>
                          )}
                          <span class="ag-chip-meta">
                            {formatAgentScope(ch.agent_ids, agentById)}
                          </span>
                        </div>
                        <div class="ag-card-acts">
                          <button
                            type="button"
                            class="pill sm quiet"
                            disabled={busy}
                            onClick={() => void handleTestChannel(ch)}
                          >
                            {I.send}
                            <span>{testing ? "Testing…" : "Test"}</span>
                          </button>
                          <Switch
                            label={`Enable ${ch.name}`}
                            on={!!ch.enabled}
                            disabled={busy}
                            onChange={(on) => void handleToggleChannel(ch, on)}
                          />
                          <button
                            type="button"
                            class="pill sm ag-danger-btn"
                            disabled={busy}
                            onClick={() => void handleDeleteChannel(ch)}
                          >
                            Delete
                          </button>
                        </div>
                      </div>

                      <div class="ag-card-meta">
                        {ch.kind === "telegram" ? (
                          <span class="ag-chip-meta is-mono">
                            Chat {ch.telegram_chat_id || "—"}
                          </span>
                        ) : (
                          ch.url && (
                            <span class="ag-chip-meta is-mono" title={ch.url}>
                              {maskUrl(ch.url)}
                            </span>
                          )
                        )}
                        {(ch.events || []).map((ev) => (
                          <span key={ev} class="ag-chip-meta is-mono">
                            {ev}
                          </span>
                        ))}
                        {ch.last_sent_at ? (
                          <span>Last sent {ago(ch.last_sent_at)}</span>
                        ) : null}
                      </div>

                      {ch.last_error && <p class="ag-card-err">{ch.last_error}</p>}

                      {fb && (
                        <div
                          class={"hk-test-fb " + (fb.ok ? "is-ok" : "is-bad")}
                          role="status"
                        >
                          {fb.ok ? I.check : null}
                          <span>{fb.message}</span>
                        </div>
                      )}
                    </article>
                  );
                })}
              </div>
            )}
          </Group>
        </div>
      )}

      {/* ====================================================================
          SUB-TAB 3: INBOUND WEBHOOKS
         ==================================================================== */}
      {section === "webhooks" && (
        <div class="hk-section">
          <form class="sg hk-form-card" onSubmit={handleCreateWebhook}>
            <div class="tq-form-head">
              <h3>Create inbound webhook</h3>
              <Segmented<TaskPriority>
                label="Queued task priority"
                pressed
                value={whPriority}
                onPick={setWhPriority}
                options={[
                  { value: "urgent", label: "Urgent" },
                  { value: "high", label: "High" },
                  { value: "normal", label: "Normal" },
                  { value: "low", label: "Low" },
                ]}
              />
            </div>

            {whErr && (
              <div class="ag-err-banner" role="alert">
                {whErr}
              </div>
            )}

            <div class="tq-form-grid">
              <div class="ag-field">
                <label for="hk-wh-name">Webhook name</label>
                <input
                  id="hk-wh-name"
                  type="text"
                  class="field"
                  placeholder="GitHub CI Failure"
                  value={whName}
                  onInput={(e) => setWhName((e.target as HTMLInputElement).value)}
                />
              </div>

              <div class="ag-field">
                <label for="hk-wh-agent">Target agent</label>
                <select
                  id="hk-wh-agent"
                  class="r-sel"
                  value={whAgentId}
                  onChange={(e) => setWhAgentId((e.target as HTMLSelectElement).value)}
                >
                  <option value="">Any matching agent</option>
                  {agents.map((a) => (
                    <option key={a.id} value={a.id}>
                      {a.name}
                    </option>
                  ))}
                </select>
              </div>

              <div class="ag-field">
                <label for="hk-wh-proj">Project path (optional)</label>
                {machineProjects.length > 0 ? (
                  <select
                    id="hk-wh-proj"
                    class="r-sel"
                    value={whProject}
                    onChange={(e) => setWhProject((e.target as HTMLSelectElement).value)}
                  >
                    <option value="">None / agent default</option>
                    {machineProjects.map((p) => (
                      <option key={p.path} value={p.path}>
                        {p.name} ({p.path})
                      </option>
                    ))}
                    {allowPathInput && <option value="__custom__">Custom path…</option>}
                  </select>
                ) : (
                  <input
                    id="hk-wh-proj"
                    type="text"
                    class="field ag-mono-in"
                    placeholder="/srv/projects/my-app"
                    value={whCustomProject}
                    onInput={(e) => setWhCustomProject((e.target as HTMLInputElement).value)}
                  />
                )}
              </div>
            </div>

            {machineProjects.length > 0 && whProject === "__custom__" && (
              <div class="ag-field">
                <label for="hk-wh-proj-custom">Custom project path</label>
                <input
                  id="hk-wh-proj-custom"
                  type="text"
                  class="field ag-mono-in"
                  placeholder="/srv/projects/my-app"
                  value={whCustomProject}
                  onInput={(e) => setWhCustomProject((e.target as HTMLInputElement).value)}
                />
              </div>
            )}

            <div class="ag-field">
              <div class="ag-field-head">
                <label for="hk-wh-prompt">Prompt template</label>
                <span class="ag-hint">
                  Use <code>{"{{payload}}"}</code>, <code>{"{{event}}"}</code>, <code>{"{{title}}"}</code>, or <code>{"{{body}}"}</code>
                </span>
              </div>
              <textarea
                id="hk-wh-prompt"
                class="field tq-prompt-in ag-mono-in"
                rows={3}
                value={whPrompt}
                onInput={(e) => setWhPrompt((e.target as HTMLTextAreaElement).value)}
              />
            </div>

            <div class="ag-field">
              <label for="hk-wh-verify">Verify command (optional)</label>
              <input
                id="hk-wh-verify"
                type="text"
                class="field ag-mono-in"
                placeholder="cargo test or npm test"
                value={whVerifyCmd}
                onInput={(e) => setWhVerifyCmd((e.target as HTMLInputElement).value)}
              />
            </div>

            <div class="tq-form-foot">
              <span class="ag-hint">
                Incoming POST requests signed with <code>X-Hook-Secret</code> enqueue a durable task immediately.
              </span>
              <button type="submit" class="pill sm main" disabled={whSaving || !capable}>
                {whSaving ? "Creating…" : "Create webhook"}
              </button>
            </div>
          </form>

          {oneTimeSecret && (
            <div class="hk-warn-banner" role="status" style="display:flex;flex-direction:column;gap:8px;">
              <div class="mp-flag-head">
                <strong>
                  Webhook secret for &ldquo;{oneTimeSecret.hookName}&rdquo; — Shown once — copy now
                </strong>
                <button
                  type="button"
                  class="pill sm quiet"
                  onClick={() => setOneTimeSecret(null)}
                >
                  Dismiss
                </button>
              </div>
              <div class="hk-endpoint-row">
                <code class="hk-endpoint-path">{oneTimeSecret.secret}</code>
                <button
                  type="button"
                  class="pill sm main"
                  onClick={() => void doCopy("ot-sec:" + oneTimeSecret.hookId, oneTimeSecret.secret)}
                >
                  {copiedKey === "ot-sec:" + oneTimeSecret.hookId ? I.check : I.copy}
                  <span>{copiedKey === "ot-sec:" + oneTimeSecret.hookId ? "Copied secret" : "Copy secret"}</span>
                </button>
              </div>
              <span class="ag-hint">
                Shown once — copy now. Pass it in the <code>X-Hook-Secret</code> header
                {oneTimeSecret.endpoint ? (
                  <>
                    {" "}when posting to <code>{oneTimeSecret.endpoint}</code>
                  </>
                ) : null}
                .
              </span>
            </div>
          )}

          <Group title={`Inbound webhooks (${inbound.length})`} bare>
            {inbound.length === 0 ? (
              <div class="ag-empty">
                <span class="ag-empty-ico">{I.webhook}</span>
                <h2>No inbound webhooks yet</h2>
                <p>
                  Create a signed webhook endpoint so CI pipelines, Sentry, GitHub Actions, or cron jobs can enqueue tasks directly onto your server agents.
                </p>
              </div>
            ) : (
              <div class="ag-list">
                {inbound.map((wh) => {
                  const busy =
                    !!pendingIds["wh:" + wh.id] ||
                    !!pendingIds["wh-rot:" + wh.id] ||
                    !!pendingIds["wh-del:" + wh.id];
                  const endpoint = webhookEndpoint(wh);
                  const hits = wh.hits ?? wh.hit_count ?? 0;
                  const agentName = wh.agent_id
                    ? agentById.get(wh.agent_id)?.name || wh.agent_id
                    : "Any agent";
                  const activeSecret =
                    (oneTimeSecret && oneTimeSecret.hookId === wh.id
                      ? oneTimeSecret.secret
                      : wh.secret) || "";
                  const showSecret = !!revealedSecrets[wh.id];
                  const curlText = buildCurlSnippet(wh, activeSecret || undefined);
                  const maskedCurl = activeSecret && !showSecret
                    ? curlText.replace(activeSecret, `${activeSecret.slice(0, 6)}••••••••`)
                    : curlText;

                  return (
                    <article key={wh.id} class={"ag-card" + (wh.enabled ? "" : " is-paused")}>
                      <div class="ag-card-top">
                        <div class="ag-card-title">
                          <span class={"ag-dot " + (wh.enabled ? "ok" : "paused")} />
                          <h3>{wh.name}</h3>
                          <span class="ag-badge">{priorityLabel(wh.priority || "normal")}</span>
                          <span class="ag-chip-meta">{agentName}</span>
                          <span class="ag-chip-meta is-mono">
                            {hits} hit{hits === 1 ? "" : "s"}
                          </span>
                          {wh.project && (
                            <span class="ag-chip-meta is-mono" title={wh.project}>
                              {wh.project}
                            </span>
                          )}
                          {wh.verify_cmd && (
                            <span class="ag-chip-meta is-mono" title={wh.verify_cmd}>
                              verify: {wh.verify_cmd}
                            </span>
                          )}
                        </div>
                        <div class="ag-card-acts">
                          <button
                            type="button"
                            class="pill sm quiet"
                            disabled={busy}
                            onClick={() => void handleRotateSecret(wh)}
                          >
                            {I.rotate}
                            <span>Rotate secret</span>
                          </button>
                          <Switch
                            label={`Enable ${wh.name}`}
                            on={!!wh.enabled}
                            disabled={busy}
                            onChange={(on) => void handleToggleWebhook(wh, on)}
                          />
                          <button
                            type="button"
                            class="pill sm ag-danger-btn"
                            disabled={busy}
                            onClick={() => void handleDeleteWebhook(wh)}
                          >
                            Delete
                          </button>
                        </div>
                      </div>

                      <div class="hk-endpoint-row">
                        <code class="hk-endpoint-path">{endpoint}</code>
                        <button
                          type="button"
                          class="pill sm quiet"
                          onClick={() => void doCopy("ep:" + wh.id, endpoint)}
                        >
                          {copiedKey === "ep:" + wh.id ? I.check : I.copy}
                          <span>{copiedKey === "ep:" + wh.id ? "Copied" : "Copy path"}</span>
                        </button>
                        {activeSecret && (
                          <button
                            type="button"
                            class="pill sm quiet"
                            onClick={() =>
                              setRevealedSecrets((cur) => ({ ...cur, [wh.id]: !cur[wh.id] }))
                            }
                          >
                            {showSecret ? "Hide secret" : "Reveal secret"}
                          </button>
                        )}
                        <button
                          type="button"
                          class="pill sm quiet"
                          onClick={() => void doCopy("curl:" + wh.id, curlText)}
                        >
                          {copiedKey === "curl:" + wh.id ? I.check : I.copy}
                          <span>{copiedKey === "curl:" + wh.id ? "Copied curl" : "Copy curl"}</span>
                        </button>
                      </div>

                      <pre class="hk-curl-pre">{maskedCurl}</pre>

                      <div class="ag-card-meta">
                        {wh.last_hit_at ? (
                          <span>Last triggered {ago(wh.last_hit_at)}</span>
                        ) : (
                          <span>Never triggered yet</span>
                        )}
                        {wh.prompt_template && (
                          <>
                            <span class="ag-sep-dot">·</span>
                            <span class="hk-tpl-preview" title={wh.prompt_template}>
                              Template: {wh.prompt_template.replace(/\s+/g, " ").slice(0, 90)}
                            </span>
                          </>
                        )}
                      </div>
                    </article>
                  );
                })}
              </div>
            )}
          </Group>
        </div>
      )}
    </div>
  );
}
