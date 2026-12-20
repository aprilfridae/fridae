/* The Shorts panel's inspector: the open short's player, where it has been sent and how it did there, and the form
   that sends it somewhere new. */
import { useEffect, useRef, useState } from "preact/hooks";
import { useMovie } from "./Delivery";
import { nameOf } from "../remote/route";
import { api } from "../api";
import { host } from "../host";
import { useTrayMotion } from "../sidebar/useTrayMotion";
import { Grow } from "../ui/MorphPane";
import { openSetup, openUsage } from "../windows";
import { usagePick } from "../usage/usage";
import { engagement, fmtCount, fmtRate, SOCIAL } from "../usage/socialStats";
import { connections, schedule } from "./data";
import { chatKnown, hideLocal, lib, libRev, promoLen, promoName, promoSrc, promoWhen, type Card } from "./lib";
import { dayOf, dayTime, postTotals, say, shortsOpen, whenOf, type Posts } from "./library";
import { connectionId, connectionReady, isDraft, platformName, type Schedule } from "./model";
import { voiceLine } from "../chat/shortsPicks";
import { PostForm } from "./PostForm";
import { PlatformIcon } from "./platforms";
import { tts } from "./voice";
import { ago } from "../util";

const IcoPlay = <svg width="10" height="10" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><path d="M4 2.6Q4 1.4 5.1 2L14 7.3Q15 8 14 8.7L5.1 14Q4 14.6 4 13.4Z" /></svg>;
const IcoPause = <svg width="10" height="10" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><rect x="3.5" y="2.5" width="3.2" height="11" rx="1" /><rect x="9.3" y="2.5" width="3.2" height="11" rx="1" /></svg>;
const IcoVol = <svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2.5 6.2h2.4L8.2 3.5v9L4.9 9.8H2.5z" /><path d="M10.8 5.8a3.2 3.2 0 0 1 0 4.4M12.7 4a5.8 5.8 0 0 1 0 8" /></svg>;
const IcoMute = <svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2.5 6.2h2.4L8.2 3.5v9L4.9 9.8H2.5zM11 6l3 4M14 6l-3 4" /></svg>;
const IcoMore = <svg width="16" height="16" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><circle cx="3.5" cy="8" r="1.25" /><circle cx="8" cy="8" r="1.25" /><circle cx="12.5" cy="8" r="1.25" /></svg>;
const IcoOut = <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4.5 2.5h5v5M9.5 2.5L3 9" /></svg>;
const ico = (d: preact.ComponentChildren) => <svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">{d}</svg>;
const IcoDown = ico(<><path d="M8 2.5v8M4.8 7.5 8 10.7l3.2-3.2" /><path d="M3 13.5h10" /></>);
const IcoFolder = ico(<path d="M2 4.6c0-.6.5-1.1 1.1-1.1h2.7l1.4 1.6h5.7c.6 0 1.1.5 1.1 1.1v5.2c0 .6-.5 1.1-1.1 1.1H3.1c-.6 0-1.1-.5-1.1-1.1Z" />);
const IcoChat = ico(<path d="M2.5 4.2c0-.7.5-1.2 1.2-1.2h8.6c.7 0 1.2.5 1.2 1.2v5.6c0 .7-.5 1.2-1.2 1.2H7l-3 2.5V11h-.3c-.7 0-1.2-.5-1.2-1.2Z" />);
const IcoSend = ico(<path d="M13.5 2.5 7 9M13.5 2.5l-4 11L7 9 2.5 6.5Z" />);
const IcoBin = ico(<><path d="M3 4.5h10M6.2 4.5V3h3.6v1.5M4.3 4.5l.6 8.3c0 .4.4.7.8.7h4.6c.4 0 .8-.3.8-.7l.6-8.3" /><path d="M6.7 7v4M9.3 7v4" /></>);
const IcoClose = ico(<path d="M3.5 3.5l9 9m0-9-9 9" />);
const IcoCalendar = ico(<><rect x="2" y="3.5" width="12" height="10.5" rx="2"/><path d="M5 2v3m6-3v3M2 7h12" /></>);
const IcoPerformance = ico(<path d="M3 13V8m5 5V3m5 10V6"/>);
const IcoBack = <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M10 3L5 8l5 5" /></svg>;

