import { useLayoutEffect, useRef, useState } from "preact/hooks";
import { cell, store } from "../store";
import { host } from "../host";
import { projRow } from "./ProjectMenu";
import { ModalShell } from "./DeleteChat";
import { copiesOf, deleteCopies, goes, projectNamed } from "../project/remove";
import { bare, machineOf, nameOf } from "../remote/route";

const asking = cell({ path: "", name: "", copies: [] as string[], on: false, n: 0 });
/** Also for one that is on no list any more (its folder is gone, its chats are not). */
export function askDelete(path: string) {
  if (path) asking.set({ path, name: projectNamed(path), copies: copiesOf(path, store.get().projects), on: true, n: asking.get().n + 1 });
}

export function DeleteProject() {
  const a = asking.use(), wrap = useRef<HTMLDivElement>(null);
  /* the computers it stays on */
  const [kept, setKept] = useState<string[]>([]), [busy, setBusy] = useState(false), [err, setErr] = useState("");
  useLayoutEffect(() => {
    if (!a.on) return;
    // (one of the same name on another computer may be something else, or somebody else's: it is ticked by hand)
    setKept(a.copies.filter((p) => p !== a.path && p !== a.copies[0])); setBusy(false); setErr("");
    document.getElementById("pj-del-no")?.focus();
  }, [a.n]);

  const several = a.copies.length > 1, picked = a.copies.filter((p) => !kept.includes(p));
  const close = () => {
    if (busy) return;
    asking.set({ ...a, on: false });
    if (a.path) projRow(a.path)?.focus();
  };
  const go = async () => {
    if (!picked.length) return;
    setBusy(true); setErr("");
    const r = await deleteCopies(a.name, picked);
    setBusy(false);
    if (!r.ok) { setErr(r.said); return; }
    asking.set({ ...a, on: false });
    await host.projectDeleted(picked);
    /* with the last project gone the page is on New project, which has no chat bar to say it in */
    (store.get().nav.view === "chat" ? host.sayTop : host.say)(r.said);
  };

  return (
    <ModalShell
      id="pj-del" on={a.on} busy={busy} title={a.name ? `Delete ${a.name}?` : ""} err={err}
      descId="pj-del-what" okLabel={busy ? "Deleting…" : "Delete"}
      onClose={close} onConfirm={() => void go()} wrapRef={wrap}
      getStops={(el) => [...el.querySelectorAll<HTMLElement>("input"), document.getElementById("pj-del-no"), document.getElementById("pj-del-go")]}
    >
      <p class="sub" id="pj-del-what">{picked.length ? goes(several || machineOf(a.path) ? picked.map((p) => nameOf(machineOf(p))) : []) : "Pick at least one computer."}</p>
      {several ? (
        <div class="dlg-opts" role="group" aria-label="Where it is deleted">
          {a.copies.map((p) => (
            <label class="dlg-opt" key={p}>
              <input type="checkbox" checked={!kept.includes(p)} disabled={busy} onChange={(ev) => setKept((ev.currentTarget as HTMLInputElement).checked ? kept.filter((x) => x !== p) : [...kept, p])} />
              <span><b>{nameOf(machineOf(p))}</b><small>{bare(p)}</small></span>
            </label>
          ))}
        </div>
      ) : <p class="sub">{bare(a.path)}</p>}
    </ModalShell>
  );
}
