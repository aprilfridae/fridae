/* The top bar of the sidebar and of every panel that takes its place (Settings, Usage, Agents): the Fridae logo and
   name centred between back and forward, over a small night sky in the theme's accent colour that slowly twinkles.
   On a windowed Mac the system's close, minimise and full screen buttons sit at the bar's left, so there back
   and forward sit at its right, as far from the edge as those are, with the logo and name still in the bar's middle.
   In fullscreen, CSS places Back before the brand without replacing either button. */
import { Brand } from "../ui/Brand";
import { macFrame } from "../ui/WindowBar";
import { labelOf } from "../palette/keys";
import { back, forward, useHistory } from "./history";
import { stroke } from "../ui/icons";

// Fixed star field (seeded, so it never jumps between reloads): three layers that twinkle out of step.
function field(seed: number, n: number, big: number, from = 0, deep = 44) {
  let s = seed;
  const r = () => ((s = (s * 16807) % 2147483647) / 2147483647);
  const out: string[] = [];
  for (let i = 0; i < n; i++) {
    const x = Math.round(r() * 480), y = from + Math.round(Math.pow(r(), 1.2) * deep), a = (0.35 + r() * 0.65).toFixed(2);
    out.push(`${x}px ${y}px 0 ${i < big ? "0.5px" : "0"} color-mix(in srgb, var(--sky-star) ${Math.round(+a * 100)}%, transparent)`);
  }
  return out.join(",");
}
const LAYERS = [field(7, 34, 3), field(101, 28, 2), field(4099, 12, 4)];
// The stars further down, for where the sky runs on behind the panel buttons (layout.css). None is large: beside an icon
// it would look like a badge.
const LOW = [field(31, 24, 0, 42, 40), field(733, 18, 0, 42, 40)];

function Sky() {
  return (
    <div class="sky" aria-hidden="true">
      {LAYERS.map((shadow, i) => <i key={i} class={"sky-s sky-s" + i} style={{ boxShadow: shadow }} />)}
      {LOW.map((shadow, i) => <i key={"low" + i} class={"sky-s low sky-s" + i} style={{ boxShadow: shadow }} />)}
    </div>
  );
}

const Arrow = (d: string) => stroke(15, 16, 1.5, d);

/** `arrows`: off where the browser's own go back and forth (a server's page). */
export function SideHead({ arrows = true }: { arrows?: boolean }) {
  const { canBack, canForward } = useHistory();
  const toBack = <button type="button" class="icon sh-btn" aria-label="Back" title={`Back (${labelOf("back")})`} disabled={!canBack} onClick={back}>{Arrow("M13 8H3.5M7.5 4 3.5 8l4 4")}</button>;
  const toForward = <button type="button" class="icon sh-btn" aria-label="Forward" title={`Forward (${labelOf("forward")})`} disabled={!canForward} onClick={forward}>{Arrow("M3 8h9.5M8.5 4l4 4-4 4")}</button>;
  if (arrows && macFrame()) {
    return (
      <div class="side-top mac">
        <Sky />
        <span class="sh-lights" aria-hidden="true" />
        <Brand />
        <span class="sh-nav">{toBack}{toForward}</span>
      </div>
    );
  }
  return (
    <div class="side-top">
      <Sky />
      {arrows && toBack}
      <Brand />
      {arrows && toForward}
    </div>
  );
}
