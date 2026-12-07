const K = 0.5523;

export function drawerRadius(w: number, h: number) {
  return Math.max(2, Math.min(7 + (h - 16) * 0.2, 12, h / 2 - 0.5, w / 4));
}

export function drawerPaths(w: number, h: number, at: { dx?: number; dy?: number; up?: boolean; k?: number; flushLeft?: boolean } = {}) {
  const dx = at.dx || 0, dy = at.dy || 0, up = !!at.up, k = at.k ?? 1, flushLeft = !!at.flushLeft;
  const r = drawerRadius(w, h);
  const X = (v: number) => +(dx + v).toFixed(2), R = (v: number) => +(dx + w - v).toFixed(2);
  const Y = (v: number) => +(dy + (up ? h - 0.5 - (v - 0.5) * k : 0.5 + (v - 0.5) * k)).toFixed(2);
  const base = `M${X(0)} ${Y(0.5)}H${R(0)}`;

  const sideDown = (A: (v: number) => number, t: number, b: number) =>
    `C${A(r * K)} ${Y(t)} ${A(r)} ${Y(t + r - r * K)} ${A(r)} ${Y(t + r)}V${Y(b - r)}C${A(r)} ${Y(b - r + r * K)} ${A(2 * r - r * K)} ${Y(b)} ${A(2 * r)} ${Y(b)}`;
  const sideUp = (A: (v: number) => number, t: number, b: number) =>
    `H${A(2 * r)}C${A(2 * r - r * K)} ${Y(b)} ${A(r)} ${Y(b - r + r * K)} ${A(r)} ${Y(b - r)}V${Y(t + r)}C${A(r)} ${Y(t + r - r * K)} ${A(r * K)} ${Y(t)} ${A(0)} ${Y(t)}`;

  if (flushLeft) {
    return {
      fill: `M${X(0)} ${Y(0)}H${R(0)}V${Y(1)}${sideDown(R, 1, h)}H${X(0)}Z`,
      line: `M${X(0)} ${Y(h - 0.5)}${sideUp(R, 0.5, h - 0.5)}`,
      base,
    };
  }
  return {
    fill: `M${X(0)} ${Y(0)}H${R(0)}V${Y(1)}${sideDown(R, 1, h)}${sideUp(X, 1, h)}Z`,
    line: `M${X(0)} ${Y(0.5)}${sideDown(X, 0.5, h - 0.5)}${sideUp(R, 0.5, h - 0.5)}`,
    base,
  };
}

export function TabShape({ w, h, up }: { w: number; h: number; up?: boolean }) {
  const t = drawerPaths(w, h, { up });
  return (
    <svg class="tab-shape" width={w} height={h} viewBox={`0 0 ${w} ${h}`} aria-hidden="true">
      <path class="f" d={t.fill} />
      <path class="s" d={t.line} />
      {up && <path class="b" d={t.base} />}
    </svg>
  );
}

/* Curved leftward protrusion spliced into a vertical edge at x = boxW - edgeX (shared by sideDrawerPaths & sideSlidePaths). */
function sideTabBump(edgeX: number, fy0: number, fy1: number, tw: number, fr: number, f: number, X: (v: number) => number, Y: (v: number) => number) {
  const fx1 = edgeX + fr * f, fx2 = edgeX + (tw - fr) * f, fx3 = edgeX + tw * f;
  const cxA = X(edgeX + (fr - fr * K) * f), cxB = X(edgeX + (tw - fr + fr * K) * f);
  return (
    `C${X(edgeX)} ${Y(fy0 + fr * K)} ${cxA} ${Y(fy0 + fr)} ${X(fx1)} ${Y(fy0 + fr)}` +
    `H${X(fx2)}C${cxB} ${Y(fy0 + fr)} ${X(fx3)} ${Y(fy0 + 2 * fr - fr * K)} ${X(fx3)} ${Y(fy0 + 2 * fr)}` +
    `V${Y(fy1 - 2 * fr)}C${X(fx3)} ${Y(fy1 - 2 * fr + fr * K)} ${cxB} ${Y(fy1 - fr)} ${X(fx2)} ${Y(fy1 - fr)}` +
    `H${X(fx1)}C${cxA} ${Y(fy1 - fr)} ${X(edgeX)} ${Y(fy1 - fr * K)} ${X(edgeX)} ${Y(fy1)}`
  );
}

export function sideDrawerPaths(w: number, h: number, H: number, boxW: number, foot?: { h: number; w: number; f: number }) {
  const clampedH = Math.max(16, Math.min(H, h)), y0 = Math.max(0, (H - clampedH) / 2), y1 = Math.min(H, y0 + clampedH);
  const room = Math.max(0, y0), r = Math.max(2, Math.min(7 + (w - 16) * 0.2, 12, w / 2 - 0.5, clampedH / 4));
  const rf = Math.min(r, room), rc = Math.min(r, Math.max(0, room * 1.5));
  const X = (v: number) => +(boxW - v).toFixed(2), Y = (v: number) => +v.toFixed(2);

  const leftEdge = (edgeX: number, yTop: number, yBot: number) => {
    if (!foot || foot.f < 0.01 || yBot - yTop < foot.h + 24) return `V${Y(yBot)}`;
    const f = Math.max(0, Math.min(1, foot.f)), fy0 = (H - foot.h) / 2, fy1 = fy0 + foot.h;
    const fr = Math.max(2, Math.min(7, foot.w / 2 - 0.5, foot.h / 4));
    return `V${Y(fy0)}${sideTabBump(edgeX, fy0, fy1, foot.w, fr, f, X, Y)}V${Y(yBot)}`;
  };

  const trace = (edgeW: number, inset: number) => {
    const t0 = y0 + inset, b0 = y1 - inset, yTop = t0 + rf + rc, yBot = b0 - rf - rc;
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

  const lineW = Math.max(1, w - 0.5);
  return {
    fill: `${trace(w, 0)}L${X(0)} ${Y(y0)}Z`,
    line: room < 0.5 ? `M${X(lineW)} 0${leftEdge(lineW, 0, H)}` : trace(lineW, 0.5),
  };
}

export function sideSlidePaths(dw: number, H: number, boxW: number, tabW: number, tabH: number) {
  const th = Math.max(32, Math.min(H, tabH)), tw = Math.max(10, tabW);
  const fy0 = (H - th) / 2, fy1 = fy0 + th, fr = Math.max(2, Math.min(7, tw / 2 - 0.5, th / 4));
  const X = (v: number) => +(boxW - v).toFixed(2), Y = (v: number) => +v.toFixed(2);
  const bump = (edgeX: number) => sideTabBump(edgeX, fy0, fy1, tw, fr, 1, X, Y);
  if (dw < 0.5) {
    return { fill: `M${X(0)} ${Y(fy0)}${bump(0)}L${X(0)} ${Y(fy0)}Z`, line: `M${X(0.5)} ${Y(fy0)}${bump(0.5)}` };
  }
  const edgeLine = Math.max(0.5, dw - 0.5);
  return {
    fill: `M${X(0)} 0H${X(dw)}V${Y(fy0)}${bump(dw)}V${Y(H)}H${X(0)}Z`,
    line: `M${X(edgeLine)} 0V${Y(fy0)}${bump(edgeLine)}V${Y(H)}`,
  };
}
