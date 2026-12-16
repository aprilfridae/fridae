/* Types, app catalog, icons, and shared form/row primitives for IntegrationsTab. */
import type { ComponentChildren, JSX } from "preact";
import type { ServerAgent, TaskPriority } from "./agents";
import { FormField, svgIcon } from "./shared";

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

export type HooksReply = {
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
  serverDefaultId?: string;
};

export type AppCat = "all" | "alerts" | "productivity" | "design" | "dev";

export type AppField = {
  key: string;
  label: string;
  placeholder: string;
  hint?: string;
  secret?: boolean;
  required?: boolean;
  defaultVal?: string;
};

export type McpConfig = {
  name: string;
  transport: McpTransport;
  command?: string;
  args?: string[];
  envMap?: Record<string, string>;
  urlField?: string;
  authHeaderField?: string;
  authPrefix?: string;
};

export type AppSpec = {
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

export type CredDraft = {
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

export const DEFAULT_EVENTS = ["done", "failed", "blocked", "circuit_open"];

const ico = (d: JSX.Element) => svgIcon(d, 16, 1.45);
const globeIcon = ico(<><circle cx="8" cy="8" r="5.5" /><path d="M2.8 8h10.4M8 2.5a8.5 8.5 0 0 1 0 11M8 2.5a8.5 8.5 0 0 0 0 11" /></>);

export const APP_ICONS: Record<string, JSX.Element> = {
  discord: ico(
    <>
      <path d="M3 5c1.5-1 3.2-1.3 5-1.3s3.5.3 5 1.3l.7 5.2c-1.4 1.1-3.4 1.6-5.7 1.6S3.7 11.3 2.3 10.2z" />
      <circle cx="6" cy="8" r=".8" fill="currentColor" />
      <circle cx="10" cy="8" r=".8" fill="currentColor" />
    </>
  ),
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

export const APPS: AppSpec[] = [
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
        { key: "creds", label: "OAuth JSON path (optional)", placeholder: "~/.gmail-mcp/credentials.json" },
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

export const CATS: { id: AppCat; label: string }[] = [
  { id: "all", label: "All" },
  { id: "alerts", label: "Chat & Alerts" },
  { id: "productivity", label: "Productivity" },
  { id: "design", label: "Design & 3D" },
  { id: "dev", label: "Dev & Tools" },
];

export const EMPTY_CRED = (agentId = ""): CredDraft => ({
  editId: null, label: "", domain: "", loginUrl: "", user: "", pass: "", totp: "", notes: "", agentId,
});

const slugify = (s: string) => s.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "");

export function uniqueMcpName(base: string, existing: McpIntegration[], ownerName?: string): string {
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

export const valOf = (e: Event) => (e.target as HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement).value;

export function BotSelectOptions(p: {
  specialists: ServerAgent[];
  currentId?: string;
  emptyLabel: string;
  emptyLast?: boolean;
}) {
  const emptyOpt = <option value="">{p.emptyLabel}</option>;
  return (
    <>
      {!p.emptyLast && emptyOpt}
      {p.specialists.map((a) => <option key={a.id} value={a.id}>{a.name}</option>)}
      {p.currentId && !p.specialists.some((a) => a.id === p.currentId) &&
        <option disabled value={p.currentId}>Restricted</option>}
      {p.emptyLast && emptyOpt}
    </>
  );
}

export function ConnectedRow(p: {
  dot: string; icon?: JSX.Element; title: ComponentChildren; subtitle: ComponentChildren;
  acts: ComponentChildren; feedback?: { ok: boolean; msg: string };
}) {
  return (
    <div class="cn-conn-item">
      <div class="cn-conn-row">
        <span class={"ag-dot " + p.dot} />
        {p.icon && <span class="cn-conn-ico">{p.icon}</span>}
        <div class="cn-conn-meta"><b>{p.title}</b><small>{p.subtitle}</small></div>
        <div class="cn-conn-acts">{p.acts}</div>
      </div>
      {p.feedback && <div class={"hk-test-fb " + (p.feedback.ok ? "is-ok" : "is-bad")}>{p.feedback.msg}</div>}
    </div>
  );
}

export function FieldList(p: {
  prefix: string;
  fields: Array<{ id?: string; key: string; label: string; placeholder: string; secret?: boolean }>;
  vals: Record<string, string>;
  onChange: (key: string, val: string) => void;
}) {
  return (
    <>
      {p.fields.map((f) => {
        const fid = f.id || p.prefix + f.key;
        return (
          <FormField key={f.key} id={fid} label={f.label}>
            {f.secret ? (
              <input id={fid} type="password" class="field" placeholder={f.placeholder}
                value={p.vals[f.key] || ""} onInput={(e) => p.onChange(f.key, valOf(e))} />
            ) : (
              <input id={fid} type="text" class="field" placeholder={f.placeholder}
                value={p.vals[f.key] || ""} onInput={(e) => p.onChange(f.key, valOf(e))} />
            )}
          </FormField>
        );
      })}
    </>
  );
}
