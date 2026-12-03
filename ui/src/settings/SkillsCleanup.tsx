/* Settings, Knowledge, Skills cleanup (docs/superpowers/specs/2026-12-02-learning-loop-design.md section 10): the
   on/off switch (`skills_cleanup`), how many of the skills Fridae made (the learning reviewer or an AI in a chat) are
   in use, unused or put away, and a row for each unused or put-away one with Open, Keep (never tidy it) and Restore
   (back into the library). Everything shown is what the app says (`/api/skills/cleanup`), asked again when the page
   comes into view and after each button. */
import { useEffect } from "preact/hooks";
import { api } from "../api";
import { cell } from "../store";
import { quiet } from "../util";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { Switch } from "../ui/Switch";
import { whenShown } from "./state";
import "./skills-cleanup.css";

type Item = { key: string; name: string; category: string; state: string; made_by: string; made_at: number; last_used: number; archived_at: number; path: string; chat_name?: string };
let data: any = null, err = "", busy = "", asked = false;
const changed = cell(0), paint = () => changed.poke();

async function load() {
  const r = await quiet("/api/skills/cleanup");
  if (r && Array.isArray(r.items)) { data = r; err = ""; } else if (!data) err = "Couldn't read the skills cleanup.";
  paint();
}
whenShown(["knowledge"], load);

async function act(action: "keep" | "restore", it: Item) {
  busy = it.key; err = ""; paint();
  let r: any = null;
  try { r = await api("/api/skills/cleanup", { action, key: it.key }); } catch { r = null; }
  busy = "";
  if (!r || !r.ok) err = (r && r.error) || (action === "keep" ? "Couldn't keep that skill." : "Couldn't put that skill back.");
  await load();
}
async function setOn(on: boolean) {
  const r = await quiet("/api/learning/settings", { skills_cleanup: on ? "on" : "off" });
  if (!r || r.ok === false) err = (r && r.error) || "Couldn't change the setting.";
  await load();
}
async function open(it: Item) {
  const r = await quiet("/api/reveal", { path: it.path });
  if (!r || !r.ok) { err = "That skill isn't there any more."; paint(); }
}

const DAY = 86400;
const days = (n: number) => (n === 1 ? "1 day" : n + " days");
function maker(it: Item) {
  const by = it.made_by === "reviewer" ? "made by Fridae's reviewer" : "made by an AI";
  return it.chat_name ? by + " in “" + it.chat_name + "”" : by;
}
function line(it: Item) {
  const now = Date.now() / 1000;
  if (it.state === "archived") {
    const at = it.archived_at ? new Date(it.archived_at * 1000).toLocaleDateString(undefined, { day: "numeric", month: "short" }) : "";
    return (at ? "Put away " + at : "Put away") + " · " + maker(it);
  }
  const since = it.last_used || it.made_at;
  return (since ? "Unused " + days(Math.max(0, Math.floor((now - since) / DAY))) : "Unused") + " · " + maker(it);
}

export function SkillsCleanup() {
  changed.use();
  useEffect(() => { if (!asked) { asked = true; load(); } }, []);
  const on = !data || data.on !== false;
  const items: Item[] = data ? data.items.filter((i: Item) => i.state === "stale" || i.state === "archived") : [];
  const n = (k: string) => (data ? Number(data[k]) || 0 : 0), total = n("active") + n("stale") + n("archived");
  return (
    <Group id="set-cleanup" find="cleanup stale archive skills tidy unused" title="Skills cleanup">
      <SettingsRow id="cl-on" title="Tidy skills Fridae made"
        desc="Once a week, while you're away, skills an AI made that haven't been used for 14 days are marked unused, and after 30 days they're put away. Your own skills and the vault's are never touched. Nothing is deleted."
        ctl={<Switch id="cl-switch" label="Tidy skills Fridae made" on={on} onChange={setOn} />} />
      <div class="sr cl-counts-row" hidden={!data}>
        <p class="cl-cap">Made by Fridae</p>
        <div class="cl-counts" role="list">
          <div class="cl-count" role="listitem"><b>{n("active")}</b><span>in use</span></div>
          <div class="cl-count" role="listitem"><b>{n("stale")}</b><span>unused</span></div>
          <div class="cl-count" role="listitem"><b>{n("archived")}</b><span>put away</span></div>
        </div>
      </div>
      {data && !items.length && (
        <div class="sr"><p class="sub cl-none">{total ? "Every skill Fridae made is in use." : "No skills made by an AI yet. When one saves a skill, it's counted here."}</p></div>
      )}
      {items.length > 0 && (
        <div class="sg-list cl-list">
          {items.map((it) => (
            <div class={"sk-row cl-row " + it.state} data-key={it.key} key={it.key}>
              <b><span>{it.name}</span></b>
              <div class="cl-acts">
                <button class="pill sm" title="Show it in Finder" onClick={() => open(it)}>Open</button>
                {it.state === "stale"
                  ? <button class="pill sm" disabled={busy === it.key} title="Never tidy this skill" onClick={() => act("keep", it)}>Keep</button>
                  : <button class="pill sm" disabled={busy === it.key} title="Put it back in the library" onClick={() => act("restore", it)}>Restore</button>}
              </div>
              <small>{line(it)}</small>
            </div>
          ))}
        </div>
      )}
      <div class="sr" hidden={!err}><p class="sub sk-err cl-err" role="status">{err}</p></div>
    </Group>
  );
}
