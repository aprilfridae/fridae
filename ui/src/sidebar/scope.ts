import { cell } from "../store";

export const ALL_PROJECTS = "__all__";
const SCOPE_KEY = "t3-proj-scope";

let initScope = "";
try { initScope = localStorage.getItem(SCOPE_KEY) || ""; } catch {}

export type SidebarTray = "closed" | "projects" | "actions" | "newchat";

export const projectScope = cell<string>(initScope);
export const sidebarSearch = cell<string>("");
export const sidebarTray = cell<SidebarTray>("closed");
export const actionProjectPath = cell<string>("");
export const projectSwitcherOpen = cell<boolean>(false);

export function openSidebarTray(next: SidebarTray, actionPath?: string) {
  if (next === "actions" && actionPath !== undefined) actionProjectPath.set(actionPath);
  if (next === "closed") actionProjectPath.set("");
  sidebarTray.set(next);
  projectSwitcherOpen.set(next !== "closed");
}

export function closeSidebarTray() {
  openSidebarTray("closed");
}

export function setProjectScope(next: string) {
  const clean = next || "";
  if (projectScope.get() === clean) return;
  projectScope.set(clean);
  try {
    if (clean) localStorage.setItem(SCOPE_KEY, clean);
    else localStorage.removeItem(SCOPE_KEY);
  } catch {}
}
