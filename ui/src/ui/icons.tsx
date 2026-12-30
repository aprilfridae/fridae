/* How every screen draws its small icons, and the few marks more than one of them uses. */
import type { ComponentChildren } from "preact";

const draw = (d: ComponentChildren) => (typeof d === "string" ? <path d={d} /> : d);
/** A line drawing on a square grid `box` units wide, in the text's colour. `d` is its path, or its shapes. */
export const stroke = (size: number, box: number, width: number, d: ComponentChildren, name?: string) => (
  <svg class={name} width={size} height={size} viewBox={`0 0 ${box} ${box}`} fill="none" stroke="currentColor" stroke-width={width} stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">{draw(d)}</svg>
);
/** An icon drawn on 16 by 16. */
export const icon16 = (d: ComponentChildren) => stroke(16, 16, 1.5, d);
/** The same for a filled drawing. */
export const solid = (size: number, box: number, d: ComponentChildren, name?: string) => (
  <svg class={name} width={size} height={size} viewBox={`0 0 ${box} ${box}`} fill="currentColor" aria-hidden="true">{draw(d)}</svg>
);
export const X = stroke(12, 12, 1.6, "M2 2l8 8M10 2l-8 8");
export const Lens = stroke(16, 16, 1.5, <><circle cx="7" cy="7" r="4.2" /><path d="M10.2 10.2l3.3 3.3" /></>);
export const Dots = solid(14, 16, <><circle cx="3.5" cy="8" r="1.25" /><circle cx="8" cy="8" r="1.25" /><circle cx="12.5" cy="8" r="1.25" /></>);
export const Chevron = stroke(12, 12, 1.5, "M4.5 2.5L8 6l-3.5 3.5");
export const Check = stroke(10, 12, 2, "M2.5 6.4l2.4 2.4 4.6-5.3");
export const Arrow = <span class="go">{stroke(12, 12, 1.6, "M3 9l6-6M4.5 3H9v4.5")}</span>;
export const ScriptsMark = stroke(12, 12, 1.4, "M4 3.5L1.5 6 4 8.5M8 3.5L10.5 6 8 8.5M7 2L5 10");
export const Pin = <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" role="img" aria-label="Pinned"><title>Pinned: in every AI's instructions</title><path d="M4.5 1.5h3M5 1.5v3L3 7h6L7 4.5v-3M6 7v3.5" /></svg>;
/* Noun Project icons (credited in THIRD_PARTY.md): Change (1766505), Info (1929135) and Agent (6892250). */
export const ChangesIcon = (
  solid(16, 100, <><path d="M28.7,66.5c-2.1,2.5-5.3,3.9-8.5,3.9H4.9c-1.3,0-2.4,1.1-2.4,2.4s1.1,2.4,2.4,2.4h15.2c4.7,0,9.1-2,12.2-5.6l10.2-11.8l-3.2-3.7L28.7,66.5z" />
    <path d="M63.4,33.5c2.1-2.5,5.3-3.9,8.5-3.9h17.3l-7.4,7.4c-0.9,0.9-0.9,2.5,0,3.4c0.9,0.9,2.5,0.9,3.4,0l11.5-11.5c0.5-0.5,0.7-1.1,0.7-1.7c0-0.6-0.3-1.3-0.7-1.7L85.3,14c-0.5-0.5-1.1-0.7-1.7-0.7c-0.6,0-1.2,0.2-1.7,0.7c-0.9,0.9-0.9,2.5,0,3.4l7.4,7.4H72c-4.7,0-9.2,2-12.2,5.6L49.6,42.2l3.2,3.7L63.4,33.5z" />
    <path d="M96.8,71.1L85.3,59.6c-0.5-0.5-1.1-0.7-1.7-0.7c-0.6,0-1.2,0.2-1.7,0.7c-0.9,0.9-0.9,2.5,0,3.4l7.4,7.4H72c-3.3,0-6.4-1.4-8.5-3.9L32.4,30.4c-3.1-3.6-7.5-5.6-12.2-5.6H4.9c-1.3,0-2.4,1.1-2.4,2.4c0,1.3,1.1,2.4,2.4,2.4h15.2c3.3,0,6.4,1.4,8.5,3.9l31.1,36.1c3.1,3.6,7.5,5.6,12.2,5.6h17.3l-7.4,7.4C81,83.5,81,85,81.9,86c0.9,0.9,2.5,0.9,3.4,0l11.5-11.5C97.7,73.6,97.7,72.1,96.8,71.1z" /></>)
);
export const KnowledgeIcon = (
  <svg aria-hidden="true" width="16" height="16" viewBox="4 4 92 92" fill="currentColor" fill-rule="evenodd">
    <path d="M50,94c24.3,0,44-19.7,44-44S74.3,6,50,6S6,25.7,6,50S25.7,94,50,94L50,94z M59.5,23.3c0,2.8-1,5.3-2.9,7.2c-2,2-4.3,3-7.1,3c-2.8,0-5.1-1-7.1-3c-2-2-3-4.4-3-7.2c0-2.8,1-5.3,3-7.3c2-2,4.3-3,7.1-3c2.8,0,5.1,1,7.1,3C58.5,18.1,59.5,20.5,59.5,23.3L59.5,23.3z M62.8,84.9c-2.7,1.3-4.9,2.3-6.5,3c-1.6,0.7-3.5,1-5.6,1c-3.3,0-5.8-1-7.6-2.9c-1.8-1.9-2.7-4.4-2.7-7.4c0-1.2,0.1-2.3,0.2-3.6c0.1-1.2,0.4-2.6,0.7-4.1l3.4-14.5c0.3-1.4,0.6-2.7,0.8-4c0.2-1.2,0.3-2.4,0.3-3.4c0-1.9-0.3-3.2-0.9-3.9c-0.6-0.7-1.8-1.1-3.6-1.1c-0.9,0-1.8,0.2-2.7,0.5C37.5,44.9,37,41,37,41c2.2-1.1,4.3-2,6.4-2.8c2-0.8,3.9-1.2,5.7-1.2c3.2,0,5.8,1,7.5,2.9c1.8,1.9,2.6,4.4,2.6,7.4c0,0.6-0.1,1.7-0.2,3.3c-0.1,1.6-0.3,3.1-0.7,4.4L55,69.5c-0.3,1.2-0.5,2.5-0.7,4C54.1,75,54,76.1,54,76.9c0,1.9,0.4,3.2,1.1,3.9c0.7,0.7,1.9,1,3.7,1c0.8,0,1.7-0.2,2.8-0.5C62.5,81,62.8,84.9,62.8,84.9L62.8,84.9z" />
  </svg>
);
