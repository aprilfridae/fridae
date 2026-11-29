/* A tab's outline, shared by the chat bar's pull tab (Head.tsx, hanging down from the line under the top bar), Jump to
   latest (Timeline.tsx, standing up on the message box's top edge) and the Overview's pull-down bar: each side one smooth
   curve out of the line it joins, round into the far edge. `fill` covers the line where the tab joins it (so the line runs round
   the tab); `line` is the outline alone, open along the joined edge. w and h in pixels; up: the tab stands on its line. */
export function tabPaths(w: number, h: number, up = false, at: { dx?: number; dy?: number; k?: number } = {}) {
  /* at: moved by dx, dy; k, how far the tab has grown out of its line (0 to 1: 0 is flat on the line) */
  const dx = at.dx || 0, dy = at.dy || 0, k = at.k === undefined ? 1 : at.k;
  const y = (v: number) => +(dy + (up ? h - v * k : v * k)).toFixed(2), r = (v: number) => +(dx + w - v).toFixed(2), x = (v: number) => +(dx + v).toFixed(2);
  /* each side is one smooth curve, level where it leaves the line and level where it meets the far edge, s across */
  const S = Math.min(14, w / 4), c = S / 2, b = h - 0.5;
  const fill = `M${x(0)} ${y(0)}H${r(0)}V${y(1)}C${r(c)} ${y(1)} ${r(c)} ${y(h)} ${r(S)} ${y(h)}H${x(S)}C${x(c)} ${y(h)} ${x(c)} ${y(1)} ${x(0)} ${y(1)}Z`;
  const line = `M${x(0)} ${y(0.5)}C${x(c)} ${y(0.5)} ${x(c)} ${y(b)} ${x(S)} ${y(b)}H${r(S)}C${r(c)} ${y(b)} ${r(c)} ${y(0.5)} ${r(0)} ${y(0.5)}`;
  /* the flat piece of line the tab stands on, where it leaves the line it joins */
  const base = `M${x(0)} ${y(0.5)}H${r(0)}`;
  return { fill, line, base };
}
/* A tab that can grow into a drawer (the pull tab of PullBar.tsx, which becomes Find in this chat and back): each side
   a hollow curve out of the line it hangs from, straight down, then round into the foot. At the tab's own size (148 by
   16) it is the tab above; taller, its corners grow rounder (7 to 12 pixels), so one outline morphs between the two. */
export function drawerPaths(w: number, h: number, at: { dx?: number; dy?: number } = {}) {
  const dx = at.dx || 0, dy = at.dy || 0, K = 0.5523;
  const r = Math.max(2, Math.min(7 + (h - 16) * 0.2, 12, h / 2 - 0.5, w / 4));
  const X = (v: number) => +(dx + v).toFixed(2), Y = (v: number) => +(dy + v).toFixed(2), R = (v: number) => +(dx + w - v).toFixed(2);
  /* the outline from its left end on the line (t) round its foot (b) to its right end, without the first point */
  const round = (t: number, b: number) =>
    `C${X(r * K)} ${Y(t)} ${X(r)} ${Y(t + r - r * K)} ${X(r)} ${Y(t + r)}V${Y(b - r)}C${X(r)} ${Y(b - r + r * K)} ${X(2 * r - r * K)} ${Y(b)} ${X(2 * r)} ${Y(b)}` +
    `H${R(2 * r)}C${R(2 * r - r * K)} ${Y(b)} ${R(r)} ${Y(b - r + r * K)} ${R(r)} ${Y(b - r)}V${Y(t + r)}C${R(r)} ${Y(t + r - r * K)} ${R(r * K)} ${Y(t)} ${R(0)} ${Y(t)}`;
  /* the same outline from its right end round to its left end: the fill goes round the way the glass's own outline
     does (clockwise), or where the two overlap they cancel out and the page shows through as a thin gap */
  const back = (t: number, b: number) =>
    `C${R(r * K)} ${Y(t)} ${R(r)} ${Y(t + r - r * K)} ${R(r)} ${Y(t + r)}V${Y(b - r)}C${R(r)} ${Y(b - r + r * K)} ${R(2 * r - r * K)} ${Y(b)} ${R(2 * r)} ${Y(b)}` +
    `H${X(2 * r)}C${X(2 * r - r * K)} ${Y(b)} ${X(r)} ${Y(b - r + r * K)} ${X(r)} ${Y(b - r)}V${Y(t + r)}C${X(r)} ${Y(t + r - r * K)} ${X(r * K)} ${Y(t)} ${X(0)} ${Y(t)}`;
  /* fill: the strip of line it hangs from and the drawer; line: its outline, open along that line, left to right */
  const fill = `M${X(0)} ${Y(0)}H${R(0)}V${Y(1)}${back(1, h)}Z`;
  const line = `M${X(0)} ${Y(0.5)}${round(0.5, h - 0.5)}`;
  return { fill, line };
}
/* the outline drawn: the fill in the tab's colour (.f), the line (.s), and standing up, the flat line under it (.b) */
export function TabShape({ w, h, up }: { w: number; h: number; up?: boolean }) {
  const t = tabPaths(w, h, up);
  return <svg class="tab-shape" width={w} height={h} viewBox={`0 0 ${w} ${h}`} aria-hidden="true"><path class="f" d={t.fill} /><path class="s" d={t.line} />{up && <path class="b" d={t.base} />}</svg>;
}
