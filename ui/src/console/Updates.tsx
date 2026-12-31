/* The server's page, Updates: its version, and whether a newer one is out. It does not install one itself: the releases'
   own updater is made for the app with a window (app-rs/src/update.rs). */
import { useEffect } from "preact/hooks";
import { api } from "../api";
import { openPage } from "../chat/appTools";
import { host } from "../host";
import { useStore } from "../store";
import { md } from "../chat/md";
import { Fold } from "../settings/Fold";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { Press } from "../ui/controls";
import { server } from "./data";

export function updateWords(u: any, version: string): { short: string; long: string; newer: boolean } {
  switch (u?.status) {
    case "checking": return { short: "Checking…", long: "Looking for a newer version…", newer: false };
    case "current": return { short: "Up to date", long: "This is the newest version.", newer: false };
    case "available": case "unavailable": case "ready": case "downloading":
      return { short: `${u.latest} is out`, long: `Version ${u.latest} is out. This server can't install it by itself yet, so update it the way it was set up.`, newer: true };
    case "error": return { short: "Could not check", long: "Could not look for updates: " + (u.error || "no connection"), newer: false };
    default: return { short: version, long: "", newer: false };
  }
}
export async function checkUpdates() { await api("/api/update", { action: "check" }); setTimeout(() => void host.refresh(), 700); }

export function Updates() {
  const status = useStore("status"), s = server.use(), u = status.update || {}, ver = s?.version || status.version || "", said = updateWords(u, ver);
  useEffect(() => { if (!u.status || u.status === "idle") void checkUpdates(); }, []);
  useEffect(() => { if (u.status !== "checking") return; const t = setInterval(() => void host.refresh(), 1500); return () => clearInterval(t); }, [u.status]);
  return <Group id="set-about" title="Version">
    <SettingsRow id="cn-version" title={<>fridae <span class="ab-ver">{ver}</span></>} desc={said.long || undefined}
      ctl={<>
        <Press cls="pill sm" id="cn-check" disabled={u.status === "checking"} onPress={checkUpdates}>Check now</Press>
        {said.newer && u.page && <button type="button" class="pill sm main" onClick={() => openPage(u.page)}>Open the release</button>}
      </>} />
    {said.newer && u.notes && <Fold title={"What's new in " + u.latest}><div class="prose cn-notes" dangerouslySetInnerHTML={{ __html: md(String(u.notes)) }} /></Fold>}
  </Group>;
}