/* The clip: tap to play, a scrubber, and sound on or off. */
function Player({ c }: { c: Card }) {
  const movie=useMovie(c);
  const [badMedia, setBadMedia] = useState(false);
  useEffect(()=>setBadMedia(false), [movie.url]);
  const [playing, setPlaying] = useState(false), [muted, setMuted] = useState(false);
  const [cur, setCur] = useState(0), [dur, setDur] = useState(Number(c.duration) || 0);
  const video = useRef<HTMLVideoElement>(null), track = useRef<HTMLDivElement>(null), scrubbing = useRef(false);
  useEffect(() => { setCur(0); setPlaying(false); setDur(Number(c.duration) || 0); }, [c.id, c.mtime]);
  const toggle = () => { const v = video.current; if (!v) return; if (v.paused) void v.play().catch(() => {}); else v.pause(); };
  const seek = (secs: number) => { const v = video.current; if (!v) return; v.currentTime = Math.max(0, Math.min(secs, dur || secs)); setCur(v.currentTime); };
  const scrubAt = (x: number) => { const b = track.current?.getBoundingClientRect(); if (b?.width && dur) seek(Math.max(0, Math.min(1, (x - b.left) / b.width)) * dur); };
  const key = (e: KeyboardEvent) => {
    if (!dur) return;
    const step = e.shiftKey ? 5 : 2;
    if (e.key === "ArrowLeft") { e.preventDefault(); seek(cur - step); }
    else if (e.key === "ArrowRight") { e.preventDefault(); seek(cur + step); }
    else if (e.key === "Home") { e.preventDefault(); seek(0); }
    else if (e.key === "End") { e.preventDefault(); seek(dur); }
    else if (e.key === " " || e.key === "Enter") { e.preventDefault(); toggle(); }
  };
  const pct = dur > 0 ? Math.max(0, Math.min(100, (cur / dur) * 100)) : 0;
  return (
    <div class="movie sh-movie">
      <video ref={video} key={c.id} playsInline loop preload="metadata" src={movie.url || undefined} poster={promoSrc(c, "cover") || undefined} muted={muted}
        onError={()=>setBadMedia(true)} onClick={toggle} onPlay={() => setPlaying(true)} onPause={() => setPlaying(false)} onEnded={() => setPlaying(false)}
        onTimeUpdate={(e) => setCur(e.currentTarget.currentTime)}
        onLoadedMetadata={(e) => { if (Number.isFinite(e.currentTarget.duration)) setDur(e.currentTarget.duration); }} />
      {(!movie.url || movie.error || badMedia) && <span class="sh-loading">{badMedia ? "Can’t play this video here. Use Download in the menu." : movie.error || <span class="pr-spin" aria-label="Loading video"/>}</span>}
      <div class="movie-scrim" aria-hidden="true" />
      <div class="transport">
        <button type="button" class="tr-btn" aria-label={playing ? "Pause" : "Play"} onClick={toggle}>{playing ? IcoPause : IcoPlay}</button>
        <div ref={track} class="tr-track" role="slider" tabIndex={0} aria-label="Playback position" aria-valuemin={0} aria-valuemax={Math.round(dur)} aria-valuenow={Math.round(cur)}
          aria-valuetext={`${promoLen(cur) || "0:00"} of ${promoLen(dur) || "0:00"}`} title={`${promoLen(cur) || "0:00"} / ${promoLen(dur) || "0:00"}`} onKeyDown={key}
          onPointerDown={(e: PointerEvent) => { scrubbing.current = true; (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId); scrubAt(e.clientX); }}
          onPointerMove={(e: PointerEvent) => { if (scrubbing.current) scrubAt(e.clientX); }}
          onPointerUp={(e: PointerEvent) => { scrubbing.current = false; const t = e.currentTarget as HTMLElement; if (t.hasPointerCapture?.(e.pointerId)) t.releasePointerCapture(e.pointerId); }}>
          <i style={{ width: pct + "%" }} />
        </div>
        <button type="button" class="tr-btn" aria-label={muted ? "Turn sound on" : "Mute"} aria-pressed={muted ? "true" : "false"} onClick={() => setMuted((m) => !m)}>{muted ? IcoMute : IcoVol}</button>
      </div>
    </div>
  );
}

