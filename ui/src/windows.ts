/* Opening and closing full-window overlays (Settings, Usage). */
import { store } from "./store";
import { host } from "./host";
import { closeSettings, openSettings } from "./settings/state";
import { loadUsage } from "./usage/usage";
import { loadGithub } from "./project/github";
import { loadEngine } from "./promos/engine";
import { goScreen } from "./screen";
import { goTab, home } from "./phone/nav";
import { onPhone } from "./phone/mode";
import { phoneSettings } from "./phone/link";

const body = () => document.body.classList;
const closeOverlay = (cls: string, onClose: () => void) => {
  if (!body().contains(cls)) return;
  goScreen(() => { if (!body().contains(cls)) return; body().remove(cls); onClose(); host.panelClosed(); });
};

export function openSetup(page?: string) {
  if (phoneSettings(typeof page === "string" ? page : undefined)) return;
  goScreen(() => {
    host.closePops(); host.closeProject(); closeUsage();
    body().add("setup"); host.panelOpened(null);
    store.set({ curProj: store.get().nav.proj || "" });
    openSettings(typeof page === "string" ? page : undefined);
    host.refresh(); loadEngine(); loadGithub();
  });
}
export const closeSetup = () => closeOverlay("setup", closeSettings);

export function openUsage() {
  if (onPhone()) { home(); goTab("stats"); return; }
  goScreen(() => {
    host.closePops(); host.closeProject(); closeSetup();
    body().add("usage"); host.panelOpened(document.querySelector("#us-list button.on"));
    store.set({ usageOpen: true }); loadUsage(); host.refresh();
  });
}
export const closeUsage = () => closeOverlay("usage", () => store.set({ usageOpen: false }));

/* A chat's scheduled jobs open in the bar over it. */
export function openRoutines() {
  closeSetup(); closeUsage();
  window.dispatchEvent(new Event("fridae-chat-jobs"));
}
