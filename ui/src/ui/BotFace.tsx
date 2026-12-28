/* A project's Bot: a soft round shape in the project's main colour with two small eyes. They are all the same but for the
   colour. Dithered like a small lit ball (botDither.ts): its light side is where it looks. A soft glow of its own colour is around it. How it moves is
   botMotion.ts. Drawn here. */
import { memo } from "./memo";
import { useLayoutEffect, useRef, useState } from "preact/hooks";
import { bodyAt, enliven, eyeOf, sheetAt, shapeAt, stillPose, type Mood } from "./botMotion";
import { ACROSS, DOWN, dotsAcross, sheet } from "./botDither";
import "./botFace.css";
export type { Mood };

const AT = stillPose("calm");   /* as it is first drawn; from then on botMotion.ts has these attributes */

const ROUND = "M16 3.2c7.6 0 12.8 5.2 12.8 12.8S23.6 28.8 16 28.8 3.2 23.6 3.2 16 8.4 3.2 16 3.2Z";
let ids = 0;

/** `done`: how much it has finished. It is glad when that grows. */
export const BotFace = memo(function BotFace({ color, size = 28, mood = "calm", done = 0 }: { color?: string; size?: number; mood?: Mood; done?: number }) {
  const svg = useRef<SVGSVGElement>(null), life = useRef<ReturnType<typeof enliven> | null>(null), had = useRef(done);
  const [id] = useState(() => "bf" + ++ids), dots = sheet(dotsAcross(size)), [sx, sy] = sheetAt(AT);
  useLayoutEffect(() => { const l = (life.current = enliven(svg.current!, mood)); return () => { l.leave(); life.current = null; }; }, []);
  useLayoutEffect(() => { life.current?.become(mood); }, [mood]);
  useLayoutEffect(() => { if (done > had.current) life.current?.cheer(); had.current = done; }, [done]);
  return (
    <svg ref={svg} class={"bot-face " + mood} width={size} height={size} viewBox="0 0 32 32" aria-hidden="true" style={{ color: color || "var(--text)" }}>
      <defs>
        <radialGradient id={id + "g"}><stop offset="0.5" stop-color="currentColor" stop-opacity="0.55" /><stop offset="0.72" stop-color="currentColor" stop-opacity="0.2" /><stop offset="1" stop-color="currentColor" stop-opacity="0" /></radialGradient>
        <clipPath id={id + "c"}><path d={ROUND} /></clipPath>
      </defs>
      <circle class="bf-glow" cx="16" cy="16" r="21.5" fill={`url(#${id}g)`} />
      <g class="bf-body" transform={bodyAt(AT)}>
        <g class="bf-shape" fill="currentColor" transform={shapeAt(AT)}><path d={ROUND} /></g>
        {dots && <g clip-path={`url(#${id}c)`}><image class="bf-dots" href={dots} x={sx} y={sy} width={32 * ACROSS} height={32 * DOWN} preserveAspectRatio="none" /></g>}
        <g fill="none" stroke={color ? "#fff" : "var(--bg)"} stroke-linecap="round" stroke-linejoin="round">
          {[0, 1].map((i) => { const e = eyeOf(AT, i); return <path key={i} class="bf-eye" d={e.d} stroke-width={e.width} transform={e.at} />; })}
        </g>
      </g>
    </svg>
  );
});
