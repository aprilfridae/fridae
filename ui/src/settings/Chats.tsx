/* Settings, Chats: compaction thresholds, saved chats deletion/restore, and archived chats. */
import { useEffect, useState } from "preact/hooks";
import { api } from "../api";
import { useStore } from "../store";
import { host } from "../host";
import { aiName } from "../ai";
import { ago, post } from "../util";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { Field, ListRow } from "../ui/controls";
import { closeSetup } from "../windows";
import { isAgentChatId, isDirectorChatId } from "../agents/servers";

const IDLE: [string, string][] = [["on_return", "When you return"], ["before_cache_expires", "Before the cache expires (beta)"], ["off", "Never"]];
const commas = (n: number) => n.toLocaleString("en-US");
const isPlainChat = (c: any) => !c.persistent && !c.agent_owner && !isDirectorChatId(c.id) && !isAgentChatId(c.id);
const chatMeta = (c: any) => `${aiName(c.ai || "claude")} · ${ago(c.updated)} · ${c.messages} ${c.messages === 1 ? "message" : "messages"}`;

function readAfter(v: string): number | null | undefined {
  const t = v.trim().toLowerCase().replace(/[\s,_]/g, "");
  if (!t) return null;
  const m = /^(\d+(?:\.\d+)?)(k|m)?$/.exec(t);
  if (!m) return undefined;
  const n = Math.round(parseFloat(m[1]) * (m[2] === "m" ? 1e6 : m[2] === "k" ? 1e3 : 1));
  return n >= 100000 && n <= 1000000 ? n : undefined;
}

function LongChats() {
  const status = useStore((s) => s.status), known = "compact_idle" in status || "compact_after" in status;
  const idle = IDLE.some(([id]) => id === status.compact_idle) ? status.compact_idle : "on_return";
  const after: number | null = typeof status.compact_after === "number" ? status.compact_after : null;
  const [text, setText] = useState(after ? commas(after) : ""), [note, setNote] = useState(""), [busy, setBusy] = useState(false);
  useEffect(() => { setText(after ? commas(after) : ""); }, [after]);
  const save = async (body: { idle?: string; after?: number | null }) => {
    setBusy(true); const r = await post("/api/compact-settings", body); setBusy(false);
    if (r?.error) { setNote(r.error); return false; }
    setNote(""); await host.refresh(); return true;
  };
  const saveAfter = async () => {
    const n = readAfter(text);
    if (n === undefined) { setNote("Use a number from 100,000 to 1,000,000, or leave it empty for the AI's default."); return; }
    if (n === after) { setText(n ? commas(n) : ""); setNote(""); return; }
    if (await save({ after: n })) setText(n ? commas(n) : "");
  };
  return (
    <Group id="set-compact" find="compact compaction context tokens summary idle cache long" title="Long chats">
      <SettingsRow id="set-compact-idle" title="Compact idle chats" labelFor="compact-idle" desc="When to compact an idle chat over 200,000 tokens: after you return, just before its cache expires, or never."
        ctl={<select class="r-sel" id="compact-idle" disabled={!known || busy} value={idle} onChange={(e) => save({ idle: (e.target as HTMLSelectElement).value })}>{IDLE.map(([id, name]) => <option value={id}>{name}</option>)}</select>} />
      <SettingsRow id="set-compact-after" title="Compact after" labelFor="compact-after" desc="Compact sooner to use fewer tokens on long chats. The AI keeps a summary of what came before, so it may forget small details."
        ctl={<input class="field ca-in" id="compact-after" type="text" inputMode="numeric" autocomplete="off" spellcheck={false} placeholder="AI's default" disabled={!known} title="400,000 unless you change it. Empty: the AI's default. Or 100,000 to 1,000,000 tokens." value={text}
          onInput={(e) => { setText((e.target as HTMLInputElement).value); if (note) setNote(""); }}
          onKeyDown={(e) => { if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); saveAfter(); } }} onBlur={saveAfter} />}>
        <p class={note ? "sr-status coffee-inline" : "sr-status"} id="compact-after-note" role="status">{note || "400,000 unless you change it. Empty: the AI's default. Or 100,000 to 1,000,000 tokens."}</p>
      </SettingsRow>
    </Group>
  );
}

