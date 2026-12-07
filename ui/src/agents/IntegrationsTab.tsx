/* App Connections (#rt-tab-connections): simple 1-click app buttons for Discord, Telegram, Slack,
   Gmail, Google Calendar, Figma, Blender, Roblox Studio, GitHub, Browser, etc., plus collapsible
   Advanced (Custom MCP & Inbound Webhooks). Routes through `at(machine, "/api/hooks")`. */
import type { JSX } from "preact";
import { useCallback, useEffect, useMemo, useState } from "preact/hooks";
import { api } from "../api";
import { at, bare } from "../remote/route";
import { useStore } from "../store";
import { Switch } from "../ui/Switch";
import { Lens, X } from "../ui/icons";
import { ago } from "../util";
import { closeRoutines, openSetup } from "../windows";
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
  telegram_agent_id?: string | null;
  last_sent_at?: number | null;
  last_error?: string | null;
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
  verify_cmd?: string | null;
  hits?: number;
  hit_count?: number;
  last_hit_at?: number | null;
};

export type SiteCredential = {
  id: string;
  label: string;
  domain: string;
  login_url?: string;
  username: string;
  password?: string;
  has_password?: boolean;
  has_totp?: boolean;
  notes?: string;
  agent_ids?: string[];
  created_at?: number;
  updated_at?: number;
};

type HooksReply = {
  ok: boolean;
  capable?: boolean;
  inbound?: InboundWebhook[];
  outbound?: OutboundChannel[];
  mcp_servers?: McpIntegration[];
  site_credentials?: SiteCredential[];
  error?: string;
};

export type IntegrationsTabProps = {
  machine: string;
  agents: ServerAgent[];
  selectedAgentId?: string | null;
};

type AppCat = "all" | "alerts" | "productivity" | "design" | "dev";

type AppField = {
  key: string;
  label: string;
  placeholder: string;
  hint?: string;
  secret?: boolean;
  required?: boolean;
  defaultVal?: string;
};

type AppSpec = {
  id: string;
  name: string;
  cat: Exclude<AppCat, "all">;
  kind: "channel" | "mcp" | "local";
  perBot?: boolean;
  tagline: string;
  whereHint?: string;
  iconBg?: string;
  fields?: AppField[];
  channelKind?: OutboundKind;
  mcp?: {
    name: string;
    transport: McpTransport;
    command?: string;
    args?: string[];
    envMap?: Record<string, string>;
    urlField?: string;
    authHeaderField?: string;
    authPrefix?: string;
  };
};

const DEFAULT_EVENTS = ["done", "failed", "blocked", "circuit_open"];

const iconSvg = (d: JSX.Element) => (
  <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    {d}
  </svg>
);

const APP_ICONS: Record<string, JSX.Element> = {
  discord: iconSvg(<><path d="M3 5c1.5-1 3.2-1.3 5-1.3s3.5.3 5 1.3l.7 5.2c-1.4 1.1-3.4 1.6-5.7 1.6S3.7 11.3 2.3 10.2z" /><circle cx="6" cy="8" r=".8" fill="currentColor" /><circle cx="10" cy="8" r=".8" fill="currentColor" /></>),
  telegram: iconSvg(<><path d="M13.8 2.6 2 7.3l4.2 1.6L11.7 4.7 7.6 9.5l4.3 3.2z" /></>),
  slack: iconSvg(<><path d="M6 2.5v8M10 5.5v8M2.5 6h8M5.5 10h8" /></>),
  ntfy: iconSvg(<><path d="M4.2 6.8a3.8 3.8 0 1 1 7.6 0c0 3 1.2 4 1.2 4H3s1.2-1 1.2-4ZM6.6 13.2a1.6 1.6 0 0 0 2.8 0" /></>),
  gmail: iconSvg(<><rect x="2" y="3.5" width="12" height="9" rx="1.5" /><path d="M2.5 4.2 8 8.8l5.5-4.6" /></>),
  "google-calendar": iconSvg(<><rect x="2.2" y="3.2" width="11.6" height="10.6" rx="1.5" /><path d="M2.2 6.5h11.6M5.2 1.8v2.6M10.8 1.8v2.6" /></>),
  notion: iconSvg(<><rect x="2.5" y="2.2" width="11" height="11.6" rx="1.4" /><path d="M5.5 10.5V5.5l5 5V5.5" /></>),
  linear: iconSvg(<><circle cx="8" cy="8" r="5.5" /><path d="M4.3 9.7 9.7 4.3M5.5 11.7 11.7 5.5" /></>),
  figma: iconSvg(<><path d="M6 2.2h4a2 2 0 0 1 0 4H6zM6 6.2H4a2 2 0 0 0 0 4h2zM6 10.2v2.1a1.7 1.7 0 0 0 3.4 0v-2.1z" /><circle cx="10" cy="8.2" r="2" /></>),
  blender: iconSvg(<><circle cx="8" cy="8.5" r="4" /><circle cx="8" cy="8.5" r="1.4" fill="currentColor" /><path d="M8 2.5v2M3.2 5l1.6 1M12.8 5l-1.6 1" /></>),
  roblox: iconSvg(<><rect x="3.4" y="3.4" width="9.2" height="9.2" rx="1.4" transform="rotate(14 8 8)" /><rect x="6.7" y="6.7" width="2.6" height="2.6" transform="rotate(14 8 8)" /></>),
  github: iconSvg(<><circle cx="5.2" cy="4.2" r="1.5" /><circle cx="11" cy="6" r="1.5" /><circle cx="5.2" cy="11.8" r="1.5" /><path d="M5.2 5.7v4.6M11 7.5c0 2-2.2 2.2-5.8 2.2" /></>),
  instagram: iconSvg(<><rect x="2.5" y="2.5" width="11" height="11" rx="3.2" /><circle cx="8" cy="8" r="2.6" /><circle cx="11.3" cy="4.7" r=".6" fill="currentColor" /></>),
  browser: iconSvg(<><circle cx="8" cy="8" r="5.5" /><circle cx="8" cy="8" r="2.1" /><path d="M8 5.9h5.1M6.2 9.1 3.7 4.7M9.8 9.1l-2.5 4.4" /></>),
  web: iconSvg(<><circle cx="8" cy="8" r="5.5" /><path d="M2.8 8h10.4M8 2.5a8.5 8.5 0 0 1 0 11M8 2.5a8.5 8.5 0 0 0 0 11" /></>),
  playwright: iconSvg(<><circle cx="8" cy="8" r="5.5" /><path d="M2.8 8h10.4M8 2.5a8.5 8.5 0 0 1 0 11M8 2.5a8.5 8.5 0 0 0 0 11" /></>),
  docker: iconSvg(<><rect x="2" y="7" width="12" height="5" rx="1.5" /><path d="M5 7V4.5h3V7M8 4.5h3V7" /></>),
  postgres: iconSvg(<><ellipse cx="8" cy="4" rx="5" ry="2" /><path d="M3 4v8c0 1.1 2.2 2 5 2s5-.9 5-2V4M3 8c0 1.1 2.2 2 5 2s5-.9 5-2" /></>),
  "home-assistant": iconSvg(<><path d="M2.5 8 8 3l5.5 5v5.2a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1z" /><path d="M8 10V7.5" /></>),
};

