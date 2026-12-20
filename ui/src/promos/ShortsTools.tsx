/* The Shorts panel's part of the top bar: where you are, and New short. */
import { host } from "../host";
import { useStore } from "../store";
import { connections } from "./data";
import { shortsAccount } from "./library";
import { connectionId, platformName } from "./model";

const PLUS = <svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" aria-hidden="true"><path d="M8 3v10M3 8h10" /></svg>;

/* "Shorts › All shorts", or the account in view. */
export function shortsCrumb(): string[] {
  const a = connections.current().find((x) => connectionId(x) === shortsAccount.get());
  return ["Shorts", a ? `${platformName(a.platform)} ${a.handle || a.account_name || ""}`.trim() : "All shorts"];
}

export function ShortsTools() {
  const projects = useStore((s) => s.projects), here = useStore((s) => s.nav.proj);
  const home = projects.find((p) => p.path === here && p.shorts) || projects.find((p) => p.shorts);
  return (
    <div class="sh-tools">
      {home && <button type="button" class="pill sm" id="sh-new" aria-label={"New short: start a chat in " + home.name} title={"New short: start a chat in " + home.name} onClick={() => host.newChat(home.path)}>{PLUS}<span>New short</span></button>}
    </div>
  );
}
