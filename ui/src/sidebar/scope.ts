/* Reactive project workspace scope, sidebar search filter, and Project Switcher popover state. */
import { cell } from "../store";

export const ALL_PROJECTS = "__all__";
const SCOPE_KEY = "t3-proj-scope";

function loadScope(): string {
  try {
    return localStorage.getItem(SCOPE_KEY) || "";
  } catch {
    return "";
  }
}

export const projectScope = cell<string>(loadScope());

export function setProjectScope(next: string) {
  const clean = next || "";
  if (projectScope.get() === clean) return;
  projectScope.set(clean);
  try {
    if (clean) localStorage.setItem(SCOPE_KEY, clean);
    else localStorage.removeItem(SCOPE_KEY);
  } catch {}
}

export const sidebarSearch = cell<string>("");
export const projectSwitcherOpen = cell<boolean>(false);
