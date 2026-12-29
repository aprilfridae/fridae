/* Collapsible Advanced section for IntegrationsTab: Custom MCP servers & Inbound Webhooks. */
import { useState } from "preact/hooks";
import { Segmented } from "../ui/Segmented";
import { Switch } from "../ui/Switch";
import { stroke } from "../ui/icons";
import { ago, copyText, valOf } from "../util";
import { ConnectedRow, type InboundWebhook, type McpTransport, type RoutineName, type TaskPriority } from "./integrationsCatalog";
import { FormField, TextField } from "./shared";
import { AGE, came, forGithub, GITHUB, githubOf, inboundPayload, MERGE, NEW_WEBHOOK } from "./webhookForm";

const PRIORITIES: Record<TaskPriority, string> = { urgent: "Urgent", high: "High", normal: "Normal", low: "Low" };
const COPY = stroke(16, 16, 1.45, <><rect x="5.2" y="5.2" width="8" height="8" rx="1.4" /><path d="M10.5 5.2V3.3A1.3 1.3 0 0 0 9.2 2H3.3A1.3 1.3 0 0 0 2 3.3v5.9a1.3 1.3 0 0 0 1.3 1.3h1.9" /></>);
const COPIED = stroke(16, 16, 1.45, "M3 8.2 6.3 11.5 13 4.5");

/** One of a few, in the form's own look. */
const Pick = (p: { id: string; label: string; value: string; options: [string, string][]; onPick: (v: string) => void }) => (
  <FormField id={p.id} label={p.label}>
    <select id={p.id} class="r-sel" value={p.value} onChange={(e) => p.onPick(valOf(e))}>
      {p.options.map(([v, words]) => <option key={v} value={v}>{words}</option>)}
    </select>
  </FormField>
);

