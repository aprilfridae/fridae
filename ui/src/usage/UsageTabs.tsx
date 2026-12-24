/* Which AI, or which social account, Stats is about: the panel's list as sliding tabs, for a phone's bar. */
import { SlideTabs } from "../ui/SlideTabs";
import { usagePick, usageRail } from "./usage";

export function UsageTabs() {
  const list = usageRail.use(), pick = usagePick.use(), all = list.length ? list : [{ id: "all", name: "All AIs", icon: null }];
  return <SlideTabs label="Show stats for" value={all.some((x) => x.id === pick) ? pick : "all"} onChange={(id) => usagePick.set(id)}
    items={all.map(({ id, name, icon }) => ({ id, text: name, label: <span class="us-tab">{icon}{name}</span> }))} />;
}
