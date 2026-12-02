/* Open in...: the apps a project's folder can be opened in (VS Code, Cursor, Terminal), only those installed on this
   computer (app-rs projects.rs open_with), asked for once. The project panel and a project's right-click menu offer
   them beside Open folder, which is always there (Finder on a Mac, Explorer on Windows). */
import { api } from "../api";
import { cell } from "../store";

export type App = { id: string; name: string };
export const apps = cell<App[]>([]);
let asked = false;
export async function loadApps() {
  if (asked) return;
  asked = true;
  try { const r = await api("/api/project", { action: "apps" }); if (r && Array.isArray(r.apps)) apps.set(r.apps); } catch (e) { asked = false; }
}
/* the file browser's own name here */
export const filesName = /mac/i.test(navigator.platform || navigator.userAgent) ? "Finder" : /win/i.test(navigator.platform || navigator.userAgent) ? "Explorer" : "";
export const folderLabel = filesName ? "Open in " + filesName : "Open folder";
export const openIn = (path: string, what: string) => api("/api/project", { action: "open", path, what }).catch(() => null);