let unarchiving = false, deleting = false;
export async function unarchive(id: string, open: boolean) {
  if (unarchiving) return; unarchiving = true;
  try {
    let r; try { r = await api("/api/chat-archive", { id, action: "put_back" }); } catch { r = null; }
    if (!r?.ok) { host.sayTop("Could not take the chat out of the archive. It may be gone."); return; }
    await host.reloadSaved();
    if (open) { closeSetup(); host.openChatById(id); }
  } finally { unarchiving = false; }
}

export function Chats() {
  const saved = useStore((s) => s.saved), [open, setOpen] = useState(false), [word, setWord] = useState("");
  useStore((s) => s.ais); useStore((s) => s.directorChatIds); useStore((s) => s.agentChatIds);
  const all = (saved.chats || []).filter(isPlainChat), gone = (saved.deleted || []).filter(isPlainChat);
  const archived: any[] = ((saved as any).archived || []).filter(isPlainChat);
  const unlocked = word.trim().toLowerCase() === "delete";
  const row = (c: any, label: string, act: () => void, locked?: boolean) => (
    <ListRow name={c.name} line={chatMeta(c)}>
      <button class="pill sm" aria-label={`${label} ${c.name}`} disabled={locked} title={locked === undefined ? undefined : locked ? "Type delete in the box above first." : "Move this chat to Deleted."} onClick={act}>{label}</button>
    </ListRow>
  );
  return (
    <>
      <LongChats />
      <Group id="set-saved" find="delete history restore" title="Saved chats">
        <SettingsRow id="set-saved-manage" title="Saved chats" descId="saved-state"
          desc={`${all.length} ${all.length === 1 ? "saved chat" : "saved chats"}${gone.length ? ` · ${gone.length} deleted` : ""}. Open chats are not counted.`}
          ctl={<button class="pill" id="saved-manage" onClick={() => { setWord(""); if (!open) host.reloadSaved(); setOpen(!open); }}>Delete a chat</button>}
          after={<div id="saved-panel" hidden={!open}>
            <p class="sub">Type delete to unlock one deletion. A deleted chat can be put back below.</p>
            <Field id="saved-word" value={word} onInput={setWord} placeholder="Type delete" label="Type delete to unlock one deletion" />
            <div id="saved-list">
              {all.map((c) => row(c, "Delete", async () => {
                const said = word; if (deleting) return; deleting = true; setWord("");
                try { await api("/api/delete-chat", { id: c.id, confirm: said }); await host.reloadSaved(); } finally { deleting = false; }
              }, !unlocked))}
              {!all.length && <p class="sub">No saved chats to delete.</p>}
            </div>
            <div class="g-group" id="saved-gone-head" hidden={gone.length === 0}>Deleted</div>
            <div id="saved-gone">{gone.map((c) => row(c, "Put back", async () => { await api("/api/restore-chat", { id: c.id }); await host.reloadSaved(); }))}</div>
          </div>} />
      </Group>
      <Group id="set-archived" find="archive archived pin hidden restore put back" title="Archived chats">
        <SettingsRow id="set-archived-list" title="Archived chats" descId="archived-state"
          desc={archived.length ? `${archived.length} ${archived.length === 1 ? "archived chat. It is" : "archived chats. They are"} kept, out of the sidebar and the chat list.` : "None yet. To archive a finished chat, right-click it in the sidebar and choose Archive."}
          after={archived.length ? <div id="archived-list">{archived.map((c) => <ListRow name={c.name} line={chatMeta(c)}>
            <span style={{ display: "flex", gap: "8px", gridRow: "1 / span 2", gridColumn: 2 }}>
              <button class="pill sm" aria-label={"Open " + c.name} title="Open it again. It comes back to the sidebar." onClick={() => unarchive(c.id, true)}>Open</button>
              <button class="pill sm" aria-label={"Put back " + c.name} title="Put it back among your saved chats, under Settled in the chat list." onClick={() => unarchive(c.id, false)}>Put back</button>
            </span></ListRow>)}</div> : undefined} />
      </Group>
    </>
  );
}
