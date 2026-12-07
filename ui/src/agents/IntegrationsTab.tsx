/* App Connections (#rt-tab-connections): simple 1-click app buttons for Discord, Telegram, Slack,
   Gmail, Google Calendar, Figma, Blender, Roblox Studio, GitHub, Browser, etc., plus collapsible
   Advanced (Custom MCP & Inbound Webhooks). Routes through `at(machine, "/api/hooks")`. */
import type { ComponentChildren, JSX } from "preact";
import { useCallback, useEffect, useMemo, useState } from "preact/hooks";
import { api } from "../api";
import { at } from "../remote/route";
import { useStore } from "../store";
import { Switch } from "../ui/Switch";
import { X } from "../ui/icons";
import { ago } from "../util";
import { closeRoutines, openSetup } from "../windows";
import "./agents.css";
import { priorityLabel, type ServerAgent, type TaskPriority } from "./agents";
import { AG_ICONS as I, Banners, copyText, FormField, postApiJson, SearchBox, svgIcon, useMachineProjects, usePending } from "./shared";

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

type McpConfig = {
  name: string;
  transport: McpTransport;
  command?: string;
  args?: string[];
  envMap?: Record<string, string>;
  urlField?: string;
  authHeaderField?: string;
  authPrefix?: string;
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
  mcp?: McpConfig;
};

const DEFAULT_EVENTS = ["done", "failed", "blocked", "circuit_open"];
const ico = (d: JSX.Element) => svgIcon(d, 16, 1.45);
const globeIcon = ico(<><circle cx="8" cy="8" r="5.5" /><path d="M2.8 8h10.4M8 2.5a8.5 8.5 0 0 1 0 11M8 2.5a8.5 8.5 0 0 0 0 11" /></>);

const APP_ICONS: Record<string, JSX.Element> = {
  discord: ico(<><path d="M3 5c1.5-1 3.2-1.3 5-1.3s3.5.3 5 1.3l.7 5.2c-1.4 1.1-3.4 1.6-5.7 1.6S3.7 11.3 2.3 10.2z" /><circle cx="6" cy="8" r=".8" fill="currentColor" /><circle cx="10" cy="8" r=".8" fill="currentColor" /></>),
  telegram: ico(<path d="M13.8 2.6 2 7.3l4.2 1.6L11.7 4.7 7.6 9.5l4.3 3.2z" />),
  slack: ico(<path d="M6 2.5v8M10 5.5v8M2.5 6h8M5.5 10h8" />),
  ntfy: ico(<path d="M4.2 6.8a3.8 3.8 0 1 1 7.6 0c0 3 1.2 4 1.2 4H3s1.2-1 1.2-4ZM6.6 13.2a1.6 1.6 0 0 0 2.8 0" />),
  gmail: ico(<><rect x="2" y="3.5" width="12" height="9" rx="1.5" /><path d="M2.5 4.2 8 8.8l5.5-4.6" /></>),
  "google-calendar": ico(<><rect x="2.2" y="3.2" width="11.6" height="10.6" rx="1.5" /><path d="M2.2 6.5h11.6M5.2 1.8v2.6M10.8 1.8v2.6" /></>),
  notion: ico(<><rect x="2.5" y="2.2" width="11" height="11.6" rx="1.4" /><path d="M5.5 10.5V5.5l5 5V5.5" /></>),
  linear: ico(<><circle cx="8" cy="8" r="5.5" /><path d="M4.3 9.7 9.7 4.3M5.5 11.7 11.7 5.5" /></>),
  figma: ico(<><path d="M6 2.2h4a2 2 0 0 1 0 4H6zM6 6.2H4a2 2 0 0 0 0 4h2zM6 10.2v2.1a1.7 1.7 0 0 0 3.4 0v-2.1z" /><circle cx="10" cy="8.2" r="2" /></>),
  blender: ico(<><circle cx="8" cy="8.5" r="4" /><circle cx="8" cy="8.5" r="1.4" fill="currentColor" /><path d="M8 2.5v2M3.2 5l1.6 1M12.8 5l-1.6 1" /></>),
  roblox: ico(<><rect x="3.4" y="3.4" width="9.2" height="9.2" rx="1.4" transform="rotate(14 8 8)" /><rect x="6.7" y="6.7" width="2.6" height="2.6" transform="rotate(14 8 8)" /></>),
  github: ico(<><circle cx="5.2" cy="4.2" r="1.5" /><circle cx="11" cy="6" r="1.5" /><circle cx="5.2" cy="11.8" r="1.5" /><path d="M5.2 5.7v4.6M11 7.5c0 2-2.2 2.2-5.8 2.2" /></>),
  instagram: ico(<><rect x="2.5" y="2.5" width="11" height="11" rx="3.2" /><circle cx="8" cy="8" r="2.6" /><circle cx="11.3" cy="4.7" r=".6" fill="currentColor" /></>),
  browser: ico(<><circle cx="8" cy="8" r="5.5" /><circle cx="8" cy="8" r="2.1" /><path d="M8 5.9h5.1M6.2 9.1 3.7 4.7M9.8 9.1l-2.5 4.4" /></>),
  web: globeIcon,
  playwright: globeIcon,
  docker: ico(<><rect x="2" y="7" width="12" height="5" rx="1.5" /><path d="M5 7V4.5h3V7M8 4.5h3V7" /></>),
  postgres: ico(<><ellipse cx="8" cy="4" rx="5" ry="2" /><path d="M3 4v8c0 1.1 2.2 2 5 2s5-.9 5-2V4M3 8c0 1.1 2.2 2 5 2s5-.9 5-2" /></>),
  "home-assistant": ico(<><path d="M2.5 8 8 3l5.5 5v5.2a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1z" /><path d="M8 10V7.5" /></>),
};

const channelApp = (
  id: OutboundKind, name: string, tagline: string, whereHint: string, fields: AppField[]
): AppSpec => ({ id, name, cat: "alerts", kind: "channel", perBot: true, channelKind: id, tagline, whereHint, fields });

const mcpApp = (
  id: string, name: string, cat: Exclude<AppCat, "all">, tagline: string, mcp: Omit<McpConfig, "name">,
  opts?: { perBot?: boolean; whereHint?: string; fields?: AppField[] }
): AppSpec => ({ id, name, cat, kind: "mcp", tagline, mcp: { name: id, ...mcp }, ...opts });

