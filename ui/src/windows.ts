/* Settings and Usage take the window (the sidebar turns into their list, the page takes the chat's place): how each
   is opened and closed. The page behind goes inert and the
   keyboard comes back to where it was (the old page's panelOpened and panelClosed, which its project panel shares). */
import { store } from "./store";
import { host } from "./host";
import { closeSettings, openSettings } from "./settings/state";
import { loadUsage } from "./usage/usage";
import { loadRoutines } from "./routines/routines";
import { loadGithub } from "./project/github";
import { loadEngine } from "./promos/engine";
import { goScreen } from "./screen";
import { isAutonomousAgentsEnabled } from "./agents/servers";

const body = () => document.body.classList;
/* each slides to its screen (screen.ts) */
export function openSetup(page?: string) {
  goScreen(() => {
    host.closePops(); host.closeProject(); closeUsage(); closeRoutines();
    body().add("setup"); host.panelOpened(null);
    store.set({ curProj: store.get().nav.proj || "" });
    openSettings(typeof page === "string" ? page : undefined);
    host.refresh(); loadEngine(); loadGithub();
  });
}
export function closeSetup() {
  if (!body().contains("setup")) return;
  goScreen(() => { if (!body().contains("setup")) return; body().remove("setup"); closeSettings(); host.panelClosed(); });
}
export function openUsage() {
  goScreen(() => {
    host.closePops(); host.closeProject(); closeSetup(); closeRoutines();
    body().add("usage"); host.panelOpened(document.querySelector("#us-list button.on"));
    store.set({ usageOpen: true }); loadUsage(); host.refresh();
  });
}
export function closeUsage() {
  if (!body().contains("usage")) return;
  goScreen(() => { if (!body().contains("usage")) return; body().remove("usage"); store.set({ usageOpen: false }); host.panelClosed(); });
}
export function openRoutines(initialTab?: string) {
  if (!isAutonomousAgentsEnabled()) {
    if (initialTab === "skills") openSetup("skills");
    return;
  }
  goScreen(() => {
    host.closePops(); host.closeProject(); closeSetup(); closeUsage();
    body().add("routines"); host.panelOpened(document.querySelector("#rt-list button.on"));
    store.set({ routinesOpen: true, routinesTab: initialTab || null }); host.refresh();
  });
}
export function closeRoutines() {
  if (!body().contains("routines")) return;
  goScreen(() => { if (!body().contains("routines")) return; body().remove("routines"); store.set({ routinesOpen: false }); host.panelClosed(); });
}
