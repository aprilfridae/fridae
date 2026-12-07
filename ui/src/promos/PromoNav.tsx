/* Promos in the sidebar: while a game's Promos is in front, the sidebar turns into its list, as it does for Settings
   and Usage. New promo first, then the promos still being made (Making now), then the finished ones by day: each
   with a tiny cover and its length, or "Check" in the warning colour when its check found something. The page shows
   what is picked (Promos.tsx). */
import { useEffect, useRef } from "preact/hooks";
import { useStore } from "../store";
import { useNavSlide } from "../ui/slide";
import { chatState, dayGroups, herePromos, lib, makingNow, pickNow, prChats, promoLen, promoName, promoPick, promoSrc, setChats } from "./lib";
import "./promos.css";

const PLUS = <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true"><path d="M8 3v10M3 8h10" /></svg>;

export function PromoNav() {
  const cards = lib.use(), list = prChats.use(); promoPick.use();
  const chats = useStore((s) => s.chats); useStore((s) => s.nav.proj); useStore((s) => s.saved);
  /* a chat leaves Making now once its promo arrives */
  useEffect(() => {
    const madeBy = new Set([...cards.values()].map((c) => c.agent).filter(Boolean));
    if (list.some((x) => madeBy.has(x.agent))) setChats(list.filter((x) => !madeBy.has(x.agent)));
  });
  const on = pickNow(), making = makingNow(), groups = dayGroups(herePromos(), Date.now());
  const nav = useRef<HTMLElement>(null), pill = useRef<HTMLSpanElement>(null);
  useNavSlide(nav, pill, "button.on", on);
  const row = (id: string, inner: any, label?: string) => (
    <li><button class={on === id ? "on" : ""} aria-current={on === id ? "page" : undefined} aria-label={label} onClick={() => promoPick.set(id)}>{inner}</button></li>
  );
  return (
    <nav class="st-nav-in pr-nav" ref={nav} aria-label="Promos">
      <span class="slide-hi" ref={pill} aria-hidden="true" />
      <ul class="st-menu">{row("new", [PLUS, <span>New promo</span>])}</ul>
      {making.length > 0 && (
        <div class="st-group"><h3 id="pr-g-making">Making now</h3>
          <ul class="st-menu" role="group" aria-labelledby="pr-g-making">
            {making.map((x) => {
              const p = chats.find((c) => c.id === x.agent), state = chatState(p).split(" · ")[0];
              return row("chat:" + x.agent, [p && p.busy ? <span class="pr-spin" aria-hidden="true" /> : <span class="pr-idle" aria-hidden="true" />,
                <span>{(p && p.name) || x.title}</span>, <small class="pr-n">{state}</small>], ((p && p.name) || x.title) + ": " + state);
            })}
          </ul>
        </div>
      )}
      {groups.map(([label, xs], g) => (
        <div class="st-group"><h3 id={"pr-g-" + g}>{label}</h3>
          <ul class="st-menu" role="group" aria-labelledby={"pr-g-" + g}>
            {xs.map((c) => {
              const ok = !!(c.check && c.check.passed), name = promoName(c);
              return row(c.id, [<img class="pr-thumb" src={promoSrc(c, "cover")} alt="" loading="lazy" />, <span>{name}</span>,
                ok ? <small class="pr-n">{promoLen(c.duration)}</small> : <small class="pr-n pr-warn">Check</small>], name + (ok ? "" : ": its check found something"));
            })}
          </ul>
        </div>
      ))}
    </nav>
  );
}
