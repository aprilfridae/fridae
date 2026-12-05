/* A tab's outline, shared by the chat bar's pull tab (PullBar.tsx, hanging down from the line under the top bar, and
   growing into a drawer: Find in this chat, what the chat changed), the Overview's pull-down bar, and Jump to latest
   (Timeline.tsx, standing up on the message box's top edge): each side a hollow curve out of the line it joins,
   straight on, then round into the far edge. At a tab's own size (148 by 16) the curves are 7 pixels; taller, they grow
   rounder (up to 12), so one outline morphs from the tab to a drawer and back.
   `fill` covers the line where the tab joins it (so the line runs round the tab); `line` is the outline alone, open
   along the joined edge, left to right; `base` the flat piece of line it stands on. w and h in pixels.
   at: moved by dx, dy; up: it stands on its line (Jump to latest) rather than hanging from it; k: how far it has grown
   out of its line (0 to 1: 0 is flat on it). */
export function drawerRadius(w: number, h: number) {
  return Math.max(2, Math.min(7 + (h - 16) * 0.2, 12, h / 2 - 0.5, w / 4));
}

export function drawerPaths(w: number, h: number, at: { dx?: number; dy?: number; up?: boolean; k?: number; flushLeft?: boolean } = {}) {
  const dx = at.dx || 0, dy = at.dy || 0, up = !!at.up, k = at.k === undefined ? 1 : at.k, flushLeft = !!at.flushLeft, K = 0.5523;
  const r = drawerRadius(w, h);
  const X = (v: number) => +(dx + v).toFixed(2), R = (v: number) => +(dx + w - v).toFixed(2);
  /* grown k of the way, about the middle of the line it joins (half a pixel in), so its feet stay on that line */
  const Y = (v: number) => +(dy + (up ? h - 0.5 - (v - 0.5) * k : 0.5 + (v - 0.5) * k)).toFixed(2);
  if (flushLeft) {
    /* flush against the left edge (x = dx): straight vertical left wall (no gap or left fillet), rounded bottom-right
       corner and hollow concave fillet on the right side only, flowing smoothly back into the bar's line */
    const rightUp = (t: number, b: number) =>
      `H${R(2 * r)}C${R(2 * r - r * K)} ${Y(b)} ${R(r)} ${Y(b - r + r * K)} ${R(r)} ${Y(b - r)}V${Y(t + r)}C${R(r)} ${Y(t + r - r * K)} ${R(r * K)} ${Y(t)} ${R(0)} ${Y(t)}`;
    const rightDown = (t: number, b: number) =>
      `C${R(r * K)} ${Y(t)} ${R(r)} ${Y(t + r - r * K)} ${R(r)} ${Y(t + r)}V${Y(b - r)}C${R(r)} ${Y(b - r + r * K)} ${R(2 * r - r * K)} ${Y(b)} ${R(2 * r)} ${Y(b)}H${X(0)}`;
    const fill = `M${X(0)} ${Y(0)}H${R(0)}V${Y(1)}${rightDown(1, h)}Z`;
    const line = `M${X(0)} ${Y(h - 0.5)}${rightUp(0.5, h - 0.5)}`;
    const base = `M${X(0)} ${Y(0.5)}H${R(0)}`;
    return { fill, line, base };
  }
  /* the outline from its left end on the line (t) round its foot (b) to its right end, without the first point */
  const round = (t: number, b: number) =>
    `C${X(r * K)} ${Y(t)} ${X(r)} ${Y(t + r - r * K)} ${X(r)} ${Y(t + r)}V${Y(b - r)}C${X(r)} ${Y(b - r + r * K)} ${X(2 * r - r * K)} ${Y(b)} ${X(2 * r)} ${Y(b)}` +
    `H${R(2 * r)}C${R(2 * r - r * K)} ${Y(b)} ${R(r)} ${Y(b - r + r * K)} ${R(r)} ${Y(b - r)}V${Y(t + r)}C${R(r)} ${Y(t + r - r * K)} ${R(r * K)} ${Y(t)} ${R(0)} ${Y(t)}`;
  /* the same outline from its right end round to its left end: the fill goes round the way the glass it is part of
     does (the top bar's clockwise; the message box's, which it stands on upside down, the other way), or where the two
     overlap they cancel out and the page shows through as a thin gap */
  const back = (t: number, b: number) =>
    `C${R(r * K)} ${Y(t)} ${R(r)} ${Y(t + r - r * K)} ${R(r)} ${Y(t + r)}V${Y(b - r)}C${R(r)} ${Y(b - r + r * K)} ${R(2 * r - r * K)} ${Y(b)} ${R(2 * r)} ${Y(b)}` +
    `H${X(2 * r)}C${X(2 * r - r * K)} ${Y(b)} ${X(r)} ${Y(b - r + r * K)} ${X(r)} ${Y(b - r)}V${Y(t + r)}C${X(r)} ${Y(t + r - r * K)} ${X(r * K)} ${Y(t)} ${X(0)} ${Y(t)}`;
  const fill = `M${X(0)} ${Y(0)}H${R(0)}V${Y(1)}${back(1, h)}Z`;
  const line = `M${X(0)} ${Y(0.5)}${round(0.5, h - 0.5)}`;
  const base = `M${X(0)} ${Y(0.5)}H${R(0)}`;
  return { fill, line, base };
}
/* the outline drawn: the fill in the tab's colour (.f), the line (.s), and standing up, the flat line under it (.b) */
export function TabShape({ w, h, up }: { w: number; h: number; up?: boolean }) {
  const t = drawerPaths(w, h, { up });
  return <svg class="tab-shape" width={w} height={h} viewBox={`0 0 ${w} ${h}`} aria-hidden="true"><path class="f" d={t.fill} /><path class="s" d={t.line} />{up && <path class="b" d={t.base} />}</svg>;
}

