/* App Connections (#rt-tab-connections): simple 1-click app buttons for Discord, Telegram, Slack,
   Gmail, Google Calendar, Figma, Blender, Roblox Studio, GitHub, Browser, etc., plus collapsible
   Advanced (Custom MCP & Inbound Webhooks). Routes through `at(machine, "/api/hooks")`. */
import { useCallback, useEffect, useMemo, useState } from "preact/hooks";
import { api } from "../api";
import { openPage } from "../chat/appTools";
import { at, bare } from "../remote/route";
import { useStore } from "../store";
import { Segmented } from "../ui/Segmented";
import { Switch } from "../ui/Switch";
import { Lens, X } from "../ui/icons";
import { ago, quiet, valOf } from "../util";
import { openSetup } from "../windows";
import "./agents.css";
import {
  APP_ICONS, APPS, CATS, ConnectedRow, DEFAULT_EVENTS, EMPTY_CRED, FieldList,
  uniqueMcpName,
  type AppCat, type AppSpec, type CredDraft, type HooksReply, type InboundWebhook,
  type McpIntegration, type OutboundChannel, type RoutineName, type SiteCredential,
} from "./integrationsCatalog";
import { IntegrationsAdvanced } from "./IntegrationsAdvanced";
import { Banners, FormField, usePending } from "./shared";
import { Vaults } from "./Vaults";

/* A connection made for one server agent, before those were retired, stays its own. */
const owned = (ids?: string[] | null, id?: string | null) => !!id || ids?.length === 1;

