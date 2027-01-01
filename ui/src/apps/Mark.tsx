import { MARKS } from "./marks";
/** An app's mark on its tile. */
export const Mark = ({ slug, name, size = 32 }: { slug: string; name: string; size?: number }) => (
  <span class="ba-mark" style={{ width: size + "px", height: size + "px" }} aria-hidden="true">
    {MARKS[slug] ? <svg viewBox="0 0 24 24" width={size / 2} height={size / 2}><path fill="currentColor" d={MARKS[slug]} /></svg> : <b style={{ fontSize: size * 0.44 + "px" }}>{name.charAt(0).toUpperCase()}</b>}
  </span>
);
