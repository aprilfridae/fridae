/* Settings, Chats: compaction thresholds, saved chats deletion/restore, and archived chats. */
import { useEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { useStore, type Machine } from "../store";
import { host } from "../host";
import { aiName } from "../ai";
import { at } from "../remote/route";
import { ago, quiet, valOf } from "../util";
import { Group } from "../ui/Group";
import { Grow } from "../ui/MorphPane";
import { Segmented } from "../ui/Segmented";
import { SettingsRow } from "../ui/SettingsRow";
import { Field, ListRow, Press } from "../ui/controls";
import { closeSetup } from "../windows";
import { compactionOf, elsewhere, saveCompaction, saveOn, tell, type Compaction } from "./compaction";

const IDLE: [string, string][] = [["on_return", "When you return"], ["before_cache_expires", "Before the cache expires (beta)"], ["off", "Never"]];
const commas = (n: number) => n.toLocaleString("en-US");
const isPlainChat = (c: any) => !c.persistent && !c.agent_owner;
const chatMeta = (c: any) => `${aiName(c.ai || "claude")} · ${ago(c.updated)} · ${c.messages} ${c.messages === 1 ? "message" : "messages"}`;

function readAfter(v: string): number | null | undefined {
  const t = v.trim().toLowerCase().replace(/[\s,_]/g, "");
  if (!t) return null;
  const m = /^(\d+(?:\.\d+)?)(k|m)?$/.exec(t);
  if (!m) return undefined;
  const n = Math.round(parseFloat(m[1]) * (m[2] === "m" ? 1e6 : m[2] === "k" ? 1e3 : 1));
  return n >= 100000 && n <= 1000000 ? n : undefined;
}

const listed = (ms: Machine[]) => ms.map((m) => m.name).join(", ").replace(/, ([^,]*)$/, " and $1");

/* What each paired computer uses, asked when Settings opens and when one comes online. */
function useSeen(machines: Machine[]) {
  const open = useStore((s) => s.settings.open), [seen, setSeen] = useState<Record<string, Compaction | null>>({}), turn = useRef(0);
  const online = machines.filter((m) => m.online);
  useEffect(() => {
    const asked = ++turn.current;
    if (open) online.forEach(async (m) => {
      const now = compactionOf(await quiet(at(m.id, "/api/status")));
      if (asked === turn.current) setSeen((t) => ({ ...t, [m.id]: now }));
    });
  }, [open, online.map((m) => m.id).join()]);
  // a save is newer than any answer still on its way
  const told = (now: Record<string, Compaction>) => { turn.current++; setSeen((t) => ({ ...t, ...now })); };
  return [seen, told] as const;
}

function LongChats() {
  const own = compactionOf(useStore("status")), machines = useStore("machines"), known = !!own;
  const [mine, setMine] = useState<Compaction>(own || { idle: "on_return", after: null }), [seen, told] = useSeen(machines);
  useEffect(() => { if (own) setMine(own); }, [own?.idle, own?.after]);
  const after = mine.after, idle = IDLE.some(([id]) => id === mine.idle) ? mine.idle : "on_return";
  const [text, setText] = useState(after ? commas(after) : ""), [note, setNote] = useState(""), [missed, setMissed] = useState<string[]>([]), [busy, setBusy] = useState(false);
  useEffect(() => { setText(after ? commas(after) : ""); }, [after]);
  const save = async (change: Partial<Compaction>) => {
    setBusy(true); const r = await saveCompaction(change, machines); setBusy(false);
    setNote(r.error); if (r.error) return false;
    setMine((m) => ({ ...m, ...change })); told(r.saved); setMissed(r.missed); await host.refresh(); return true;
  };
  const saveAfter = async () => {
    const n = readAfter(text);
    if (n === undefined) { setNote("Use a number from 100,000 to 1,000,000, or leave it empty for the AI's default."); return; }
    if (n === after) { setText(n ? commas(n) : ""); setNote(""); return; }
    if (await save({ after: n })) setText(n ? commas(n) : "");
  };
  const applyOn = async (m: Machine) => {
    const now = await saveOn(m.id, mine);
    if (now) told({ [m.id]: now });
    setNote(now ? "" : `Couldn’t reach ${m.name}. Try again.`);
  };
  const { same, other } = elsewhere(mine, seen, machines);
  const lost = machines.filter((m) => missed.includes(m.id) && !same.includes(m) && !other.includes(m));
  const theirs = (c: Compaction) => [
    c.after !== after && (c.after ? `Chats there compact after ${commas(c.after)} tokens.` : "Chats there compact at the AI’s default."),
    c.idle !== mine.idle && `Compact idle chats: ${IDLE.find(([id]) => id === c.idle)?.[1] || c.idle}.`,
  ].filter(Boolean).join(" ");
  const hint = lost.length ? `Saved. Couldn’t reach ${listed(lost)}, so ${lost.length > 1 ? "they keep their" : "it keeps its"} own setting.`
    : "Use 100,000 to 1,000,000 tokens. Leave blank for the AI’s default." + (same.length ? ` Also applies on ${listed(same)}.` : "");
  return (
    <Group id="set-compact" find="compact compaction context tokens summary idle cache long" title="Compaction">
      <SettingsRow id="set-compact-idle" title="Compact idle chats" desc="Applies to idle chats over 200,000 tokens."
        ctl={<Segmented id="compact-idle" label="Compact idle chats" disabled={!known || busy} value={idle}
          onPick={(v) => save({ idle: v })} options={IDLE.map(([id, name]) => ({ value: id, label: name }))} />} />
      <SettingsRow id="set-compact-after" title="Compact after" labelFor="compact-after" desc="Compact sooner to use fewer tokens on long chats. The AI keeps a summary of what came before, so it may forget small details."
        ctl={<input class="field ca-in" id="compact-after" type="text" inputMode="numeric" autocomplete="off" spellcheck={false} placeholder="AI's default" disabled={!known} title="Use 100,000 to 1,000,000 tokens. Leave blank for the AI’s default." value={text}
          onInput={(e) => { setText(valOf(e)); if (note) setNote(""); }}
          onKeyDown={(e) => { if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); saveAfter(); } }} onBlur={saveAfter} />}
        after={machines.map((m) => <Grow key={m.id} cls="ca-there">{other.includes(m) ? (
          <ListRow name={`${m.name} has its own settings`} line={theirs(seen[m.id]!)}>
            <Press cls="pill" say={`Apply these settings on ${m.name}`} onPress={() => applyOn(m)}>Apply there too</Press>
          </ListRow>) : null}</Grow>)}>
        <p class={note ? "sr-status coffee-inline" : "sr-status"} id="compact-after-note" role="status">{note || hint}</p>
      </SettingsRow>
    </Group>
  );
}

