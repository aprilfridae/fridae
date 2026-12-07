/* Standalone 3D Viewer sidebar navigation (`view === "all"`): Chats, Knowledge (with category fly-to),
   and What Fridae knows (About you + unified memory all in one place). */
import { useRef } from "preact/hooks";
import { ovMode, setMode, type Mode } from "./mode";
import { useKnowCats } from "./Knowledge";
import { useNavSlide } from "../ui/slide";
import { useAutonomousAgentsEnabled } from "../agents/servers";

const I = (d: any) => (
  <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    {d}
  </svg>
);
const NODES = I(<><circle cx="4" cy="4" r="2" /><circle cx="12" cy="5" r="2" /><circle cx="7" cy="12" r="2" /><path d="M5.7 5l4.5.2M5 5.8l1.4 4.4M11 6.8l-2.8 3.6" /></>);
const BOOK = I(<><path d="M2.5 3.5c2-.8 3.8-.6 5.5.6 1.7-1.2 3.5-1.4 5.5-.6v9c-2-.8-3.8-.6-5.5.6-1.7-1.2-3.5-1.4-5.5-.6z" /><path d="M8 4.1v9" /></>);
const BRAIN = I(<><circle cx="8" cy="5.5" r="2.75" /><path d="M3.5 13.5c.6-2.4 2.4-3.7 4.5-3.7s3.9 1.3 4.5 3.7" /></>);
const DOT = I(<circle cx="8" cy="8" r="2.2" />);

export function OvNav() {
  const mode = ovMode.use();
  const cats = useKnowCats();
  const autonomous = useAutonomousAgentsEnabled();
  const nav = useRef<HTMLElement>(null), pill = useRef<HTMLSpanElement>(null);
  useNavSlide(nav, pill, "button.on", mode);
  const row = (m: Mode, ico: any, name: string, tip: string) => (
    <li>
      <button
        type="button"
        id={"ov-nav-" + m}
        class={mode === m ? "on" : ""}
        aria-current={mode === m ? "page" : undefined}
        title={tip}
        onClick={() => setMode(m)}
      >
        {ico}
        <span>{name}</span>
      </button>
    </li>
  );
  return (
    <nav class="st-nav-in pr-nav" ref={nav} aria-label="3D Map">
      <span class="slide-hi" ref={pill} aria-hidden="true" />
      <div class="st-group">
        <h3 id="ov-g-maps">3D Viewer</h3>
        <ul class="st-menu" role="group" aria-labelledby="ov-g-maps">
          {row("chats", NODES, "Chats", "Every project, its chats and experts in 3D")}
          {row("knowledge", BOOK, "Knowledge", "3D map of your vault, guides, skills, and shared memories")}
          {row("about", BRAIN, "What Fridae knows", autonomous ? "Everything Fridae and your autonomous agents know about you" : "Everything Fridae knows about you")}
        </ul>
      </div>
      {mode === "knowledge" && cats && cats.length > 0 && (
        <div class="st-group">
          <h3 id="ov-g-cats">Categories</h3>
          <ul class="st-menu" role="group" aria-labelledby="ov-g-cats">
            {cats.map((c) => (
              <li key={c.name}>
                <button type="button" title={"Fly to " + c.name} onClick={c.go}>
                  {DOT}
                  <span>{c.name}</span>
                  <small class="pr-n">{c.n}</small>
                </button>
              </li>
            ))}
          </ul>
        </div>
      )}
    </nav>
  );
}
