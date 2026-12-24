import type { ComponentChildren, RefObject } from "preact";
import { useLayoutEffect, useRef, useState } from "preact/hooks";
import { useBack } from "../phone/nav";
import { usePull } from "../phone/touch";
import { shortsOpen } from "./library";
import { stroke } from "../ui/icons";
import { clamp, halt, still } from "../util";

type Props = {
  id: string;
  root: RefObject<HTMLDivElement>;
  step?: (offset: number) => void;
  notice: ComponentChildren;
  children: (details: boolean, showDetails: (on: boolean) => void, close: () => void) => ComponentChildren;
};

const arrow = stroke(17, 16, 1.5, "m9.75 3.25-4.5 4.75 4.5 4.75");
const enter = { duration: 340, easing: "cubic-bezier(.36,0,.32,1)" };
const exit = { duration: 245, easing: "cubic-bezier(.34,0,.3,1)" };

// Scale the whole player around the movie. At progress zero the movie, not
// the outer frame, must exactly cover the tile. Keep the grid in place.
function playerMotion(d: HTMLDialogElement, origin?: DOMRect, closing = false) {
  const stage = d.querySelector<HTMLElement>(".sh-stage")!;
  const frame = stage.getBoundingClientRect();
  const movie = stage.querySelector<HTMLElement>(".sh-movie")!.getBoundingClientRect();
  const timing: KeyframeAnimationOptions = { ...(closing ? exit : enter), fill: closing ? "forwards" : "backwards" };
  const frames = (a: Keyframe, b: Keyframe) => closing ? [b, a] : [a, b];
  const bar = document.getElementById("top")?.getBoundingClientRect();
  const edge = bar ? Math.max(0, bar.bottom) : 0;
  // A deep link or arrow navigation can point to a tile outside the viewport.
  if (!origin?.width || !movie.width || origin.bottom <= edge || origin.top >= innerHeight) {
    return [d.animate(frames({ opacity: 0 }, { opacity: 1 }), timing)];
  }
  const sx = origin.width / movie.width, sy = origin.height / movie.height;
  const x = origin.x - frame.x - (movie.x - frame.x) * sx;
  const y = origin.y - frame.y - (movie.y - frame.y) * sy;
  const start = { transform: `translate(${x}px,${y}px) scale(${sx},${sy})` };
  const ends = frames(start, { transform: "none" });
  let path = ends;
  if (edge > 0 && frame.top + y < edge) {
    // A modal is above the frosted toolbar even when its source tile is below it.
    // Keep the crop fixed in viewport space near the grid, then lift it as the
    // backdrop takes over. The stage scales around its top left, so convert each
    // sample to local pixels. Negative side insets leave the arrows and shadow free.
    const steps = 24;
    path = Array.from({ length: steps + 1 }, (_, i) => {
      const p = closing ? 1 - i / steps : i / steps;
      const t = Math.max(0, 2 * p - 1);
      const boundary = edge * (1 - t * t * (3 - 2 * t));
      const top = frame.top + y * (1 - p);
      const inset = (boundary - top) / (sy + (1 - sy) * p);
      // Only the endpoints specify a transform, keeping it in sync with the controls.
      const endpoint = i === 0 ? ends[0] : i === steps ? ends[1] : {};
      return { ...endpoint, clipPath: `inset(${inset}px -200px -200px)` };
    });
  }
  const parts = d.querySelectorAll(".sh-dim, .sh-surface, .sh-ins-head, .sh-action, .sh-prev, .sh-next, .transport, .movie-scrim");
  // All effects are created in one frame, on the same document timeline.
  return [
    stage.animate(path, timing),
    ...Array.from(parts, part => part.animate(frames({ opacity: 0 }, { opacity: 1 }), timing)),
  ];
}

// Keep both faces of the card in the same coordinate system. Only the new
// face participates in layout. The old one is inert until the handoff ends.
function measure(d: HTMLDialogElement, details: boolean) {
  const box = (s: string) => d.querySelector(s)!.getBoundingClientRect();
  return {
    frame: box(".sh-surface"), title: box(".sh-ins-title"), right: box(".sh-close"),
    face: box(details ? ".sh-info" : ".sh-watch"),
    media: box(details ? ".sh-mini" : ".sh-movie"),
  };
}

