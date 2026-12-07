/* GitHub status polling and actions (connect, put repo, push). */
import { api } from "../api";
import { cell, store } from "../store";

export const ghProj = cell<{ path: string; info: any }>({ path: "", info: null });
export let panelPath = "";
export function setPanelPath(p: string) { panelPath = p; }

let poll = 0, asked = 0;
const running = () => ghProj.get().info?.last_push?.state === "running";

export async function loadGithub(project?: string) {
  project = project || panelPath;
  const mine = ++asked;
  let r: any = null;
  try { r = await api("/api/github/status" + (project ? "?project=" + encodeURIComponent(project) : "")); } catch { return; }
  if (!r || mine !== asked) return;
  if (project) ghProj.set({ path: project, info: r.project || null });
  store.set({ gh: r });
  clearTimeout(poll);
  if (r.pending || (project && running())) poll = setTimeout(() => loadGithub(project), r.pending ? 2000 : 1500) as unknown as number;
}

export async function ghAct(action: string, body?: Record<string, unknown>): Promise<any> {
  if (store.get().ghBusy) return { busy: true };
  store.set({ ghBusy: true });
  let r: any = null;
  try { r = await api("/api/github/" + action, body || {}); } catch {}
  store.set({ ghBusy: false, ghNote: r ? "" : "Could not reach the app. Try again." });
  await loadGithub();
  return r;
}