export function IntegrationsTab({ machine }: { machine: string }) {
  const status = useStore("status");
  const machines = useStore("machines");
  const projects = useStore("projects");
  const machineProjects = useMemo(() => projects.filter((p) => (machine ? p.machine === machine : !p.machine)).map((p) => ({ path: bare(p.path), name: p.name })), [projects, machine]);
  const { pending, run: runPending, isBusy } = usePending();

  const [capable, setCapable] = useState(true);
  const [loading, setLoading] = useState(true);
  const [err, setErr] = useState("");
  const [notice, setNotice] = useState("");
  const [mcpServers, setMcpServers] = useState<McpIntegration[]>([]);
  const [outbound, setOutbound] = useState<OutboundChannel[]>([]);
  const [inbound, setInbound] = useState<InboundWebhook[]>([]);
  const [routines, setRoutines] = useState<RoutineName[]>([]);
  const [siteCredentials, setSiteCredentials] = useState<SiteCredential[]>([]);

  const [cat, setCat] = useState<AppCat>("all");
  const [query, setQuery] = useState("");
  const [testFb, setTestFb] = useState<Record<string, { ok: boolean; msg: string }>>({});

  /* Website Logins vault state */
  const [credFormOpen, setCredFormOpen] = useState(false);
  const [cred, setCred] = useState<CredDraft>(EMPTY_CRED);
  const [credErr, setCredErr] = useState("");
  const [credSaving, setCredSaving] = useState(false);

  /* Guided connect card state */
  const [setupApp, setSetupApp] = useState<AppSpec | null>(null);
  const [fieldVals, setFieldVals] = useState<Record<string, string>>({});
  const [tgInbound, setTgInbound] = useState(true);
  const [setupErr, setSetupErr] = useState("");
  const [saving, setSaving] = useState(false);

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

  /* `quiet`: by itself, while the user may be reading or typing here. */
  const load = useCallback(async (quiet?: boolean) => {
    if (!quiet) { setLoading(true); setErr(""); }
    try {
      const r = (await api(at(machine, "/api/hooks"))) as HooksReply | null;
      if (!r || r.ok === false) { if (!quiet) setErr((r && r.error) || "Could not load connections."); return; }
      setCapable(r.capable !== false);
      setMcpServers(Array.isArray(r.mcp_servers) ? r.mcp_servers : []);
      setOutbound(Array.isArray(r.outbound) ? r.outbound : []);
      setInbound(Array.isArray(r.inbound) ? r.inbound : []);
      setRoutines(Array.isArray(r.routines) ? r.routines : []);
      setSiteCredentials(Array.isArray(r.site_credentials) ? r.site_credentials : []);
    } catch {
      if (!quiet) setErr("Could not reach server.");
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

  /* A delivery came, or a run began: what this computer's server says of it is shown at once, a burst of them once. */
  useEffect(() => {
    let soon = 0;
    const changed = () => { clearTimeout(soon); soon = window.setTimeout(() => void load(true), 400); };
    window.addEventListener("server_hooks", changed);
    return () => { clearTimeout(soon); window.removeEventListener("server_hooks", changed); };
  }, [load]);

  const postHook = async (payload: Record<string, unknown>): Promise<any> =>
    (await quiet(at(machine, "/api/hooks"), payload)) || { ok: false, error: "Could not reach server." };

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

  const isAppConnected = (app: AppSpec): boolean => {
    if (app.kind === "local") return !!(status.studio || status.plugin?.connected);
    if (app.kind === "channel") return outbound.some((c) => c.kind === app.channelKind);
    const target = app.mcp?.name || app.id;
    return mcpServers.some((m) => m.name.toLowerCase() === target || m.name.toLowerCase().startsWith(target + "-"));
  };

  const connectImmediateMcp = async (app: AppSpec, vals: Record<string, string>) => {
    if (!app.mcp) return { ok: false, error: "Missing app config." };
    const payload: Record<string, unknown> = {
      action: "create_mcp",
      name: uniqueMcpName(app.mcp.name, mcpServers),
      description: app.tagline,
      transport: app.mcp.transport,
      agent_ids: [],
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

  const openAppSetup = (app: AppSpec) => {
    setErr("");
    setNotice("");
    if (app.kind === "local") { openSetup("tools"); return; }
    if ((!app.fields || app.fields.length === 0) && app.kind === "mcp") {
      void withBusy("app:" + app.id, async () => {
        const r = await connectImmediateMcp(app, {});
        if (!r.ok) { setErr(r.error || `Could not connect ${app.name}.`); return; }
        setNotice(`Connected ${app.name}.`);
        await load();
      });
      return;
    }
    const init: Record<string, string> = {};
    for (const f of app.fields || []) init[f.key] = f.defaultVal || "";
    setFieldVals(init);
    setTgInbound(true);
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
      const r = setupApp.kind === "channel"
        ? await postHook({
            action: "create_outbound",
            name: setupApp.name,
            kind: setupApp.channelKind,
            events: DEFAULT_EVENTS,
            agent_ids: [],
            ...(setupApp.channelKind === "telegram"
              ? {
                  telegram_bot_token: (fieldVals.token || "").trim(),
                  telegram_chat_id: (fieldVals.chatId || "").trim(),
                  telegram_inbound: tgInbound,
                  telegram_agent_id: null,
                }
              : { url: (fieldVals.url || "").trim() }),
          })
        : await connectImmediateMcp(setupApp, fieldVals);
      if (!r || r.ok === false) { setSetupErr((r && r.error) || `Could not connect ${setupApp.name}.`); return; }
      const name = setupApp.name;
      setSetupApp(null);
      setNotice(`Connected ${name}.`);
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
        : EMPTY_CRED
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
      setCred(EMPTY_CRED);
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

  const connectedCount = outbound.length + mcpServers.length;

  /* Test, on or off, and remove: what every connection's row can do. */
  const rowActs = (x: { id: string; name: string; enabled?: boolean }, key: string, kind: string, busy: boolean, show: (fn: (cur: any[]) => any[]) => void, say: { testing: string; ok: string; bad: string; kept: string }) => <>
    <button type="button" class="pill sm quiet" disabled={busy} onClick={() => testTarget(key + "-test:" + x.id, "test_" + kind, x.id, say.ok, say.bad)}>
      {pending[key + "-test:" + x.id] ? say.testing : "Test"}
    </button>
    <Switch label={`Enable ${x.name}`} on={!!x.enabled} disabled={busy} onChange={(on) => toggleTarget(key + ":" + x.id, "toggle_" + kind, x.id, on, show, say.kept)} />
    <button type="button" class="pill sm ag-danger-btn" disabled={busy} onClick={() => deleteTarget(key + "-del:" + x.id, "delete_" + kind, x.id, show, "Could not remove.")}>Remove</button>
  </>;

  const credFields: Array<{ id: string; key: keyof CredDraft; label: string; placeholder: string; secret?: boolean }> = [
    { id: "cn-cr-label", key: "label", label: "Site name", placeholder: "Instagram" },
    { id: "cn-cr-dom", key: "domain", label: "Domain", placeholder: "instagram.com" },
    { id: "cn-cr-url", key: "loginUrl", label: "Login URL (optional)", placeholder: "https://www.instagram.com/accounts/login/" },
    { id: "cn-cr-user", key: "user", label: "Username or email", placeholder: "you@example.com" },
    { id: "cn-cr-pass", key: "pass", label: cred.editId ? "New password (leave blank to keep)" : "Password", placeholder: cred.editId ? "•••••••• (unchanged)" : "••••••••", secret: true },
    { id: "cn-cr-totp", key: "totp", label: "2FA / TOTP Secret (optional)", placeholder: cred.editId ? "Base32 secret (blank to keep)" : "Base32 authenticator secret", secret: true },
  ];

  return (
    <div class="cn-wrap">
      <Banners err={err} ok={notice} />
      {!capable && <div class="ag-err-banner">Select a paired server to manage always-on connections.</div>}

      <div class="cn-top">
        <div class="mp-search-box">
          <span class="mp-search-ico">{Lens}</span>
          <input type="search" class="field mp-search-in" placeholder="Search apps (Discord, Telegram, Gmail, Figma, Blender…)" aria-label="Search app connections" value={query} onInput={(e) => setQuery(valOf(e))} />
          {query && <button type="button" class="mp-search-clear" aria-label="Clear search" onClick={() => setQuery("")}>{X}</button>}
        </div>
        <Segmented cls="cn-cats" label="Connection categories" value={cat} onPick={setCat}
          options={CATS.map((c) => ({ value: c.id, label: c.label }))} />
      </div>

      {setupApp && (
        <form class="sg cn-setup" onSubmit={submitSetup}>
          <div class="cn-setup-head">
            <div class="cn-setup-title">
              <span class="cn-app-ico">{APP_ICONS[setupApp.id]}</span>
              <div><h3>Connect {setupApp.name}</h3><p>{setupApp.tagline}</p></div>
            </div>
            <button type="button" class="icon" aria-label="Cancel setup" onClick={() => setSetupApp(null)}>{X}</button>
          </div>
          <Banners err={setupErr} />
          <div class="cn-setup-fields">
            <FieldList prefix="cn-f-" fields={setupApp.fields || []} vals={fieldVals} onChange={(k, v) => setFieldVals((cur) => ({ ...cur, [k]: v }))} />
          </div>
          {setupApp.channelKind === "telegram" && (
            <label class="cn-tg-row">
              <Switch on={tgInbound} label="Let me chat with Fridae from Telegram" onChange={setTgInbound} />
              <span>Let me chat with Fridae directly from Telegram</span>
            </label>
          )}
          {setupApp.whereHint && <p class="cn-hint">{setupApp.whereHint}</p>}
          <div class="cn-setup-foot">
            <button type="button" class="pill sm quiet" onClick={() => setSetupApp(null)}>Cancel</button>
            <button type="submit" class="pill sm main" disabled={saving || !capable}>{saving ? "Connecting…" : `Connect ${setupApp.name}`}</button>
          </div>
        </form>
      )}

      {connectedCount > 0 && (
        <section class="cn-sec" aria-label="Connected apps">
          <h3 class="cn-sec-title">Connected ({connectedCount})</h3>
          <div class="cn-connected">
            {outbound.map((ch) => {
              const busy = isBusy("ch:" + ch.id, "ch-del:" + ch.id, "ch-test:" + ch.id);
              const mine = owned(ch.agent_ids, ch.kind === "telegram" ? ch.telegram_agent_id : null);
              return (
                <ConnectedRow key={ch.id} dot={ch.enabled ? "ok" : "paused"} icon={APP_ICONS[ch.kind] || APP_ICONS.ntfy} title={ch.name}
                  subtitle={ch.kind === "telegram"
                    ? `${mine ? "Restricted" : "Server default"} · Chat ${ch.telegram_chat_id || ""}${ch.telegram_inbound ? " · 2-way active" : ""}`
                    : `${mine ? "Restricted" : "Shared"} · ${ch.last_error || (ch.last_sent_at ? `Last sent ${ago(ch.last_sent_at)}` : "Alert channel · Ready")}`}
                  feedback={testFb[ch.id]}
                  acts={rowActs(ch, "ch", "outbound", busy, setOutbound, { testing: "Sending…", ok: "Test sent.", bad: "Test failed.", kept: "Could not update channel." })}
                />
              );
            })}

            {mcpServers.map((srv) => {
              const busy = isBusy("mcp:" + srv.id, "mcp-del:" + srv.id, "mcp-test:" + srv.id);
              const appMatch = APPS.find((a) => srv.name.toLowerCase() === a.id || srv.name.toLowerCase().startsWith(a.id + "-"));
              const isBrowser = appMatch?.id === "browser" || srv.name.toLowerCase() === "browser";
              const mine = owned(srv.agent_ids);
              const ownerText = mine ? "Restricted" : srv.agent_ids && srv.agent_ids.length > 1 ? `${srv.agent_ids.length} bots` : "Shared";
              return (
                <ConnectedRow key={srv.id} dot={srv.enabled ? "ok" : "paused"} icon={APP_ICONS[appMatch?.id || ""] || APP_ICONS.github}
                  title={(appMatch?.name || srv.name) + (mine ? " · Restricted" : "")}
                  subtitle={`${ownerText} · ${srv.description || (srv.transport === "http" ? srv.url : `${srv.command} ${(srv.args || []).join(" ")}`)}`}
                  feedback={testFb[srv.id]}
                  acts={<>
                    {isBrowser && capable && <button type="button" class="pill sm quiet" onClick={() => openPage(liveChromeUrl)}>Live Chrome</button>}
                    {rowActs(srv, "mcp", "mcp", busy, setMcpServers, { testing: "Testing…", ok: "Connected.", bad: "Check failed.", kept: "Could not update." })}
                  </>}
                />
              );
            })}
          </div>
        </section>
      )}

      <section class="cn-sec" aria-label="Website Logins">
        <div class="cn-sec-head">
          <h3 class="cn-sec-title">Website Logins ({siteCredentials.length})</h3>
          <div class="cn-sec-acts">
            {capable && <button type="button" class="pill sm quiet" onClick={() => openPage(liveChromeUrl)}>Open Live Chrome</button>}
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
              <FieldList prefix="cn-cr-" fields={credFields} vals={cred as unknown as Record<string, string>}
                onChange={(k, v) => setCred((c) => ({ ...c, [k]: v }))} />
            </div>
            <FormField id="cn-cr-notes" label="Notes (optional)">
              <input id="cn-cr-notes" class="field" placeholder="Which account this is for" value={cred.notes} onInput={(e) => setCred((c) => ({ ...c, notes: valOf(e) }))} />
            </FormField>
            <div class="cn-setup-foot">
              <button type="button" class="pill sm quiet" onClick={() => setCredFormOpen(false)}>Cancel</button>
              <button type="submit" class="pill sm main" disabled={credSaving || !capable}>{credSaving ? "Saving…" : "Save login"}</button>
            </div>
          </form>
        )}

        <Vaults machine={machine} />
        {siteCredentials.length > 0 && (
          <div class="cn-connected">
            {siteCredentials.map((c) => {
              const busy = isBusy("cr:" + c.id, "cr-del:" + c.id);
              return (
                <ConnectedRow key={c.id} dot="ok" icon={APP_ICONS.browser} title={`${c.label} · ${c.domain}`}
                  subtitle={`${owned(c.agent_ids) ? "Restricted" : "Shared"} · ${c.username}${c.has_totp ? " · 2FA TOTP" : ""}${c.notes ? " · " + c.notes : ""}`}
                  acts={<>
                    <button type="button" class="pill sm quiet" disabled={busy} onClick={() => openCredForm(c)}>Edit</button>
                    <button type="button" class="pill sm ag-danger-btn" disabled={busy}
                      onClick={() => deleteTarget("cr-del:" + c.id, "delete_cred", c.id, setSiteCredentials, "Could not remove saved login.")}>
                      Remove
                    </button>
                  </>}
                />
              );
            })}
          </div>
        )}
      </section>

      <section class="cn-sec" aria-label="Popular apps">
        <h3 class="cn-sec-title">{connectedCount > 0 ? "Add another app" : "Apps & services"}</h3>
        {loading && !mcpServers.length && !outbound.length ? <p class="ag-hint">Loading apps…</p> : (
          <div class="cn-grid">
            {visibleApps.map((app) => {
              const connected = isAppConnected(app), busy = !!pending["app:" + app.id];
              return (
                <div key={app.id} class={"cn-app" + (connected ? " is-on" : "")}>
                  <span class="cn-app-ico">{APP_ICONS[app.id]}</span>
                  <div class="cn-app-copy"><div class="cn-app-name"><b>{app.name}</b>{connected && <span class="cn-app-badge">Connected</span>}</div><small>{app.tagline}</small></div>
                  <button type="button" class={"pill sm " + (connected ? "quiet" : "main")}
                    disabled={busy || (!capable && app.kind !== "local")}
                    onClick={() => openAppSetup(app)}>
                    {busy ? "Adding…" : app.kind === "local" ? "Settings" : connected ? "Add" : "Connect"}
                  </button>
                </div>
              );
            })}
          </div>
        )}
      </section>

      <IntegrationsAdvanced
        capable={capable}
        machineProjects={machineProjects}
        inbound={inbound}
        routines={routines}
        postHook={postHook}
        onNotice={setNotice}
        onReload={() => load()}
      />
    </div>
  );
}
