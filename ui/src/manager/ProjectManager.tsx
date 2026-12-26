/* The manager's part of a project's panel: on or off, who runs it, how many chats it may keep going, and, for Grok Bot,
   the connection both ways. */
import { useEffect, useState } from "preact/hooks";
import { host } from "../host";
import { machineOf } from "../remote/route";
import { Segmented } from "../ui/Segmented";
import { Switch } from "../ui/Switch";
import { stroke } from "../ui/icons";
import { AI_NAME } from "../ui/AiLogo";
import { useStore } from "../store";
import { boxStatus } from "../remote/remote";
import { giveChat } from "../chat/compose";
import { closeProject } from "../project/strip";
import { ago } from "../util";
import { askManager, loadManagers, managers, managersReady, newestGrok, projectName, type Manager } from "./model";
import "./manager.css";

const Minus = stroke(12, 12, 1.5, "M2.5 6h7"), Plus = stroke(12, 12, 1.5, "M6 2.5v7M2.5 6h7");

export async function openManager(project: string) {
  const r = managers.get()[project] || (await askManager(project, { action: "on" }));
  const chat = managers.get()[project]?.chat;
  if (!chat) { host.sayTop(r?.error || "Could not start the manager."); return; }
  host.openChatById(chat);
}

export function ProjectManager({ project }: { project: string }) {
  const all = managers.use(), ready = managersReady.use()[machineOf(project)], m = all[project] || null;
  const [busy, setBusy] = useState(false), [error, setError] = useState("");
  useEffect(() => { void loadManagers(machineOf(project)); setError(""); }, [project]);
  if (ready === false) return null;
  const change = async (body: Record<string, unknown>) => {
    setBusy(true); setError("");
    const r = await askManager(project, body);
    setBusy(false);
    if (!r.ok) setError(r.error || "That did not work.");
    return r;
  };
  return (
    <div class="ps-settings"><div class="pmg-block" id="pd-manager-part">
      <div class="ps-line">
        <label class="pmg-say" for="pd-manager"><span>Project manager</span><small>One chat you tell what you need. It starts the other chats, follows them and reports back.</small></label>
        {m && <button type="button" class="pd-btn sm" id="pd-manager-open" onClick={() => { closeProject(); void openManager(project); }}>Open</button>}
        <Switch id="pd-manager" on={!!m} disabled={busy || ready === undefined} onChange={(on) => change({ action: on ? "on" : "off" })} />
      </div>
      <div class={"pmg-open" + (m ? " on" : "")} inert={!m}><div>{m && <Options m={m} busy={busy} change={change} />}</div></div>
      {error && <p class="pmg-said bad" role="alert">{error}</p>}
    </div></div>
  );
}

/** Who can run it, as one press: the user's AIs that are here, and Grok, which runs through Cursor (xAI's own). */
function runners(status: any): { id: string; label: string; ai: string; model: string; title?: string }[] {
  const ai = status?.ai || {}, here = (id: string) => !!ai.installed?.[id] && (!ai.offered || ai.offered.includes(id));
  const grok = here("cursor") ? newestGrok(ai.models?.cursor) : "";
  return [
    ...["claude", "chatgpt", "gemini"].filter(here).map((id) => ({ id, label: AI_NAME[id], ai: id, model: "" })),
    ...(grok ? [{ id: "grok", label: "Grok", ai: "cursor", model: grok, title: `Grok ${/(\d+(?:\.\d+)?)/.exec(grok)?.[1] || ""} on your own plan, through Cursor. Nothing to set up.` }] : []),
  ];
}

function Options({ m, busy, change }: { m: Manager; busy: boolean; change(b: Record<string, unknown>): Promise<any> }) {
  const machine = machineOf(m.project), own = useStore("status"), status = machine ? boxStatus(machine) : own;
  const ai = useStore((s) => s.chats.find((c) => c.id === m.chat)?.ai || ""), all = runners(status);
  const [moving, setMoving] = useState(""), [error, setError] = useState("");
  const now = m.by === "grok" ? null : all.find((r) => r.ai === ai)?.id ?? null;
  const pick = async (id: string) => {
    const r = all.find((x) => x.id === id)!;
    if (id === now) return;
    setMoving(id); setError("");
    if (m.by === "grok") await change({ action: "set", by: "fridae" });
    setError(await giveChat(m.chat, r.ai, r.model));
    setMoving("");
  };
  return <>
    <div class="ps-line">
      <span class="ps-label">Run by</span><span class="grow" />
      <Segmented id="pd-manager-by" label="Who runs the manager" value={moving || now} disabled={busy || !!moving} onPick={(id) => void pick(id)}
        options={all.map((r) => ({ value: r.id, label: r.label, title: r.title || "Its model is picked in the message box, as in any chat." }))} />
    </div>
    {error && <p class="pmg-said bad" role="alert">{error}</p>}
    <div class="ps-line">
      <span class="ps-label">Chats at once</span><span class="grow" />
      <span class="pmg-step" role="group" aria-label="Chats at once">
        <button type="button" aria-label="One fewer" disabled={busy || m.at_once <= 1} onClick={() => void change({ action: "set", at_once: m.at_once - 1 })}>{Minus}</button>
        <output>{m.at_once}</output>
        <button type="button" aria-label="One more" disabled={busy || m.at_once >= 8} onClick={() => void change({ action: "set", at_once: m.at_once + 1 })}>{Plus}</button>
      </span>
    </div>
    <div class={"pmg-open" + (m.by === "grok" ? " on" : "")} inert={m.by !== "grok"}><div>{m.by === "grok" && <GrokBot key={m.project} m={m} busy={busy} change={change} />}</div></div>
    {m.by !== "grok" && <button type="button" class="linkish pmg-bot" id="pd-manager-bot" disabled={busy} title="xAI's always-on Bot, from its own app. It lives in the cloud, so it needs a web address that leads here." onClick={() => void change({ action: "set", by: "grok" })}>Use the Grok Bot app instead</button>}
  </>;
}

