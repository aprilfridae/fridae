import { api } from "../api";
import { store } from "../store";
import { host } from "../host";
import { chatOf, projRow, rowOf } from "./ProjectMenu";

function editOver(k: string, was: string, title: string, save: (name: string) => Promise<void>) {
  const row = rowOf(k) || (k.startsWith("p:") ? document.getElementById("t3-proj-btn") : null);
  const inp = document.getElementById("proj-rename") as HTMLInputElement | null;
  const list = document.getElementById("proj-list");
  if (!row || !inp || !list) return;
  inp.hidden = false;
  const base = (inp.offsetParent as HTMLElement | null) || list;
  const br = base.getBoundingClientRect(), rr = row.getBoundingClientRect();
  const z = br.width ? base.offsetWidth / br.width : 1;
  Object.assign(inp.style, {
    left: (rr.left - br.left) * z + "px",
    top: (rr.top - br.top) * z + "px",
    width: row.offsetWidth + "px",
    height: row.offsetHeight + "px",
  });
  inp.value = was;
  inp.title = title;
  inp.focus();
  inp.select();
  let over = false;
  const end = async (keep: boolean) => {
    if (over) return;
    over = true;
    const name = inp.value.replace(/\s+/g, " ").trim(), back = document.activeElement === inp;
    inp.onkeydown = inp.onblur = null;
    inp.hidden = true;
    if (keep && name && name !== was) await save(name);
    if (back) rowOf(k)?.focus();
  };
  inp.onkeydown = (ev) => {
    ev.stopPropagation();
    if (ev.key === "Enter" && !ev.isComposing) { ev.preventDefault(); void end(true); }
    else if (ev.key === "Escape") { ev.preventDefault(); void end(false); }
  };
  inp.onblur = () => void end(true);
}

export function renameProject(path: string) {
  const pr = store.get().projects.find((x) => x.path === path);
  if (!pr || !projRow(path)) return;
  editOver("p:" + path, pr.name, "fridae's name for it. The folder keeps its own: " + path, async (name) => {
    let r: any;
    try { r = await api("/api/project", { action: "rename", path, name }); } catch { r = null; }
    if (!r?.ok) host.sayTop(r?.error || "Could not rename the project.");
    else await host.projectRenamed(path, name);
  });
}

export function renameChat(id: string) {
  const c = chatOf(id);
  if (!c) return;
  editOver("c:" + id, c.name, "The chat's name", async (name) => {
    let r: any;
    try { r = await api("/api/rename", { agent: id, name }); } catch { r = null; }
    if (!r?.ok) host.sayTop("Could not rename the chat.");
  });
}

export function RenameBox() {
  return <input class="field p-rename" id="proj-rename" type="text" maxLength={80} aria-label="The new name" hidden />;
}
