/* Rename: the name is typed where it stands. Enter (or leaving the box) keeps it, Escape leaves it as it was. For a
   project only the name Fridae shows changes: the folder on disk keeps its own, so chats and git still find it. A
   chat's name is the one its list and tab show (the chat tells the page, `renamed`). */
import { api } from "../api";
import { store } from "../store";
import { host } from "../host";
import { chatOf, projRow, rowOf } from "./ProjectMenu";

/* the box over `row`, holding `was`; `save` is given the new name when it differs */
function editOver(k: string, was: string, title: string, save: (name: string) => Promise<void>) {
  const row = rowOf(k) || (k.startsWith("p:") ? document.getElementById("t3-proj-btn") : null);
  const inp = document.getElementById("proj-rename") as HTMLInputElement | null, list = document.getElementById("proj-list");
  if (!row || !inp || !list) return;
  /* over the row, wherever it sits (a chat's row is inside its project's box): measured from the box's own frame */
  inp.hidden = false;
  const base = (inp.offsetParent as HTMLElement | null) || list, br = base.getBoundingClientRect(), rr = row.getBoundingClientRect(), z = br.width ? base.offsetWidth / br.width : 1;
  Object.assign(inp.style, { left: (rr.left - br.left) * z + "px", top: (rr.top - br.top) * z + "px", width: row.offsetWidth + "px", height: row.offsetHeight + "px" });
  inp.value = was; inp.title = title;
  inp.hidden = false; inp.focus(); inp.select();
  let over = false;
  const end = async (keep: boolean) => {
    if (over) return; over = true;
    const name = inp.value.replace(/\s+/g, " ").trim(), back = document.activeElement === inp;
    inp.onkeydown = inp.onblur = null; inp.hidden = true;
    if (keep && name && name !== was) await save(name);
    if (back) { const again = rowOf(k); if (again) again.focus(); }
  };
  inp.onkeydown = (ev) => { ev.stopPropagation(); if (ev.key === "Enter" && !ev.isComposing) { ev.preventDefault(); end(true); } else if (ev.key === "Escape") { ev.preventDefault(); end(false); } };
  inp.onblur = () => end(true);
}

export function renameProject(path: string) {
  const pr = store.get().projects.find((x) => x.path === path);
  if (!pr || !projRow(path)) return;
  editOver("p:" + path, pr.name, "Fridae's name for it. The folder keeps its own: " + path, async (name) => {
    let r; try { r = await api("/api/project", { action: "rename", path, name }); } catch (e) { r = null; }
    if (!r || !r.ok) host.say((r && r.error) || "Could not rename the project.");
    else await host.projectRenamed(path, name);
  });
}

export function renameChat(id: string) {
  const c = chatOf(id); if (!c) return;
  editOver("c:" + id, c.name, "The chat's name", async (name) => {
    let r; try { r = await api("/api/rename", { agent: id, name }); } catch (e) { r = null; }
    if (!r || !r.ok) host.say("Could not rename the chat.");
  });
}
/* the box itself: out of sight until a project is being renamed (its place, its words and whether it shows are set
   above, so it is drawn once and left alone) */
export function RenameBox() {
  return <input class="field p-rename" id="proj-rename" type="text" maxLength={80} aria-label="The new name" hidden />;
}
