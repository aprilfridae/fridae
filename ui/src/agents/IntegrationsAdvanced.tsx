/* Collapsible Advanced section for IntegrationsTab: Custom MCP servers & Inbound Webhooks. */
import { useState } from "preact/hooks";
import { Segmented } from "../ui/Segmented";
import { Switch } from "../ui/Switch";
import { priorityLabel, type ServerAgent, type TaskPriority } from "./agents";
import { ConnectedRow, valOf, type InboundWebhook, type McpTransport } from "./integrationsCatalog";
import { AG_ICONS as I, copyText, FormField } from "./shared";

export type IntegrationsAdvancedProps = {
  capable: boolean;
  agents: ServerAgent[];
  machineProjects: Array<{ name: string; path: string }>;
  inbound: InboundWebhook[];
  postHook: (payload: Record<string, unknown>) => Promise<any>;
  onNotice: (msg: string) => void;
  onReload: () => Promise<void>;
};

export function IntegrationsAdvanced({
  capable,
  agents,
  machineProjects,
  inbound,
  postHook,
  onNotice,
  onReload,
}: IntegrationsAdvancedProps) {
  const [advOpen, setAdvOpen] = useState(false);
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
      onNotice("Added custom MCP server.");
      await onReload();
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
      onNotice("Created inbound webhook.");
      await onReload();
    } finally {
      setWhSaving(false);
    }
  };

  return (
    <div class={"st-adv cn-adv" + (advOpen ? " open" : "")}>
      <button type="button" class="st-adv-head" aria-expanded={advOpen ? "true" : "false"} onClick={() => setAdvOpen((v) => !v)}>
        <span>Advanced (Custom MCP &amp; Inbound Webhooks)</span>
        <span class="st-adv-toggle">{advOpen ? "Hide" : "Show"}</span>
      </button>
      <div class={"wg-grow st-adv-grow" + (advOpen ? " open" : "")} {...({ inert: !advOpen } as any)}>
        <div class="wg-grow-in">
      <div class="st-adv-body">
        <form class="sg hk-form-card" onSubmit={submitCustomMcp}>
          <div class="tq-form-head">
            <h3>Custom MCP server</h3>
            <Segmented
              label="MCP transport"
              value={customMcp.transport}
              onPick={(tr) => setCustomMcp((c) => ({ ...c, transport: tr }))}
              options={[
                { value: "stdio" as McpTransport, label: "Command (stdio)" },
                { value: "http" as McpTransport, label: "Remote URL (http)" },
              ]}
            />
          </div>
          {customErr && <div class="ag-err-banner">{customErr}</div>}
          <div class="tq-form-grid">
            <FormField id="cn-cmcp-name" label="Name (lowercase)">
              <input id="cn-cmcp-name" class="field" placeholder="my-tool" value={customMcp.name}
                onInput={(e) => setCustomMcp((c) => ({ ...c, name: valOf(e) }))} />
            </FormField>
            {customMcp.transport === "stdio" ? <>
              <FormField id="cn-cmcp-cmd" label="Command">
                <input id="cn-cmcp-cmd" class="field ag-mono-in" placeholder="npx" value={customMcp.cmd}
                  onInput={(e) => setCustomMcp((c) => ({ ...c, cmd: valOf(e) }))} />
              </FormField>
              <FormField id="cn-cmcp-args" label="Arguments">
                <input id="cn-cmcp-args" class="field ag-mono-in" placeholder="-y @scope/mcp-server" value={customMcp.args}
                  onInput={(e) => setCustomMcp((c) => ({ ...c, args: valOf(e) }))} />
              </FormField>
            </> : (
              <FormField id="cn-cmcp-url" label="HTTP / SSE URL">
                <input id="cn-cmcp-url" class="field ag-mono-in" placeholder="https://..." value={customMcp.url}
                  onInput={(e) => setCustomMcp((c) => ({ ...c, url: valOf(e) }))} />
              </FormField>
            )}
          </div>
          {customMcp.transport === "stdio" && (
            <FormField id="cn-cmcp-env" label="Environment variables (KEY=VALUE per line)">
              <textarea id="cn-cmcp-env" class="field hk-kv-area ag-mono-in" rows={2} placeholder="API_KEY=..."
                value={customMcp.env} onInput={(e) => setCustomMcp((c) => ({ ...c, env: valOf(e) }))} />
            </FormField>
          )}
          <div class="cn-setup-foot"><button type="submit" class="pill sm main" disabled={customSaving || !capable}>{customSaving ? "Adding…" : "Add MCP server"}</button></div>
        </form>

        <form class="sg hk-form-card" onSubmit={submitWebhook}>
          <div class="tq-form-head"><h3>Inbound webhooks ({inbound.length})</h3></div>
          {whErr && <div class="ag-err-banner">{whErr}</div>}
          <div class="tq-form-grid">
            <FormField id="cn-wh-name" label="Name">
              <input id="cn-wh-name" class="field" placeholder="GitHub CI Failure" value={whForm.name}
                onInput={(e) => setWhForm((w) => ({ ...w, name: valOf(e) }))} />
            </FormField>
            {agents.length > 0 && <FormField id="cn-wh-agent" label="Agent">
              <select id="cn-wh-agent" class="r-sel" value={whForm.agentId} onChange={(e) => setWhForm((w) => ({ ...w, agentId: valOf(e) }))}>
                <option value="">Any agent</option>
                {agents.map((a) => <option key={a.id} value={a.id}>{a.name}</option>)}
              </select>
            </FormField>}
            <FormField id="cn-wh-prio" label="Priority">
              <Segmented id="cn-wh-prio" label="Priority" value={whForm.priority}
                onPick={(p) => setWhForm((w) => ({ ...w, priority: p }))}
                options={(["urgent", "high", "normal", "low"] as TaskPriority[]).map((p) => ({ value: p, label: priorityLabel(p) }))} />
            </FormField>
            {machineProjects.length > 0 && (
              <FormField id="cn-wh-proj" label="Project">
                <select id="cn-wh-proj" class="r-sel" value={whForm.project} onChange={(e) => setWhForm((w) => ({ ...w, project: valOf(e) }))}>
                  <option value="">Default</option>
                  {machineProjects.map((p) => <option key={p.path} value={p.path}>{p.name}</option>)}
                </select>
              </FormField>
            )}
          </div>
          <FormField id="cn-wh-tpl" label="Prompt template">
            <textarea id="cn-wh-tpl" class="field hk-kv-area ag-mono-in" rows={2} value={whForm.prompt} onInput={(e) => setWhForm((w) => ({ ...w, prompt: valOf(e) }))} />
          </FormField>
          <div class="cn-setup-foot"><button type="submit" class="pill sm main" disabled={whSaving || !capable}>{whSaving ? "Creating…" : "Create webhook"}</button></div>
        </form>

        {oneTimeSecret && (
          <div class="ag-ok-banner" style="display:flex;align-items:center;gap:8px;flex-wrap:wrap;">
            <span>Secret for <b>{oneTimeSecret.name}</b> (shown once): <code>{oneTimeSecret.secret}</code></span>
            <button type="button" class="pill sm quiet"
              onClick={() => void copyText(oneTimeSecret.secret).then((ok) => ok && setCopiedKey("sec"))}>
              {copiedKey === "sec" ? I.check : I.copy}<span>{copiedKey === "sec" ? "Copied" : "Copy"}</span>
            </button>
          </div>
        )}

        {inbound.length > 0 && (
          <div class="cn-connected">
            {inbound.map((wh) => {
              const ep = wh.endpoint_path || wh.endpoint || `/api/hooks/in/${wh.id}`;
              return (
                <ConnectedRow key={wh.id} dot={wh.enabled ? "ok" : "paused"}
                  title={`${wh.name} · ${priorityLabel(wh.priority || "normal")}`}
                  subtitle={`${ep} · ${wh.hits ?? wh.hit_count ?? 0} hits`}
                  acts={<>
                    <button type="button" class="pill sm quiet" onClick={() => void copyText(ep)}>Copy path</button>
                    <Switch label={`Enable ${wh.name}`} on={!!wh.enabled} onChange={(on) => void postHook({ action: "toggle_inbound", id: wh.id, enabled: on }).then(() => void onReload())} />
                    <button type="button" class="pill sm ag-danger-btn" onClick={() => void postHook({ action: "delete_inbound", id: wh.id }).then(() => void onReload())}>Remove</button>
                  </>}
                />
              );
            })}
          </div>
        )}
      </div>
        </div>
      </div>
    </div>
  );
}
