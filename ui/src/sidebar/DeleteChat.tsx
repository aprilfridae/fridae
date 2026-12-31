import { kindOf } from "../manager/servers";
import type { ComponentChildren, RefObject } from "preact";
import { useLayoutEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { cell, store } from "../store";
import { host } from "../host";
import { chatOf, rowOf } from "./ProjectMenu";
import { machineOf, nameOf } from "../remote/route";
import { byBot, managerByChat, heirOf, managers, twinsOf } from "../manager/model";

export function ModalShell({
  id, on, busy, title, err, descId, okLabel, onClose, onConfirm, wrapRef, getStops, children,
}: {
  id: string; on: boolean; busy: boolean; title: string; err: string; descId: string; okLabel: string;
  onClose: () => void; onConfirm: () => void; wrapRef: RefObject<HTMLDivElement>;
  getStops: (el: HTMLElement) => (HTMLElement | null)[]; children: ComponentChildren;
}) {
  const keys = (ev: KeyboardEvent) => {
    ev.stopPropagation();
    if (ev.key === "Escape") { ev.preventDefault(); onClose(); return; }
    if (ev.key !== "Tab") return;
    const stops = getStops(wrapRef.current!).filter(Boolean) as HTMLElement[];
    const at = document.activeElement as HTMLElement;
    const idx = stops.includes(at) ? stops.indexOf(at) : at.matches("input") ? 0 : -1;
    ev.preventDefault();
    stops[(idx + (ev.shiftKey ? stops.length - 1 : 1)) % stops.length]?.focus();
  };
  return (
    <div class="dlg-wrap" id={id} ref={wrapRef} hidden={!on} onKeyDown={keys} onMouseDown={(ev) => { if (ev.target === wrapRef.current) onClose(); }}>
      <div class="dlg" role="dialog" aria-modal="true" aria-labelledby={id + "-h"} aria-describedby={descId}>
        <h2 id={id + "-h"}>{title}</h2>
        {children}
        <p class="rv-err" id={id + "-err"}>{err}</p>
        <div class="act">
          <button class="pill" id={id + "-no"} disabled={busy} onClick={onClose}>Cancel</button>
          <button class="pill main" id={id + "-go"} disabled={busy} onClick={onConfirm}>{okLabel}</button>
        </div>
      </div>
    </div>
  );
}

const asking = cell({ id: "", name: "", busy: false, expert: false, bot: false, on: false, n: 0 });
export const isBotChat = (id: string) => { const m = managerByChat(managers.get(), id); return !!m && byBot(m); };
export function askDeleteChat(id: string) {
  const c = chatOf(id);
  if (!c) return;
  const open = store.get().chats.find((x) => x.id === id);
  const expert = !!(open ? open.helper : (store.get().saved.chats || []).find((x: any) => x.id === id && x.parent));
  asking.set({ id, name: c.name, busy: c.busy, expert, bot: isBotChat(id), on: true, n: asking.get().n + 1 });
}

export function DeleteChat() {
  const a = asking.use(), wrap = useRef<HTMLDivElement>(null);
  const [busy, setBusy] = useState(false), [err, setErr] = useState("");
  useLayoutEffect(() => {
    if (!a.on) return;
    setBusy(false); setErr("");
    document.getElementById("ch-del-no")?.focus();
  }, [a.n]);

  const close = () => {
    if (busy) return;
    asking.set({ ...a, on: false });
    rowOf((a.expert ? "x:" : "c:") + a.id)?.focus();
  };
  const go = async () => {
    setBusy(true); setErr("");
    const m = a.bot ? managerByChat(managers.get(), a.id) : null, twins = m ? twinsOf(managers.get(), m.key) : [];
    let r: any;
    try { r = await api("/api/delete-chat", { id: a.id, confirm: "delete" }); } catch { r = { ok: false }; }
    setBusy(false);
    if (!r?.ok) {
      setErr("It could not be deleted. " + (store.get().chats.some((x) => x.id === a.id) ? "Try again in a moment." : "It may already be gone."));
      return;
    }
    const left: string[] = [];
    for (const t of twins) if (!(await api("/api/delete-chat", { id: t.chat, confirm: "delete" }).catch(() => null))?.ok) left.push(nameOf(machineOf(t.key)));
    asking.set({ ...a, on: false });
    await host.reloadSaved();
    host.sayTop(a.bot ? `“${a.name}” is deleted. ` + (left.length ? `${left.join(" and ")} could not be reached, so its own copy stays there.` : `To give the project a ${kindOf(a.id)} again, open the project's menu.`) : `“${a.name}” is deleted. To put it back, open the chat list over a conversation and look under Deleted.`);
  };
  const kids = a.on ? store.get().chats.filter((x) => x.parent === a.id).length : 0;
  const own = a.bot && a.on ? managerByChat(managers.get(), a.id) : null, heir = own && heirOf(managers.get(), own.key);
  const what = a.expert ? "expert" : a.bot ? kindOf(a.id) : "chat";

  return (
    <ModalShell
      id="ch-del" on={a.on} busy={busy} title={a.name ? `Delete “${a.name}”?` : ""} err={err}
      descId="ch-del-say" okLabel={busy ? "Deleting…" : "Delete " + what}
      onClose={close} onConfirm={() => void go()} wrapRef={wrap}
      getStops={() => [document.getElementById("ch-del-no"), document.getElementById("ch-del-go")]}
    >
      <p class="sub" id="ch-del-say">
        {(a.busy ? "It is working: it stops first. " : "") + (a.bot ? (heir ? `It leaves the project, and its routines are paused. You also wrote to the one on ${nameOf(machineOf(heir.key))}: that one takes its place.` : "It leaves the project, on every computer, and its routines are paused.") + " The chats it started stay. Its own chat moves to Deleted." : `The ${what} closes and moves to Deleted, at the bottom of the chat list over a conversation. You can put it back from there.`)}
        {kids > 0 ? ` ${kids === 1 ? "The expert it started closes too." : `The ${kids} experts it started close too.`}` : ""}
      </p>
    </ModalShell>
  );
}
