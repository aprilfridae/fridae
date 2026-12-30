/* Manual recovery of skills hidden or archived by earlier versions. */
import { useEffect } from "preact/hooks";
import { api } from "../api";
import { cell } from "../store";
import { dayMonth, quiet } from "../util";
import { Group } from "../ui/Group";
import { whenShown } from "./state";

type Item = { key: string; name: string; category: string; state: string; made_by: string; made_at: number; last_used: number; archived_at: number; path: string; chat_name?: string };
let data: any = null, err = "", busy = "", asked = false;
const changed = cell(0), paint = () => changed.poke();

async function load() {
  const r = await quiet("/api/skills/cleanup");
  if (r && Array.isArray(r.items)) { data = r; err = ""; } else if (!data) err = "Couldn't read archived skills.";
  paint();
}
whenShown(["knowledge"], load);

async function act(action: "keep" | "restore", it: Item) {
  busy = it.key; err = ""; paint();
  let r: any = null; try { r = await api("/api/skills/cleanup", { action, key: it.key }); } catch {}
  busy = "";
  if (!r?.ok) err = r?.error || (action === "keep" ? "Couldn't keep that skill." : "Couldn't put that skill back.");
  await load();
}
async function open(it: Item) {
  const r = await quiet("/api/reveal", { path: it.path });
  if (!r?.ok) { err = "That skill isn't there any more."; paint(); }
}

function line(it: Item) {
  const by = (it.made_by === "reviewer" ? "made by fridae's reviewer" : "made by an AI") + (it.chat_name ? ` in “${it.chat_name}”` : "");
  if (it.state === "archived") {
    const at = it.archived_at ? dayMonth(new Date(it.archived_at * 1000)) : "";
    return `${at ? "Put away " + at : "Put away"} · ${by}`;
  }
  return `Previously marked unused · ${by}`;
}

export function SkillsCleanup() {
  changed.use();
  useEffect(() => { if (!asked) { asked = true; load(); } }, []);
  const items: Item[] = data ? data.items.filter((i: Item) => i.state === "stale" || i.state === "archived") : [];
  return (
    <Group id="set-cleanup" find="archived skills restore unused" title="Skill recovery">
      {data && !items.length && <div class="sr"><p class="sub cl-none">No hidden or archived skills.</p></div>}
      {items.length > 0 && <div class="sg-list cl-list">
        {items.map((it) => <div class={"sk-row cl-row " + it.state} data-key={it.key} key={it.key}>
          <b><span>{it.name}</span></b>
          <div class="cl-acts"><button class="pill sm" title="Show in folder" onClick={() => open(it)}>Open</button>
            {it.state === "stale" ? <button class="pill sm" disabled={busy === it.key} title="Return this skill to the library" onClick={() => act("keep", it)}>Show</button>
              : <button class="pill sm" disabled={busy === it.key} title="Put it back in the library" onClick={() => act("restore", it)}>Restore</button>}
          </div>
          <small>{line(it)}</small>
        </div>)}
      </div>}
      <div class="sr" hidden={!err}><p class="sub sk-err cl-err" role="status">{err}</p></div>
    </Group>
  );
}