const APPS: AppSpec[] = [
  /* Chat & Alerts */
  {
    id: "discord",
    name: "Discord",
    cat: "alerts",
    kind: "channel",
    perBot: true,
    channelKind: "discord",
    tagline: "Give any bot a Discord channel webhook.",
    whereHint: "In Discord: Server Settings → Integrations → Webhooks → New Webhook → Copy URL.",
    fields: [{ key: "url", label: "Webhook URL", placeholder: "https://discord.com/api/webhooks/...", required: true }],
  },
  {
    id: "telegram",
    name: "Telegram",
    cat: "alerts",
    kind: "channel",
    perBot: true,
    channelKind: "telegram",
    tagline: "Give any bot its own 2-way Telegram bot.",
    whereHint: "Create a bot with @BotFather on Telegram to get your Bot Token, then message @userinfobot for your Chat ID.",
    fields: [
      { key: "token", label: "Bot Token", placeholder: "123456:ABC-DEF...", secret: true, required: true },
      { key: "chatId", label: "Your Chat ID", placeholder: "123456789", required: true },
    ],
  },
  {
    id: "slack",
    name: "Slack",
    cat: "alerts",
    kind: "channel",
    perBot: true,
    channelKind: "slack",
    tagline: "Send a bot's messages to Slack.",
    whereHint: "Create an Incoming Webhook app for your workspace and paste the webhook URL.",
    fields: [{ key: "url", label: "Webhook URL", placeholder: "https://hooks.slack.com/services/...", required: true }],
  },
  {
    id: "ntfy",
    name: "ntfy",
    cat: "alerts",
    kind: "channel",
    perBot: true,
    channelKind: "ntfy",
    tagline: "Push alerts per bot to your phone.",
    whereHint: "Pick any ntfy topic URL (e.g. https://ntfy.sh/my-fridae-alerts).",
    fields: [{ key: "url", label: "Topic URL", placeholder: "https://ntfy.sh/fridae-alerts", required: true }],
  },
  /* Productivity */
  {
    id: "gmail",
    name: "Gmail",
    cat: "productivity",
    kind: "mcp",
    perBot: true,
    tagline: "Read, search, draft, and send emails per bot.",
    whereHint: "Google Account → Security → 2-Step Verification → App passwords (myaccount.google.com/apppasswords). Or provide an OAuth JSON path.",
    mcp: {
      name: "gmail",
      transport: "stdio",
      command: "fridae-mcp-gmail",
      args: [],
      envMap: {
        GMAIL_EMAIL: "email",
        GMAIL_APP_PASSWORD: "appPassword",
        GMAIL_OAUTH_CREDENTIALS: "creds",
      },
    },
    fields: [
      { key: "email", label: "Gmail Address", placeholder: "you@gmail.com" },
      { key: "appPassword", label: "Google App Password", placeholder: "xxxx xxxx xxxx xxxx", secret: true },
      { key: "creds", label: "OAuth JSON path (optional)", placeholder: "/home/river/.gmail-mcp/credentials.json" },
    ],
  },
  {
    id: "instagram",
    name: "Instagram",
    cat: "productivity",
    kind: "mcp",
    perBot: true,
    tagline: "Posts, insights, comments & publishing per bot.",
    whereHint: "Paste a Meta Graph API token for Business/Creator accounts. For personal Instagram accounts or DMs, add a login scoped to that bot under Website Logins below and use Real Chrome.",
    mcp: {
      name: "instagram",
      transport: "stdio",
      command: "fridae-mcp-instagram",
      args: [],
      envMap: {
        INSTAGRAM_ACCESS_TOKEN: "token",
        INSTAGRAM_ACCOUNT_ID: "accountId",
      },
    },
    fields: [
      { key: "token", label: "Graph API Access Token", placeholder: "EAAB...", secret: true, required: true },
      { key: "accountId", label: "Instagram Business Account ID (optional)", placeholder: "1784140..." },
    ],
  },
  {
    id: "google-calendar",
    name: "Google Calendar",
    cat: "productivity",
    kind: "mcp",
    perBot: true,
    tagline: "Check events and schedule time.",
    whereHint: "Optional path to your Google OAuth credentials JSON on this server.",
    mcp: {
      name: "google-calendar",
      transport: "stdio",
      command: "npx",
      args: ["-y", "@cocal/google-calendar-mcp"],
      envMap: { GOOGLE_OAUTH_CREDENTIALS: "creds" },
    },
    fields: [{ key: "creds", label: "Credentials JSON path (optional)", placeholder: "/home/user/.gmail-mcp/gcp-oauth.keys.json" }],
  },
  {
    id: "notion",
    name: "Notion",
    cat: "productivity",
    kind: "mcp",
    perBot: true,
    tagline: "Search pages and update notes.",
    whereHint: "Create an internal integration at notion.so/my-integrations and copy its secret.",
    mcp: {
      name: "notion",
      transport: "stdio",
      command: "npx",
      args: ["-y", "@notionhq/notion-mcp-server"],
      envMap: { NOTION_TOKEN: "token" },
    },
    fields: [{ key: "token", label: "Integration Secret", placeholder: "ntn_...", secret: true, required: true }],
  },
  {
    id: "linear",
    name: "Linear",
    cat: "productivity",
    kind: "mcp",
    perBot: true,
    tagline: "Track issues, bugs, and sprints.",
    whereHint: "Linear → Settings → API → Personal API keys.",
    mcp: {
      name: "linear",
      transport: "http",
      authHeaderField: "key",
      authPrefix: "Bearer ",
    },
    fields: [
      { key: "url", label: "Endpoint URL", placeholder: "https://mcp.linear.app/mcp", defaultVal: "https://mcp.linear.app/mcp", required: true },
      { key: "key", label: "Linear API Key", placeholder: "lin_api_...", secret: true, required: true },
    ],
  },
  /* Design & 3D */
  {
    id: "figma",
    name: "Figma",
    cat: "design",
    kind: "mcp",
    perBot: true,
    tagline: "Inspect frames, styles, and tokens.",
    whereHint: "Figma → Account Settings → Security → Generate new personal access token.",
    mcp: {
      name: "figma",
      transport: "stdio",
      command: "npx",
      args: ["-y", "figma-developer-mcp", "--stdio"],
      envMap: { FIGMA_API_KEY: "token" },
    },
    fields: [{ key: "token", label: "Personal Access Token", placeholder: "figd_...", secret: true, required: true }],
  },
  {
    id: "blender",
    name: "Blender",
    cat: "design",
    kind: "mcp",
    tagline: "Create and edit 3D scenes & models.",
    mcp: { name: "blender", transport: "stdio", command: "uvx", args: ["blender-mcp"] },
  },
  {
    id: "roblox",
    name: "Roblox Studio",
    cat: "design",
    kind: "local",
    tagline: "Edit places and scripts directly.",
  },
  /* Dev & Tools */
  {
    id: "github",
    name: "GitHub",
    cat: "dev",
    kind: "mcp",
    perBot: true,
    tagline: "Issues, PRs, branches, and code.",
    whereHint: "GitHub → Settings → Developer settings → Personal access tokens.",
    mcp: {
      name: "github",
      transport: "stdio",
      command: "npx",
      args: ["-y", "@modelcontextprotocol/server-github"],
      envMap: { GITHUB_PERSONAL_ACCESS_TOKEN: "token" },
    },
    fields: [{ key: "token", label: "Personal Access Token", placeholder: "ghp_... or github_pat_...", secret: true, required: true }],
  },
  {
    id: "browser",
    name: "Browser (Real Chrome)",
    cat: "dev",
    kind: "mcp",
    tagline: "Persistent Chrome with logins, screenshots & viewer.",
    mcp: { name: "browser", transport: "stdio", command: "fridae-mcp-browser", args: [] },
  },
  {
    id: "web",
    name: "Web Search & Fetch",
    cat: "dev",
    kind: "mcp",
    tagline: "Search the web and read pages without API keys.",
    mcp: { name: "web", transport: "stdio", command: "fridae-mcp-web", args: [] },
  },
  {
    id: "docker",
    name: "Docker",
    cat: "dev",
    kind: "mcp",
    tagline: "Inspect containers, logs, and stacks.",
    mcp: { name: "docker", transport: "stdio", command: "uvx", args: ["mcp-server-docker"] },
  },
  {
    id: "postgres",
    name: "PostgreSQL",
    cat: "dev",
    kind: "mcp",
    tagline: "Query tables and inspect schemas.",
    mcp: {
      name: "postgres",
      transport: "stdio",
      command: "npx",
      args: ["-y", "@modelcontextprotocol/server-postgres"],
    },
    fields: [{ key: "dsn", label: "Connection URL", placeholder: "postgresql://user:pass@localhost:5432/dbname", required: true }],
  },
  {
    id: "home-assistant",
    name: "Home Assistant",
    cat: "dev",
    kind: "mcp",
    perBot: true,
    tagline: "Control smart-home devices & sensors.",
    whereHint: "Home Assistant → Profile → Long-lived access tokens.",
    mcp: {
      name: "home-assistant",
      transport: "http",
      authHeaderField: "token",
      authPrefix: "Bearer ",
    },
    fields: [
      { key: "url", label: "Server URL", placeholder: "http://homeassistant.local:8123/mcp_server/sse", required: true },
      { key: "token", label: "Access Token", placeholder: "Long-lived token", secret: true, required: true },
    ],
  },
];

const CATS: { id: AppCat; label: string }[] = [
  { id: "all", label: "All" },
  { id: "alerts", label: "Chat & Alerts" },
  { id: "productivity", label: "Productivity" },
  { id: "design", label: "Design & 3D" },
  { id: "dev", label: "Dev & Tools" },
];

const I = {
  copy: iconSvg(<><rect x="5.2" y="5.2" width="8" height="8" rx="1.4" /><path d="M10.5 5.2V3.3A1.3 1.3 0 0 0 9.2 2H3.3A1.3 1.3 0 0 0 2 3.3v5.9a1.3 1.3 0 0 0 1.3 1.3h1.9" /></>),
  check: iconSvg(<path d="M3 8.2 6.3 11.5 13 4.5" />),
};