/* The same hollow-curve outline turned sideways onto the right edge of the window (the Team board in app/board.ts):
   grows leftward from `x = boxW` by `w` pixels over vertical span `h` (centred in `H`), flattening its top and bottom
   fillets cleanly into the viewport edges as `h` reaches `H`. When `foot` is given (`f` > 0), a close tab of height
   `foot.h` and protrusion `foot.w * foot.f` is spliced into the middle of the left edge so the board and its tab are
   one continuous outline and glass shape, just like PullBar's `withFoot`. */
export function sideDrawerPaths(
  w: number,
  h: number,
  H: number,
  boxW: number,
  foot?: { h: number; w: number; f: number },
) {
  const K = 0.5523;
  const clampedH = Math.max(16, Math.min(H, h));
  const y0 = Math.max(0, (H - clampedH) / 2);
  const y1 = Math.min(H, y0 + clampedH);
  const room = Math.max(0, y0);
  const r = Math.max(2, Math.min(7 + (w - 16) * 0.2, 12, w / 2 - 0.5, clampedH / 4));
  const rf = Math.min(r, room);
  const rc = Math.min(r, Math.max(0, room * 1.5));
  const X = (v: number) => +(boxW - v).toFixed(2);
  const Y = (v: number) => +v.toFixed(2);

  const leftEdge = (edgeX: number, yTop: number, yBot: number) => {
    if (!foot || foot.f < 0.01 || yBot - yTop < foot.h + 24) return `V${Y(yBot)}`;
    const f = Math.max(0, Math.min(1, foot.f));
    const fy0 = (H - foot.h) / 2, fy1 = fy0 + foot.h;
    const fr = Math.max(2, Math.min(7, foot.w / 2 - 0.5, foot.h / 4));
    const fx1 = edgeX + fr * f, fx2 = edgeX + (foot.w - fr) * f, fx3 = edgeX + foot.w * f;
    return (
      `V${Y(fy0)}` +
      `C${X(edgeX)} ${Y(fy0 + fr * K)} ${X(edgeX + (fr - fr * K) * f)} ${Y(fy0 + fr)} ${X(fx1)} ${Y(fy0 + fr)}` +
      `H${X(fx2)}` +
      `C${X(edgeX + (foot.w - fr + fr * K) * f)} ${Y(fy0 + fr)} ${X(fx3)} ${Y(fy0 + 2 * fr - fr * K)} ${X(fx3)} ${Y(fy0 + 2 * fr)}` +
      `V${Y(fy1 - 2 * fr)}` +
      `C${X(fx3)} ${Y(fy1 - 2 * fr + fr * K)} ${X(edgeX + (foot.w - fr + fr * K) * f)} ${Y(fy1 - fr)} ${X(fx2)} ${Y(fy1 - fr)}` +
      `H${X(fx1)}` +
      `C${X(edgeX + (fr - fr * K) * f)} ${Y(fy1 - fr)} ${X(edgeX)} ${Y(fy1 - fr * K)} ${X(edgeX)} ${Y(fy1)}` +
      `V${Y(yBot)}`
    );
  };

  const trace = (edgeW: number, topInset: number) => {
    const t0 = y0 + topInset, b0 = y1 - topInset;
    const yTop = t0 + rf + rc, yBot = b0 - rf - rc;
    let d = `M${X(0)} ${Y(t0)}`;
    if (rf > 0.05) d += `C${X(0)} ${Y(t0 + rf * K)} ${X(rf - rf * K)} ${Y(t0 + rf)} ${X(rf)} ${Y(t0 + rf)}`;
    d += `H${X(edgeW - rc)}`;
    if (rc > 0.05) d += `C${X(edgeW - rc + rc * K)} ${Y(t0 + rf)} ${X(edgeW)} ${Y(t0 + rf + rc - rc * K)} ${X(edgeW)} ${Y(yTop)}`;
    d += leftEdge(edgeW, yTop, yBot);
    if (rc > 0.05) d += `C${X(edgeW)} ${Y(b0 - rf - rc + rc * K)} ${X(edgeW - rc + rc * K)} ${Y(b0 - rf)} ${X(edgeW - rc)} ${Y(b0 - rf)}`;
    d += `H${X(rf)}`;
    if (rf > 0.05) d += `C${X(rf - rf * K)} ${Y(b0 - rf)} ${X(0)} ${Y(b0 - rf * K)} ${X(0)} ${Y(b0)}`;
    return d;
  };

  const fill = `${trace(w, 0)}L${X(0)} ${Y(y0)}Z`;
  const lineW = Math.max(1, w - 0.5);
  const line = room < 0.5
    ? `M${X(lineW)} 0${leftEdge(lineW, 0, H)}`
    : trace(lineW, 0.5);
  return { fill, line };
}

