/* Settings, Chats: long chats (when they are compacted: ui/src/chat/compact.ts), saved chats and archived chats.
   Deleting is behind a typed word, and it can be undone. An archived chat (Archive in a chat's right-click menu in
   the sidebar) is kept here, out of the sidebar and the chat list, to open again or put back. */
import { useEffect, useState } from "preact/hooks";
import { api } from "../api";
import { useStore } from "../store";
import { host } from "../host";
import { aiName } from "../ai";
import { ago } from "../util";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { Field } from "../ui/Field";
import { ListRow } from "../ui/Row";
import { post } from "../util";
import { closeSetup } from "../windows";
import { isAgentChatId, isDirectorChatId } from "../agents/servers";

/* T3 Code's two compaction settings (MIT; see THIRD_PARTY.md), for every AI: when an idle chat over 200,000 tokens is
   compacted, and how full a chat gets before it compacts by itself (400,000 tokens until changed; empty for the AI's
   own default). Saved in the app's config (compact_idle, compact_after) with /api/compact-settings, read back from
   the app's status. */
const IDLE: [string, string][] = [["on_return", "When you return"], ["before_cache_expires", "Before the cache expires (beta)"], ["off", "Never"]];
const AFTER_MIN = 100000, AFTER_MAX = 1000000;
const commas = (n: number) => n.toLocaleString("en-US");
/* what was typed, as a number of tokens: "300000", "300,000" and "300k" are the same; "" is the AI's default */
function readAfter(v: string): number | null | undefined {
  const t = v.trim().toLowerCase().replace(/[\s,_]/g, "");
  if (!t) return null;
  const m = /^(\d+(?:\.\d+)?)(k|m)?$/.exec(t);
  if (!m) return undefined;
  const n = Math.round(parseFloat(m[1]) * (m[2] === "m" ? 1e6 : m[2] === "k" ? 1e3 : 1));
  return n >= AFTER_MIN && n <= AFTER_MAX ? n : undefined;
}
function LongChats() {
  const status = useStore((s) => s.status), known = "compact_idle" in status || "compact_after" in status;
  const idle = IDLE.some(([id]) => id === status.compact_idle) ? status.compact_idle : "on_return";
  const after: number | null = typeof status.compact_after === "number" ? status.compact_after : null;
  const [text, setText] = useState(after ? commas(after) : ""), [note, setNote] = useState(""), [busy, setBusy] = useState(false);
  useEffect(() => { setText(after ? commas(after) : ""); }, [after]);
  const save = async (body: { idle?: string; after?: number | null }) => {
    setBusy(true);
    const r = await post("/api/compact-settings", body);
    setBusy(false);
    if (r && r.error) { setNote(r.error); return false; }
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
      <SettingsRow id="set-compact-idle" title="Compact idle chats" labelFor="compact-idle"
        desc="When to compact an idle chat over 200,000 tokens: after you return, just before its cache expires, or never."
        ctl={<select class="r-sel" id="compact-idle" disabled={!known || busy} value={idle} onChange={(e) => save({ idle: (e.target as HTMLSelectElement).value })}>
          {IDLE.map(([id, name]) => <option value={id}>{name}</option>)}
        </select>} />
      <SettingsRow id="set-compact-after" title="Compact after" labelFor="compact-after"
        desc="Compact sooner to use fewer tokens on long chats. The AI keeps a summary of what came before, so it may forget small details."
        ctl={<input class="field ca-in" id="compact-after" type="text" inputMode="numeric" autocomplete="off" spellcheck={false} placeholder="AI's default" disabled={!known}
          title="400,000 unless you change it. Empty: the AI's default. Or 100,000 to 1,000,000 tokens." value={text}
          onInput={(e) => { setText((e.target as HTMLInputElement).value); if (note) setNote(""); }}
          onKeyDown={(e) => { if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); saveAfter(); } }}
          onBlur={saveAfter} />}>
        <p class="sr-status" id="compact-after-note" role="status">{note || "400,000 unless you change it. Empty: the AI's default. Or 100,000 to 1,000,000 tokens."}</p>
      </SettingsRow>
    </Group>
  );
}

