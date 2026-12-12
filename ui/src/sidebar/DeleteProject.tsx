import { useLayoutEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { cell, store } from "../store";
import { host } from "../host";
import { projRow } from "./ProjectMenu";
import { ModalShell } from "./DeleteChat";

const BIN = /Mac|Linux|X11/.test(navigator.userAgent) ? "Trash" : "Recycle Bin";
const asking = cell({ path: "", name: "", on: false, n: 0 });
export function askDelete(path: string) {
  const pr = store.get().projects.find((x) => x.path === path);
  if (!pr) return;
  asking.set({ path, name: pr.name, on: true, n: asking.get().n + 1 });
}

export function DeleteProject() {
  const a = asking.use(), wrap = useRef<HTMLDivElement>(null);
  const [trash, setTrash] = useState(false), [busy, setBusy] = useState(false), [err, setErr] = useState("");
  useLayoutEffect(() => {
    if (!a.on) return;
    setTrash(false); setBusy(false); setErr("");
    const first = wrap.current?.querySelector<HTMLInputElement>('input[value="list"]');
    if (first) { first.checked = true; first.focus(); }
  }, [a.n]);

  const close = () => {
    if (busy) return;
    asking.set({ ...a, on: false });
    if (a.path) projRow(a.path)?.focus();
  };
  const go = async () => {
    const path = a.path, pr = store.get().projects.find((x) => x.path === path);
    if (!path || !pr) { close(); return; }
    setBusy(true); setErr("");
    let r: any;
    try { r = await api("/api/project", { action: "delete", path, trash }); } catch { r = { ok: false, error: "The app did not answer." }; }
    setBusy(false);
    if (!r?.ok) { setErr(r?.error || "That did not work."); return; }
    asking.set({ ...a, on: false });
    await host.projectDeleted(path);
    host.sayTop(pr.name + (trash ? ` is in the ${BIN}.` : " is no longer in fridae. Its folder is untouched."));
  };

  return (
    <ModalShell
      id="pj-del" on={a.on} busy={busy} title={a.name ? `Delete ${a.name}?` : ""} err={err}
      descId="pj-del-path" okLabel={a.name ? (trash ? "Move to " + BIN : "Remove from fridae") : ""}
      onClose={close} onConfirm={() => void go()} wrapRef={wrap}
      getStops={(el) => [el.querySelector<HTMLElement>("input:checked"), document.getElementById("pj-del-no"), document.getElementById("pj-del-go")]}
    >
      <p class="sub" id="pj-del-path">{a.path}</p>
      <div class="dlg-opts" role="radiogroup" aria-label="What happens to it">
        <label class="dlg-opt">
          <input type="radio" name="pj-del-how" value="list" checked={!trash} onChange={() => setTrash(false)} />
          <span><b>Remove from fridae</b><small>It leaves fridae's list. The folder and every file in it stay where they are.</small></span>
        </label>
        <label class="dlg-opt">
          <input type="radio" name="pj-del-how" value="trash" checked={trash} onChange={() => setTrash(true)} />
          <span>
            <b id="pj-del-bin">{a.name ? "Move the folder to the " + BIN : ""}</b>
            <small id="pj-del-bin-note">{a.name ? `It leaves fridae's list, and its folder goes to the ${BIN}. You can put it back from there.` : ""}</small>
          </span>
        </label>
      </div>
      <p class="sub">Its chats stay in your history. Nothing is deleted for good.</p>
    </ModalShell>
  );
}
