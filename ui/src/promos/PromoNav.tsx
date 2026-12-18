/* Shorts sections, work in progress and the library grouped by day. */
import { useEffect, useRef } from "preact/hooks";
import { useStore } from "../store";
import { navListKey, useNavSlide } from "../ui/slide";
import { chatState, completed, scope, libraryError, libraryLoading, loadPromos, dayGroups, herePromos, lib, makingNow, pickNow, prChats, promoLen, promoName, promoPick, promoSrc, qualityPassed, setChats } from "./lib";
import { Segmented } from "../ui/Segmented";
import "./promos.css";

const PLUS = <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true"><path d="M8 3v10M3 8h10" /></svg>;

export function PromoNav() {
  const filter = scope.use(), error = libraryError.use(), loading = libraryLoading.use();
  const cards = lib.use(), list = prChats.use(); promoPick.use();
  const chats = useStore(s => s.chats), current = useStore(s => s.nav); useStore(s => s.saved);
  useEffect(() => {
    const active = list.find(x => promoPick.get() === "chat:" + x.agent);
    const card = active && completed(active);
    if (card) promoPick.set(card.id);
    if (list.some(completed)) setChats(list.filter(x => !completed(x)));
  }, [list, cards.size, pickNow()]);
  useEffect(() => {
    const delays = list.map(x => x.at + 10000 - Date.now()).filter(t => t > 0);
    if (!delays.length) return;
    const timer = setTimeout(() => prChats.poke(), Math.min(...delays) + 20);
    return () => clearTimeout(timer);
  });
  const on = pickNow(), making = makingNow(), groups = dayGroups(herePromos(), Date.now());
  const nav = useRef<HTMLElement>(null), pill = useRef<HTMLSpanElement>(null);
  useNavSlide(nav, pill, ".st-menu button.on", on);
  const row = (id: string, inner: any, label?: string) => (
    <li key={id}><button data-short={id} class={on === id ? "on" : ""} aria-current={on === id ? "page" : undefined} aria-label={label} onClick={() => promoPick.set(id)}>{inner}</button></li>
  );
  return (
    <nav class="st-nav-in pr-nav" ref={nav} aria-label="Shorts" onKeyDown={navListKey(nav, "[data-short]")}>
      <span class="slide-hi" ref={pill} aria-hidden="true" />
      <ul class="st-menu">
        {row("new", [PLUS, <span>New short</span>])}
        {row("guides", [<svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"><path d="M3 12V4a2 2 0 0 1 2-2h8v12H5a2 2 0 0 1 0-4h8M6 5h4"/></svg>, <span>Style guides</span>])}
        {row("publish", [<svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"><rect x="2" y="3.5" width="12" height="10.5" rx="2"/><path d="M5 2v3m6-3v3M2 7h12"/></svg>, <span>Publish &amp; schedule</span>])}
      </ul>
      <div class="pr-scope">
        <Segmented<typeof filter> cls="seg" label="Filter shorts" value={filter} options={[
          {value:"chat", label:"This chat", off:!current.chat}, {value:"project", label:"This project", off:!current.proj}, {value:"all", label:"All"}
        ]} onPick={value => { scope.set(value); if (pickNow() !== on) promoPick.set("new"); }} />
      </div>
      {error && !loading ? <p class="pr-empty" role="alert">{error} <button class="linkish" onClick={() => loadPromos()}>Retry</button></p>
        : !groups.length && !making.length && <p class="pr-empty">{loading ? "Loading shorts…" : "No shorts here yet."}</p>}
      {making.length > 0 && (
        <div class="st-group"><h3 id="pr-g-making">Making now</h3>
          <ul class="st-menu" role="group" aria-labelledby="pr-g-making">
            {making.map((x) => {
              const p = chats.find((c) => c.id === x.agent), state = chatState(p, x.at).split(" · ")[0], title = p?.name || x.title;
              return row("chat:" + x.agent, [p?.busy ? <span class="pr-spin" aria-hidden="true" /> : <span class="pr-idle" aria-hidden="true" />, <span>{title}</span>, <small class="pr-n">{state}</small>], `${title}: ${state}`);
            })}
          </ul>
        </div>
      )}
      {groups.map(([label, xs], g) => (
        <div class="st-group"><h3 id={"pr-g-" + g}>{label}</h3>
          <ul class="st-menu" role="group" aria-labelledby={"pr-g-" + g}>
            {xs.map((c) => {
              const ok = qualityPassed(c), name = promoName(c);
              return row(c.id, [<img class="pr-thumb" src={promoSrc(c, "cover")} alt="" loading="lazy" />, <span>{name}</span>, ok ? <small class="pr-n">{promoLen(c.duration)}</small> : <small class="pr-n pr-warn">Check</small>], name + (ok ? "" : ": its check found something"));
            })}
          </ul>
        </div>
      ))}
    </nav>
  );
}
