/* A project's Bot: a soft round shape in the project's main colour with two small eyes. They are all the same but for the
   colour. How it moves is botMotion.ts. Drawn here. */
import { memo } from "./memo";
import { useLayoutEffect, useRef } from "preact/hooks";
import { bodyAt, enliven, eyeOf, shapeAt, stillPose, type Mood } from "./botMotion";
import "./botFace.css";
export type { Mood };

const AT = stillPose("calm");   /* as it is first drawn; from then on botMotion.ts has these attributes */

/** `done`: how much it has finished. It is glad when that grows. */
export const BotFace = memo(function BotFace({ color, size = 28, mood = "calm", done = 0 }: { color?: string; size?: number; mood?: Mood; done?: number }) {
  const svg = useRef<SVGSVGElement>(null), life = useRef<ReturnType<typeof enliven> | null>(null), had = useRef(done);
  useLayoutEffect(() => { const l = (life.current = enliven(svg.current!, mood)); return () => { l.leave(); life.current = null; }; }, []);
  useLayoutEffect(() => { life.current?.become(mood); }, [mood]);
  useLayoutEffect(() => { if (done > had.current) life.current?.cheer(); had.current = done; }, [done]);
  return (
    <svg ref={svg} class="bot-face" width={size} height={size} viewBox="0 0 32 32" aria-hidden="true" style={{ color: color || "var(--text)" }}>
      <g class="bf-body" transform={bodyAt(AT)}>
        <g class="bf-shape" fill="currentColor" transform={shapeAt(AT)}><path d="M16 3.2c7.6 0 12.8 5.2 12.8 12.8S23.6 28.8 16 28.8 3.2 23.6 3.2 16 8.4 3.2 16 3.2Z" /></g>
        <g fill="none" stroke={color ? "#fff" : "var(--bg)"} stroke-linecap="round" stroke-linejoin="round">
          {[0, 1].map((i) => { const e = eyeOf(AT, i); return <path key={i} class="bf-eye" d={e.d} stroke-width={e.width} transform={e.at} />; })}
        </g>
      </g>
    </svg>
  );
});