const askOf = (name: string, address: string) => [
  `You are the project manager of "${name}" in my app Fridae.`,
  `1. Connect this MCP server: ${address.replace(/\/+$/, "")}/bot/mcp . It uses a bearer token: ask me for it with a secret card, never in the chat.`,
  `2. Make a routine called "Fridae: ${name}" that starts with a webhook. Its instruction: "Fridae sent a message for the manager of ${name}. Read it, do what it asks with the Fridae tools, and always end by calling manager_reply with the turn it came with."`,
  "3. Tell me when both are done. I will paste the routine's webhook URL and key into Fridae.",
].join("\n");

function GrokBot({ m, busy, change }: { m: Manager; busy: boolean; change(b: Record<string, unknown>): Promise<any> }) {
  const [address, setAddress] = useState(m.grok.address), [hook, setHook] = useState(m.grok.hook), [hookKey, setHookKey] = useState("");
  const [copied, setCopied] = useState(""), [testing, setTesting] = useState(false);
  const copy = async (what: string, text: string) => { try { await navigator.clipboard.writeText(text); setCopied(what); setTimeout(() => setCopied(""), 1600); } catch { host.sayTop("Could not copy it."); } };
  const saveAddress = () => { if (address.trim() !== m.grok.address) void change({ action: "grok", address: address.trim() }); };
  const copyKey = async () => { const r = await change({ action: "grok", new_key: true }); if (r.key) await copy("key", r.key); };
  const test = async () => {
    setTesting(true);
    const r = await change({ action: "grok", hook: hook.trim(), ...(hookKey.trim() ? { hook_key: hookKey.trim() } : {}), test: true });
    setTesting(false); if (r.ok) setHookKey("");
  };
  const now = Date.now() / 1000, heard = m.grok.heard > 0, waits = m.grok.sent > m.grok.heard;
  const said = m.grok.error ? m.grok.error : heard && !waits ? `Connected. Grok Bot last answered ${ago(m.grok.heard)}.`
    : m.grok.sent > 0 ? (now - m.grok.sent < 300 ? "Sent. Waiting for Grok Bot to answer." : "Grok Bot took the message but has not answered yet. Look at the routine in Grok Bot.")
    : "Needs a plan with Grok Bot in it. Until it is connected, one of your AIs runs the manager.";
  return (
    <div class="pmg-grok">
      <ol>
        <li>
          <label for="pm-address">A web address that leads to {m.grok.door || "fridae's door for it"} on this computer. Grok Bot runs in the cloud and has to reach it. Nothing else of fridae is behind it.</label>
          <div class="pmg-row"><input class="pd-input" id="pm-address" type="url" placeholder="https://" autocomplete="off" spellcheck={false} value={address} onInput={(e) => setAddress(e.currentTarget.value)} onBlur={saveAddress} /></div>
        </li>
        <li>
          <span>Send this to your Bot, and give it the key when it asks. The key lets it put chats to work here, so keep it to yourselves.</span>
          <div class="pmg-row">
            <button type="button" class="pd-btn" id="pm-copy" disabled={busy || !/^https:\/\/\S+\.\S+/.test(address)} onClick={() => { saveAddress(); void copy("ask", askOf(projectName(m.project), address.trim())); }}>{copied === "ask" ? "Copied" : "Copy the message"}</button>
            <button type="button" class="pd-btn" id="pm-key" disabled={busy} title={m.grok.key ? "The key it has now stops working." : ""} onClick={() => void copyKey()}>{copied === "key" ? "Copied" : m.grok.key ? "Copy a new key" : "Copy the key"}</button>
          </div>
        </li>
        <li>
          <span>Paste the webhook it made.</span>
          <div class="pmg-row">
            <input class="pd-input" id="pm-hook" type="url" aria-label="Webhook URL" placeholder="Webhook URL" autocomplete="off" spellcheck={false} value={hook} onInput={(e) => setHook(e.currentTarget.value)} />
            <input class="pd-input" id="pm-hook-key" type="password" aria-label="Webhook key" placeholder={m.grok.hook_key ? "Key saved" : "Webhook key"} autocomplete="new-password" value={hookKey} onInput={(e) => setHookKey(e.currentTarget.value)} />
            <button type="button" class="pd-btn primary" id="pm-test" disabled={busy || testing || !hook.trim() || !(hookKey.trim() || m.grok.hook_key)} onClick={() => void test()}>{testing ? "Connecting…" : m.grok.hook ? "Save and test" : "Connect"}</button>
          </div>
        </li>
      </ol>
      <p class={"pmg-said" + (m.grok.error ? " bad" : "")} role="status">{said}</p>
    </div>
  );
}
