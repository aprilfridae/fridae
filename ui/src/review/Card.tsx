/* Review cards: approve/request-changes decisions, user to-do cards, media items, and two-column ItemsBox. */
import { useRef } from "preact/hooks";
import { useExits } from "../ui/useExits";
import { CardFold } from "../chat/CardFold";
import { fresh } from "../chat/chatStore";
import { api } from "../api";
import { store } from "../store";
import { zoom } from "./Lightbox";
import { isClip, mediaUrl, useKept, type Answer, type Kept, type Thing } from "./model";

const Tick = <svg class="b-ico tick" width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2.5 7.4 5.6 10.4 11.5 3.8" pathLength="1" /></svg>;
const Pencil = <svg class="b-ico pen" width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9.6 2.2a1.4 1.4 0 0 1 2 2L5 10.8l-2.8.8.8-2.8z" /><path d="M8.4 3.4l2 2" /></svg>;

type Keep = (patch: Partial<Kept>) => void;
async function submit(keep: Keep, url: string, body: object, id: string, said: string, onAnswered: Answer, fallback = "That did not work.", after?: () => void) {
  keep({ busy: true, err: "" });
  let r: any; try { r = await api(url, body); } catch { r = { ok: false, error: "Could not reach the app." }; }
  if (!r?.ok) { keep({ busy: false, err: r?.error || fallback }); return; }
  onAnswered(id, said);
  after?.();
}

function Decide({ thing, kept, keep, onAnswered }: { thing: Thing; kept: Kept; keep: Keep; onAnswered: Answer }) {
  const it = thing.item!, title = it.title || "Untitled";
  const input = useRef<HTMLInputElement>(null), ask = useRef<HTMLButtonElement>(null);
  const toggle = () => {
    const el = input.current!, open = !kept.open;
    if (open) { (el.parentElement as HTMLElement).hidden = false; el.focus(); }
    keep({ open });
  };
  const decide = (body: object, said: string) => submit(keep, "/api/review", { path: thing.path, id: it.id, ...body }, it.id, said, onAnswered);
  const sendChange = () => {
    const note = kept.note.trim();
    if (!note) { input.current!.focus(); keep({ err: "Say what to change." }); return; }
    decide({ action: "change", note }, "Changes asked for: " + note);
  };
  return (
    <>
      <h4 title={it.summary || ""}>{title}</h4>
      <div class="act">
        <button class="pill main rv-yes" disabled={kept.busy} onClick={() => decide({ action: "approve" }, "Approved: " + title)}>{Tick}<span>Approve</span></button>
        <button class="pill rv-ask" aria-expanded={kept.open ? "true" : "false"} ref={ask} onClick={toggle}>{Pencil}<span>Ask for changes</span></button>
        <button class="pill quiet rv-later" disabled={kept.busy} title="The AI carries on without it, says what it assumed, and doesn't ask again" onClick={() => decide({ action: "not_now" }, "Not right now: " + title)}>Not right now</button>
      </div>
      <div class="rv-change" hidden={!kept.open}>
        <input class="field" type="text" maxLength={600} placeholder="What should change?" aria-label="What should change" ref={input} value={kept.note}
          onInput={(e) => keep({ note: (e.target as HTMLInputElement).value, err: "" })}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); sendChange(); }
            else if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); ask.current!.focus(); keep({ note: "", open: false }); }
          }} />
        <button class="pill" disabled={kept.busy || !kept.note.trim()} onClick={sendChange}>Send</button>
      </div>
    </>
  );
}

function ReviewItem({ thing, flash, onAnswered, onExit }: { onExit?: (e: AnimationEvent) => void; thing: Thing; flash: boolean; onAnswered: Answer }) {
  const [kept, keep] = useKept(thing.key), it = thing.item, c = thing.need, r = thing.media.length ? store.get().review[thing.path] : null;
  const cls = "rv-item rv-card" + (thing.said !== null ? " done" : "") + (flash ? " flash" : "");
  return (
    <CardFold onExit={onExit} face={thing.said === null ? "open" : "done"} arrive={fresh(kept.born)}>
      <div class={cls} data-id={thing.id}>
        {thing.said !== null ? <div class="rv-said">{thing.said}</div> : <>
          {thing.media.length > 0 && it && r && (
            <div class={"rv-media" + (thing.media.length > 1 ? " many" : "")}>
              {thing.media.map((f) => {
                const src = mediaUrl(r, it.id, f);
                return isClip(f) ? <video key={f} controls playsInline preload="none" src={src} />
                  : <button key={f} aria-label={"See " + f + " large"} onClick={(e) => zoom(src, thing.pics, e.currentTarget as HTMLElement)}><img alt="" loading="lazy" decoding="async" src={src} /></button>;
              })}
            </div>
          )}
          {it ? <Decide thing={thing} kept={kept} keep={keep} onAnswered={onAnswered} /> : c && (
            <>
              <h4 title={c.note || ""}>{c.title || ""}</h4>
              <div class="act">
                <button class="pill main rv-yes" disabled={kept.busy} onClick={() => submit(keep, "/api/board", { path: thing.path, action: "move", id: c.id, column: "done" }, c.id, "Done: " + (c.title || ""), onAnswered, "Could not move the card.", () => { if (thing.path && c.title) api("/api/review", { path: thing.path, action: "needs_done", title: c.title }).catch(() => {}); })}>{Tick}<span>Done</span></button>
                <button class="pill quiet rv-later" disabled={kept.busy} title="It stays on the board as a to-do, and the AI carries on with other work" onClick={() => submit(keep, "/api/review", { path: thing.path, action: "later", title: c.title || "" }, c.id, "Do later: " + (c.title || ""), onAnswered)}>Do later</button>
              </div>
            </>
          )}
          <p class="rv-err">{kept.err || null}</p>
        </>}
      </div>
    </CardFold>
  );
}

export function ItemsBox({ things, flash, onAnswered }: { things: Thing[]; flash: string; onAnswered: Answer }) {
  const shown = useExits(things, (t) => t.key);
  const pics = shown.filter((t) => t.item.media.length), plain = shown.filter((t) => !t.item.media.length);
  return (
    <div class={"rv-items" + (pics.length && plain.length ? " two" : "")} hidden={!things.length}>
      {[pics, plain].map((col, idx) => (
        <div class="rv-col" key={idx} hidden={!col.length}>
          {col.map(({ item: t, onExit }) => <ReviewItem key={t.key} onExit={onExit} thing={t} flash={flash === t.key} onAnswered={onAnswered} />)}
        </div>
      ))}
    </div>
  );
}