type Origin = { layout: ReturnType<typeof measure>; progress: number };

function changeFace(d: HTMLDialogElement, origin: Origin, details: boolean) {
  const { layout: was, progress } = origin;
  const node = (s: string) => d.querySelector<HTMLElement>(s)!;
  const now = measure(d, details);
  const end = now.frame;
  const leaving = node(details ? ".sh-watch" : ".sh-info");
  const style = leaving.style;
  leaving.classList.add("sh-leaving");
  style.left = (was.face.x - end.x) + "px";
  style.top = (was.face.y - end.y) + "px";
  style.width = was.face.width + "px";

  const movie = node(".sh-movie"), info = node(".sh-info");
  const movieRect = movie.getBoundingClientRect(), form = info.getBoundingClientRect();
  const back = node(".sh-return");
  if (!details) back.classList.add("sh-leaving");
  const mini = node(".sh-mini"), miniRect = mini.getBoundingClientRect();
  const target = details ? 1 : 0;
  const duration = (details ? 410 : 375) * Math.sqrt(Math.abs(target-progress));
  const settings = { duration, easing: "cubic-bezier(.33,.055,.2,1)" };
  const animations: Animation[] = [];
  const run = (el: Element, frames: Keyframe[]) => animations.push(el.animate(frames, settings));
  const shift = (x: number, y: number) => `translate(${x}px,${y}px)`;
  const player = details ? was : now, panel = details ? now : was;
  const lerp = (a: number, b: number, p: number) => a + (b-a)*p;
  // Each effect follows one coordinate from player (0) to details (1).
  // Retarget from the visible point if Back is pressed during the transition.
  const points = Array.from({ length: 33 }, (_, i) => lerp(progress, target, i / 32));
  const track = (el: Element, fn: (p: number) => Keyframe) => run(el, points.map(fn));
  const frameAt = (p: number) => {
    const a = player.frame, b = panel.frame;
    const x = lerp(a.x,b.x,p), y = lerp(a.y,b.y,p);
    return { transform: shift(x-end.x, y-end.y) + ` scale(${lerp(a.width,b.width,p)/end.width},${lerp(a.height,b.height,p)/end.height})` };
  };
  run(node(".sh-surface"), [frameAt(progress), frameAt(target)]);
  const smooth = (p: number) => {
    const q = clamp(p);
    return q*q*(3-2*q);
  };
  const left = (p: number) => lerp(player.frame.left, panel.frame.left, p);
  const title = details ? panel.title : player.title;
  track(node(".sh-ins-title"), p => ({
    transform: shift(left(p) + lerp(player.title.left-player.frame.left,
      panel.title.left-panel.frame.left, smooth(p/.84)) - title.left,
      lerp(player.title.top, panel.title.top, p) - title.top),
  }));
  const controlsAt = (p: number) => ({
    transform: shift((panel.right.x-player.right.x)*(p-target), (panel.right.y-player.right.y)*(p-target)),
  });
  for (const el of d.querySelectorAll(".sh-caption .sb-acts, .sh-close")) run(el, [controlsAt(progress), controlsAt(target)]);

  const movieAt = (p: number) => {
    const a = player.media, b = panel.media;
    const lift = smooth((p-.76)/.24);
    const top = lerp(player.frame.top, panel.frame.top, p);
    const y = top + lerp(a.top - player.frame.top, b.top - panel.frame.top, lift);
    // Keep a broad picture at first. Crop vertically while it folds away
    // instead of stretching the image or leaving half the player empty.
    const q = smooth((p-.23)/.61);
    const width = lerp(a.width, b.width, q);
    const height = Math.min(width * a.height / a.width, lerp(a.height, b.height, 1-(1-p)**1.26));
    // Reach the thumbnail width before crossing into the title row.
    const x = left(p) + lerp(a.left-player.frame.left, b.left-panel.frame.left, q);
    return new DOMRect(x, y, width, height);
  };
  track(movie, p => {
    const box = movieAt(p);
    const scale = box.width / movieRect.width;
    const crop = Math.max(0,(movieRect.height - box.height / scale) / 2);
    const radius = lerp(12,4,p) / scale;
    return {
      transform: shift(box.x-movieRect.x, box.y-movieRect.y - crop*scale) + ` scale(${scale})`,
      clipPath: `inset(${crop}px 0px round ${radius}px)`, opacity: Math.min(1,(1-p)*20),
    };
  });
  track(back, p => ({
    transform: shift(panel.media.x-miniRect.x + (player.frame.x-panel.frame.x)*(1-p),
      panel.media.y-miniRect.y + (player.frame.y-panel.frame.y)*(1-p)),
  }));
  track(mini, p => ({ opacity: Math.max(0, (p-.95)*20) }));
  track(node(".sh-return svg"), p => ({ opacity: p }));
  // The top of the form rides the lower edge of the picture.
  track(info, p => {
    const y = Math.max(movieAt(p).bottom + 8, lerp(player.frame.top + 65, panel.face.top, p));
    // Reserve the button row until the last trace of the label is gone.
    const bottom = lerp(player.frame.bottom, panel.frame.bottom, p) - 48*(1-smooth((p-.29)/.22));
    const scale = Math.min(1, lerp(player.frame.width / panel.frame.width, 1, p));
    return { opacity: Math.min(1, p*1.45), transform: shift(0, y-form.top) + ` scale(${scale})`,
      clipPath: `inset(0px 0px ${Math.max(0, form.height-(bottom-y-8)/scale)}px 0px)` };
  });
  const button = node(".sh-action");
  track(button, p => ({ opacity: Math.max(0,1-p*3.5), transform: shift(0,(panel.frame.bottom-player.frame.bottom)*p+8*p) }));
  for (const el of d.querySelectorAll(".transport, .movie-scrim")) {
    track(el, p => ({ opacity: Math.max(0, 1-p*2.8) }));
  }
  for (const arrow of d.querySelectorAll(".sh-prev, .sh-next")) {
    const sign = arrow.matches(".sh-prev") ? -1 : 1;
    const x = sign * (player.frame.width-end.width)/2;
    const phone = matchMedia("(max-width: 588px)").matches;
    const y = phone ? player.frame.bottom-end.bottom : 0;
    track(arrow, p => ({ opacity: Math.max(0, 1-p*3), transform: shift(x + sign * Math.min(8, p * 25),y) }));
  }
  const clear = () => {
    leaving.classList.remove("sh-leaving");
    back.classList.remove("sh-leaving");
    style.removeProperty("left"); style.removeProperty("top"); style.removeProperty("width");
  };
  // Clear before the next paint, including when a user reverses mid-flight.
  let current = true;
  animations[0].finished.then(() => { if (current) clear(); }, () => {});
  const cancel = () => {
    current = false;
    animations.forEach(a => a.cancel());
    clear();
  };
  const interrupted = (): Origin | null => {
    const effect = animations[0].effect!;
    const fraction = effect.getComputedTiming().progress;
    return fraction == null ? null : { layout: now, progress: lerp(progress, target, fraction) };
  };
  return { animations, cancel, interrupted };
}

