/* Settings and Usage take the window (the sidebar turns into their list, the page takes the chat's place): how each
   is opened and closed. The page behind goes inert and the
   keyboard comes back to where it was (the old page's panelOpened and panelClosed, which its project panel shares). */
import { store } from "./store";
import { host } from "./host";
import { closeSettings, openSettings } from "./settings/state";
import { loadUsage } from "./usage/usage";
import { loadGithub } from "./project/github";
import { loadEngine } from "./promos/engine";
import { goScreen } from "./screen";

const body = () => document.body.classList;
/* each slides to its screen (screen.ts) */
export function openSetup(page?: string) {
  goScreen(() => {
    host.closePops(); host.closeProject(); closeUsage();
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
    host.closePops(); host.closeProject(); closeSetup();
    body().add("usage"); host.panelOpened(document.querySelector("#us-list button.on"));
    store.set({ usageOpen: true }); loadUsage(); host.refresh();
  });
}
export function closeUsage() {
  if (!body().contains("usage")) return;
  goScreen(() => { if (!body().contains("usage")) return; body().remove("usage"); store.set({ usageOpen: false }); host.panelClosed(); });
}