const APPS: AppSpec[] = [
  /* Chat & Alerts */
  channelApp("discord", "Discord", "Give any bot a Discord channel webhook.",
    "In Discord: Server Settings → Integrations → Webhooks → New Webhook → Copy URL.",
    [{ key: "url", label: "Webhook URL", placeholder: "https://discord.com/api/webhooks/...", required: true }]),
  channelApp("telegram", "Telegram", "Give any bot its own 2-way Telegram bot.",
    "Create a bot with @BotFather on Telegram to get your Bot Token, then message @userinfobot for your Chat ID.",
    [
      { key: "token", label: "Bot Token", placeholder: "123456:ABC-DEF...", secret: true, required: true },
      { key: "chatId", label: "Your Chat ID", placeholder: "123456789", required: true },
    ]),
  channelApp("slack", "Slack", "Send a bot's messages to Slack.",
    "Create an Incoming Webhook app for your workspace and paste the webhook URL.",
    [{ key: "url", label: "Webhook URL", placeholder: "https://hooks.slack.com/services/...", required: true }]),
  channelApp("ntfy", "ntfy", "Push alerts per bot to your phone.",
    "Pick any ntfy topic URL (e.g. https://ntfy.sh/my-fridae-alerts).",
    [{ key: "url", label: "Topic URL", placeholder: "https://ntfy.sh/fridae-alerts", required: true }]),
  /* Productivity */
  mcpApp("gmail", "Gmail", "productivity", "Read, search, draft, and send emails per bot.",
    { transport: "stdio", command: "fridae-mcp-gmail", args: [], envMap: { GMAIL_EMAIL: "email", GMAIL_APP_PASSWORD: "appPassword", GMAIL_OAUTH_CREDENTIALS: "creds" } },
    {
      perBot: true,
      whereHint: "Google Account → Security → 2-Step Verification → App passwords (myaccount.google.com/apppasswords). Or provide an OAuth JSON path.",
      fields: [
        { key: "email", label: "Gmail Address", placeholder: "you@gmail.com" },
        { key: "appPassword", label: "Google App Password", placeholder: "xxxx xxxx xxxx xxxx", secret: true },
        { key: "creds", label: "OAuth JSON path (optional)", placeholder: "/home/river/.gmail-mcp/credentials.json" },
      ],
    }),
  mcpApp("instagram", "Instagram", "productivity", "Posts, insights, comments & publishing per bot.",
    { transport: "stdio", command: "fridae-mcp-instagram", args: [], envMap: { INSTAGRAM_ACCESS_TOKEN: "token", INSTAGRAM_ACCOUNT_ID: "accountId" } },
    {
      perBot: true,
      whereHint: "Paste a Meta Graph API token for Business/Creator accounts. For personal Instagram accounts or DMs, add a login scoped to that bot under Website Logins below and use Real Chrome.",
      fields: [
        { key: "token", label: "Graph API Access Token", placeholder: "EAAB...", secret: true, required: true },
        { key: "accountId", label: "Instagram Business Account ID (optional)", placeholder: "1784140..." },
      ],
    }),
  mcpApp("google-calendar", "Google Calendar", "productivity", "Check events and schedule time.",
    { transport: "stdio", command: "npx", args: ["-y", "@cocal/google-calendar-mcp"], envMap: { GOOGLE_OAUTH_CREDENTIALS: "creds" } },
    {
      perBot: true,
      whereHint: "Optional path to your Google OAuth credentials JSON on this server.",
      fields: [{ key: "creds", label: "Credentials JSON path (optional)", placeholder: "/home/user/.gmail-mcp/gcp-oauth.keys.json" }],
    }),
  mcpApp("notion", "Notion", "productivity", "Search pages and update notes.",
    { transport: "stdio", command: "npx", args: ["-y", "@notionhq/notion-mcp-server"], envMap: { NOTION_TOKEN: "token" } },
    {
      perBot: true,
      whereHint: "Create an internal integration at notion.so/my-integrations and copy its secret.",
      fields: [{ key: "token", label: "Integration Secret", placeholder: "ntn_...", secret: true, required: true }],
    }),
  mcpApp("linear", "Linear", "productivity", "Track issues, bugs, and sprints.",
    { transport: "http", authHeaderField: "key", authPrefix: "Bearer " },
    {
      perBot: true,
      whereHint: "Linear → Settings → API → Personal API keys.",
      fields: [
        { key: "url", label: "Endpoint URL", placeholder: "https://mcp.linear.app/mcp", defaultVal: "https://mcp.linear.app/mcp", required: true },
        { key: "key", label: "Linear API Key", placeholder: "lin_api_...", secret: true, required: true },
      ],
    }),
  /* Design & 3D */
  mcpApp("figma", "Figma", "design", "Inspect frames, styles, and tokens.",
    { transport: "stdio", command: "npx", args: ["-y", "figma-developer-mcp", "--stdio"], envMap: { FIGMA_API_KEY: "token" } },
    {
      perBot: true,
      whereHint: "Figma → Account Settings → Security → Generate new personal access token.",
      fields: [{ key: "token", label: "Personal Access Token", placeholder: "figd_...", secret: true, required: true }],
    }),
  mcpApp("blender", "Blender", "design", "Create and edit 3D scenes & models.", { transport: "stdio", command: "uvx", args: ["blender-mcp"] }),
  { id: "roblox", name: "Roblox Studio", cat: "design", kind: "local", tagline: "Edit places and scripts directly." },
  /* Dev & Tools */
  mcpApp("github", "GitHub", "dev", "Issues, PRs, branches, and code.",
    { transport: "stdio", command: "npx", args: ["-y", "@modelcontextprotocol/server-github"], envMap: { GITHUB_PERSONAL_ACCESS_TOKEN: "token" } },
    {
      perBot: true,
      whereHint: "GitHub → Settings → Developer settings → Personal access tokens.",
      fields: [{ key: "token", label: "Personal Access Token", placeholder: "ghp_... or github_pat_...", secret: true, required: true }],
    }),
  mcpApp("browser", "Browser (Real Chrome)", "dev", "Persistent Chrome with logins, screenshots & viewer.", { transport: "stdio", command: "fridae-mcp-browser", args: [] }),
  mcpApp("web", "Web Search & Fetch", "dev", "Search the web and read pages without API keys.", { transport: "stdio", command: "fridae-mcp-web", args: [] }),
  mcpApp("docker", "Docker", "dev", "Inspect containers, logs, and stacks.", { transport: "stdio", command: "uvx", args: ["mcp-server-docker"] }),
  mcpApp("postgres", "PostgreSQL", "dev", "Query tables and inspect schemas.",
    { transport: "stdio", command: "npx", args: ["-y", "@modelcontextprotocol/server-postgres"] },
    { fields: [{ key: "dsn", label: "Connection URL", placeholder: "postgresql://user:pass@localhost:5432/dbname", required: true }] }),
  mcpApp("home-assistant", "Home Assistant", "dev", "Control smart-home devices & sensors.",
    { transport: "http", authHeaderField: "token", authPrefix: "Bearer " },
    {
      perBot: true,
      whereHint: "Home Assistant → Profile → Long-lived access tokens.",
      fields: [
        { key: "url", label: "Server URL", placeholder: "http://homeassistant.local:8123/mcp_server/sse", required: true },
        { key: "token", label: "Access Token", placeholder: "Long-lived token", secret: true, required: true },
      ],
    }),
];