export function IntegrationsAdvanced({ capable, machineProjects, inbound, routines, postHook, onNotice, onReload }: {
  capable: boolean;
  machineProjects: { name: string; path: string }[];
  inbound: InboundWebhook[];
  routines: RoutineName[];
  postHook: (payload: Record<string, unknown>) => Promise<any>;
  onNotice: (msg: string) => void;
  onReload: () => Promise<void>;
}) {
  const [advOpen, setAdvOpen] = useState(false);
  const [customMcp, setCustomMcp] = useState({ name: "", transport: "stdio" as McpTransport, cmd: "npx", args: "", env: "", url: "" });
  const [customErr, setCustomErr] = useState("");
  const [customSaving, setCustomSaving] = useState(false);

  const [whForm, setWhForm] = useState(NEW_WEBHOOK);
  const [listOf, setListOf] = useState("");
  const [whErr, setWhErr] = useState("");
  const [whSaving, setWhSaving] = useState(false);
  const [oneTimeSecret, setOneTimeSecret] = useState<{ id: string; name: string; endpoint: string; secret: string; tick: string } | null>(null);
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
      const r = await postHook(inboundPayload(whForm));
      if (!r.ok) { setWhErr(r.error || "Could not create webhook."); return; }
      const sec = r.secret || r.hook?.secret || "";
      const id = r.id || r.hook?.id || "";
      const ep = r.endpoint_path || r.endpoint || (id ? `/api/hooks/in/${id}` : "");
      if (sec) setOneTimeSecret({ id, name: whForm.name.trim(), endpoint: ep, secret: sec, tick: whForm.routine ? GITHUB.find((g) => g.id === githubOf(whForm.filters))?.tick || "the events you want" : "" });
      setWhForm((w) => ({ ...w, name: "" }));
      onNotice("Created inbound webhook.");
      await onReload();
    } finally {
      setWhSaving(false);
    }
  };

  return (
    <div class={"st-adv cn-adv" + (advOpen ? " open" : "")}>
      <button type="button" class="st-adv-head" aria-expanded={advOpen} onClick={() => setAdvOpen((v) => !v)}>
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
          <div class="cn-setup-fields">
            <TextField id="cn-cmcp-name" label="Name (lowercase)" placeholder="my-tool" value={customMcp.name}
                onText={(v) => setCustomMcp((c) => ({ ...c, name: v }))} />
            {customMcp.transport === "stdio" ? <>
              <TextField id="cn-cmcp-cmd" label="Command" mono placeholder="npx" value={customMcp.cmd}
                  onText={(v) => setCustomMcp((c) => ({ ...c, cmd: v }))} />
              <TextField id="cn-cmcp-args" label="Arguments" mono placeholder="-y @scope/mcp-server" value={customMcp.args}
                  onText={(v) => setCustomMcp((c) => ({ ...c, args: v }))} />
            </> : (
              <TextField id="cn-cmcp-url" label="HTTP / SSE URL" mono placeholder="https://..." value={customMcp.url}
                  onText={(v) => setCustomMcp((c) => ({ ...c, url: v }))} />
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
          <div class="cn-setup-fields">
            <TextField id="cn-wh-name" label="Name" placeholder="GitHub CI Failure" value={whForm.name}
                onText={(v) => setWhForm((w) => ({ ...w, name: v }))} />
            {routines.length > 0 && (
              <Pick id="cn-wh-routine" label="Starts" value={whForm.routine} onPick={(v) => setWhForm((w) => ({ ...w, routine: v }))}
                options={[["", "A new task"], ...routines.map((r): [string, string] => [r.id, r.name])]} />
            )}
            {!whForm.routine && <FormField id="cn-wh-prio" label="Priority">
              <Segmented id="cn-wh-prio" label="Priority" value={whForm.priority}
                onPick={(p) => setWhForm((w) => ({ ...w, priority: p }))}
                options={(Object.keys(PRIORITIES) as TaskPriority[]).map((p) => ({ value: p, label: PRIORITIES[p] }))} />
            </FormField>}
            {!whForm.routine && machineProjects.length > 0 && (
              <FormField id="cn-wh-proj" label="Project">
                <select id="cn-wh-proj" class="r-sel" value={whForm.project} onChange={(e) => setWhForm((w) => ({ ...w, project: valOf(e) }))}>
                  <option value="">Default</option>
                  {machineProjects.map((p) => <option key={p.path} value={p.path}>{p.name}</option>)}
                </select>
              </FormField>
            )}
          </div>
          {whForm.routine && <>
            <Pick id="cn-wh-github" label="From GitHub" value={githubOf(whForm.filters)} onPick={(v) => setWhForm((w) => ({ ...w, ...forGithub(v) }))}
              options={[["", whForm.filters.trim() ? "Own filters" : "Every event you tick there"], ...GITHUB.map((g): [string, string] => [g.id, g.name])]} />
            <FormField id="cn-wh-filters" label="Only when all of these fit (one per line)">
              <textarea id="cn-wh-filters" class="field hk-kv-area ag-mono-in" rows={2} placeholder={"event = pull_request\naction = opened"} value={whForm.filters} onInput={(e) => setWhForm((w) => ({ ...w, filters: valOf(e) }))} />
            </FormField>
            <div class="cn-setup-fields">
              <Pick id="cn-wh-merge" label="Merge deliveries" value={whForm.merge} options={MERGE} onPick={(v) => setWhForm((w) => ({ ...w, merge: v }))} />
              {whForm.merge !== "0" && <TextField id="cn-wh-mergeby" label="Only with the same (optional field)" mono placeholder="ref" value={whForm.mergeBy} onText={(v) => setWhForm((w) => ({ ...w, mergeBy: v }))} />}
              <Pick id="cn-wh-age" label="Drop one that waited for" value={whForm.age} options={AGE} onPick={(v) => setWhForm((w) => ({ ...w, age: v }))} />
              <TextField id="cn-wh-same" label="Delivery ID field (optional)" mono placeholder="From the sender's header" value={whForm.sameBy} onText={(v) => setWhForm((w) => ({ ...w, sameBy: v }))} />
            </div>
          </>}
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
              {copiedKey === "sec" ? COPIED : COPY}<span>{copiedKey === "sec" ? "Copied" : "Copy"}</span>
            </button>
            {oneTimeSecret.tick && <span>In GitHub: the repository's Settings, Webhooks, Add webhook. The payload URL is your public https address followed by <code>{oneTimeSecret.endpoint}</code>, the secret is the one above. Tick {oneTimeSecret.tick}.</span>}
          </div>
        )}

        {inbound.length > 0 && (
          <div class="cn-connected">
            {inbound.map((wh) => {
              const ep = wh.endpoint_path || wh.endpoint || `/api/hooks/in/${wh.id}`;
              const lines = wh.deliveries || [], shown = listOf === wh.id;
              const does = wh.routine_id ? `starts ${routines.find((r) => r.id === wh.routine_id)?.name || "a routine that is gone"}` : PRIORITIES[wh.priority || "normal"];
              return (
                <ConnectedRow key={wh.id} dot={wh.enabled ? "ok" : "paused"}
                  title={`${wh.name} · ${does}`}
                  subtitle={`${ep} · ${wh.hits ?? 0} hits${wh.waiting ? ` · ${wh.waiting} waiting` : ""}`}
                  below={shown && (
                    <ul class="hk-came">
                      {lines.map((d, i) => { const [words, dot] = came(d); return <li key={i} title={d.id}><span class={"ag-dot " + dot} /><b>{d.event}</b><span>{words}</span><time>{ago(d.at)}</time></li>; })}
                    </ul>
                  )}
                  acts={<>
                    {lines.length > 0 && <button type="button" class="pill sm quiet" aria-expanded={shown} onClick={() => { setListOf(shown ? "" : wh.id); if (!shown) void onReload(); }}>Deliveries</button>}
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