/* One account this short went to, or is going to. */
function PostRow({ x }: { x: Schedule }) {
  const account = connections.watch().items.find((a) => connectionId(a) === x.account), busy = schedule.watch().busy;
  const missing = !account, expired = !!account && !connectionReady(account), unready = missing || expired, t = whenOf(x), draft = isDraft(x);
  const sub = x.status === "posted" ? `${draft ? "Draft sent" : "Posted"} ${dayOf(t)}` : x.status === "scheduled" ? dayTime(t) + (draft ? " · Draft" : "")
    : x.status === "posting" ? (draft ? "Sending the draft…" : "Posting now…")
    : missing ? "Account removed" : expired ? "Sign-in expired" : x.error || "Could not post.";
  const cancel = async () => {
    const r = await schedule.request({ action: "cancel", id: x.id });
    if (!r?.ok) { say(r?.error || "Could not cancel schedule."); return; }
    say(`Removed ${x.handle} from the schedule`, async () => {
      const back = await schedule.request({
        action: "schedule", short_id: x.short_id, short_title: x.short_title,
        accounts: [x.account], caption: x.caption || "", title: x.title || "",
        publish_at: x.publish_at, tiktok_mode: x.tiktok_mode || "direct",
        chat_id: x.chat_id || "", video_path: x.video_path || "",
      });
      if (back?.ok) say("Back on the schedule");
      else say(back?.error || "Could not put back on the schedule.");
    });
  };
  const retry = async () => {
    const r = await schedule.request({ action: "retry", id: x.id, short_id: x.short_id });
    if (r?.ok) say(`Posting to ${x.handle} again`);
    else say(r?.error || "Could not retry posting.");
  };
  return (
    <div class={"sh-post " + x.status} data-post={x.id}>
      <span class="wg-mark us-mark"><PlatformIcon id={x.platform} size={15} /></span>
      <span class="us-id"><strong class="us-who">{x.handle}</strong><span class={"us-sub" + (x.status === "failed" ? " warn" : "")} title={x.status === "failed" ? x.error || sub : x.status === "posted" ? dayTime(t) : undefined}>{sub}</span></span>
      <span class="sh-post-act">
        {x.status === "posted" && !draft && <><span class="us-pct" title={`${fmtCount(x.stats?.likes || 0)} likes · ${fmtCount(x.stats?.comments || 0)} comments · ${fmtCount(x.stats?.shares || 0)} shares`}>{fmtCount(x.stats?.views || 0)} views</span>
          {x.url && <a class="icon sh-out" href={x.url} target="_blank" rel="noreferrer" aria-label={`Open on ${platformName(x.platform)}`} title={`Open on ${platformName(x.platform)}`}>{IcoOut}</a>}</>}
        {x.status === "scheduled" && <button type="button" class="pill sm" disabled={busy} onClick={() => void cancel()}>Cancel</button>}
        {x.status === "posting" && <span class="pr-spin" aria-hidden="true" />}
        {x.status === "failed" && (unready ? <button type="button" class="pill sm" onClick={() => { shortsOpen.set(""); openSetup("connections"); }}>{missing ? "Connect" : "Reconnect"}</button>
          : <button type="button" class="pill sm" disabled={busy} onClick={() => void retry()}>Retry</button>)}
      </span>
    </div>
  );
}

const rows = (p: Posts) => [...p.posting, ...p.failed, ...p.scheduled.slice().sort((a, b) => whenOf(a) - whenOf(b)), ...p.posted.slice().sort((a, b) => (b.stats?.views || 0) - (a.stats?.views || 0))];

