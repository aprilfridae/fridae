/* Settings' pages under a sliding highlight, or what a search found among their settings: the left side of the panel, and
   on a phone the whole Settings tab (phone/Phone.tsx). */
import { useRef } from "preact/hooks";
import { useStore } from "../store";
import { Chevron } from "../ui/icons";
import { navListKey, useNavSlide } from "../ui/slide";
import { catalog, installs } from "./catalog";
import { NAV, PAGES } from "./nav";
import { searchSettings } from "./search";
import { skillsWaiting } from "./skills-data";

export function NavList({ nav, open, query, index = 0, onIndex, page, go }: {
  nav: { current: HTMLDivElement | null }; open: boolean; query: string; index?: number; onIndex?: (i: number) => void;
  /** the page in front, by its id */ page: string; go: (id: string, target?: string) => void;
}) {
  const status = useStore("status"), waiting = skillsWaiting.use(), installed = installs.use(), pill = useRef<HTMLSpanElement>(null);
  const searching = !!query.trim(), results = searchSettings(query, !!status.web_mode), selected = results[index];
  useNavSlide(nav, pill, "button.on", searching ? "hit-" + index : page, { open, freshKey: query + Object.keys(installed).join() });
  return (
    <div class="st-nav-in">
      <div class="st-groups" id="su-nav" ref={nav} onKeyDown={navListKey(nav, "[data-s]")}>
        <span class="slide-hi" ref={pill} aria-hidden="true" />
        {searching ? <div class="st-group sf-results">
          <h3 aria-live="polite" aria-atomic="true">
            {results.length ? "Results (" + results.length + ")" : "No matching settings"}
            {selected && <span class="sf-announce"> · {index + 1} of {results.length} · {selected.title} · {PAGES.find(p => p.id === selected.page)?.name}</span>}
          </h3>
          <ul class="st-menu" aria-label="Search results">
            {results.map((r, i) => <li key={r.target}>
              <button type="button" id={"sf-match-" + i} class={"sf-jump" + (index === i ? " on" : "")}
                data-s={r.page} aria-current={index === i ? "true" : undefined} onFocus={() => onIndex?.(i)} onClick={() => go(r.page, r.target)}>
                <span>{r.title}<small>{PAGES.find(p => p.id === r.page)?.name}</small></span>{Chevron}
              </button>
            </li>)}
          </ul>
        </div> : NAV.map(g => <div key={g.title} class="st-group">
          <h3>{g.title}</h3>
          <ul class="st-menu" aria-label={g.title}>
            {g.pages.filter(p => !catalog.some(item => item.id === p.id) || installed[p.id]).map(p => <li key={p.id}>
              <button data-s={p.id} class={page === p.id ? "on" : ""} aria-current={page === p.id ? "page" : undefined} onClick={() => go(p.id)}>
                {p.icon}<span>{p.name}</span>
                {p.id === "skills" && !!waiting && <span class="su-n" id="sk-nav-n" title="Decisions waiting">{waiting}</span>}
              </button>
            </li>)}
          </ul>
        </div>)}
      </div>
    </div>
  );
}