export function Focus({ id, root, step, notice, children }: Props) {
  const ref = useRef<HTMLDialogElement>(null);
  const [details, setDetails] = useState(false);
  const before = useRef<Origin | null>(null);
  const direction = useRef(1);
  const next = (by: number) => {
    if (closing.current || details) return;
    direction.current = by;
    step?.(by);
  };
  const opening = useRef<Animation[]>([]);
  const resizing = useRef<ReturnType<typeof changeFace> | null>(null);
  const closing = useRef(false);
  const current = useRef(id);
  const tile = () => root.current?.querySelector<HTMLElement>(`.sh-tile[data-id="${CSS.escape(id)}"]`);
  const showDetails = (on: boolean) => {
    if (details === on || closing.current) return;
    before.current = resizing.current?.interrupted() ??
      (ref.current && { layout: measure(ref.current, details), progress: details ? 1 : 0 });
    ref.current?.querySelector("video")?.pause();
    setDetails(on);
  };
  useLayoutEffect(() => {
    const d = ref.current!;
    d.showModal();
    return () => { opening.current.forEach(a => a.cancel()); d.close(); };
  }, []);
  useLayoutEffect(() => {
    const d = ref.current!;
    const switching = current.current !== id;
    current.current = id;
    opening.current.forEach(a => a.cancel());
    opening.current = [];
    const resize = resizing.current;
    if (resize) {
      resize.cancel();
      resizing.current = null;
    }
    d.scrollTop = 0;
    if (!still()) {
      if (switching) {
        const slide = direction.current * 24;
        for (const el of d.querySelectorAll(".sh-movie video, .sh-ins-title")) {
          el.animate([{ opacity: .35, transform: `translateX(${slide}px)` }, { opacity: 1, transform: "none" }],
            { duration: 290, easing: enter.easing });
        }
      } else if (before.current) {
        resizing.current = changeFace(d, before.current, details);
      } else {
        opening.current = playerMotion(d, tile()?.querySelector(".sh-cover")?.getBoundingClientRect());
      }
    }
    before.current = null;
    d.querySelector<HTMLElement>(details ? ".sh-return" : ".sh-close")?.focus({ preventScroll: true });
  }, [id, details]);

  const close = () => {
    const d = ref.current;
    if (!d || closing.current) return;
    closing.current = true;
    const target = tile();
    const finish = () => {
      if (!d.isConnected || shortsOpen.get() !== id) return;
      d.close();
      shortsOpen.set("");
      target?.focus({ preventScroll: true });
    };
    if (still()) return finish();
    d.querySelector("video")?.pause();
    d.classList.add("leaving");
    const active = opening.current;
    if (active.some(a => a.playState === "running")) {
      // Escape during the zoom retraces only the distance already covered.
      if (!active[0].currentTime) return finish();
      active.forEach(a => a.reverse());
      active[0].finished.then(finish, finish);
      return;
    }
    const rect = target?.querySelector(".sh-cover")?.getBoundingClientRect();
    const busy = resizing.current?.animations.some(a => a.playState === "running");
    const [motion] = playerMotion(d, busy ? undefined : rect, true);
    motion.finished.then(finish, finish);
  };
  /* a phone's back, or a finger that pulls it down: from its details to the player, from there to the shelf */
  const stage = useRef<HTMLDivElement>(null), put = (px: number, ms = 0) => { const el = stage.current; if (el) { el.style.transition = ms ? `translate ${ms}ms ${enter.easing}` : "none"; el.style.translate = px ? `0 ${px}px` : ""; } };
  useBack(true, close);
  useBack(details, () => showDetails(false));
  usePull(ref, true, { by: put, done: (away) => { if (away && !details) { close(); return; } put(0, still() ? 0 : 220); if (away) showDetails(false); } });
  const keyboard = (e: KeyboardEvent) => {
    if (e.defaultPrevented || e.isComposing) return;
    if (e.key === "Escape") {
      halt(e);
      if (details) showDetails(false); else close();
    } else if (step && !closing.current && !(e.target as Element).closest(".sh-capsule.open, [role=slider]")) {
      if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
        e.preventDefault(); next(e.key === "ArrowLeft" ? -1 : 1);
      }
    }
  };
  return (
    <dialog class={"sh-focus" + (details ? " details" : "")} ref={ref} aria-labelledby="sh-title"
      onCancel={e => { e.preventDefault(); details ? showDetails(false) : close(); }} onKeyDown={keyboard}
      onClick={e => { if (e.target === e.currentTarget) close(); }}>
      <div class="sh-dim" aria-hidden="true" />
      <div class="sh-stage" ref={stage}>
        <div class="sh-surface" aria-hidden="true" />
        {children(details, showDetails, close)}
        {step && <>
          <button type="button" class="icon sh-prev" inert={details} aria-label="Previous short" onClick={() => next(-1)}>{arrow}</button>
          <button type="button" class="icon sh-next" inert={details} aria-label="Next short" onClick={() => next(1)}>{arrow}</button>
        </>}
      </div>
      {notice}
    </dialog>
  );
}
