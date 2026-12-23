/* Everything you can do to a chat from the list: what a hold on its row brings up. */
import { useRef, useState } from "preact/hooks";
import { api } from "../api";
import { cell, store, useStore } from "../store";
import { machineOf } from "../remote/route";
import { askDeleteChat } from "../sidebar/DeleteChat";
import { archiveChat, chatOf, pinChat, pinnedIds } from "../sidebar/ProjectMenu";
import { orgOf, orgReady, setUnread, settleChats, snoozedNow, wakeChat } from "../sidebar/org";
import { quiet, valOf } from "../util";
import { ArchiveIcon, ClockIcon, DoneIcon, MailIcon, PenIcon, PinIcon, TrashIcon } from "./icons";
import { Line, Lines, Sheet } from "./Sheet";
import { fullName } from "./ChatRow";
import { toast } from "./toast";

export const rowSheet = cell<string>("");

export async function renameChatTo(id: string, name: string) {
  const r = await quiet("/api/rename", { agent: id, name });
  if (!r || r.ok === false) { toast("Couldn’t rename this chat. Try again."); return false; }
  return true;
}

/** A name with a pencil; pressed, it becomes a field. */
export function NameField({ name, fixed, save }: { name: string; fixed?: boolean; save: (name: string) => Promise<unknown> }) {
  const [edit, setEdit] = useState(false), over = useRef(false);
  if (!edit) return fixed ? <span class="ph-name">{name}</span>
    : <button type="button" class="ph-name" onClick={() => { over.current = false; setEdit(true); }}><span>{name}</span>{PenIcon}</button>;
  const done = (v: string) => { if (over.current) return; over.current = true; setEdit(false); const n = v.replace(/\s+/g, " ").trim(); if (n && n !== name) void save(n); };
  return <form class="ph-name-f" onSubmit={(e) => { e.preventDefault(); done((e.currentTarget.elements[0] as HTMLInputElement).value); }}>
    <input ref={(el) => { if (el && document.activeElement !== el) { el.focus(); el.select(); } }} defaultValue={name} maxLength={80} aria-label="Name" autocomplete="off" enterkeyhint="done"
      onBlur={(e) => done(valOf(e))} onKeyDown={(e) => { if (e.key === "Escape") { e.stopPropagation(); over.current = true; setEdit(false); } }} />
  </form>;
}

export function RowSheet() {
  const id = rowSheet.use(), last = useRef("");
  if (id) last.current = id;
  const at = id || last.current;
  useStore("chats"); useStore("saved");
  const c = at ? chatOf(at) : null, close = () => rowSheet.set("");
  const saved = store.get().saved, here = !!c && !machineOf(at), mine = here && c!.open, org = mine && orgReady(saved);
  const o = orgOf(saved, at), pinned = pinnedIds().includes(at);
  const go = (f: () => void) => () => { close(); f(); };
  return (
    <Sheet open={!!id && !!c} onClose={close} label="Chat" title={c && <NameField key={at} name={fullName(at, c.name)} fixed={!c.open} save={(n) => renameChatTo(at, n)} />}>
      {c && <>
        <Lines>
          {mine && <Line icon={PinIcon} name={pinned ? "Unpin" : "Pin to top"} onClick={go(() => void pinChat(at, !pinned))} />}
          {org && <Line icon={MailIcon} name={o.unread ? "Mark as read" : "Mark as unread"} onClick={go(() => void setUnread(at, !o.unread))} />}
          {org && snoozedNow(o) && <Line icon={ClockIcon} name="Wake now" onClick={go(() => void wakeChat(at))} />}
          {mine && <Line icon={DoneIcon} name={c.busy ? "Stop and settle" : "Settle"} hint="Closes it. It stays in the list under Settled." onClick={go(() => settleChats([at]))} />}
          {!here && c.open && <Line icon={DoneIcon} name={c.busy ? "Stop and close" : "Close"} onClick={go(() => void api("/api/remove", { agent: at }))} />}
          {here && !c.busy && <Line icon={ArchiveIcon} name="Archive" onClick={go(() => void archiveChat(at, c.name))} />}
        </Lines>
        <Lines><Line icon={TrashIcon} name="Delete chat" danger onClick={go(() => askDeleteChat(at))} /></Lines>
      </>}
    </Sheet>
  );
}
