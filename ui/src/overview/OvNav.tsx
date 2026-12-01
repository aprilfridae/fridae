/* Overview in the sidebar: while Overview is in front, the sidebar turns into its list, as it does for Settings,
   Usage and a game's Promos (the bottom switch, Foot.tsx, is how you get here). Its two maps first, Chats (every
   project and its chats) and Knowledge (your notes and guides); then, once the Knowledge map is made, its categories,
   each flying the map to it. The rows are Settings' own (st-menu, st-group), as Promos' are. */
import { ovMode, setMode } from "./mode";
import { useKnowCats } from "./Knowledge";

const I = (d: any) => <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">{d}</svg>;
const NODES = I(<><circle cx="4" cy="4" r="2" /><circle cx="12" cy="5" r="2" /><circle cx="7" cy="12" r="2" /><path d="M5.7 5l4.5.2M5 5.8l1.4 4.4M11 6.8l-2.8 3.6" /></>);
const BOOK = I(<><path d="M2.5 3.5c2-.8 3.8-.6 5.5.6 1.7-1.2 3.5-1.4 5.5-.6v9c-2-.8-3.8-.6-5.5.6-1.7-1.2-3.5-1.4-5.5-.6z" /><path d="M8 4.1v9" /></>);
const DOT = I(<circle cx="8" cy="8" r="2.2" />);

export function OvNav() {
  const mode = ovMode.use(), cats = useKnowCats();
  const map = (m: "chats" | "knowledge", ico: any, name: string, tip: string) => (
    <li><button class={mode === m ? "on" : ""} aria-current={mode === m ? "page" : undefined} title={tip} onClick={() => setMode(m)}>{ico}<span>{name}</span></button></li>
  );
  return (
    <nav class="st-nav-in pr-nav" aria-label="Overview">
      <div class="st-group"><h3 id="ov-g-maps">Overview</h3>
        <ul class="st-menu" role="group" aria-labelledby="ov-g-maps">
          {map("chats", NODES, "Chats", "Every project, its chats and its experts, and what needs you")}
          {map("knowledge", BOOK, "Knowledge", "A map of your notes and guides, and how they link")}
        </ul>
      </div>
      {mode === "knowledge" && cats && cats.length > 0 && (
        <div class="st-group"><h3 id="ov-g-cats">Knowledge</h3>
          <ul class="st-menu" role="group" aria-labelledby="ov-g-cats">
            {cats.map((c) => <li><button title={"Fly to " + c.name} onClick={c.go}>{DOT}<span>{c.name}</span><small class="pr-n">{c.n}</small></button></li>)}
          </ul>
        </div>
      )}
    </nav>
  );
}
