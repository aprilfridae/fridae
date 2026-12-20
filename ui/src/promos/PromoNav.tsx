/* The Shorts panel's rail: search, All shorts, and one row per connected account. Picking an account shows what is
   queued and posted there, the way picking a service does in Stats. */
import { useRef } from "preact/hooks";
import { SearchBar } from "../sidebar/SearchBar";
import { navListKey, useNavSlide } from "../ui/slide";
import { connections, schedule } from "./data";
import { useGallery } from "./lib";
import { shortsAccount, shortsOpen, shortsQuery } from "./library";
import { connectionId, connectionReady, platformName, PLATFORMS, type Connection } from "./model";
import { PlatformIcon } from "./platforms";
import "./promos.css";
import "./shorts.css";

const ALL_ICON = <svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" aria-hidden="true"><rect x="2.5" y="2" width="4.6" height="7.4" rx="1.3" /><rect x="8.9" y="2" width="4.6" height="4.4" rx="1.3" /><rect x="8.9" y="8.6" width="4.6" height="5.4" rx="1.3" /><rect x="2.5" y="11.6" width="4.6" height="2.4" rx="1.1" /></svg>;
export const handleOf = (a: Connection) => a.handle || a.account_name || a.name;
export const byService = (list: Connection[]) => PLATFORMS.flatMap((p) => list.filter((a) => a.platform === p)).concat(list.filter((a) => !PLATFORMS.includes(a.platform)));

export function PromoNav() {
  const accounts = byService(connections.watch().items), items = schedule.watch().items;
  const total = useGallery(items).size;
  const account = shortsAccount.use(), query = shortsQuery.use();
  const here = accounts.some((a) => connectionId(a) === account) ? account : "";
  const nav = useRef<HTMLElement>(null), pill = useRef<HTMLSpanElement>(null);
  useNavSlide(nav, pill, ".st-menu button.on", here, { freshKey: accounts.map(connectionId).join(",") });
  const pick = (id: string) => { shortsAccount.set(id); shortsOpen.set(""); };
  const row = (id: string, icon: any, name: string, note: any, tip?: string) => (
    <li key={id || "all"}><button type="button" data-acct={id} class={here === id ? "on" : ""} aria-current={here === id ? "page" : undefined} title={tip} onClick={() => pick(id)}>
      {icon}<span>{name}</span>{note}
    </button></li>
  );
  return (
    <>
      <div class="sb-morph sf-search">
        <SearchBar id="shorts-search" label="Search shorts" placeholder="Search shorts" value={query} onValue={(v) => shortsQuery.set(v)} />
      </div>
      <nav class="st-nav-in pr-nav" ref={nav} aria-label="Shorts by account" onKeyDown={navListKey(nav, "[data-acct]")}>
        <span class="slide-hi" ref={pill} aria-hidden="true" />
        <ul class="st-menu">{row("", ALL_ICON, "All shorts", total ? <small class="pr-n">{total}</small> : null)}</ul>
        {accounts.length > 0 && <div class="st-group"><h3 id="pr-g-accts">Accounts</h3>
          <ul class="st-menu" role="group" aria-labelledby="pr-g-accts">
            {accounts.map((a) => {
              const id = connectionId(a), queued = items.filter((x) => x.account === id && (x.status === "scheduled" || x.status === "posting")).length;
              const who = platformName(a.platform) + " " + handleOf(a);
              return row(id, <span class="us-dot"><PlatformIcon id={a.platform} size={14} /></span>, handleOf(a),
                !connectionReady(a) ? <small class="pr-n pr-warn">{a.expired ? "Expired" : "Off"}</small> : queued ? <small class="pr-n">{queued} queued</small> : null,
                !connectionReady(a) ? `${who}: ${a.expired ? "sign-in expired" : "not connected"}` : queued ? `${who}: ${queued} queued` : who);
            })}
          </ul>
        </div>}
      </nav>
    </>
  );
}
