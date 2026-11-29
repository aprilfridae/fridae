/* A tab's outline, shared by the chat bar's pull tab (PullBar.tsx, hanging down from the line under the top bar, and
   growing into a drawer: Find in this chat, what the chat changed), the Overview's pull-down bar, and Jump to latest
   (Timeline.tsx, standing up on the message box's top edge): each side a hollow curve out of the line it joins,
   straight on, then round into the far edge. At a tab's own size (148 by 16) the curves are 7 pixels; taller, they grow
   rounder (up to 12), so one outline morphs from the tab to a drawer and back.
   `fill` covers the line where the tab joins it (so the line runs round the tab); `line` is the outline alone, open
   along the joined edge, left to right; `base` the flat piece of line it stands on. w and h in pixels.
   at: moved by dx, dy; up: it stands on its line (Jump to latest) rather than hanging from it; k: how far it has grown
   out of its line (0 to 1: 0 is flat on it). */
export function drawerPaths(w: number, h: number, at: { dx?: number; dy?: number; up?: boolean; k?: number } = {}) {
  const dx = at.dx || 0, dy = at.dy || 0, up = !!at.up, k = at.k === undefined ? 1 : at.k, K = 0.5523;
  const r = Math.max(2, Math.min(7 + (h - 16) * 0.2, 12, h / 2 - 0.5, w / 4));
  const X = (v: number) => +(dx + v).toFixed(2), R = (v: number) => +(dx + w - v).toFixed(2);
  /* grown k of the way, about the middle of the line it joins (half a pixel in), so its feet stay on that line */
  const Y = (v: number) => +(dy + (up ? h - 0.5 - (v - 0.5) * k : 0.5 + (v - 0.5) * k)).toFixed(2);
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
