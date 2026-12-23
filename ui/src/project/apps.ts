/* Installed external apps (VS Code, Cursor, Terminal) for "Open in..." project actions. */
import { api } from "../api";
import { cell } from "../store";
import { quiet } from "../util";

export type App = { id: string; name: string };
export const apps = cell<App[]>([]);
let asked = false;
export async function loadApps() {
  if (asked) return;
  asked = true;
  try { const r = await api("/api/project", { action: "apps" }); if (Array.isArray(r?.apps)) apps.set(r.apps); } catch { asked = false; }
}
export const filesName = /mac/i.test(navigator.platform || navigator.userAgent) ? "Finder" : /win/i.test(navigator.platform || navigator.userAgent) ? "Explorer" : "";
export const openIn = (path: string, what: string) => quiet("/api/project", { action: "open", path, what });
