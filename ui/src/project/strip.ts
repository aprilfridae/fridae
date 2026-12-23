/* The project's strip in the chat bar and its icon chooser, as the rest of the page knows them: open, close, a turn is done. */
import { host } from "../host";
import { cell, store } from "../store";
import { later } from "../ui/later";
import { closeSetup } from "../windows";
import { loadApps } from "./apps";
import { baseName, frontProj, isPage, projOf } from "./kind";
import { phoneProject } from "../phone/link";

export const ProjectStrip = later(() => import("./Project").then((m) => m.ProjectStrip));
export const pd = cell({
  open: false,
  path: "",
  name: "Project",
  out: "",
  del: false,
  delOut: "",
  delBusy: false,
  iconOpen: false,
  iconBusy: false,
  iconErr: "",
  copiedPath: false,
});

export const set = (patch: Partial<ReturnType<typeof pd.get>>) => pd.set({ ...pd.get(), ...patch });
export const stripOpen = cell<false | "project" | "chat" | "jobs">(false);
const bodyCls = () => document.body.classList;

export function openProject(opts?: { path?: string; pickIcon?: boolean }) {
  const targetPath = opts?.path;
  const pr = targetPath ? projOf(targetPath) || { path: targetPath, name: baseName(targetPath) } : frontProj();
  if (!targetPath && isPage(store.get().nav.view)) return;
  if (!pr) {
    stripOpen.set("chat");
    return;
  }
  if (phoneProject(pr.path)) return;
  closeSetup();

  set({
    open: true,
    path: pr.path,
    name: pr.name,
    out: "",
    del: false,
    delOut: "",
    delBusy: false,
    iconOpen: !!opts?.pickIcon,
    iconBusy: false,
    iconErr: "",
    copiedPath: false,
  });
  loadApps();
  if (!opts?.pickIcon) {
    ProjectStrip.first(() => stripOpen.set("project"));
    return;
  }
  stripOpen.set(false);
  bodyCls().add("pd-open");
  requestAnimationFrame(() => {
    if (bodyCls().contains("pd-open")) host.panelOpened(document.getElementById("pd-close"));
  });

  host.loadProjects();
}

export function closeProject() {
  stripOpen.set(false);
  set({ open: false, iconOpen: false });
  if (!bodyCls().contains("pd-open")) return;
  bodyCls().remove("pd-open");

  host.panelClosed();
}

/** What wants to know that a turn in a project ended (its Git state, once that has been looked at). */
export const turnDone = new Set<(path: string) => void>();
export const project = { open: openProject, close: closeProject, done: (path: string) => turnDone.forEach((tell) => tell(path)) };