const CATS: { id: AppCat; label: string }[] = [
  { id: "all", label: "All" },
  { id: "alerts", label: "Chat & Alerts" },
  { id: "productivity", label: "Productivity" },
  { id: "design", label: "Design & 3D" },
  { id: "dev", label: "Dev & Tools" },
];

type CredDraft = {
  editId: string | null;
  label: string;
  domain: string;
  loginUrl: string;
  user: string;
  pass: string;
  totp: string;
  notes: string;
  agentId: string;
};

const EMPTY_CRED = (agentId = ""): CredDraft => ({
  editId: null, label: "", domain: "", loginUrl: "", user: "", pass: "", totp: "", notes: "", agentId,
});

const slugify = (s: string) => s.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "");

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

function BotSelectOptions(p: {
  specialists: ServerAgent[];
  director: ServerAgent | null;
  emptyLabel: string;
  emptyLast?: boolean;
  hideDirector?: boolean;
}) {
  const emptyOpt = <option value="">{p.emptyLabel}</option>;
  return (
    <>
      {!p.emptyLast && emptyOpt}
      {p.specialists.map((a) => <option key={a.id} value={a.id}>{a.name}</option>)}
      {!p.hideDirector && p.director && <option value={p.director.id}>{p.director.name}</option>}
      {p.emptyLast && emptyOpt}
    </>
  );
}

function ConnectedRow(p: {
  dot: string;
  icon?: JSX.Element;
  title: ComponentChildren;
  subtitle: ComponentChildren;
  acts: ComponentChildren;
  feedback?: { ok: boolean; msg: string };
}) {
  return (
    <div class="cn-conn-item">
      <div class="cn-conn-row">
        <span class={"ag-dot " + p.dot} />
        {p.icon && <span class="cn-conn-ico">{p.icon}</span>}
        <div class="cn-conn-meta">
          <b>{p.title}</b>
          <small>{p.subtitle}</small>
        </div>
        <div class="cn-conn-acts">{p.acts}</div>
      </div>
      {p.feedback && <div class={"hk-test-fb " + (p.feedback.ok ? "is-ok" : "is-bad")}>{p.feedback.msg}</div>}
    </div>
  );
}

