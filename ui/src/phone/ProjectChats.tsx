/* On a phone a project opens on its empty page, with the message box for something new and, here, the chats it has. */
import { useState } from "preact/hooks";
import { useStore } from "../store";
import { redraw } from "../sidebar/fold";
import { nameKey, rowsOf, type Row, type ThreadCardRow } from "../sidebar/model";
import { ThreadCardRowView } from "../sidebar/rows";
import { settling } from "../sidebar/org";
import { fullName, saidOf } from "./said";

const FIRST = 4;
const cards = (rows: Row[]): ThreadCardRow[] => rows.flatMap((r) => (r.t === "card" ? [r] : r.t === "box" ? cards(r.rows) : []));

export function ProjectChats({ path }: { path: string }) {
  const s = useStore((x) => x), [all, setAll] = useState(false), p = s.projects.find((x) => x.path === path);
  redraw.use(); settling.use();
  if (!p) return null;
  const list = cards(rowsOf({ ...s, nav: { ...s.nav, chat: null, view: "list" }, defaultAi: s.status?.ai?.default || "claude", scope: nameKey(p), query: "" }))
    .sort((a, b) => b.updated - a.updated);
  if (!list.length) return null;
  return (
    <div class="ph-mine">
      <p class="s-more s-sec-h"><span class="s-sec-l">Chats in {p.name}</span><span class="s-sec-n">{list.length}</span></p>
      {(all ? list : list.slice(0, FIRST)).map((r) => <ThreadCardRowView key={r.id} {...r} act={false} name={fullName(r.id, r.name)} said={saidOf(r)} />)}
      {!all && list.length > FIRST && <button type="button" class="s-more s-few" onClick={() => setAll(true)}><span>{list.length - FIRST} earlier</span></button>}
    </div>
  );
}
