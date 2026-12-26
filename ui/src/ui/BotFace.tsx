/* A project's Bot: a soft solid shape in the project's colour with two small eyes. Which shape follows from its name, so
   it is the same one everywhere. How it moves is botMotion.ts. Drawn here. */
import { memo } from "./memo";
import { useLayoutEffect, useRef } from "preact/hooks";
import { bodyAt, enliven, eyeOf, shapeAt, stillPose, type Mood } from "./botMotion";
import "./botFace.css";
export type { Mood };

/** The shapes, and how far up and down the eyes may go in each. */
const SHAPES: [preact.JSX.Element, number][] = [
  [<path d="M16 3.2c7.6 0 12.8 5.2 12.8 12.8S23.6 28.8 16 28.8 3.2 23.6 3.2 16 8.4 3.2 16 3.2Z" />, 1],
  [<path d="M16 3.4c5.4 0 8 4 10.2 9.6 3 7.8 2 15.6-10.2 15.6S2.8 20.8 5.8 13C8 7.4 10.6 3.4 16 3.4Z" />, 0.85],
  [<><circle cx="10.8" cy="11" r="7.7" /><circle cx="21.2" cy="11" r="7.7" /><circle cx="10.8" cy="21" r="7.7" /><circle cx="21.2" cy="21" r="7.7" /></>, 1],
  [<path d="M16 3.4c10 0 12.6 2.6 12.6 12.6S26 28.6 16 28.6 3.4 26 3.4 16 6 3.4 16 3.4Z" />, 1],
  [<rect x="2.4" y="6.6" width="27.2" height="19.6" rx="9.8" />, 0.55],
];
export const shapeOf = (name: string) => { let h = 7; for (const c of name) h = (h * 31 + c.charCodeAt(0)) >>> 0; return h % SHAPES.length; };
const AT = stillPose("calm");   /* as it is first drawn; from then on botMotion.ts has these attributes */

/** `done`: how much it has finished. It is glad when that grows. */
export const BotFace = memo(function BotFace({ name, color, size = 28, mood = "calm", done = 0 }: { name: string; color?: string; size?: number; mood?: Mood; done?: number }) {
  const [shape, reach] = SHAPES[shapeOf(name)];
  const svg = useRef<SVGSVGElement>(null), life = useRef<ReturnType<typeof enliven> | null>(null), had = useRef(done);
  useLayoutEffect(() => { const l = (life.current = enliven(svg.current!, reach, mood)); return () => { l.leave(); life.current = null; }; }, [reach]);
  useLayoutEffect(() => { life.current?.become(mood); }, [mood]);
  useLayoutEffect(() => { if (done > had.current) life.current?.cheer(); had.current = done; }, [done]);
  return (
    <svg ref={svg} class="bot-face" width={size} height={size} viewBox="0 0 32 32" aria-hidden="true" style={{ color: color || "var(--text)" }}>
      <g class="bf-body" transform={bodyAt(AT)}>
        <g class="bf-shape" fill="currentColor" transform={shapeAt(AT)}>{shape}</g>
        <g fill="none" stroke={color ? "#fff" : "var(--bg)"} stroke-linecap="round" stroke-linejoin="round">
          {[0, 1].map((i) => { const e = eyeOf(AT, i); return <path key={i} class="bf-eye" d={e.d} stroke-width={e.width} transform={e.at} />; })}
        </g>
      </g>
    </svg>
  );
});