export function IntegrationsTab({ machine, agents, selectedAgentId }: IntegrationsTabProps) {
  const status = useStore((s) => s.status);
  const machines = useStore((s) => s.machines);
  const machineProjects = useMachineProjects(machine);
  const { pending, run: runPending, isBusy } = usePending();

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
  const [testFb, setTestFb] = useState<Record<string, { ok: boolean; msg: string }>>({});

  /* Website Logins vault state */
  const [credFormOpen, setCredFormOpen] = useState(false);
  const [cred, setCred] = useState<CredDraft>(() => EMPTY_CRED());
  const [credErr, setCredErr] = useState("");
  const [credSaving, setCredSaving] = useState(false);

  /* Guided connect card state */
  const [setupApp, setSetupApp] = useState<AppSpec | null>(null);
  const [fieldVals, setFieldVals] = useState<Record<string, string>>({});
  const [tgInbound, setTgInbound] = useState(true);
  const [ownerAgentId, setOwnerAgentId] = useState("");
  const [scopeAgents, setScopeAgents] = useState<string[]>([]);
  const [setupErr, setSetupErr] = useState("");
  const [saving, setSaving] = useState(false);

  /* Advanced custom MCP + Inbound webhook state */
  const [customMcp, setCustomMcp] = useState({ name: "", transport: "stdio" as McpTransport, cmd: "npx", args: "", env: "", url: "" });
  const [customErr, setCustomErr] = useState("");
  const [customSaving, setCustomSaving] = useState(false);

  const [whForm, setWhForm] = useState({
    name: "", priority: "normal" as TaskPriority, agentId: "", project: "", prompt: "Handle incoming webhook event:\n\n{{payload}}",
  });
  const [whErr, setWhErr] = useState("");
  const [whSaving, setWhSaving] = useState(false);
  const [oneTimeSecret, setOneTimeSecret] = useState<{ id: string; name: string; endpoint: string; secret: string } | null>(null);
  const [copiedKey, setCopiedKey] = useState("");

  const liveChromeUrl = useMemo(() => {
    const m = machine ? machines.find((x) => x.id === machine) : null;
    let host = (m?.addr || "").trim();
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
    if (!isOwn) { window.open(url, "_blank", "noopener,noreferrer"); return; }
    void api("/api/open-url", { url }).then(
      (r) => { if (!r || !r.ok) window.open(url, "_blank", "noopener,noreferrer"); },
      () => { window.open(url, "_blank", "noopener,noreferrer"); }
    );
  };

  const load = useCallback(async () => {
    setLoading(true);
    setErr("");
    try {
      const r = (await api(at(machine, "/api/hooks"))) as HooksReply | null;
      if (!r || r.ok === false) { setErr((r && r.error) || "Could not load connections."); return; }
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

  const postHook = (payload: Record<string, unknown>) => postApiJson(machine, "/api/hooks", payload);

  const withBusy = (key: string, fn: () => Promise<void>) =>
    runPending(key, async () => {
      setErr("");
      setNotice("");
      await fn();
    });

  const testTarget = (busyKey: string, action: string, id: string, okMsg: string, failMsg: string) =>
    void withBusy(busyKey, async () => {
      const r = await postHook({ action, id });
      setTestFb((cur) => ({ ...cur, [id]: { ok: !!r.ok, msg: r.ok ? (r.message || okMsg) : (r.error || failMsg) } }));
    });

  const toggleTarget = <T extends { id: string; enabled: boolean }>(
    busyKey: string, action: string, id: string, enabled: boolean,
    setList: (fn: (cur: T[]) => T[]) => void, failMsg: string
  ) =>
    void withBusy(busyKey, async () => {
      const r = await postHook({ action, id, enabled });
      if (r.ok) setList((cur) => cur.map((x) => (x.id === id ? { ...x, enabled } : x)));
      else setErr(r.error || failMsg);
    });

  const deleteTarget = <T extends { id: string }>(
    busyKey: string, action: string, id: string,
    setList: (fn: (cur: T[]) => T[]) => void, failMsg: string
  ) =>
    void withBusy(busyKey, async () => {
      const r = await postHook({ action, id });
      if (r.ok) setList((cur) => cur.filter((x) => x.id !== id));
      else setErr(r.error || failMsg);
    });

  const reassignTarget = <T extends { id: string; agent_ids?: string[] }>(
    busyKey: string, action: string, id: string, nextId: string, label: string,
    setList: (fn: (cur: T[]) => T[]) => void, failMsg: string
  ) => {
    const nextAg = agents.find((a) => a.id === nextId) || null;
    void withBusy(busyKey, async () => {
      const agent_ids = nextId ? [nextId] : [];
      const r = await postHook({ action, id, agent_ids });
      if (r.ok) {
        setList((cur) => cur.map((x) => (x.id === id ? { ...x, agent_ids } : x)));
        setNotice(`Assigned ${label} to ${nextAg?.name || "All bots"}.`);
      } else setErr(r.error || failMsg);
    });
  };

  const isAppConnected = (app: AppSpec): boolean => {
    if (app.kind === "local") return !!(status.studio || status.plugin?.connected);
    if (app.kind === "channel") return outbound.some((c) => c.kind === app.channelKind);
    const target = app.mcp?.name || app.id;
    return mcpServers.some((m) => m.name.toLowerCase() === target || m.name.toLowerCase().startsWith(target + "-"));
  };

  const connectImmediateMcp = async (app: AppSpec, vals: Record<string, string>, selectedAgents: string[], owner?: ServerAgent | null) => {
    if (!app.mcp) return { ok: false, error: "Missing app config." };
    const payload: Record<string, unknown> = {
      action: "create_mcp",
      name: uniqueMcpName(app.mcp.name, mcpServers, owner?.name),
      description: owner ? `${owner.name} · ${app.tagline}` : app.tagline,
      transport: app.mcp.transport,
      agent_ids: selectedAgents,
    };
    if (app.mcp.transport === "stdio") {
      const args = [...(app.mcp.args || [])];
      if (app.id === "postgres" && vals.dsn?.trim()) args.push(vals.dsn.trim());
      const env: Record<string, string> = {};
      for (const [envKey, fKey] of Object.entries(app.mcp.envMap || {})) {
        const v = (vals[fKey] || "").trim();
        if (v) env[envKey] = v;
      }
      payload.command = app.mcp.command || "npx";
      payload.args = args;
      payload.env = env;
    } else {
      const headers: Record<string, string> = {};
      if (app.mcp.authHeaderField) {
        const tok = (vals[app.mcp.authHeaderField] || "").trim();
        if (tok) headers.Authorization = (app.mcp.authPrefix || "") + tok;
      }
      payload.url = (vals.url || "").trim();
      payload.headers = headers;
    }
    return postHook(payload);
  };

  const specialistChoices = useMemo(() => agents.filter((a) => a.name.trim().toLowerCase() !== "director"), [agents]);
  const directorAgent = useMemo(() => agents.find((a) => a.name.trim().toLowerCase() === "director") || null, [agents]);
  const preferredDefaultBotId = useMemo(() => {
    if (agentFilter) return agentFilter;
    if (selectedAgentId && specialistChoices.some((a) => a.id === selectedAgentId)) return selectedAgentId;
    return specialistChoices[0]?.id || directorAgent?.id || "";
  }, [agentFilter, selectedAgentId, specialistChoices, directorAgent]);
  const resolvedOwner = useMemo(() => (ownerAgentId ? agents.find((a) => a.id === ownerAgentId) || null : null), [ownerAgentId, agents]);

  const openAppSetup = (app: AppSpec) => {
    setErr("");
    setNotice("");
    if (app.kind === "local") { closeRoutines(); openSetup("tools"); return; }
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
      return setSetupErr("Enter Gmail Address + App Password, or an OAuth JSON path.");
    }
    if (setupApp.id === "gmail" && (fieldVals.email || "").trim() && !(fieldVals.appPassword || "").trim() && !(fieldVals.creds || "").trim()) {
      return setSetupErr("Enter your Google App Password (16 characters).");
    }
    for (const f of setupApp.fields || []) {
      if (f.required && !(fieldVals[f.key] || "").trim()) return setSetupErr(`Enter ${f.label}.`);
    }
    setSaving(true);
    setSetupErr("");
    try {
      const finalAgentIds = ownerAgentId
        ? (scopeAgents.length ? (scopeAgents.includes(ownerAgentId) ? scopeAgents : [ownerAgentId, ...scopeAgents]) : [ownerAgentId])
        : scopeAgents;
      const r = setupApp.kind === "channel"
        ? await postHook({
            action: "create_outbound",
            name: resolvedOwner ? `${setupApp.name} · ${resolvedOwner.name}` : setupApp.name,
            kind: setupApp.channelKind,
            events: DEFAULT_EVENTS,
            agent_ids: finalAgentIds,
            ...(setupApp.channelKind === "telegram"
              ? {
                  telegram_bot_token: (fieldVals.token || "").trim(),
                  telegram_chat_id: (fieldVals.chatId || "").trim(),
                  telegram_inbound: tgInbound,
                  telegram_agent_id: ownerAgentId || null,
                }
              : { url: (fieldVals.url || "").trim() }),
          })
        : await connectImmediateMcp(setupApp, fieldVals, finalAgentIds, resolvedOwner);
      if (!r || r.ok === false) { setSetupErr((r && r.error) || `Could not connect ${setupApp.name}.`); return; }
      const name = setupApp.name;
      setSetupApp(null);
      setNotice(resolvedOwner ? `Connected ${name} for ${resolvedOwner.name}.` : `Connected ${name}.`);
      await load();
    } finally {
      setSaving(false);
    }
  };

  const openCredForm = (c?: SiteCredential) => {
    setCred(
      c
        ? {
            editId: c.id, label: c.label || "", domain: c.domain || "", loginUrl: c.login_url || "",
            user: c.username || "", pass: "", totp: "", notes: c.notes || "",
            agentId: c.agent_ids && c.agent_ids.length === 1 ? c.agent_ids[0] : "",
          }
        : EMPTY_CRED(preferredDefaultBotId)
    );
    setCredErr("");
    setCredFormOpen(true);
  };

  const submitCred = async (e: Event) => {
    e.preventDefault();
    setCredErr("");
    if (!cred.domain.trim()) return setCredErr("Enter a domain (e.g. instagram.com).");
    if (!cred.user.trim()) return setCredErr("Enter a username or email.");
    if (!cred.editId && !cred.pass.trim()) return setCredErr("Enter a password.");
    setCredSaving(true);
    try {
      const payload: Record<string, unknown> = {
        action: cred.editId ? "update_cred" : "create_cred",
        ...(cred.editId ? { id: cred.editId } : {}),
        label: cred.label.trim() || (cred.editId ? "" : cred.domain.trim()),
        domain: cred.domain.trim(),
        login_url: cred.loginUrl.trim(),
        username: cred.user.trim(),
        notes: cred.notes.trim(),
        agent_ids: cred.agentId ? [cred.agentId] : [],
      };
      if (!cred.editId || cred.pass.trim()) payload.password = cred.pass;
      if (!cred.editId || cred.totp.trim()) payload.totp_secret = cred.totp.trim();
      const r = await postHook(payload);
      if (!r.ok) { setCredErr(r.error || "Could not save login."); return; }
      setCredFormOpen(false);
      setCred(EMPTY_CRED());
      setNotice(cred.editId ? "Updated saved login." : "Saved website login.");
      await load();
    } finally {
      setCredSaving(false);
    }
  };

  const visibleApps = useMemo(() => {
    const q = query.trim().toLowerCase();
    return APPS.filter((a) => (cat === "all" || a.cat === cat) && (!q || a.name.toLowerCase().includes(q) || a.tagline.toLowerCase().includes(q)));
  }, [cat, query]);

  const matchesBotFilter = (agentIds?: string[] | null, explicitId?: string | null): boolean => {
    if (!agentFilter) return true;
    if (explicitId === agentFilter) return true;
    return !agentIds?.length || agentIds.includes(agentFilter);
  };

  const visibleOutbound = useMemo(() => outbound.filter((ch) => matchesBotFilter(ch.agent_ids, ch.telegram_agent_id)), [outbound, agentFilter]);
  const visibleMcpServers = useMemo(() => mcpServers.filter((srv) => matchesBotFilter(srv.agent_ids)), [mcpServers, agentFilter]);
  const visibleCredentials = useMemo(() => siteCredentials.filter((c) => matchesBotFilter(c.agent_ids)), [siteCredentials, agentFilter]);
  const connectedCount = visibleOutbound.length + visibleMcpServers.length;

  const singleOwnerOf = (agentIds?: string[] | null, explicitId?: string | null): ServerAgent | null => {
    const id = explicitId || (agentIds?.length === 1 ? agentIds[0] : "") || "";
    return id ? agents.find((a) => a.id === id) || null : null;
  };

  const submitCustomMcp = async (e: Event) => {
    e.preventDefault();
    setCustomErr("");
    if (!customMcp.name.trim()) return setCustomErr("Enter a name (lowercase, no spaces).");
    setCustomSaving(true);
    try {
      const env: Record<string, string> = {};
      for (const line of customMcp.env.split(/\r?\n/)) {
        const i = line.indexOf("=");
        if (i > 0) env[line.slice(0, i).trim()] = line.slice(i + 1).trim();
      }
      const payload: Record<string, unknown> = {
        action: "create_mcp",
        name: customMcp.name.trim(),
        transport: customMcp.transport,
        ...(customMcp.transport === "stdio"
          ? { command: customMcp.cmd.trim(), args: customMcp.args.trim() ? customMcp.args.trim().split(/\s+/) : [], env }
          : { url: customMcp.url.trim() }),
      };
      const r = await postHook(payload);
      if (!r.ok) { setCustomErr(r.error || "Could not add MCP server."); return; }
      setCustomMcp((c) => ({ ...c, name: "", args: "", env: "", url: "" }));
      setNotice("Added custom MCP server.");
      await load();
    } finally {
      setCustomSaving(false);
    }
  };

  const submitWebhook = async (e: Event) => {
    e.preventDefault();
    setWhErr("");
    if (!whForm.name.trim()) return setWhErr("Enter a webhook name.");
    setWhSaving(true);
    try {
      const r = await postHook({
        action: "create_inbound",
        name: whForm.name.trim(),
        agent_id: whForm.agentId || null,
        priority: whForm.priority,
        project: whForm.project || null,
        prompt_template: whForm.prompt.trim() || "{{payload}}",
      });
      if (!r.ok) { setWhErr(r.error || "Could not create webhook."); return; }
      const sec = r.secret || r.hook?.secret || "";
      const id = r.id || r.hook?.id || "";
      const ep = r.endpoint_path || r.endpoint || (id ? `/api/hooks/in/${id}` : "");
      if (sec) setOneTimeSecret({ id, name: whForm.name.trim(), endpoint: ep, secret: sec });
      setWhForm((w) => ({ ...w, name: "" }));
      setNotice("Created inbound webhook.");
      await load();
    } finally {
      setWhSaving(false);
    }
  };

  const credFields: Array<{ id: string; key: keyof CredDraft; label: string; placeholder: string; secret?: boolean }> = [
    { id: "cn-cr-label", key: "label", label: "Site name", placeholder: "Instagram" },
    { id: "cn-cr-dom", key: "domain", label: "Domain", placeholder: "instagram.com" },
    { id: "cn-cr-url", key: "loginUrl", label: "Login URL (optional)", placeholder: "https://www.instagram.com/accounts/login/" },
    { id: "cn-cr-user", key: "user", label: "Username or email", placeholder: "you@example.com" },
    { id: "cn-cr-pass", key: "pass", label: cred.editId ? "New password (leave blank to keep)" : "Password", placeholder: cred.editId ? "•••••••• (unchanged)" : "••••••••", secret: true },
    { id: "cn-cr-totp", key: "totp", label: "2FA / TOTP Secret (optional)", placeholder: cred.editId ? "Base32 secret (blank to keep)" : "Base32 authenticator secret", secret: true },
  ];

  const botFilterChoices = [...specialistChoices, ...(directorAgent ? [directorAgent] : [])];

  return (
    <div class="cn-wrap">
      <Banners err={err} ok={notice} />
      {!capable && <div class="ag-err-banner">Select a paired headless Linux server to manage always-on connections.</div>}

      {/* Top search & category pills */}
      <div class="cn-top">
        <SearchBox value={query} onInput={setQuery} placeholder="Search apps (Discord, Telegram, Gmail, Figma, Blender…)" label="Search app connections" />
        <div class="cn-cats" role="tablist" aria-label="Connection categories">
          {CATS.map((c) => (
            <button key={c.id} type="button" role="tab" aria-selected={cat === c.id ? "true" : "false"}
              class={"mp-cat-pill" + (cat === c.id ? " on" : "")} onClick={() => setCat(c.id)}>
              {c.label}
            </button>
          ))}
        </div>
        {agents.length > 1 && (
          <div class="cn-bot-bar" role="tablist" aria-label="Filter connections by bot">
            <span class="cn-bot-bar-lbl">Bot:</span>
            <button type="button" role="tab" aria-selected={agentFilter === "" ? "true" : "false"}
              class={"ag-chip" + (agentFilter === "" ? " on" : "")} onClick={() => setAgentFilter("")}>All bots</button>
            {botFilterChoices.map((a) => (
              <button key={a.id} type="button" role="tab" aria-selected={agentFilter === a.id ? "true" : "false"}
                class={"ag-chip" + (agentFilter === a.id ? " on" : "")} onClick={() => setAgentFilter(a.id)}>
                {a.name}
              </button>
            ))}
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

          <Banners err={setupErr} />

          <div class="cn-setup-fields">
            {(setupApp.fields || []).map((f) => (
              <FormField key={f.key} id={"cn-f-" + f.key} label={f.label}>
                <input id={"cn-f-" + f.key} type={f.secret ? "password" : "text"} class="field" placeholder={f.placeholder}
                  value={fieldVals[f.key] || ""}
                  onInput={(e) => setFieldVals((v) => ({ ...v, [f.key]: (e.target as HTMLInputElement).value }))} />
              </FormField>
            ))}
          </div>

          {agents.length > 0 && (
            <FormField id="cn-owner-agent" label={setupApp.channelKind === "telegram" ? "Agent for this bot" : "Bot / Agent"}>
              <select id="cn-owner-agent" class="r-sel" value={ownerAgentId}
                onChange={(e) => setOwnerAgentId((e.target as HTMLSelectElement).value)}>
                <BotSelectOptions
                  specialists={specialistChoices}
                  director={directorAgent}
                  emptyLabel={setupApp.channelKind === "telegram" ? "Director (default)" : "All bots (shared)"}
                  emptyLast={setupApp.channelKind !== "telegram"}
                  hideDirector={setupApp.channelKind === "telegram"}
                />
              </select>
            </FormField>
          )}

          {setupApp.channelKind === "telegram" && (
            <label class="cn-tg-row">
              <Switch on={tgInbound} label={`Let me chat with ${resolvedOwner?.name || "Director"} from Telegram`} onChange={setTgInbound} />
              <span>Let me chat with {resolvedOwner?.name || "Director"} directly from Telegram</span>
            </label>
          )}

          {setupApp.whereHint && <p class="cn-hint">{setupApp.whereHint}</p>}

          {agents.length > 1 && !ownerAgentId && setupApp.channelKind !== "telegram" && (
            <div class="cn-scope">
              <span class="cn-scope-lbl">Available to:</span>
              <button type="button" class={"ag-chip" + (scopeAgents.length === 0 ? " on" : "")} onClick={() => setScopeAgents([])}>All agents</button>
              {agents.map((a) => {
                const on = scopeAgents.includes(a.id);
                return (
                  <button key={a.id} type="button" class={"ag-chip" + (on ? " on" : "")}
                    onClick={() => setScopeAgents((cur) => (on ? cur.filter((x) => x !== a.id) : [...cur, a.id]))}>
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
              const busy = isBusy("ch:" + ch.id, "ch-del:" + ch.id, "ch-test:" + ch.id);
              const rawBound = ch.telegram_agent_id || (ch.agent_ids?.length === 1 ? ch.agent_ids[0] : "") || "";
              const boundVal = ch.kind === "telegram" && directorAgent && rawBound === directorAgent.id ? "" : rawBound;
              const boundAgent = singleOwnerOf(ch.agent_ids, ch.kind === "telegram" ? ch.telegram_agent_id : null);
              const baseAppName = APPS.find((a) => a.channelKind === ch.kind)?.name || ch.kind;
              return (
                <ConnectedRow
                  key={ch.id}
                  dot={ch.enabled ? "ok" : "paused"}
                  icon={APP_ICONS[ch.kind] || APP_ICONS.ntfy}
                  title={ch.name}
                  subtitle={
                    ch.kind === "telegram"
                      ? `${boundAgent?.name || "Director"} · Chat ${ch.telegram_chat_id || ""}${ch.telegram_inbound ? " · 2-way active" : ""}`
                      : `${boundAgent?.name || "Shared"} · ${ch.last_error || (ch.last_sent_at ? `Last sent ${ago(ch.last_sent_at)}` : "Alert channel · Ready")}`
                  }
                  feedback={testFb[ch.id]}
                  acts={
                    <>
                      {agents.length > 0 && (
                        <select class="r-sel cn-agent-sel cn-tg-agent-sel" aria-label={`Assigned bot for ${ch.name}`}
                          value={boundVal} disabled={busy}
                          onChange={(e) => {
                            const nextId = (e.target as HTMLSelectElement).value;
                            const nextAg = agents.find((a) => a.id === nextId) || null;
                            const isAutoNamed = ch.name === baseAppName || ch.name.startsWith(baseAppName + " · ");
                            const nextName = isAutoNamed ? (nextAg ? `${baseAppName} · ${nextAg.name}` : baseAppName) : ch.name;
                            void withBusy("ch:" + ch.id, async () => {
                              const r = await postHook({
                                action: "update_outbound",
                                id: ch.id,
                                name: nextName,
                                agent_ids: nextId ? [nextId] : [],
                                ...(ch.kind === "telegram" ? { telegram_agent_id: nextId || null } : {}),
                              });
                              if (r.ok) {
                                setOutbound((cur) => cur.map((x) => (x.id === ch.id
                                  ? { ...x, name: nextName, ...(ch.kind === "telegram" ? { telegram_agent_id: nextId || null } : {}), agent_ids: nextId ? [nextId] : [] }
                                  : x)));
                                setNotice(`Assigned ${nextName} to ${nextAg?.name || (ch.kind === "telegram" ? "Director" : "All bots")}.`);
                              } else setErr(r.error || "Could not reassign channel.");
                            });
                          }}>
                          <BotSelectOptions specialists={specialistChoices} director={directorAgent}
                            emptyLabel={ch.kind === "telegram" ? "Director" : "Shared"} hideDirector={ch.kind === "telegram"} />
                        </select>
                      )}
                      <button type="button" class="pill sm quiet" disabled={busy}
                        onClick={() => testTarget("ch-test:" + ch.id, "test_outbound", ch.id, "Test sent.", "Test failed.")}>
                        {pending["ch-test:" + ch.id] ? "Sending…" : "Test"}
                      </button>
                      <Switch label={`Enable ${ch.name}`} on={!!ch.enabled} disabled={busy}
                        onChange={(on) => toggleTarget("ch:" + ch.id, "toggle_outbound", ch.id, on, setOutbound, "Could not update channel.")} />
                      <button type="button" class="pill sm ag-danger-btn" disabled={busy}
                        onClick={() => deleteTarget("ch-del:" + ch.id, "delete_outbound", ch.id, setOutbound, "Could not remove.")}>Remove</button>
                    </>
                  }
                />
              );
            })}

            {visibleMcpServers.map((srv) => {
              const busy = isBusy("mcp:" + srv.id, "mcp-del:" + srv.id, "mcp-test:" + srv.id);
              const appMatch = APPS.find((a) => srv.name.toLowerCase() === a.id || srv.name.toLowerCase().startsWith(a.id + "-"));
              const isBrowser = appMatch?.id === "browser" || srv.name.toLowerCase() === "browser";
              const ownerAg = singleOwnerOf(srv.agent_ids);
              const ownerText = ownerAg ? ownerAg.name : srv.agent_ids && srv.agent_ids.length > 1 ? `${srv.agent_ids.length} bots` : "Shared";
              return (
                <ConnectedRow
                  key={srv.id}
                  dot={srv.enabled ? "ok" : "paused"}
                  icon={APP_ICONS[appMatch?.id || ""] || APP_ICONS.github}
                  title={(appMatch?.name || srv.name) + (ownerAg ? ` · ${ownerAg.name}` : "")}
                  subtitle={`${ownerText} · ${srv.description || (srv.transport === "http" ? srv.url : `${srv.command} ${(srv.args || []).join(" ")}`)}`}
                  feedback={testFb[srv.id]}
                  acts={
                    <>
                      {agents.length > 0 && (
                        <select class="r-sel cn-agent-sel" aria-label={`Assigned bot for ${srv.name}`}
                          value={ownerAg?.id || ""} disabled={busy}
                          onChange={(e) => reassignTarget("mcp:" + srv.id, "update_mcp", srv.id, (e.target as HTMLSelectElement).value, appMatch?.name || srv.name, setMcpServers, "Could not reassign integration.")}>
                          <BotSelectOptions specialists={specialistChoices} director={directorAgent} emptyLabel="Shared" />
                        </select>
                      )}
                      {isBrowser && capable && (
                        <button type="button" class="pill sm quiet" onClick={() => openExternalUrl(liveChromeUrl)}>Live Chrome</button>
                      )}
                      <button type="button" class="pill sm quiet" disabled={busy}
                        onClick={() => testTarget("mcp-test:" + srv.id, "test_mcp", srv.id, "Connected.", "Check failed.")}>
                        {pending["mcp-test:" + srv.id] ? "Testing…" : "Test"}
                      </button>
                      <Switch label={`Enable ${srv.name}`} on={!!srv.enabled} disabled={busy}
                        onChange={(on) => toggleTarget("mcp:" + srv.id, "toggle_mcp", srv.id, on, setMcpServers, "Could not update.")} />
                      <button type="button" class="pill sm ag-danger-btn" disabled={busy}
                        onClick={() => deleteTarget("mcp-del:" + srv.id, "delete_mcp", srv.id, setMcpServers, "Could not remove.")}>Remove</button>
                    </>
                  }
                />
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
            {capable && <button type="button" class="pill sm quiet" onClick={() => openExternalUrl(liveChromeUrl)}>Open Live Chrome</button>}
            <button type="button" class="pill sm main" disabled={!capable} onClick={() => openCredForm()}>+ Add login</button>
          </div>
        </div>
        <p class="cn-hint">Stored privately on the server so Chrome fills forms per bot without exposing passwords in chat. Or sign in visually with Open Live Chrome.</p>

        {credFormOpen && (
          <form class="sg cn-setup" onSubmit={submitCred}>
            <div class="cn-setup-head">
              <div class="cn-setup-title"><h3>{cred.editId ? "Edit Website Login" : "Add Website Login"}</h3></div>
              <button type="button" class="icon" aria-label="Close login form" onClick={() => setCredFormOpen(false)}>{X}</button>
            </div>
            <Banners err={credErr} />
            <div class="cn-setup-fields">
              {credFields.map((f) => (
                <FormField key={f.id} id={f.id} label={f.label}>
                  <input id={f.id} type={f.secret ? "password" : "text"} class="field" placeholder={f.placeholder}
                    value={(cred[f.key] as string) || ""}
                    onInput={(e) => setCred((c) => ({ ...c, [f.key]: (e.target as HTMLInputElement).value }))} />
                </FormField>
              ))}
              {agents.length > 0 && (
                <FormField id="cn-cr-agent" label="Bot / Agent">
                  <select id="cn-cr-agent" class="r-sel" value={cred.agentId}
                    onChange={(e) => setCred((c) => ({ ...c, agentId: (e.target as HTMLSelectElement).value }))}>
                    <BotSelectOptions specialists={specialistChoices} director={directorAgent} emptyLabel="All bots (shared)" emptyLast />
                  </select>
                </FormField>
              )}
            </div>
            <FormField id="cn-cr-notes" label="Notes (optional)">
              <input id="cn-cr-notes" class="field" placeholder="Which account this is for" value={cred.notes}
                onInput={(e) => setCred((c) => ({ ...c, notes: (e.target as HTMLInputElement).value }))} />
            </FormField>
            <div class="cn-setup-foot">
              <button type="button" class="pill sm quiet" onClick={() => setCredFormOpen(false)}>Cancel</button>
              <button type="submit" class="pill sm main" disabled={credSaving || !capable}>{credSaving ? "Saving…" : "Save login"}</button>
            </div>
          </form>
        )}

        {visibleCredentials.length > 0 && (
          <div class="cn-connected">
            {visibleCredentials.map((c) => {
              const busy = isBusy("cr:" + c.id, "cr-del:" + c.id);
              const ownerAg = singleOwnerOf(c.agent_ids);
              return (
                <ConnectedRow
                  key={c.id}
                  dot="ok"
                  icon={APP_ICONS.browser}
                  title={`${c.label} · ${c.domain}`}
                  subtitle={`${ownerAg?.name || "Shared"} · ${c.username}${c.has_totp ? " · 2FA TOTP" : ""}${c.notes ? " · " + c.notes : ""}`}
                  acts={
                    <>
                      {agents.length > 0 && (
                        <select class="r-sel cn-agent-sel" aria-label={`Assigned bot for ${c.label}`}
                          value={ownerAg?.id || ""} disabled={busy}
                          onChange={(e) => reassignTarget("cr:" + c.id, "update_cred", c.id, (e.target as HTMLSelectElement).value, `${c.label} login`, setSiteCredentials, "Could not reassign login.")}>
                          <BotSelectOptions specialists={specialistChoices} director={directorAgent} emptyLabel="Shared" />
                        </select>
                      )}
                      <button type="button" class="pill sm quiet" disabled={busy} onClick={() => openCredForm(c)}>Edit</button>
                      <button type="button" class="pill sm ag-danger-btn" disabled={busy}
                        onClick={() => deleteTarget("cr-del:" + c.id, "delete_cred", c.id, setSiteCredentials, "Could not remove saved login.")}>Remove</button>
                    </>
                  }
                />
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
                  <button type="button" class={"pill sm " + (connected ? "quiet" : "main")}
                    disabled={busy || (!capable && app.kind !== "local")} onClick={() => openAppSetup(app)}>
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
                {([["stdio", "Command (stdio)"], ["http", "Remote URL (http)"]] as [McpTransport, string][]).map(([tr, lbl]) => (
                  <button key={tr} type="button" class={"ag-chip" + (customMcp.transport === tr ? " on" : "")}
                    onClick={() => setCustomMcp((c) => ({ ...c, transport: tr }))}>{lbl}</button>
                ))}
              </div>
            </div>
            {customErr && <div class="ag-err-banner">{customErr}</div>}
            <div class="tq-form-grid">
              <FormField id="cn-cmcp-name" label="Name (lowercase)">
                <input id="cn-cmcp-name" class="field" placeholder="my-tool" value={customMcp.name}
                  onInput={(e) => setCustomMcp((c) => ({ ...c, name: (e.target as HTMLInputElement).value }))} />
              </FormField>
              {customMcp.transport === "stdio" ? (
                <>
                  <FormField id="cn-cmcp-cmd" label="Command">
                    <input id="cn-cmcp-cmd" class="field ag-mono-in" placeholder="npx" value={customMcp.cmd}
                      onInput={(e) => setCustomMcp((c) => ({ ...c, cmd: (e.target as HTMLInputElement).value }))} />
                  </FormField>
                  <FormField id="cn-cmcp-args" label="Arguments">
                    <input id="cn-cmcp-args" class="field ag-mono-in" placeholder="-y @scope/mcp-server" value={customMcp.args}
                      onInput={(e) => setCustomMcp((c) => ({ ...c, args: (e.target as HTMLInputElement).value }))} />
                  </FormField>
                </>
              ) : (
                <FormField id="cn-cmcp-url" label="HTTP / SSE URL">
                  <input id="cn-cmcp-url" class="field ag-mono-in" placeholder="https://..." value={customMcp.url}
                    onInput={(e) => setCustomMcp((c) => ({ ...c, url: (e.target as HTMLInputElement).value }))} />
                </FormField>
              )}
            </div>
            {customMcp.transport === "stdio" && (
              <FormField id="cn-cmcp-env" label="Environment variables (KEY=VALUE per line)">
                <textarea id="cn-cmcp-env" class="field hk-kv-area ag-mono-in" rows={2} placeholder="API_KEY=..." value={customMcp.env}
                  onInput={(e) => setCustomMcp((c) => ({ ...c, env: (e.target as HTMLTextAreaElement).value }))} />
              </FormField>
            )}
            <div class="cn-setup-foot">
              <button type="submit" class="pill sm main" disabled={customSaving || !capable}>{customSaving ? "Adding…" : "Add MCP server"}</button>
            </div>
          </form>

          <form class="sg hk-form-card" onSubmit={submitWebhook}>
            <div class="tq-form-head"><h3>Inbound webhooks ({inbound.length})</h3></div>
            {whErr && <div class="ag-err-banner">{whErr}</div>}
            <div class="tq-form-grid">
              <FormField id="cn-wh-name" label="Name">
                <input id="cn-wh-name" class="field" placeholder="GitHub CI Failure" value={whForm.name}
                  onInput={(e) => setWhForm((w) => ({ ...w, name: (e.target as HTMLInputElement).value }))} />
              </FormField>
              <FormField id="cn-wh-agent" label="Agent">
                <select id="cn-wh-agent" class="r-sel" value={whForm.agentId}
                  onChange={(e) => setWhForm((w) => ({ ...w, agentId: (e.target as HTMLSelectElement).value }))}>
                  <option value="">Any agent</option>
                  {agents.map((a) => <option key={a.id} value={a.id}>{a.name}</option>)}
                </select>
              </FormField>
              <FormField id="cn-wh-prio" label="Priority">
                <select id="cn-wh-prio" class="r-sel" value={whForm.priority}
                  onChange={(e) => setWhForm((w) => ({ ...w, priority: (e.target as HTMLSelectElement).value as TaskPriority }))}>
                  {(["urgent", "high", "normal", "low"] as TaskPriority[]).map((p) => <option key={p} value={p}>{priorityLabel(p)}</option>)}
                </select>
              </FormField>
              {machineProjects.length > 0 && (
                <FormField id="cn-wh-proj" label="Project">
                  <select id="cn-wh-proj" class="r-sel" value={whForm.project}
                    onChange={(e) => setWhForm((w) => ({ ...w, project: (e.target as HTMLSelectElement).value }))}>
                    <option value="">Default</option>
                    {machineProjects.map((p) => <option key={p.path} value={p.path}>{p.name}</option>)}
                  </select>
                </FormField>
              )}
            </div>
            <FormField id="cn-wh-tpl" label="Prompt template">
              <textarea id="cn-wh-tpl" class="field hk-kv-area ag-mono-in" rows={2} value={whForm.prompt}
                onInput={(e) => setWhForm((w) => ({ ...w, prompt: (e.target as HTMLTextAreaElement).value }))} />
            </FormField>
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
                  <ConnectedRow
                    key={wh.id}
                    dot={wh.enabled ? "ok" : "paused"}
                    title={`${wh.name} · ${priorityLabel(wh.priority || "normal")}`}
                    subtitle={`${ep} · ${wh.hits ?? wh.hit_count ?? 0} hits`}
                    acts={
                      <>
                        <button type="button" class="pill sm quiet" onClick={() => void copyText(ep)}>Copy path</button>
                        <Switch label={`Enable ${wh.name}`} on={!!wh.enabled}
                          onChange={(on) => void postHook({ action: "toggle_inbound", id: wh.id, enabled: on }).then(() => void load())} />
                        <button type="button" class="pill sm ag-danger-btn"
                          onClick={() => void postHook({ action: "delete_inbound", id: wh.id }).then(() => void load())}>Remove</button>
                      </>
                    }
                  />
                );
              })}
            </div>
          )}
        </div>
      </details>
    </div>
  );
}
