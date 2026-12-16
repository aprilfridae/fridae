/* App Connections (#rt-tab-connections): simple 1-click app buttons for Discord, Telegram, Slack,
   Gmail, Google Calendar, Figma, Blender, Roblox Studio, GitHub, Browser, etc., plus collapsible
   Advanced (Custom MCP & Inbound Webhooks). Routes through `at(machine, "/api/hooks")`. */
import { useCallback, useEffect, useMemo, useState } from "preact/hooks";
import { api } from "../api";
import { at } from "../remote/route";
import { useStore } from "../store";
import { Switch } from "../ui/Switch";
import { X } from "../ui/icons";
import { ago } from "../util";
import { closeRoutines, openSetup } from "../windows";
import "./agents.css";
import type { ServerAgent } from "./agents";
import {
  APP_ICONS, APPS, BotSelectOptions, CATS, ConnectedRow, DEFAULT_EVENTS, EMPTY_CRED, FieldList,
  uniqueMcpName, valOf,
  type AppCat, type AppSpec, type CredDraft, type HooksReply, type InboundWebhook, type IntegrationsTabProps,
  type McpIntegration, type OutboundChannel, type SiteCredential,
} from "./integrationsCatalog";
import { IntegrationsAdvanced } from "./IntegrationsAdvanced";
import { Banners, FormField, postApiJson, SearchBox, useMachineProjects, usePending } from "./shared";

export type {
  InboundWebhook, IntegrationsTabProps, McpIntegration, McpTransport, OutboundChannel, OutboundKind, SiteCredential,
} from "./integrationsCatalog";