async function copyText(text: string): Promise<boolean> {
  try {
    if (navigator.clipboard?.writeText) { await navigator.clipboard.writeText(text); return true; }
  } catch {}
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
  } catch { return false; }
}

function slugify(s: string): string {
  return s.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "");
}

function uniqueMcpName(base: string, existing: McpIntegration[], ownerName?: string): string {
  const slug = ownerName ? slugify(ownerName) : "";
  const seed = slug ? `${base}-${slug}` : base;
  const taken = new Set(existing.map((m) => m.name.toLowerCase()));
  if (!taken.has(seed.toLowerCase())) return seed;
  for (let n = 2; n < 99; n++) {
    const cand = `${seed}-${n}`;
    if (!taken.has(cand.toLowerCase())) return cand;
  }
  return `${seed}-${Date.now() % 1000}`;
}

export function IntegrationsTab({ machine, agents, selectedAgentId }: IntegrationsTabProps) {
  const projects = useStore((s) => s.projects);
  const status = useStore((s) => s.status);
  const machines = useStore((s) => s.machines);

  const [capable, setCapable] = useState(true);
  const [loading, setLoading] = useState(true);
  const [err, setErr] = useState("");
  const [notice, setNotice] = useState("");

  const [mcpServers, setMcpServers] = useState<McpIntegration[]>([]);
  const [outbound, setOutbound] = useState<OutboundChannel[]>([]);
  const [inbound, setInbound] = useState<InboundWebhook[]>([]);
  const [siteCredentials, setSiteCredentials] = useState<SiteCredential[]>([]);

  const [cat, setCat] = useState<AppCat>("all");
  const [agentFilter, setAgentFilter] = useState("");
  const [query, setQuery] = useState("");
  const [pending, setPending] = useState<Record<string, boolean>>({});
  const [testFb, setTestFb] = useState<Record<string, { ok: boolean; msg: string }>>({});

  /* Website Logins vault state */
  const [credFormOpen, setCredFormOpen] = useState(false);
  const [credEditId, setCredEditId] = useState<string | null>(null);
  const [credLabel, setCredLabel] = useState("");
  const [credDomain, setCredDomain] = useState("");
  const [credLoginUrl, setCredLoginUrl] = useState("");
  const [credUser, setCredUser] = useState("");
  const [credPass, setCredPass] = useState("");
  const [credTotp, setCredTotp] = useState("");
  const [credNotes, setCredNotes] = useState("");
  const [credAgentId, setCredAgentId] = useState("");
  const [credErr, setCredErr] = useState("");
  const [credSaving, setCredSaving] = useState(false);

  const liveChromeUrl = useMemo(() => {
    const m = machine ? machines.find((x) => x.id === machine) : null;
    let host = (m && m.addr ? m.addr : "").trim();
    if (/^https?:\/\//i.test(host)) {
      try { host = new URL(host).hostname; } catch {}
    } else if (host) {
      host = host.split("/")[0].replace(/:\d+$/, "");
    }
    if (!host) host = (typeof window !== "undefined" && window.location.hostname) || "127.0.0.1";
    const h = host.includes(":") && !host.startsWith("[") ? `[${host}]` : host;
    return `http://${h}:6080/vnc.html?autoconnect=true&resize=scale`;
  }, [machine, machines]);

  const openExternalUrl = (url: string) => {
    const isOwn = !status?.web_mode && /^(127\.0\.0\.1|localhost|\[::1\])$/.test(location.hostname);
    if (!isOwn) {
      window.open(url, "_blank", "noopener,noreferrer");
      return;
    }
    void api("/api/open-url", { url }).then(
      (r) => { if (!r || !r.ok) window.open(url, "_blank", "noopener,noreferrer"); },
      () => { window.open(url, "_blank", "noopener,noreferrer"); }
    );
  };

  /* Guided connect modal/card state */
  const [setupApp, setSetupApp] = useState<AppSpec | null>(null);
  const [fieldVals, setFieldVals] = useState<Record<string, string>>({});
  const [tgInbound, setTgInbound] = useState(true);
  const [ownerAgentId, setOwnerAgentId] = useState("");
  const [scopeAgents, setScopeAgents] = useState<string[]>([]);
  const [setupErr, setSetupErr] = useState("");
  const [saving, setSaving] = useState(false);

  /* Advanced custom MCP + Inbound webhook state */
  const [customName, setCustomName] = useState("");
  const [customTransport, setCustomTransport] = useState<McpTransport>("stdio");
  const [customCmd, setCustomCmd] = useState("npx");
  const [customArgs, setCustomArgs] = useState("");
  const [customEnv, setCustomEnv] = useState("");
  const [customUrl, setCustomUrl] = useState("");
  const [customErr, setCustomErr] = useState("");
  const [customSaving, setCustomSaving] = useState(false);

  const [whName, setWhName] = useState("");
  const [whPriority, setWhPriority] = useState<TaskPriority>("normal");
  const [whAgentId, setWhAgentId] = useState("");
  const [whProject, setWhProject] = useState("");
  const [whPrompt, setWhPrompt] = useState("Handle incoming webhook event:\n\n{{payload}}");
  const [whErr, setWhErr] = useState("");
  const [whSaving, setWhSaving] = useState(false);
  const [oneTimeSecret, setOneTimeSecret] = useState<{ id: string; name: string; endpoint: string; secret: string } | null>(null);
  const [copiedKey, setCopiedKey] = useState("");

  const machineProjects = useMemo(
    () => projects.filter((p) => (machine ? p.machine === machine : !p.machine)).map((p) => ({ path: bare(p.path), name: p.name })),
    [projects, machine]
  );

  const load = useCallback(async () => {
    setLoading(true);
    setErr("");
    try {
      const r = (await api(at(machine, "/api/hooks"))) as HooksReply | null;
      if (!r || r.ok === false) {
        setErr((r && r.error) || "Could not load connections.");
        return;
      }
      setCapable(r.capable !== false);
      setMcpServers(Array.isArray(r.mcp_servers) ? r.mcp_servers : []);
      setOutbound(Array.isArray(r.outbound) ? r.outbound : []);
      setInbound(Array.isArray(r.inbound) ? r.inbound : []);
      setSiteCredentials(Array.isArray(r.site_credentials) ? r.site_credentials : []);
    } catch {
      setErr("Could not reach server.");
    } finally {
      setLoading(false);
    }
  }, [machine]);

  useEffect(() => {
    setSetupApp(null);
    setErr("");
    setNotice("");
    setTestFb({});
    void load();
  }, [machine, load]);

  const postHook = async (payload: Record<string, unknown>) => {
    try {
      return (await api(at(machine, "/api/hooks"), payload)) || { ok: false, error: "Could not reach server." };
    } catch {
      return { ok: false, error: "Could not reach server." };
    }
  };

  const withBusy = async (key: string, fn: () => Promise<void>) => {
    setPending((p) => ({ ...p, [key]: true }));
    setErr("");
    setNotice("");
    try { await fn(); } finally {
      setPending((p) => { const n = { ...p }; delete n[key]; return n; });
    }
  };

  const isAppConnected = (app: AppSpec): boolean => {
    if (app.kind === "local") return !!(status.studio || status.plugin?.connected);
    if (app.kind === "channel") return outbound.some((c) => c.kind === app.channelKind);
    const target = app.mcp?.name || app.id;
    return mcpServers.some((m) => m.name.toLowerCase() === target || m.name.toLowerCase().startsWith(target + "-"));
  };

  const connectImmediateMcp = async (app: AppSpec, vals: Record<string, string>, selectedAgents: string[], owner?: ServerAgent | null) => {
    if (!app.mcp) return { ok: false, error: "Missing app config." };
    const name = uniqueMcpName(app.mcp.name, mcpServers, owner?.name);
    const desc = owner ? `${owner.name} · ${app.tagline}` : app.tagline;
    const payload: Record<string, unknown> = {
      action: "create_mcp",
      name,
      description: desc,
      transport: app.mcp.transport,
      agent_ids: selectedAgents,
    };
    if (app.mcp.transport === "stdio") {
      const args = [...(app.mcp.args || [])];
      if (app.id === "postgres" && vals.dsn?.trim()) args.push(vals.dsn.trim());
      const env: Record<string, string> = {};
      if (app.mcp.envMap) {
        for (const [envKey, fKey] of Object.entries(app.mcp.envMap)) {
          const v = (vals[fKey] || "").trim();
          if (v) env[envKey] = v;
        }
      }
      payload.command = app.mcp.command || "npx";
      payload.args = args;
      payload.env = env;
    } else {
      const url = (vals.url || "").trim();
      const headers: Record<string, string> = {};
      if (app.mcp.authHeaderField) {
        const tok = (vals[app.mcp.authHeaderField] || "").trim();
        if (tok) headers.Authorization = (app.mcp.authPrefix || "") + tok;
      }
      payload.url = url;
      payload.headers = headers;
    }
    return postHook(payload);
  };

  const specialistChoices = useMemo(
    () => agents.filter((a) => a.name.trim().toLowerCase() !== "director"),
    [agents]
  );
  const directorAgent = useMemo(
    () => agents.find((a) => a.name.trim().toLowerCase() === "director") || null,
    [agents]
  );
  const preferredDefaultBotId = useMemo(() => {
    if (agentFilter) return agentFilter;
    if (selectedAgentId && specialistChoices.some((a) => a.id === selectedAgentId)) return selectedAgentId;
    return specialistChoices[0]?.id || directorAgent?.id || "";
  }, [agentFilter, selectedAgentId, specialistChoices, directorAgent]);
  const resolvedOwner = useMemo(
    () => (ownerAgentId ? agents.find((a) => a.id === ownerAgentId) || null : null),
    [ownerAgentId, agents]
  );

  const openAppSetup = (app: AppSpec) => {
    setErr("");
    setNotice("");
    if (app.kind === "local") {
      closeRoutines();
      openSetup("tools");
      return;
    }
    if ((!app.fields || app.fields.length === 0) && app.kind === "mcp") {
      void withBusy("app:" + app.id, async () => {
        const targetId = app.perBot ? preferredDefaultBotId : "";
        const targetAg = targetId ? agents.find((a) => a.id === targetId) || null : null;
        const r = await connectImmediateMcp(app, {}, targetId ? [targetId] : [], targetAg);
        if (!r.ok) { setErr(r.error || `Could not connect ${app.name}.`); return; }
        setNotice(targetAg ? `Connected ${app.name} for ${targetAg.name}.` : `Connected ${app.name}.`);
        await load();
      });
      return;
    }
    const init: Record<string, string> = {};
    for (const f of app.fields || []) init[f.key] = f.defaultVal || "";
    setFieldVals(init);
    setTgInbound(true);
    if (app.channelKind === "telegram") {
      const tgDef = agentFilter && specialistChoices.some((a) => a.id === agentFilter)
        ? agentFilter
        : (selectedAgentId && specialistChoices.some((a) => a.id === selectedAgentId) ? selectedAgentId : "");
      setOwnerAgentId(tgDef);
    } else {
      setOwnerAgentId(app.perBot ? preferredDefaultBotId : "");
    }
    setScopeAgents([]);
    setSetupErr("");
    setSetupApp(app);
  };

  const submitSetup = async (e: Event) => {
    e.preventDefault();
    if (!setupApp) return;
    if (setupApp.id === "gmail" && !(fieldVals.email || "").trim() && !(fieldVals.creds || "").trim()) {
      setSetupErr("Enter Gmail Address + App Password, or an OAuth JSON path.");
      return;
    }
    if (setupApp.id === "gmail" && (fieldVals.email || "").trim() && !(fieldVals.appPassword || "").trim() && !(fieldVals.creds || "").trim()) {
      setSetupErr("Enter your Google App Password (16 characters).");
      return;
    }
    for (const f of setupApp.fields || []) {
      if (f.required && !(fieldVals[f.key] || "").trim()) {
        setSetupErr(`Enter ${f.label}.`);
        return;
      }
    }
    setSaving(true);
    setSetupErr("");
    try {
      let r: any;
      const finalAgentIds = ownerAgentId
        ? (scopeAgents.length ? (scopeAgents.includes(ownerAgentId) ? scopeAgents : [ownerAgentId, ...scopeAgents]) : [ownerAgentId])
        : scopeAgents;
      if (setupApp.kind === "channel") {
        const chName = resolvedOwner ? `${setupApp.name} · ${resolvedOwner.name}` : setupApp.name;
        const payload: Record<string, unknown> = {
          action: "create_outbound",
          name: chName,
          kind: setupApp.channelKind,
          events: DEFAULT_EVENTS,
          agent_ids: finalAgentIds,
        };
        if (setupApp.channelKind === "telegram") {
          payload.telegram_bot_token = (fieldVals.token || "").trim();
          payload.telegram_chat_id = (fieldVals.chatId || "").trim();
          payload.telegram_inbound = tgInbound;
          payload.telegram_agent_id = ownerAgentId || null;
        } else {
          payload.url = (fieldVals.url || "").trim();
        }
        r = await postHook(payload);
      } else {
        r = await connectImmediateMcp(setupApp, fieldVals, finalAgentIds, resolvedOwner);
      }
      if (!r || r.ok === false) {
        setSetupErr((r && r.error) || `Could not connect ${setupApp.name}.`);
        return;
      }
      const name = setupApp.name;
      setSetupApp(null);
      setNotice(resolvedOwner ? `Connected ${name} for ${resolvedOwner.name}.` : `Connected ${name}.`);
      await load();
    } finally {
      setSaving(false);
    }
  };

  const openNewCred = () => {
    setCredEditId(null);
    setCredLabel("");
    setCredDomain("");
    setCredLoginUrl("");
    setCredUser("");
    setCredPass("");
    setCredTotp("");
    setCredNotes("");
    setCredAgentId(preferredDefaultBotId);
    setCredErr("");
    setCredFormOpen(true);
  };

  const openEditCred = (c: SiteCredential) => {
    setCredEditId(c.id);
    setCredLabel(c.label || "");
    setCredDomain(c.domain || "");
    setCredLoginUrl(c.login_url || "");
    setCredUser(c.username || "");
    setCredPass("");
    setCredTotp("");
    setCredNotes(c.notes || "");
    setCredAgentId(c.agent_ids && c.agent_ids.length === 1 ? c.agent_ids[0] : "");
    setCredErr("");
    setCredFormOpen(true);
  };

  const submitCred = async (e: Event) => {
    e.preventDefault();
    setCredErr("");
    if (!credDomain.trim()) { setCredErr("Enter a domain (e.g. instagram.com)."); return; }
    if (!credUser.trim()) { setCredErr("Enter a username or email."); return; }
    if (!credEditId && !credPass.trim()) { setCredErr("Enter a password."); return; }
    setCredSaving(true);
    try {
      const payload: Record<string, unknown> = credEditId
        ? {
            action: "update_cred",
            id: credEditId,
            label: credLabel.trim(),
            domain: credDomain.trim(),
            login_url: credLoginUrl.trim(),
            username: credUser.trim(),
            notes: credNotes.trim(),
            agent_ids: credAgentId ? [credAgentId] : [],
          }
        : {
            action: "create_cred",
            label: credLabel.trim() || credDomain.trim(),
            domain: credDomain.trim(),
            login_url: credLoginUrl.trim(),
            username: credUser.trim(),
            password: credPass,
            totp_secret: credTotp.trim(),
            notes: credNotes.trim(),
            agent_ids: credAgentId ? [credAgentId] : [],
          };
      if (credEditId && credPass.trim()) payload.password = credPass;
      if (credEditId && credTotp.trim()) payload.totp_secret = credTotp.trim();
      const r = await postHook(payload);
      if (!r.ok) { setCredErr(r.error || "Could not save login."); return; }
      setCredFormOpen(false);
      setCredEditId(null);
      setNotice(credEditId ? "Updated saved login." : "Saved website login.");
      await load();
    } finally {
      setCredSaving(false);
    }
  };

  const visibleApps = useMemo(() => {
    const q = query.trim().toLowerCase();
    return APPS.filter((a) => {
      if (cat !== "all" && a.cat !== cat) return false;
      if (!q) return true;
      return a.name.toLowerCase().includes(q) || a.tagline.toLowerCase().includes(q);
    });
  }, [cat, query]);

  const matchesBotFilter = (agentIds?: string[] | null, explicitId?: string | null): boolean => {
    if (!agentFilter) return true;
    if (explicitId && explicitId === agentFilter) return true;
    if (agentIds && agentIds.length > 0) return agentIds.includes(agentFilter);
    return true; /* shared items are available to every bot */
  };

  const visibleOutbound = useMemo(
    () => outbound.filter((ch) => matchesBotFilter(ch.agent_ids, ch.telegram_agent_id)),
    [outbound, agentFilter]
  );
  const visibleMcpServers = useMemo(
    () => mcpServers.filter((srv) => matchesBotFilter(srv.agent_ids)),
    [mcpServers, agentFilter]
  );
  const visibleCredentials = useMemo(
    () => siteCredentials.filter((c) => matchesBotFilter(c.agent_ids)),
    [siteCredentials, agentFilter]
  );

  const singleOwnerOf = (agentIds?: string[] | null, explicitId?: string | null): ServerAgent | null => {
    const id = explicitId || (agentIds && agentIds.length === 1 ? agentIds[0] : "") || "";
    return id ? agents.find((a) => a.id === id) || null : null;
  };

  const connectedCount = visibleOutbound.length + visibleMcpServers.length;

  const submitCustomMcp = async (e: Event) => {
    e.preventDefault();
    setCustomErr("");
    if (!customName.trim()) { setCustomErr("Enter a name (lowercase, no spaces)."); return; }
    setCustomSaving(true);
    try {
      const env: Record<string, string> = {};
      for (const line of customEnv.split(/\r?\n/)) {
        const i = line.indexOf("=");
        if (i > 0) env[line.slice(0, i).trim()] = line.slice(i + 1).trim();
      }
      const payload: Record<string, unknown> = {
        action: "create_mcp",
        name: customName.trim(),
        transport: customTransport,
      };
      if (customTransport === "stdio") {
        payload.command = customCmd.trim();
        payload.args = customArgs.trim() ? customArgs.trim().split(/\s+/) : [];
        payload.env = env;
      } else {
        payload.url = customUrl.trim();
      }
      const r = await postHook(payload);
      if (!r.ok) { setCustomErr(r.error || "Could not add MCP server."); return; }
      setCustomName("");
      setCustomArgs("");
      setCustomEnv("");
      setCustomUrl("");
      setNotice("Added custom MCP server.");
      await load();
    } finally {
      setCustomSaving(false);
    }
  };

  const submitWebhook = async (e: Event) => {
    e.preventDefault();
    setWhErr("");
    if (!whName.trim()) { setWhErr("Enter a webhook name."); return; }
    setWhSaving(true);
    try {
      const r = await postHook({
        action: "create_inbound",
        name: whName.trim(),
        agent_id: whAgentId || null,
        priority: whPriority,
        project: whProject || null,
        prompt_template: whPrompt.trim() || "{{payload}}",
      });
      if (!r.ok) { setWhErr(r.error || "Could not create webhook."); return; }
      const sec = r.secret || r.hook?.secret || "";
      const id = r.id || r.hook?.id || "";
      const ep = r.endpoint_path || r.endpoint || (id ? `/api/hooks/in/${id}` : "");
      if (sec) setOneTimeSecret({ id, name: whName.trim(), endpoint: ep, secret: sec });
      setWhName("");
      setNotice("Created inbound webhook.");
      await load();
    } finally {
      setWhSaving(false);
    }
  };

  return (
    <div class="cn-wrap">
      {err && <div class="ag-err-banner" role="alert">{err}</div>}
      {notice && <div class="ag-ok-banner" role="status">{notice}</div>}
      {!capable && (
        <div class="ag-err-banner">Select a paired headless Linux server to manage always-on connections.</div>
      )}

      {/* Top search & category pills */}
      <div class="cn-top">
        <div class="mp-search-box">
          <span class="mp-search-ico">{Lens}</span>
          <input
            type="search"
            class="field mp-search-in"
            placeholder="Search apps (Discord, Telegram, Gmail, Figma, Blender…)"
            aria-label="Search app connections"
            value={query}
            onInput={(e) => setQuery((e.target as HTMLInputElement).value)}
          />
          {query && (
            <button type="button" class="mp-search-clear" aria-label="Clear search" onClick={() => setQuery("")}>{X}</button>
          )}
        </div>
        <div class="cn-cats" role="tablist" aria-label="Connection categories">
          {CATS.map((c) => (
            <button
              key={c.id}
              type="button"
              role="tab"
              aria-selected={cat === c.id ? "true" : "false"}
              class={"mp-cat-pill" + (cat === c.id ? " on" : "")}
              onClick={() => setCat(c.id)}
            >
              {c.label}
            </button>
          ))}
        </div>
        {agents.length > 1 && (
          <div class="cn-bot-bar" role="tablist" aria-label="Filter connections by bot">
            <span class="cn-bot-bar-lbl">Bot:</span>
            <button
              type="button"
              role="tab"
              aria-selected={agentFilter === "" ? "true" : "false"}
              class={"ag-chip" + (agentFilter === "" ? " on" : "")}
              onClick={() => setAgentFilter("")}
            >
              All bots
            </button>
            {specialistChoices.map((a) => (
              <button
                key={a.id}
                type="button"
                role="tab"
                aria-selected={agentFilter === a.id ? "true" : "false"}
                class={"ag-chip" + (agentFilter === a.id ? " on" : "")}
                onClick={() => setAgentFilter(a.id)}
              >
                {a.name}
              </button>
            ))}
            {directorAgent && (
              <button
                key={directorAgent.id}
                type="button"
                role="tab"
                aria-selected={agentFilter === directorAgent.id ? "true" : "false"}
                class={"ag-chip" + (agentFilter === directorAgent.id ? " on" : "")}
                onClick={() => setAgentFilter(directorAgent.id)}
              >
                {directorAgent.name}
              </button>
            )}
          </div>
        )}
      </div>

      {/* Focused 1-2 field connect card when connecting an app that requires credentials */}
      {setupApp && (
        <form class="sg cn-setup" onSubmit={submitSetup}>
          <div class="cn-setup-head">
            <div class="cn-setup-title">
              <span class="cn-app-ico">{APP_ICONS[setupApp.id]}</span>
              <div>
                <h3>Connect {setupApp.name}</h3>
                <p>{setupApp.tagline}</p>
              </div>
            </div>
            <button type="button" class="icon" aria-label="Cancel setup" onClick={() => setSetupApp(null)}>{X}</button>
          </div>

          {setupErr && <div class="ag-err-banner" role="alert">{setupErr}</div>}

          <div class="cn-setup-fields">
            {(setupApp.fields || []).map((f) => {
              const common = {
                id: "cn-f-" + f.key,
                class: "field",
                placeholder: f.placeholder,
                value: fieldVals[f.key] || "",
                onInput: (e: Event) => setFieldVals((v) => ({ ...v, [f.key]: (e.target as HTMLInputElement).value })),
              };
              return (
                <div class="ag-field" key={f.key}>
                  <label for={"cn-f-" + f.key}>{f.label}</label>
                  {f.secret ? <input type="password" {...common} /> : <input type="text" {...common} />}
                </div>
              );
            })}
          </div>

          {agents.length > 0 && (
            <div class="ag-field">
              <label for="cn-owner-agent">{setupApp.channelKind === "telegram" ? "Agent for this bot" : "Bot / Agent"}</label>
              <select
                id="cn-owner-agent"
                class="r-sel"
                value={ownerAgentId}
                onChange={(e) => setOwnerAgentId((e.target as HTMLSelectElement).value)}
              >
                {setupApp.channelKind === "telegram" ? (
                  <>
                    <option value="">Director (default)</option>
                    {specialistChoices.map((a) => (
                      <option key={a.id} value={a.id}>{a.name}</option>
                    ))}
                  </>
                ) : (
                  <>
                    {specialistChoices.map((a) => (
                      <option key={a.id} value={a.id}>{a.name}</option>
                    ))}
                    {directorAgent && (
                      <option value={directorAgent.id}>{directorAgent.name}</option>
                    )}
                    <option value="">All bots (shared)</option>
                  </>
                )}
              </select>
            </div>
          )}

          {setupApp.channelKind === "telegram" && (
            <label class="cn-tg-row">
              <Switch
                on={tgInbound}
                label={`Let me chat with ${resolvedOwner?.name || "Director"} from Telegram`}
                onChange={setTgInbound}
              />
              <span>Let me chat with {resolvedOwner?.name || "Director"} directly from Telegram</span>
            </label>
          )}

          {setupApp.whereHint && <p class="cn-hint">{setupApp.whereHint}</p>}

          {agents.length > 1 && !ownerAgentId && setupApp.channelKind !== "telegram" && (
            <div class="cn-scope">
              <span class="cn-scope-lbl">Available to:</span>
              <button type="button" class={"ag-chip" + (scopeAgents.length === 0 ? " on" : "")} onClick={() => setScopeAgents([])}>
                All agents
              </button>
              {agents.map((a) => {
                const on = scopeAgents.includes(a.id);
                return (
                  <button
                    key={a.id}
                    type="button"
                    class={"ag-chip" + (on ? " on" : "")}
                    onClick={() => setScopeAgents((cur) => (on ? cur.filter((x) => x !== a.id) : [...cur, a.id]))}
                  >
                    {a.name}
                  </button>
                );
              })}
            </div>
          )}

          <div class="cn-setup-foot">
            <button type="button" class="pill sm quiet" onClick={() => setSetupApp(null)}>Cancel</button>
            <button type="submit" class="pill sm main" disabled={saving || !capable}>
              {saving ? "Connecting…" : `Connect ${setupApp.name}`}
            </button>
          </div>
        </form>
      )}

      {/* Active connected apps strip */}
      {connectedCount > 0 && (
        <section class="cn-sec" aria-label="Connected apps">
          <h3 class="cn-sec-title">Connected ({connectedCount})</h3>
          <div class="cn-connected">
            {visibleOutbound.map((ch) => {
              const busy = !!pending["ch:" + ch.id] || !!pending["ch-del:" + ch.id] || !!pending["ch-test:" + ch.id];
              const fb = testFb[ch.id];
              const rawBound = ch.telegram_agent_id || (ch.agent_ids && ch.agent_ids.length === 1 ? ch.agent_ids[0] : "") || "";
              const boundVal = ch.kind === "telegram" && directorAgent && rawBound === directorAgent.id ? "" : rawBound;
              const boundAgent = singleOwnerOf(ch.agent_ids, ch.kind === "telegram" ? ch.telegram_agent_id : null);
              const baseAppName = APPS.find((a) => a.channelKind === ch.kind)?.name || ch.kind;
              return (
                <div class="cn-conn-item" key={ch.id}>
                  <div class="cn-conn-row">
                    <span class={"ag-dot " + (ch.enabled ? "ok" : "paused")} />
                    <span class="cn-conn-ico">{APP_ICONS[ch.kind] || APP_ICONS.ntfy}</span>
                    <div class="cn-conn-meta">
                      <b>{ch.name}</b>
                      <small>
                        {ch.kind === "telegram"
                          ? `${boundAgent?.name || "Director"} · Chat ${ch.telegram_chat_id || ""}${ch.telegram_inbound ? " · 2-way active" : ""}`
                          : `${boundAgent?.name || "Shared"} · ${ch.last_error || (ch.last_sent_at ? `Last sent ${ago(ch.last_sent_at)}` : "Alert channel · Ready")}`}
                      </small>
                    </div>
                    <div class="cn-conn-acts">
                      {agents.length > 0 && (
                        <select
                          class="r-sel cn-agent-sel cn-tg-agent-sel"
                          aria-label={`Assigned bot for ${ch.name}`}
                          value={boundVal}
                          disabled={busy}
                          onChange={(e) => {
                            const nextId = (e.target as HTMLSelectElement).value;
                            const nextAg = agents.find((a) => a.id === nextId) || null;
                            const isAutoNamed = ch.name === baseAppName || ch.name.startsWith(baseAppName + " · ");
                            const nextName = isAutoNamed ? (nextAg ? `${baseAppName} · ${nextAg.name}` : baseAppName) : ch.name;
                            void withBusy("ch:" + ch.id, async () => {
                              const payload: Record<string, unknown> = {
                                action: "update_outbound",
                                id: ch.id,
                                name: nextName,
                                agent_ids: nextId ? [nextId] : [],
                              };
                              if (ch.kind === "telegram") payload.telegram_agent_id = nextId || null;
                              const r = await postHook(payload);
                              if (r.ok) {
                                setOutbound((cur) =>
                                  cur.map((x) =>
                                    x.id === ch.id
                                      ? {
                                          ...x,
                                          name: nextName,
                                          ...(ch.kind === "telegram" ? { telegram_agent_id: nextId || null } : {}),
                                          agent_ids: nextId ? [nextId] : [],
                                        }
                                      : x
                                  )
                                );
                                setNotice(`Assigned ${nextName} to ${nextAg?.name || (ch.kind === "telegram" ? "Director" : "All bots")}.`);
                              } else {
                                setErr(r.error || "Could not reassign channel.");
                              }
                            });
                          }}
                        >
                          {ch.kind === "telegram" ? (
                            <>
                              <option value="">Director</option>
                              {specialistChoices.map((a) => (
                                <option key={a.id} value={a.id}>{a.name}</option>
                              ))}
                            </>
                          ) : (
                            <>
                              <option value="">Shared</option>
                              {specialistChoices.map((a) => (
                                <option key={a.id} value={a.id}>{a.name}</option>
                              ))}
                              {directorAgent && (
                                <option value={directorAgent.id}>{directorAgent.name}</option>
                              )}
                            </>
                          )}
                        </select>
                      )}
                      <button
                        type="button"
                        class="pill sm quiet"
                        disabled={busy}
                        onClick={() =>
                          void withBusy("ch-test:" + ch.id, async () => {
                            const r = await postHook({ action: "test_outbound", id: ch.id });
                            setTestFb((cur) => ({
                              ...cur,
                              [ch.id]: { ok: !!r.ok, msg: r.ok ? (r.message || "Test sent.") : (r.error || "Test failed.") },
                            }));
                          })
                        }
                      >
                        {pending["ch-test:" + ch.id] ? "Sending…" : "Test"}
                      </button>
                      <Switch
                        label={`Enable ${ch.name}`}
                        on={!!ch.enabled}
                        disabled={busy}
                        onChange={(on) =>
                          void withBusy("ch:" + ch.id, async () => {
                            const r = await postHook({ action: "toggle_outbound", id: ch.id, enabled: on });
                            if (r.ok) setOutbound((cur) => cur.map((x) => (x.id === ch.id ? { ...x, enabled: on } : x)));
                            else setErr(r.error || "Could not update channel.");
                          })
                        }
                      />
                      <button
                        type="button"
                        class="pill sm ag-danger-btn"
                        disabled={busy}
                        onClick={() =>
                          void withBusy("ch-del:" + ch.id, async () => {
                            const r = await postHook({ action: "delete_outbound", id: ch.id });
                            if (r.ok) setOutbound((cur) => cur.filter((x) => x.id !== ch.id));
                            else setErr(r.error || "Could not remove.");
                          })
                        }
                      >
                        Remove
                      </button>
                    </div>
                  </div>
                  {fb && <div class={"hk-test-fb " + (fb.ok ? "is-ok" : "is-bad")}>{fb.msg}</div>}
                </div>
              );
            })}

            {visibleMcpServers.map((srv) => {
              const busy = !!pending["mcp:" + srv.id] || !!pending["mcp-del:" + srv.id] || !!pending["mcp-test:" + srv.id];
              const appMatch = APPS.find((a) => srv.name.toLowerCase() === a.id || srv.name.toLowerCase().startsWith(a.id + "-"));
              const fb = testFb[srv.id];
              const isBrowser = appMatch?.id === "browser" || srv.name.toLowerCase() === "browser";
              const ownerAg = singleOwnerOf(srv.agent_ids);
              const boundVal = ownerAg ? ownerAg.id : "";
              const ownerText = ownerAg ? ownerAg.name : srv.agent_ids && srv.agent_ids.length > 1 ? `${srv.agent_ids.length} bots` : "Shared";
              return (
                <div class="cn-conn-item" key={srv.id}>
                  <div class="cn-conn-row">
                    <span class={"ag-dot " + (srv.enabled ? "ok" : "paused")} />
                    <span class="cn-conn-ico">{APP_ICONS[appMatch?.id || ""] || APP_ICONS.github}</span>
                    <div class="cn-conn-meta">
                      <b>{(appMatch?.name || srv.name) + (ownerAg ? ` · ${ownerAg.name}` : "")}</b>
                      <small>{`${ownerText} · ${srv.description || (srv.transport === "http" ? srv.url : `${srv.command} ${(srv.args || []).join(" ")}`)}`}</small>
                    </div>
                    <div class="cn-conn-acts">
                      {agents.length > 0 && (
                        <select
                          class="r-sel cn-agent-sel"
                          aria-label={`Assigned bot for ${srv.name}`}
                          value={boundVal}
                          disabled={busy}
                          onChange={(e) => {
                            const nextId = (e.target as HTMLSelectElement).value;
                            const nextAg = agents.find((a) => a.id === nextId) || null;
                            void withBusy("mcp:" + srv.id, async () => {
                              const r = await postHook({
                                action: "update_mcp",
                                id: srv.id,
                                agent_ids: nextId ? [nextId] : [],
                              });
                              if (r.ok) {
                                setMcpServers((cur) =>
                                  cur.map((x) => (x.id === srv.id ? { ...x, agent_ids: nextId ? [nextId] : [] } : x))
                                );
                                setNotice(`Assigned ${appMatch?.name || srv.name} to ${nextAg?.name || "All bots"}.`);
                              } else {
                                setErr(r.error || "Could not reassign integration.");
                              }
                            });
                          }}
                        >
                          <option value="">Shared</option>
                          {specialistChoices.map((a) => (
                            <option key={a.id} value={a.id}>{a.name}</option>
                          ))}
                          {directorAgent && (
                            <option value={directorAgent.id}>{directorAgent.name}</option>
                          )}
                        </select>
                      )}
                      {isBrowser && capable && (
                        <button
                          type="button"
                          class="pill sm quiet"
                          onClick={() => openExternalUrl(liveChromeUrl)}
                        >
                          Live Chrome
                        </button>
                      )}
                      <button
                        type="button"
                        class="pill sm quiet"
                        disabled={busy}
                        onClick={() =>
                          void withBusy("mcp-test:" + srv.id, async () => {
                            const r = await postHook({ action: "test_mcp", id: srv.id });
                            setTestFb((cur) => ({
                              ...cur,
                              [srv.id]: { ok: !!r.ok, msg: r.ok ? (r.message || "Connected.") : (r.error || "Check failed.") },
                            }));
                          })
                        }
                      >
                        {pending["mcp-test:" + srv.id] ? "Testing…" : "Test"}
                      </button>
                      <Switch
                        label={`Enable ${srv.name}`}
                        on={!!srv.enabled}
                        disabled={busy}
                        onChange={(on) =>
                          void withBusy("mcp:" + srv.id, async () => {
                            const r = await postHook({ action: "toggle_mcp", id: srv.id, enabled: on });
                            if (r.ok) setMcpServers((cur) => cur.map((x) => (x.id === srv.id ? { ...x, enabled: on } : x)));
                            else setErr(r.error || "Could not update.");
                          })
                        }
                      />
                      <button
                        type="button"
                        class="pill sm ag-danger-btn"
                        disabled={busy}
                        onClick={() =>
                          void withBusy("mcp-del:" + srv.id, async () => {
                            const r = await postHook({ action: "delete_mcp", id: srv.id });
                            if (r.ok) setMcpServers((cur) => cur.filter((x) => x.id !== srv.id));
                            else setErr(r.error || "Could not remove.");
                          })
                        }
                      >
                        Remove
                      </button>
                    </div>
                  </div>
                  {fb && <div class={"hk-test-fb " + (fb.ok ? "is-ok" : "is-bad")}>{fb.msg}</div>}
                </div>
              );
            })}
          </div>
        </section>
      )}

      {/* Website Logins Vault (0600 server storage, never plaintext to agents) */}
      <section class="cn-sec" aria-label="Website Logins">
        <div class="cn-sec-head">
          <h3 class="cn-sec-title">Website Logins ({visibleCredentials.length})</h3>
          <div class="cn-sec-acts">
            {capable && (
              <button type="button" class="pill sm quiet" onClick={() => openExternalUrl(liveChromeUrl)}>
                Open Live Chrome
              </button>
            )}
            <button type="button" class="pill sm main" disabled={!capable} onClick={openNewCred}>
              + Add login
            </button>
          </div>
        </div>
        <p class="cn-hint">Stored privately on the server so Chrome fills forms per bot without exposing passwords in chat. Or sign in visually with Open Live Chrome.</p>

        {credFormOpen && (
          <form class="sg cn-setup" onSubmit={submitCred}>
            <div class="cn-setup-head">
              <div class="cn-setup-title">
                <h3>{credEditId ? "Edit Website Login" : "Add Website Login"}</h3>
              </div>
              <button type="button" class="icon" aria-label="Close login form" onClick={() => setCredFormOpen(false)}>{X}</button>
            </div>
            {credErr && <div class="ag-err-banner" role="alert">{credErr}</div>}
            <div class="cn-setup-fields">
              <div class="ag-field">
                <label for="cn-cr-label">Site name</label>
                <input id="cn-cr-label" class="field" placeholder="Instagram" value={credLabel} onInput={(e) => setCredLabel((e.target as HTMLInputElement).value)} />
              </div>
              <div class="ag-field">
                <label for="cn-cr-dom">Domain</label>
                <input id="cn-cr-dom" class="field" placeholder="instagram.com" value={credDomain} onInput={(e) => setCredDomain((e.target as HTMLInputElement).value)} />
              </div>
              <div class="ag-field">
                <label for="cn-cr-url">Login URL (optional)</label>
                <input id="cn-cr-url" class="field" placeholder="https://www.instagram.com/accounts/login/" value={credLoginUrl} onInput={(e) => setCredLoginUrl((e.target as HTMLInputElement).value)} />
              </div>
              <div class="ag-field">
                <label for="cn-cr-user">Username or email</label>
                <input id="cn-cr-user" class="field" placeholder="you@example.com" value={credUser} onInput={(e) => setCredUser((e.target as HTMLInputElement).value)} />
              </div>
              <div class="ag-field">
                <label for="cn-cr-pass">{credEditId ? "New password (leave blank to keep)" : "Password"}</label>
                <input id="cn-cr-pass" type="password" class="field" placeholder={credEditId ? "•••••••• (unchanged)" : "••••••••"} value={credPass} onInput={(e) => setCredPass((e.target as HTMLInputElement).value)} />
              </div>
              <div class="ag-field">
                <label for="cn-cr-totp">2FA / TOTP Secret (optional)</label>
                <input id="cn-cr-totp" type="password" class="field" placeholder={credEditId ? "Base32 secret (blank to keep)" : "Base32 authenticator secret"} value={credTotp} onInput={(e) => setCredTotp((e.target as HTMLInputElement).value)} />
              </div>
              {agents.length > 0 && (
                <div class="ag-field">
                  <label for="cn-cr-agent">Bot / Agent</label>
                  <select
                    id="cn-cr-agent"
                    class="r-sel"
                    value={credAgentId}
                    onChange={(e) => setCredAgentId((e.target as HTMLSelectElement).value)}
                  >
                    {specialistChoices.map((a) => (
                      <option key={a.id} value={a.id}>{a.name}</option>
                    ))}
                    {directorAgent && (
                      <option value={directorAgent.id}>{directorAgent.name}</option>
                    )}
                    <option value="">All bots (shared)</option>
                  </select>
                </div>
              )}
            </div>
            <div class="ag-field">
              <label for="cn-cr-notes">Notes (optional)</label>
              <input id="cn-cr-notes" class="field" placeholder="Which account this is for" value={credNotes} onInput={(e) => setCredNotes((e.target as HTMLInputElement).value)} />
            </div>
            <div class="cn-setup-foot">
              <button type="button" class="pill sm quiet" onClick={() => setCredFormOpen(false)}>Cancel</button>
              <button type="submit" class="pill sm main" disabled={credSaving || !capable}>{credSaving ? "Saving…" : "Save login"}</button>
            </div>
          </form>
        )}

        {visibleCredentials.length > 0 && (
          <div class="cn-connected">
            {visibleCredentials.map((c) => {
              const busy = !!pending["cr:" + c.id] || !!pending["cr-del:" + c.id];
              const ownerAg = singleOwnerOf(c.agent_ids);
              const boundVal = ownerAg ? ownerAg.id : "";
              return (
                <div class="cn-conn-item" key={c.id}>
                  <div class="cn-conn-row">
                    <span class="ag-dot ok" />
                    <span class="cn-conn-ico">{APP_ICONS.browser}</span>
                    <div class="cn-conn-meta">
                      <b>{c.label} · {c.domain}</b>
                      <small>{ownerAg?.name || "Shared"} · {c.username}{c.has_totp ? " · 2FA TOTP" : ""}{c.notes ? " · " + c.notes : ""}</small>
                    </div>
                    <div class="cn-conn-acts">
                      {agents.length > 0 && (
                        <select
                          class="r-sel cn-agent-sel"
                          aria-label={`Assigned bot for ${c.label}`}
                          value={boundVal}
                          disabled={busy}
                          onChange={(e) => {
                            const nextId = (e.target as HTMLSelectElement).value;
                            const nextAg = agents.find((a) => a.id === nextId) || null;
                            void withBusy("cr:" + c.id, async () => {
                              const r = await postHook({
                                action: "update_cred",
                                id: c.id,
                                agent_ids: nextId ? [nextId] : [],
                              });
                              if (r.ok) {
                                setSiteCredentials((cur) =>
                                  cur.map((x) => (x.id === c.id ? { ...x, agent_ids: nextId ? [nextId] : [] } : x))
                                );
                                setNotice(`Assigned ${c.label} login to ${nextAg?.name || "All bots"}.`);
                              } else {
                                setErr(r.error || "Could not reassign login.");
                              }
                            });
                          }}
                        >
                          <option value="">Shared</option>
                          {specialistChoices.map((a) => (
                            <option key={a.id} value={a.id}>{a.name}</option>
                          ))}
                          {directorAgent && (
                            <option value={directorAgent.id}>{directorAgent.name}</option>
                          )}
                        </select>
                      )}
                      <button type="button" class="pill sm quiet" disabled={busy} onClick={() => openEditCred(c)}>Edit</button>
                      <button
                        type="button"
                        class="pill sm ag-danger-btn"
                        disabled={busy}
                        onClick={() =>
                          void withBusy("cr-del:" + c.id, async () => {
                            const r = await postHook({ action: "delete_cred", id: c.id });
                            if (r.ok) setSiteCredentials((cur) => cur.filter((x) => x.id !== c.id));
                            else setErr(r.error || "Could not remove saved login.");
                          })
                        }
                      >
                        Remove
                      </button>
                    </div>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </section>

      {/* Clean 2-column 1-click app buttons */}
      <section class="cn-sec" aria-label="Popular apps">
        <h3 class="cn-sec-title">{connectedCount > 0 ? "Add another app" : "Apps & services"}</h3>
        {loading && !mcpServers.length && !outbound.length ? (
          <p class="ag-hint">Loading apps…</p>
        ) : (
          <div class="cn-grid">
            {visibleApps.map((app) => {
              const connected = isAppConnected(app);
              const busy = !!pending["app:" + app.id];
              return (
                <div key={app.id} class={"cn-app" + (connected ? " is-on" : "")}>
                  <span class="cn-app-ico">{APP_ICONS[app.id]}</span>
                  <div class="cn-app-copy">
                    <div class="cn-app-name">
                      <b>{app.name}</b>
                      {connected && <span class="cn-app-badge">Connected</span>}
                    </div>
                    <small>{app.tagline}</small>
                  </div>
                  <button
                    type="button"
                    class={"pill sm " + (connected ? "quiet" : "main")}
                    disabled={busy || (!capable && app.kind !== "local")}
                    onClick={() => openAppSetup(app)}
                  >
                    {busy ? "Adding…" : app.kind === "local" ? "Settings" : connected ? "Add" : "Connect"}
                  </button>
                </div>
              );
            })}
          </div>
        )}
      </section>

      {/* Collapsible Advanced: Custom MCP & Inbound Webhooks */}
      <details class="st-adv cn-adv">
        <summary>Advanced (Custom MCP &amp; Inbound Webhooks)</summary>
        <div class="st-adv-body">
          <form class="sg hk-form-card" onSubmit={submitCustomMcp}>
            <div class="tq-form-head">
              <h3>Custom MCP server</h3>
              <div class="ag-chips">
                <button type="button" class={"ag-chip" + (customTransport === "stdio" ? " on" : "")} onClick={() => setCustomTransport("stdio")}>Command (stdio)</button>
                <button type="button" class={"ag-chip" + (customTransport === "http" ? " on" : "")} onClick={() => setCustomTransport("http")}>Remote URL (http)</button>
              </div>
            </div>
            {customErr && <div class="ag-err-banner">{customErr}</div>}
            <div class="tq-form-grid">
              <div class="ag-field">
                <label for="cn-cmcp-name">Name (lowercase)</label>
                <input id="cn-cmcp-name" class="field" placeholder="my-tool" value={customName} onInput={(e) => setCustomName((e.target as HTMLInputElement).value)} />
              </div>
              {customTransport === "stdio" ? (
                <>
                  <div class="ag-field">
                    <label for="cn-cmcp-cmd">Command</label>
                    <input id="cn-cmcp-cmd" class="field ag-mono-in" placeholder="npx" value={customCmd} onInput={(e) => setCustomCmd((e.target as HTMLInputElement).value)} />
                  </div>
                  <div class="ag-field">
                    <label for="cn-cmcp-args">Arguments</label>
                    <input id="cn-cmcp-args" class="field ag-mono-in" placeholder="-y @scope/mcp-server" value={customArgs} onInput={(e) => setCustomArgs((e.target as HTMLInputElement).value)} />
                  </div>
                </>
              ) : (
                <div class="ag-field">
                  <label for="cn-cmcp-url">HTTP / SSE URL</label>
                  <input id="cn-cmcp-url" class="field ag-mono-in" placeholder="https://..." value={customUrl} onInput={(e) => setCustomUrl((e.target as HTMLInputElement).value)} />
                </div>
              )}
            </div>
            {customTransport === "stdio" && (
              <div class="ag-field">
                <label for="cn-cmcp-env">Environment variables (KEY=VALUE per line)</label>
                <textarea id="cn-cmcp-env" class="field hk-kv-area ag-mono-in" rows={2} placeholder="API_KEY=..." value={customEnv} onInput={(e) => setCustomEnv((e.target as HTMLTextAreaElement).value)} />
              </div>
            )}
            <div class="cn-setup-foot">
              <button type="submit" class="pill sm main" disabled={customSaving || !capable}>{customSaving ? "Adding…" : "Add MCP server"}</button>
            </div>
          </form>

          <form class="sg hk-form-card" onSubmit={submitWebhook}>
            <div class="tq-form-head">
              <h3>Inbound webhooks ({inbound.length})</h3>
            </div>
            {whErr && <div class="ag-err-banner">{whErr}</div>}
            <div class="tq-form-grid">
              <div class="ag-field">
                <label for="cn-wh-name">Name</label>
                <input id="cn-wh-name" class="field" placeholder="GitHub CI Failure" value={whName} onInput={(e) => setWhName((e.target as HTMLInputElement).value)} />
              </div>
              <div class="ag-field">
                <label for="cn-wh-agent">Agent</label>
                <select id="cn-wh-agent" class="r-sel" value={whAgentId} onChange={(e) => setWhAgentId((e.target as HTMLSelectElement).value)}>
                  <option value="">Any agent</option>
                  {agents.map((a) => <option key={a.id} value={a.id}>{a.name}</option>)}
                </select>
              </div>
              <div class="ag-field">
                <label for="cn-wh-prio">Priority</label>
                <select id="cn-wh-prio" class="r-sel" value={whPriority} onChange={(e) => setWhPriority((e.target as HTMLSelectElement).value as TaskPriority)}>
                  <option value="urgent">Urgent</option>
                  <option value="high">High</option>
                  <option value="normal">Normal</option>
                  <option value="low">Low</option>
                </select>
              </div>
              {machineProjects.length > 0 && (
                <div class="ag-field">
                  <label for="cn-wh-proj">Project</label>
                  <select id="cn-wh-proj" class="r-sel" value={whProject} onChange={(e) => setWhProject((e.target as HTMLSelectElement).value)}>
                    <option value="">Default</option>
                    {machineProjects.map((p) => <option key={p.path} value={p.path}>{p.name}</option>)}
                  </select>
                </div>
              )}
            </div>
            <div class="ag-field">
              <label for="cn-wh-tpl">Prompt template</label>
              <textarea id="cn-wh-tpl" class="field hk-kv-area ag-mono-in" rows={2} value={whPrompt} onInput={(e) => setWhPrompt((e.target as HTMLTextAreaElement).value)} />
            </div>
            <div class="cn-setup-foot">
              <button type="submit" class="pill sm main" disabled={whSaving || !capable}>{whSaving ? "Creating…" : "Create webhook"}</button>
            </div>
          </form>

          {oneTimeSecret && (
            <div class="ag-ok-banner" style="display:flex;align-items:center;gap:8px;flex-wrap:wrap;">
              <span>Secret for <b>{oneTimeSecret.name}</b> (shown once): <code>{oneTimeSecret.secret}</code></span>
              <button type="button" class="pill sm quiet" onClick={() => void copyText(oneTimeSecret.secret).then((ok) => ok && setCopiedKey("sec"))}>
                {copiedKey === "sec" ? I.check : I.copy}<span>{copiedKey === "sec" ? "Copied" : "Copy"}</span>
              </button>
            </div>
          )}

          {inbound.length > 0 && (
            <div class="cn-connected">
              {inbound.map((wh) => {
                const ep = wh.endpoint_path || wh.endpoint || `/api/hooks/in/${wh.id}`;
                return (
                  <div class="cn-conn-item" key={wh.id}>
                    <div class="cn-conn-row">
                      <span class={"ag-dot " + (wh.enabled ? "ok" : "paused")} />
                      <div class="cn-conn-meta">
                        <b>{wh.name} · {priorityLabel(wh.priority || "normal")}</b>
                        <small>{ep} · {wh.hits ?? wh.hit_count ?? 0} hits</small>
                      </div>
                      <div class="cn-conn-acts">
                        <button type="button" class="pill sm quiet" onClick={() => void copyText(ep)}>Copy path</button>
                        <Switch label={`Enable ${wh.name}`} on={!!wh.enabled} onChange={(on) => void postHook({ action: "toggle_inbound", id: wh.id, enabled: on }).then(() => void load())} />
                        <button type="button" class="pill sm ag-danger-btn" onClick={() => void postHook({ action: "delete_inbound", id: wh.id }).then(() => void load())}>Remove</button>
                      </div>
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      </details>
    </div>
  );
}