/* Open (it comes back to the sidebar, out of the archive) or Put back (among the saved chats, under Earlier) */
let unarchiving = false;
export async function unarchive(id: string, open: boolean) {
  if (unarchiving) return; unarchiving = true;
  try {
    let r; try { r = await api("/api/chat-archive", { id, action: "put_back" }); } catch (e) { r = null; }
    if (!r || !r.ok) { host.say("Could not take the chat out of the archive. It may be gone."); return; }
    await host.reloadSaved();
    if (open) { closeSetup(); host.openChatById(id); }
  } finally { unarchiving = false; }
}
function Archived() {
  const saved = useStore((s) => s.saved);
  useStore((s) => s.directorChatIds);
  useStore((s) => s.agentChatIds);
  const list: any[] = ((saved as any).archived || []).filter((c: any) => !c.persistent && !c.agent_owner && !isDirectorChatId(c.id) && !isAgentChatId(c.id));
  useStore((s) => s.ais);
  return (
    <Group id="set-archived" find="archive archived pin hidden restore put back" title="Archived chats">
      <SettingsRow id="set-archived-list" title="Archived chats" descId="archived-state"
        desc={list.length ? list.length + (list.length === 1 ? " archived chat. It is kept, out of the sidebar and the chat list." : " archived chats. They are kept, out of the sidebar and the chat list.") : "None yet. To archive a finished chat, right-click it in the sidebar and choose Archive."}
        after={list.length ? <div id="archived-list">{list.map((c) => (
          <ListRow name={c.name} line={aiName(c.ai || "claude") + " · " + ago(c.updated) + " · " + c.messages + (c.messages === 1 ? " message" : " messages")}>
            {/* both buttons in the row's one place for a control */}
            <span style={{ display: "flex", gap: "8px", gridRow: "1 / span 2", gridColumn: 2 }}><button class="pill sm" aria-label={"Open " + c.name} title="Open it again. It comes back to the sidebar." onClick={() => unarchive(c.id, true)}>Open</button>
            <button class="pill sm" aria-label={"Put back " + c.name} title="Put it back among your saved chats, under Earlier in the chat list." onClick={() => unarchive(c.id, false)}>Put back</button></span>
          </ListRow>))}</div> : undefined} />
    </Group>
  );
}

let deleting = false;
export function Chats() {
  const saved = useStore((s) => s.saved), [open, setOpen] = useState(false), [word, setWord] = useState("");
  useStore((s) => s.ais);
  useStore((s) => s.directorChatIds);
  useStore((s) => s.agentChatIds);
  const all = (saved.chats || []).filter((c: any) => !c.persistent && !c.agent_owner && !isDirectorChatId(c.id) && !isAgentChatId(c.id));
  const gone = (saved.deleted || []).filter((c: any) => !c.persistent && !c.agent_owner && !isDirectorChatId(c.id) && !isAgentChatId(c.id));
  const unlocked = word.trim().toLowerCase() === "delete";
  const row = (c: any, label: string, act: () => void, locked?: boolean) => (
    <ListRow name={c.name} line={aiName(c.ai || "claude") + " · " + ago(c.updated) + " · " + c.messages + (c.messages === 1 ? " message" : " messages")}>
      <button class="pill sm" aria-label={label + " " + c.name} disabled={locked} title={locked === undefined ? undefined : locked ? "Type delete in the box above first." : "Move this chat to Deleted."} onClick={act}>{label}</button>
    </ListRow>
  );
  return (
    <>
    <LongChats />
    <Group id="set-saved" find="delete history restore" title="Saved chats">
      <SettingsRow id="set-saved-manage" title="Saved chats" descId="saved-state"
        desc={all.length + (all.length === 1 ? " saved chat" : " saved chats") + (gone.length ? " · " + gone.length + " deleted" : "") + ". Open chats are not counted."}
        ctl={<button class="pill" id="saved-manage" onClick={() => { setWord(""); if (!open) host.reloadSaved(); setOpen(!open); }}>Delete a chat</button>}
        after={<div id="saved-panel" hidden={!open}>
          <p class="sub">Type delete to unlock one deletion. A deleted chat can be put back below.</p>
          <Field id="saved-word" value={word} onInput={setWord} placeholder="Type delete" label="Type delete to unlock one deletion" />
          <div id="saved-list">
            {all.map((c) => row(c, "Delete", async () => {
              /* one deletion per word typed: the box is emptied at once, so a quick second press deletes nothing */
              const said = word; if (deleting) return; deleting = true; setWord("");
              try { await api("/api/delete-chat", { id: c.id, confirm: said }); await host.reloadSaved(); } finally { deleting = false; }
            }, !unlocked))}
            {!all.length && <p class="sub">No saved chats to delete.</p>}
          </div>
          <div class="g-group" id="saved-gone-head" hidden={gone.length === 0}>Deleted</div>
          <div id="saved-gone">{gone.map((c) => row(c, "Put back", async () => { await api("/api/restore-chat", { id: c.id }); await host.reloadSaved(); }))}</div>
        </div>} />
    </Group>
    <Archived />
    </>
  );
}
