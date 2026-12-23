/* The Shorts panel's rail for a phone's bar: its accounts as sliding tabs, or its search while none is connected. */
import { SearchBar } from "../sidebar/SearchBar";
import { SlideTabs } from "../ui/SlideTabs";
import { connections } from "./data";
import { shortsAccount, shortsOpen, shortsQuery } from "./library";
import { connectionId, platformName } from "./model";
import { PlatformIcon } from "./platforms";
import { byService, handleOf } from "./PromoNav";

export function ShortsTabs() {
  const accounts = byService(connections.watch().items), account = shortsAccount.use(), query = shortsQuery.use();
  if (!accounts.length) return <SearchBar id="shorts-search" label="Search shorts" placeholder="Search shorts" value={query} onValue={(v) => shortsQuery.set(v)} />;
  return <SlideTabs label="Shorts by account" value={accounts.some((a) => connectionId(a) === account) ? account : ""} onChange={(id) => { shortsAccount.set(id); shortsOpen.set(""); }}
    items={[{ id: "", label: "All shorts" }, ...accounts.map((a) => ({ id: connectionId(a), text: handleOf(a), say: platformName(a.platform) + " " + handleOf(a), label: <span class="us-tab"><PlatformIcon id={a.platform} size={14} />{handleOf(a)}</span> }))]} />;
}
