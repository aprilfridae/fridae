import type { ComponentChildren, RefObject } from "preact";
import { useLayoutEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { cell, store } from "../store";
import { host } from "../host";
import { onPhone } from "../phone/mode";
import { leaveChat, leftChat, useBack } from "../phone/nav";
import { fullName } from "../phone/said";
import { useFlick } from "../phone/touch";
import { chatOf, rowOf } from "./ProjectMenu";

export function ModalShell({
  id, on, busy, title, err, descId, okLabel, onClose, onConfirm, wrapRef, getStops, children,
}: {
  id: string; on: boolean; busy: boolean; title: string; err: string; descId: string; okLabel: string;
  onClose: () => void; onConfirm: () => void; wrapRef: RefObject<HTMLDivElement>;
  getStops: (el: HTMLElement) => (HTMLElement | null)[]; children: ComponentChildren;
}) {
  const dlg = useRef<HTMLDivElement>(null);
  useBack(on, onClose);
  useFlick(dlg, on && !busy, onClose);
  const keys = (ev: KeyboardEvent) => {
    ev.stopPropagation();
    if (ev.key === "Escape") { ev.preventDefault(); onClose(); return; }
    if (ev.key !== "Tab") return;
    const stops = getStops(wrapRef.current!).filter(Boolean) as HTMLElement[];
    const at = document.activeElement as HTMLElement;
    const idx = stops.indexOf(at.matches("input") ? stops[0] : at);
    ev.preventDefault();
    stops[(idx + (ev.shiftKey ? stops.length - 1 : 1)) % stops.length]?.focus();
  };
  return (
    <div class="dlg-wrap" id={id} ref={wrapRef} hidden={!on} onKeyDown={keys} onMouseDown={(ev) => { if (ev.target === wrapRef.current) onClose(); }}>
      <div class="dlg" ref={dlg} role="dialog" aria-modal="true" aria-labelledby={id + "-h"} aria-describedby={descId}>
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

/* a phone has no chat list over a conversation: there the deleted ones are found in Settings */
const SAVED = "Settings, Memory, Saved chats";
const asking = cell({ id: "", name: "", busy: false, expert: false, on: false, n: 0 });
export function askDeleteChat(id: string) {
  const c = chatOf(id);
  if (!c) return;
  const open = store.get().chats.find((x) => x.id === id);
  const expert = !!(open ? open.helper : (store.get().saved.chats || []).find((x: any) => x.id === id && x.parent));
  asking.set({ id, name: onPhone() ? fullName(id, c.name) : c.name, busy: c.busy, expert, on: true, n: asking.get().n + 1 });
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
    leaveChat(a.id);
    let r: any;
    try { r = await api("/api/delete-chat", { id: a.id, confirm: "delete" }); } catch { r = { ok: false }; }
    setBusy(false);
    if (!r?.ok) {
      leaveChat("");
      setErr("It could not be deleted. " + (store.get().chats.some((x) => x.id === a.id) ? "Try again in a moment." : "It may already be gone."));
      return;
    }
    asking.set({ ...a, on: false });
    leftChat();
    await host.reloadSaved();
    host.sayTop(`“${a.name}” is deleted. To put it back, open ${onPhone() ? SAVED : "the chat list over a conversation and look under Deleted"}.`);
  };
  const kids = a.on ? store.get().chats.filter((x) => x.parent === a.id).length : 0;
  const what = a.expert ? "expert" : "chat";

  return (
    <ModalShell
      id="ch-del" on={a.on} busy={busy} title={a.name ? `Delete “${a.name}”?` : ""} err={err}
      descId="ch-del-say" okLabel={busy ? "Deleting…" : "Delete " + what}
      onClose={close} onConfirm={() => void go()} wrapRef={wrap}
      getStops={() => [document.getElementById("ch-del-no"), document.getElementById("ch-del-go")]}
    >
      <p class="sub" id="ch-del-say">
        {(a.busy ? "It is working: it stops first. " : "") + `The ${what} closes and moves to Deleted${onPhone() ? `. You can put it back from ${SAVED}` : ", at the bottom of the chat list over a conversation. You can put it back from there"}.`}
        {kids > 0 ? ` ${kids === 1 ? "The expert it started closes too." : `The ${kids} experts it started close too.`}` : ""}
      </p>
    </ModalShell>
  );
}
