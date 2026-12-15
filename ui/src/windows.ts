/* Opening and closing full-window overlays (Settings, Usage, Agents/Routines). */
import { store } from "./store";
import { host } from "./host";
import { closeSettings, openSettings } from "./settings/state";
import { loadUsage } from "./usage/usage";
import { loadGithub } from "./project/github";
import { loadEngine } from "./promos/engine";
import { goScreen } from "./screen";

const body = () => document.body.classList;
const closeOverlay = (cls: string, onClose: () => void) => {
  if (!body().contains(cls)) return;
  goScreen(() => { if (!body().contains(cls)) return; body().remove(cls); onClose(); host.panelClosed(); });
};

export function openSetup(page?: string) {
  goScreen(() => {
    host.closePops(); host.closeProject(); closeUsage(); closeRoutines();
    body().add("setup"); host.panelOpened(null);
    store.set({ curProj: store.get().nav.proj || "" });
    openSettings(typeof page === "string" ? page : undefined);
    host.refresh(); loadEngine(); loadGithub();
  });
}
export const closeSetup = () => closeOverlay("setup", closeSettings);

export function openUsage() {
  goScreen(() => {
    host.closePops(); host.closeProject(); closeSetup(); closeRoutines();
    body().add("usage"); host.panelOpened(document.querySelector("#us-list button.on"));
    store.set({ usageOpen: true }); loadUsage(); host.refresh();
  });
}
export const closeUsage = () => closeOverlay("usage", () => store.set({ usageOpen: false }));

export function openRoutines(initialTab?: string) {
  if (initialTab === "skills") { openSetup("skills"); return; }
  closeSetup(); closeUsage();
  window.dispatchEvent(new Event("fridae-chat-jobs"));
}
export const closeRoutines = () => closeOverlay("routines", () => store.set({ routinesOpen: false }));
