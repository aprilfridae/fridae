/* Delete a chat or an expert, from its right-click menu: a dialog that names it and says what happens. It closes (it
   stops first if it is working) and moves to Deleted, at the bottom of the chat list over a conversation, where it can
   be put back. Works the same for a chat on another of the user's computers (its id says which, ui/src/remote). Nothing
   happens without a press here. */
import { useLayoutEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { cell, store } from "../store";
import { host } from "../host";
import { chatOf, rowOf } from "./ProjectMenu";

const asking = cell<{ id: string; name: string; busy: boolean; expert: boolean; on: boolean; n: number }>({ id: "", name: "", busy: false, expert: false, on: false, n: 0 });
export function askDeleteChat(id: string) {
  const c = chatOf(id); if (!c) return;
  const open = store.get().chats.find((x) => x.id === id), expert = !!(open ? open.helper : (store.get().saved.chats || []).find((x: any) => x.id === id && x.parent));
  asking.set({ id, name: c.name, busy: c.busy, expert, on: true, n: asking.get().n + 1 });
}
/* the experts it started that are still open: they close with it */
const kidsOf = (id: string) => store.get().chats.filter((x) => x.parent === id);

export function DeleteChat() {
  const a = asking.use(), wrap = useRef<HTMLDivElement>(null);
  const [busy, setBusy] = useState(false), [err, setErr] = useState("");
  useLayoutEffect(() => {
    if (!a.on) return;
    setBusy(false); setErr("");
    const no = document.getElementById("ch-del-no"); if (no) no.focus();
  }, [a.n]);
  const close = () => { if (busy) return; asking.set({ ...a, on: false }); const row = rowOf((a.expert ? "x:" : "c:") + a.id); if (row) row.focus(); };
  const keys = (ev: KeyboardEvent) => {
    ev.stopPropagation();
    if (ev.key === "Escape") { ev.preventDefault(); close(); return; }
    if (ev.key !== "Tab") return;
    const stops = [document.getElementById("ch-del-no"), document.getElementById("ch-del-go")], i = stops.indexOf(document.activeElement as HTMLElement);
    ev.preventDefault(); stops[(i + 1) % stops.length]!.focus();
  };
  const go = async () => {
    setBusy(true); setErr("");
    let r; try { r = await api("/api/delete-chat", { id: a.id, confirm: "delete" }); } catch (e) { r = { ok: false }; }
    setBusy(false);
    if (!r || !r.ok) { setErr("It could not be deleted. " + (store.get().chats.some((x) => x.id === a.id) ? "Try again in a moment." : "It may already be gone.")); return; }
    asking.set({ ...a, on: false });
    await host.reloadSaved();
    host.say("“" + a.name + "” is deleted. To put it back, open the chat list over a conversation and look under Deleted.");
  };
  const kids = a.on ? kidsOf(a.id).length : 0, what = a.expert ? "expert" : "chat";
  return (
    <div class="dlg-wrap" id="ch-del" ref={wrap} hidden={!a.on} onKeyDown={keys} onMouseDown={(ev) => { if (ev.target === wrap.current) close(); }}><div class="dlg" role="dialog" aria-modal="true" aria-labelledby="ch-del-h" aria-describedby="ch-del-say">
      <h2 id="ch-del-h">{a.name ? "Delete “" + a.name + "”?" : ""}</h2>
      <p class="sub" id="ch-del-say">
        {(a.busy ? "It is working: it stops first. " : "") + "The " + what + " closes and moves to Deleted, at the bottom of the chat list over a conversation. You can put it back from there."}
        {kids > 0 ? " " + (kids === 1 ? "The expert it started closes too." : "The " + kids + " experts it started close too.") : ""}
      </p>
      <p class="rv-err" id="ch-del-err">{err}</p>
      <div class="act"><button class="pill" id="ch-del-no" disabled={busy} onClick={close}>Cancel</button><button class="pill main" id="ch-del-go" disabled={busy} onClick={go}>{busy ? "Deleting…" : "Delete " + what}</button></div>
    </div></div>
  );
}