const KEEP: [string, string][] = [["0", "Never"], ["1", "After a day"], ["7", "After a week"], ["30", "After a month"]];
/* One setting for all your computers, as compaction is: each cleans up its own chats. */
function KeepSettled() {
  const status: any = useStore("status"), machines = useStore("machines"), [now, setNow] = useState<string | null>(null), [note, setNote] = useState("");
  if (status && !("delete_settled_days" in status)) return null;
  const days = now ?? String(status?.delete_settled_days ?? 0);
  const pick = async (v: string) => {
    setNow(v); setNote("");
    const r = await quiet("/api/settled-settings", { days: Number(v) });
    if (!r?.ok) { setNow(null); setNote("Could not save this setting."); return; }
    const missed = (await Promise.all(machines.map(async (m) => (m.online && (await tell(m.id, "/api/settled-settings", { days: Number(v) })) ? "" : m.name)))).filter(Boolean);
    setNote(missed.length ? `Saved here. Not on ${missed.join(" and ")}: set it there once it is online and up to date.` : "");
  };
  return <SettingsRow id="set-settled-keep" title="Delete settled chats" descId="settled-keep-state"
    desc={(days === "0" ? "Settled chats stay until you delete them." : "They go for good, with what their AI kept of them. Pinned and archived chats and the Bots' stay, and so does the work on their branches.") + (note ? " " + note : "")}
    ctl={<Segmented id="settled-keep" label="Delete settled chats" value={days} onPick={(v) => void pick(v)} options={KEEP.map(([value, label]) => ({ value, label }))} />} />;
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
  const saved = useStore("saved"), [open, setOpen] = useState(false), [word, setWord] = useState("");
  useStore("ais");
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
      <Group id="set-saved" find="delete history restore" title="Chat storage">
        <KeepSettled />
        <SettingsRow id="set-saved-manage" title="Saved chats" descId="saved-state"
          desc={`${all.length} ${all.length === 1 ? "saved chat" : "saved chats"}${gone.length ? ` · ${gone.length} deleted` : ""}. Open chats are not counted.`}
          ctl={<button class="pill" id="saved-manage" aria-expanded={open} aria-controls="saved-panel" onClick={() => { setWord(""); if (!open) host.reloadSaved(); setOpen(!open); }}>{open ? "Close" : "Manage"}</button>}
          after={<div id="saved-panel" hidden={!open}>
            <p class="sub">Type delete to unlock one deletion. You can restore deleted chats below.</p>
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
      <Group id="set-archived" find="archive archived pin hidden restore put back" title="Hidden from the sidebar">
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
