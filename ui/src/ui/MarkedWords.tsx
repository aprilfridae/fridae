/* A text with the words a search found marked. */
import type { JSX } from "preact";

export function MarkedWords({ text, marks }: { text: string; marks?: [number, number][] }) {
  if (!marks?.length) return <>{text}</>;
  const out: (string | JSX.Element)[] = [];
  let at = 0;
  marks.forEach(([a, b], i) => { if (a > at) out.push(text.slice(at, a)); out.push(<mark key={i}>{text.slice(a, b)}</mark>); at = b; });
  if (at < text.length) out.push(text.slice(at));
  return <>{out}</>;
}