export function IntegrationsTab({ machine, agents, selectedAgentId, serverDefaultId }: IntegrationsTabProps) {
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

  const preferredDefaultBotId = useMemo(() => {
    if (agentFilter && agents.some((a) => a.id === agentFilter)) return agentFilter;
    if (selectedAgentId && agents.some((a) => a.id === selectedAgentId)) return selectedAgentId;
    return agents[0]?.id || serverDefaultId || "";
  }, [agentFilter, selectedAgentId, agents, serverDefaultId]);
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
      const tgDef = agentFilter && agents.some((a) => a.id === agentFilter)
        ? agentFilter
        : (selectedAgentId && agents.some((a) => a.id === selectedAgentId) ? selectedAgentId : "");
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

  const singleOwnerOf = (agentIds?: string[] | null, explicitId?: string | null) => {
    const id = explicitId || (agentIds?.length === 1 ? agentIds[0] : "") || "";
    return id ? agents.find((a) => a.id === id) || { id, name: "Restricted" } : null;
  };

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
            {agents.map((a) => (
              <button key={a.id} type="button" role="tab" aria-selected={agentFilter === a.id ? "true" : "false"}
                class={"ag-chip" + (agentFilter === a.id ? " on" : "")} onClick={() => setAgentFilter(a.id)}>
                {a.name}
              </button>
            ))}
          </div>
        )}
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
          {agents.length > 0 && (
            <FormField id="cn-owner-agent" label={setupApp.channelKind === "telegram" ? "Agent for this bot" : "Bot / Agent"}>
              <select id="cn-owner-agent" class="r-sel" value={ownerAgentId} onChange={(e) => setOwnerAgentId(valOf(e))}>
                <BotSelectOptions specialists={agents}
                  emptyLabel={setupApp.channelKind === "telegram" ? "Server default" : "All bots (shared)"}
                  emptyLast={setupApp.channelKind !== "telegram"} />
              </select>
            </FormField>
          )}
          {setupApp.channelKind === "telegram" && (
            <label class="cn-tg-row">
              <Switch on={tgInbound} label={`Let me chat with ${resolvedOwner?.name || "Fridae"} from Telegram`} onChange={setTgInbound} />
              <span>Let me chat with {resolvedOwner?.name || "Fridae"} directly from Telegram</span>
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
            <button type="submit" class="pill sm main" disabled={saving || !capable}>{saving ? "Connecting…" : `Connect ${setupApp.name}`}</button>
          </div>
        </form>
      )}

      {connectedCount > 0 && (
        <section class="cn-sec" aria-label="Connected apps">
          <h3 class="cn-sec-title">Connected ({connectedCount})</h3>
          <div class="cn-connected">
            {visibleOutbound.map((ch) => {
              const busy = isBusy("ch:" + ch.id, "ch-del:" + ch.id, "ch-test:" + ch.id);
              const rawBound = ch.telegram_agent_id || (ch.agent_ids?.length === 1 ? ch.agent_ids[0] : "") || "";
              const boundVal = ch.kind === "telegram" && !agents.some((a) => a.id === rawBound) ? "" : rawBound;
              const boundAgent = singleOwnerOf(ch.agent_ids, ch.kind === "telegram" ? ch.telegram_agent_id : null);
              const baseAppName = APPS.find((a) => a.channelKind === ch.kind)?.name || ch.kind;
              return (
                <ConnectedRow key={ch.id} dot={ch.enabled ? "ok" : "paused"} icon={APP_ICONS[ch.kind] || APP_ICONS.ntfy} title={ch.name}
                  subtitle={ch.kind === "telegram"
                    ? `${boundAgent?.name || "Server default"} · Chat ${ch.telegram_chat_id || ""}${ch.telegram_inbound ? " · 2-way active" : ""}`
                    : `${boundAgent?.name || "Shared"} · ${ch.last_error || (ch.last_sent_at ? `Last sent ${ago(ch.last_sent_at)}` : "Alert channel · Ready")}`}
                  feedback={testFb[ch.id]}
                  acts={<>
                    {agents.length > 0 && (
                      <select class="r-sel cn-agent-sel cn-tg-agent-sel" aria-label={`Assigned bot for ${ch.name}`} value={boundVal} disabled={busy}
                        onChange={(e) => {
                          const nextId = valOf(e), nextAg = agents.find((a) => a.id === nextId) || null;
                          const nextName = (ch.name === baseAppName || ch.name.startsWith(baseAppName + " · ")) ? (nextAg ? `${baseAppName} · ${nextAg.name}` : baseAppName) : ch.name;
                          void withBusy("ch:" + ch.id, async () => {
                            const r = await postHook({
                              action: "update_outbound",
                              id: ch.id,
                              name: nextName,
                              agent_ids: nextId ? [nextId] : [],
                              ...(ch.kind === "telegram" ? { telegram_agent_id: nextId || null } : {}),
                            });
                            if (r.ok) {
                              setOutbound((cur) => cur.map((x) => (x.id === ch.id ? {
                                ...x, name: nextName,
                                ...(ch.kind === "telegram" ? { telegram_agent_id: nextId || null } : {}),
                                agent_ids: nextId ? [nextId] : [],
                              } : x)));
                              setNotice(`Assigned ${nextName} to ${nextAg?.name || (ch.kind === "telegram" ? "Server default" : "All bots")}.`);
                            } else setErr(r.error || "Could not reassign channel.");
                          });
                        }}>
                        <BotSelectOptions specialists={agents} currentId={boundVal} emptyLabel={ch.kind === "telegram" ? "Server default" : "Shared"} />
                      </select>
                    )}
                    <button type="button" class="pill sm quiet" disabled={busy}
                      onClick={() => testTarget("ch-test:" + ch.id, "test_outbound", ch.id, "Test sent.", "Test failed.")}>
                      {pending["ch-test:" + ch.id] ? "Sending…" : "Test"}
                    </button>
                    <Switch label={`Enable ${ch.name}`} on={!!ch.enabled} disabled={busy}
                      onChange={(on) => toggleTarget("ch:" + ch.id, "toggle_outbound", ch.id, on, setOutbound, "Could not update channel.")} />
                    <button type="button" class="pill sm ag-danger-btn" disabled={busy}
                      onClick={() => deleteTarget("ch-del:" + ch.id, "delete_outbound", ch.id, setOutbound, "Could not remove.")}>
                      Remove
                    </button>
                  </>}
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
                <ConnectedRow key={srv.id} dot={srv.enabled ? "ok" : "paused"} icon={APP_ICONS[appMatch?.id || ""] || APP_ICONS.github}
                  title={(appMatch?.name || srv.name) + (ownerAg ? ` · ${ownerAg.name}` : "")}
                  subtitle={`${ownerText} · ${srv.description || (srv.transport === "http" ? srv.url : `${srv.command} ${(srv.args || []).join(" ")}`)}`}
                  feedback={testFb[srv.id]}
                  acts={<>
                    {agents.length > 0 && (
                      <select class="r-sel cn-agent-sel" aria-label={`Assigned bot for ${srv.name}`} value={ownerAg?.id || ""} disabled={busy}
                        onChange={(e) => reassignTarget("mcp:" + srv.id, "update_mcp", srv.id, valOf(e), appMatch?.name || srv.name, setMcpServers, "Could not reassign integration.")}>
                        <BotSelectOptions specialists={agents} currentId={ownerAg?.id} emptyLabel="Shared" />
                      </select>
                    )}
                    {isBrowser && capable && <button type="button" class="pill sm quiet" onClick={() => openExternalUrl(liveChromeUrl)}>Live Chrome</button>}
                    <button type="button" class="pill sm quiet" disabled={busy}
                      onClick={() => testTarget("mcp-test:" + srv.id, "test_mcp", srv.id, "Connected.", "Check failed.")}>
                      {pending["mcp-test:" + srv.id] ? "Testing…" : "Test"}
                    </button>
                    <Switch label={`Enable ${srv.name}`} on={!!srv.enabled} disabled={busy}
                      onChange={(on) => toggleTarget("mcp:" + srv.id, "toggle_mcp", srv.id, on, setMcpServers, "Could not update.")} />
                    <button type="button" class="pill sm ag-danger-btn" disabled={busy}
                      onClick={() => deleteTarget("mcp-del:" + srv.id, "delete_mcp", srv.id, setMcpServers, "Could not remove.")}>
                      Remove
                    </button>
                  </>}
                />
              );
            })}
          </div>
        </section>
      )}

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
              <FieldList prefix="cn-cr-" fields={credFields} vals={cred as unknown as Record<string, string>}
                onChange={(k, v) => setCred((c) => ({ ...c, [k]: v }))} />
              {agents.length > 0 && (
                <FormField id="cn-cr-agent" label="Bot / Agent">
                  <select id="cn-cr-agent" class="r-sel" value={cred.agentId} onChange={(e) => setCred((c) => ({ ...c, agentId: valOf(e) }))}>
                    <BotSelectOptions specialists={agents} currentId={cred.agentId} emptyLabel="All bots (shared)" emptyLast />
                  </select>
                </FormField>
              )}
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

        {visibleCredentials.length > 0 && (
          <div class="cn-connected">
            {visibleCredentials.map((c) => {
              const busy = isBusy("cr:" + c.id, "cr-del:" + c.id);
              const ownerAg = singleOwnerOf(c.agent_ids);
              return (
                <ConnectedRow key={c.id} dot="ok" icon={APP_ICONS.browser} title={`${c.label} · ${c.domain}`}
                  subtitle={`${ownerAg?.name || "Shared"} · ${c.username}${c.has_totp ? " · 2FA TOTP" : ""}${c.notes ? " · " + c.notes : ""}`}
                  acts={<>
                    {agents.length > 0 && (
                      <select class="r-sel cn-agent-sel" aria-label={`Assigned bot for ${c.label}`} value={ownerAg?.id || ""} disabled={busy}
                        onChange={(e) => reassignTarget("cr:" + c.id, "update_cred", c.id, valOf(e), `${c.label} login`, setSiteCredentials, "Could not reassign login.")}>
                        <BotSelectOptions specialists={agents} currentId={ownerAg?.id} emptyLabel="Shared" />
                      </select>
                    )}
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
        agents={agents}
        machineProjects={machineProjects}
        inbound={inbound}
        postHook={postHook}
        onNotice={setNotice}
        onReload={load}
      />
    </div>
  );
}
