/* The top bar of the sidebar and of every panel that takes its place (Settings, Usage, Agents): the Fridae logo and
   name centred between back and forward, over a small night sky in the theme's accent colour that slowly twinkles. */
import { Brand } from "../ui/Brand";
import { back, forward, useHistory } from "./history";

// Fixed star field (seeded, so it never jumps between reloads): three layers that twinkle out of step.
function field(seed: number, n: number, big: number) {
  let s = seed;
  const r = () => ((s = (s * 16807) % 2147483647) / 2147483647);
  const out: string[] = [];
  for (let i = 0; i < n; i++) {
    const x = Math.round(r() * 480), y = Math.round(Math.pow(r(), 1.2) * 44), a = (0.35 + r() * 0.65).toFixed(2);
    out.push(`${x}px ${y}px 0 ${i < big ? "0.5px" : "0"} color-mix(in srgb, var(--sky-star) ${Math.round(+a * 100)}%, transparent)`);
  }
  return out.join(",");
}
const LAYERS = [field(7, 34, 3), field(101, 28, 2), field(4099, 12, 4)];

function Sky() {
  return (
    <div class="sky" aria-hidden="true">
      {LAYERS.map((shadow, i) => <i key={i} class={"sky-s sky-s" + i} style={{ boxShadow: shadow }} />)}
    </div>
  );
}

const Arrow = (d: string) => <svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d={d} /></svg>;

export function SideHead() {
  const { canBack, canForward } = useHistory();
  return (
    <div class="side-top">
      <Sky />
      <button type="button" class="icon sh-btn" aria-label="Back" title="Back" disabled={!canBack} onClick={back}>{Arrow("M13 8H3.5M7.5 4 3.5 8l4 4")}</button>
      <Brand />
      <button type="button" class="icon sh-btn" aria-label="Forward" title="Forward" disabled={!canForward} onClick={forward}>{Arrow("M3 8h9.5M8.5 4l4 4-4 4")}</button>
    </div>
  );
}