export function Inspector({ c, posts, preset, details, showDetails, close }: {
  c: Card; posts: Posts; preset: string; details: boolean; showDetails: (on: boolean) => void; close: () => void;
}) {
  const engine = tts.use();
  const [deleting, setDeleting] = useState(false);
  const [tray, setTray] = useState<"closed" | "actions" | "confirm">("closed");
  const [more, setMore] = useState(false), [note, setNote] = useState("");
  const moreBtn = useRef<HTMLButtonElement>(null), formEl = useRef<HTMLDivElement>(null);
  const { renderedTray, trayWrapRef, trayInnerRef } = useTrayMotion(tray, inner =>
    Math.max(100, window.innerHeight - inner.getBoundingClientRect().top - 16), "weighted");
  const menu = tray !== "closed", sure = renderedTray === "confirm";
  useEffect(() => { setTray("closed"); setMore(false); setNote(""); }, [c.id]);
  useEffect(() => {
    if (!menu) return;
    const away = (e: Event) => {
      // WebKit can focus the dialog itself between a button press and its click.
      // Real outside presses are already handled by pointerdown.
      if (e.type === "focusin" && e.target === moreBtn.current?.closest("dialog")) return;
      if (!(e.target as Element).closest?.("#sh-menu, #sh-more")) setTray("closed");
    };
    document.addEventListener("pointerdown", away, true);
    document.addEventListener("focusin", away, true);
    return () => {
      document.removeEventListener("pointerdown", away, true);
      document.removeEventListener("focusin", away, true);
    };
  }, [menu]);
  useEffect(() => {
    if (!menu || renderedTray !== tray) return;
    const first = sure ? ".sh-keep" : "[role=menuitem]";
    trayInnerRef.current?.querySelector<HTMLElement>(first)?.focus({ preventScroll: true });
  }, [tray, renderedTray]);
  const closeMenu = (refocus = true) => {
    setTray("closed");
    if (refocus) moreBtn.current?.focus({ preventScroll: true });
  };
  const menuKey = (e: KeyboardEvent) => {
    if (!menu) return;
    const all = [...(trayInnerRef.current?.querySelectorAll<HTMLElement>("button:not(:disabled)") || [])], i = all.indexOf(e.target as HTMLElement);
    if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); closeMenu(); }
    else if (e.key === "ArrowDown" || e.key === "ArrowUp") { e.preventDefault(); all[(i + (e.key === "ArrowDown" ? 1 : -1) + all.length) % all.length]?.focus(); }
    else if (e.key === "Home" || e.key === "End") { e.preventDefault(); all[e.key === "Home" ? 0 : all.length - 1]?.focus(); }
  };

  const name = promoName(c), state = posts.state, list = rows(posts);
  const live = postTotals(posts.posted), tot = { ...live, posts: posts.posted.length };
  const readOnly=!!(c.delivery || c.remote);
  const toChat=()=>{ closeMenu(false); shortsOpen.set(""); if (c.agent) host.openChatById(c.agent); };
  const download = async () => {
    closeMenu(); setNote("");
    if (readOnly) {
      const link=document.createElement("a");
      link.href=promoSrc(c,"video"); link.download=c.delivery?.relative.split("/").pop() || name+".mp4";
      document.body.append(link); link.click(); link.remove(); return;
    }
    const r = await api("/api/promo", { action: "save", id: c.id }).catch(() => null);
    if (r?.ok) say(r.path ? "Saved to " + r.path : "Saved"); else if (!r?.cancelled) setNote(r?.error || "Could not save the short.");
  };
  const reveal = async () => { closeMenu(); const r = await api("/api/promo", { action: "reveal", id: c.id }).catch(() => null); if (!r?.ok) setNote(r?.error || "The video is no longer there."); };
  const another = () => { closeMenu(false); showDetails(true); setMore(true); requestAnimationFrame(() => formEl.current?.scrollIntoView({ block: "nearest", behavior: "smooth" })); };
  const remove = async () => {
    if (deleting) return;
    setDeleting(true);
    closeMenu(false);
    if (readOnly) {
      setDeleting(false);
      if (!hideLocal(c,true)) {setNote("Could not remove this video on this device.");return;}
      shortsOpen.set("");
      say("Removed “"+name+"” from this device",()=>{if(hideLocal(c,false)) shortsOpen.set(c.id);});
      return;
    }
    const r = await api("/api/promo", { action: "delete", id: c.id }).catch(() => null);
    if (r?.ok === false && r.error === "Unknown action.") {
      const current = await schedule.request();
      setDeleting(false);
      if (current?.ok === false || !Array.isArray(current?.items)) { setNote("Could not check the schedule. Try again."); return; }
      if (current.items.some((x: Schedule) => x.short_id === c.id)) {
        setNote("Update the desktop app to delete this short. No posts were changed.");
        return;
      }
      if (!hideLocal(c, true)) { setNote("Could not remove the short on this device."); return; }
      if (shortsOpen.get() === c.id) shortsOpen.set("");
      say(`Removed “${name}” from this device`, () => {
        if (hideLocal(c, false)) shortsOpen.set(c.id);
        else say("Could not restore the short.");
      });
      return;
    }
    setDeleting(false);
    if (!r?.ok) { setNote(r?.error || "Could not delete the short."); return; }
    lib.get().delete(c.id); libRev.set(libRev.get() + 1); lib.poke(); schedule.refresh();
    if (shortsOpen.get() === c.id) shortsOpen.set("");
    say(`Deleted “${name}”`, async () => {
      const back = await api("/api/promo", { action: "restore", id: c.id }).catch(() => null);
      if (back?.ok) { lib.get().set(c.id, back.card || c); libRev.set(libRev.get() + 1); lib.poke(); schedule.refresh(); shortsOpen.set(c.id); say(`Restored “${name}”`); }
      else say("Could not restore the short.");
    });
  };
  const toStats = () => { shortsOpen.set(""); usagePick.set(SOCIAL); openUsage(); };
  const voice = voiceLine(c.voice_model, engine);
  const made = promoWhen(c);
  const heading = state === "ready" ? "Schedule & post" : state === "posted" ? "Performance" : "Schedule";
  /* one line for where the short stands; the counts live in the list below it */
  const waiting = posts.scheduled.length + posts.posting.length;
  const status = c.delivery ? "Draft" : c.remote ? nameOf(c.remote.machine) : state === "ready" ? "Ready to post"
    : state === "posted" ? "Posted" + (posts.failed.length ? ` · ${posts.failed.length} failed` : waiting ? ` · ${waiting} to come` : "")
    : posts.posting.length ? "Posting now" : posts.failed.length && !posts.scheduled.length ? "Could not post"
    : "Scheduled" + (posts.failed.length ? ` · ${posts.failed.length} failed` : "");
  const others = connections.watch().items.some((a) => connectionReady(a) && !posts.all.some((x) => x.account === connectionId(a) && x.status !== "failed"));

  return (
    <aside class="sh-ins" aria-label={name} data-id={c.id} data-state={state}>
      <header class="sh-ins-head" onKeyDown={menuKey}>
        <div class={"sb-morph sh-capsule" + (menu ? " open" : "")}>
          <div class="sh-caption">
            <button type="button" class="icon sh-return" inert={!details} hidden={!details} aria-label="Back to player" title="Back to player" onClick={() => showDetails(false)}>
              {IcoBack}{!readOnly && <img class="sh-mini" src={promoSrc(c, "cover")} alt="" />}
            </button>
            <div class="sh-ins-title">
              <h2 id="sh-title" title={name}>{name}</h2>
              <p>{[status, promoLen(c.duration), c.revision ? "Rev. " + c.revision : ""].filter(Boolean).join(" · ")}</p>
            </div>
            <div class="sb-acts">
              <div class={"sb-act-hi" + (menu ? " on" : "")} aria-hidden="true" />
              <button type="button" class={"sb-btn" + (menu ? " on" : "")} id="sh-more" ref={moreBtn} aria-label="More actions" title="More actions"
                aria-haspopup="menu" aria-controls="sh-menu" aria-expanded={menu ? "true" : "false"} onClick={() => menu ? closeMenu() : setTray("actions")}>{IcoMore}</button>
            </div>
            <button type="button" class="icon sh-close" aria-label="Close short" title="Close short" onClick={close}>{IcoClose}</button>
          </div>
          <div class="sb-tray-wrap" ref={trayWrapRef} inert={!menu}>
            <div id="sh-menu" class="sb-tray-inner sh-menu" ref={trayInnerRef}>
              {renderedTray !== "closed" && (sure ?
                <div class="sb-view sh-sure" key="confirm" role="alertdialog" aria-labelledby="sh-question">
                  <p id="sh-question">{readOnly ? "Remove “"+name+"” from Shorts on this device?" : "Delete “"+name+"”?"} {posts.scheduled.length ? "Its scheduled posts are cancelled. " : ""}{posts.posted.length ? "Posts already live stay on their accounts." : ""}</p>
                  <div class="act">
                    <button type="button" class="pill sm sh-keep" disabled={deleting} onClick={() => setTray("actions")}>Keep</button>
                    <button type="button" class="pill sm danger" disabled={deleting} onClick={() => void remove()}>{readOnly ? "Remove" : "Delete"}</button>
                  </div>
                </div> :
                <div class="sb-view" key="actions" role="menu" aria-label={"Actions for " + name}>
                  <div class="pm-top-row">
                    <button type="button" class="pm-add-pill" role="menuitem" onClick={() => void download()}>{IcoDown}<span>Download</span></button>
                    {!readOnly && <button type="button" class="pm-all-btn" role="menuitem" onClick={() => void reveal()}>{IcoFolder}<span>Show in folder</span></button>}
                  </div>
                  {!readOnly && chatKnown(c.agent) && <button type="button" class="pa-act" role="menuitem" onClick={toChat}>{IcoChat}<span>Open chat</span></button>}
                  {!readOnly && state !== "ready" && <button type="button" class="pa-act" role="menuitem" disabled={!others} title={others ? undefined : "It is on every connected account"} onClick={another}>{IcoSend}<span>Post to another account</span></button>}
                  <button type="button" class="pa-act danger sh-danger" role="menuitem" onClick={() => setTray("confirm")}>{IcoBin}<span>{readOnly ? "Remove…" : "Delete…"}</span></button>
                </div>)}
            </div>
          </div>
        </div>
      </header>
      <div class="sh-ins-body" key={c.id}>
        <div class="sh-watch" hidden={details} inert={details}>
          <Player c={c} />
          {readOnly ? <button type="button" class="pill sh-action" onClick={chatKnown(c.agent) ? toChat : download}>
            {chatKnown(c.agent) ? <>{IcoChat}Open chat</> : <>{IcoDown}Download</>}
          </button> : <button type="button" class={"pill sh-action" + (state === "ready" ? " main" : "")} onClick={() => showDetails(true)}>
            {state === "posted" ? IcoPerformance : IcoCalendar}
            {state === "ready" ? "Schedule & post" : state === "posted" ? "View performance" : "View schedule"}
          </button>}
        </div>
        {note && <p class="r-note warn" role="alert">{note}</p>}
        {!readOnly && <section class="sh-sec sh-info" hidden={!details} inert={!details}>
          <div class="st-sec-head"><h2>{heading}</h2>
            {state === "posted" && <div class="st-sec-act"><button type="button" class="us-sec-link" onClick={toStats}>Open in Stats</button></div>}
          </div>
          {state === "ready" ? <div class="sg sh-box-in"><PostForm card={c} posts={posts} preset={preset} /></div> : <>
            <div class="sg">
              {state === "posted" && <dl class="sh-stats">
                <div><dt>Views</dt><dd>{fmtCount(tot.views)}</dd></div>
                <div><dt>Likes</dt><dd>{fmtCount(tot.likes)}</dd></div>
                <div><dt>Comments</dt><dd>{fmtCount(tot.comments)}</dd></div>
                <div><dt>Shares</dt><dd>{fmtCount(tot.shares)}</dd></div>
                <div><dt>Engagement</dt><dd>{fmtRate(engagement(tot))}</dd></div>
                <div><dt>Posts</dt><dd>{tot.posts}</dd></div>
              </dl>}
              <div class="sh-posts">{list.map((x) => <PostRow key={x.id} x={x} />)}</div>
            </div>
            <div ref={formEl}>
              <Grow open={more} cls="sh-grow">
                <div class="sh-again">
                  <div class="st-sec-head"><h2>Post to another account</h2><div class="st-sec-act"><button type="button" class="us-sec-link" onClick={() => setMore(false)}>Close</button></div></div>
                  <div class="sg sh-box-in"><PostForm card={c} posts={posts} preset={preset} onDone={() => setMore(false)} /></div>
                </div>
              </Grow>
              {!more && others && <button type="button" class="pill sh-another" onClick={() => setMore(true)}>Post to another account</button>}
            </div>
          </>}
          <div class="sh-facts">
            <span>{voice}</span>
            <span>{c.guide_name || "Freeform"}</span>
            {made > 0 && <span>Made {ago(made / 1000)}</span>}
          </div>
        </section>}
      </div>
    </aside>
  );
}