/* Purely horizontal right-edge sliding drawer (SideDrawer.tsx): full viewport height `H` at all times
   (zero vertical morphing). `dw` slides from 0 (shut) to panelW (open), while a constant-height curved
   pull tab (`tabW` × `tabH`, centered vertically at `H / 2`) rides seamlessly on its left edge as one
   continuous outline and frosted-glass shape. */
export function sideSlidePaths(
  dw: number,
  H: number,
  boxW: number,
  tabW: number,
  tabH: number,
) {
  const K = 0.5523;
  const th = Math.max(32, Math.min(H, tabH));
  const tw = Math.max(10, tabW);
  const fy0 = (H - th) / 2, fy1 = fy0 + th;
  const fr = Math.max(2, Math.min(7, tw / 2 - 0.5, th / 4));
  const X = (v: number) => +(boxW - v).toFixed(2);
  const Y = (v: number) => +v.toFixed(2);

  const tabBump = (edgeX: number) => {
    const fx1 = edgeX + fr, fx2 = edgeX + tw - fr, fx3 = edgeX + tw;
    return (
      `C${X(edgeX)} ${Y(fy0 + fr * K)} ${X(edgeX + fr - fr * K)} ${Y(fy0 + fr)} ${X(fx1)} ${Y(fy0 + fr)}` +
      `H${X(fx2)}` +
      `C${X(edgeX + tw - fr + fr * K)} ${Y(fy0 + fr)} ${X(fx3)} ${Y(fy0 + 2 * fr - fr * K)} ${X(fx3)} ${Y(fy0 + 2 * fr)}` +
      `V${Y(fy1 - 2 * fr)}` +
      `C${X(fx3)} ${Y(fy1 - 2 * fr + fr * K)} ${X(edgeX + tw - fr + fr * K)} ${Y(fy1 - fr)} ${X(fx2)} ${Y(fy1 - fr)}` +
      `H${X(fx1)}` +
      `C${X(edgeX + fr - fr * K)} ${Y(fy1 - fr)} ${X(edgeX)} ${Y(fy1 - fr * K)} ${X(edgeX)} ${Y(fy1)}`
    );
  };

  if (dw < 0.5) {
    /* Fully shut: only the curved pull tab protrudes from the right edge (no stray vertical line along the viewport edge). */
    const fill = `M${X(0)} ${Y(fy0)}${tabBump(0)}L${X(0)} ${Y(fy0)}Z`;
    const line = `M${X(0.5)} ${Y(fy0)}${tabBump(0.5)}`;
    return { fill, line };
  }
  const fill = `M${X(0)} 0H${X(dw)}V${Y(fy0)}${tabBump(dw)}V${Y(H)}H${X(0)}Z`;
  const edgeLine = Math.max(0.5, dw - 0.5);
  const line = `M${X(edgeLine)} 0V${Y(fy0)}${tabBump(edgeLine)}V${Y(H)}`;
  return { fill, line };
}
