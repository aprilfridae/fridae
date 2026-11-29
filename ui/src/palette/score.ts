/* How well a name matches what was typed in the palette, after T3 Code's palette search (MIT; see THIRD_PARTY.md:
   packages/shared/src/paletteSearch.ts): case and accents don't matter, and a match at the start of a word counts more
   than one inside it. Each typed word must match somewhere; the score is their average, 0 for no match.
     the whole name ......... 1.5      a whole word ........ 1
     the start of a word .... 0.8      first letters ("nc" for New chat) 0.6
     inside a word .......... 0.3      the letters in order (3 or more typed) 0.15 */

export const fold = (s: string) => (s || "").normalize("NFD").replace(/[̀-ͯ]/g, "").toLowerCase();
const wordsOf = (s: string) => s.split(/[^\p{L}\p{N}]+/u).filter(Boolean);

function inOrder(text: string, q: string) {
  let i = 0;
  for (const ch of text) if (ch === q[i] && ++i === q.length) return true;
  return false;
}
function one(name: string, words: string[], q: string): number {
  if (words.includes(q)) return 1;
  if (words.some((w) => w.startsWith(q))) return 0.8;
  if (q.length >= 2 && words.map((w) => w[0]).join("").startsWith(q)) return 0.6;
  if (name.includes(q)) return 0.3;
  if (q.length >= 3 && inOrder(name, q)) return 0.15;
  return 0;
}

/* `also`: other words it can be found by (worth a little less than its name) */
export function score(text: string, typed: string, also = ""): number {
  const q = fold(typed).trim();
  if (!q) return 1;
  const name = fold(text);
  if (name === q) return 1.5;
  const words = wordsOf(name), more = fold(also), moreWords = wordsOf(more);
  let sum = 0;
  for (const t of q.split(/\s+/)) {
    const s = one(name, words, t) || (also ? 0.7 * one(more, moreWords, t) : 0);
    if (!s) return 0;
    sum += s;
  }
  return sum / q.split(/\s+/).length + (name.startsWith(q) ? 0.2 : 0);
}

/* where in `text` the typed words are, to show them in bold: [start, end] pairs, sorted, not overlapping */
export function marks(text: string, typed: string): [number, number][] {
  /* folded one letter at a time, so a place in it is the same place in `text` */
  const name = text.split("").map((c) => fold(c).charAt(0) || c).join(""), out: [number, number][] = [];
  const quoted = /^"(.+)"$/.exec(typed.trim());
  const qs = quoted ? [fold(quoted[1])] : fold(typed).split(/\s+/).filter(Boolean);
  for (const q of qs) {
    let at = name.indexOf(q);
    while (at >= 0 && out.length < 40) { out.push([at, at + q.length]); at = name.indexOf(q, at + q.length); }
  }
  out.sort((a, b) => a[0] - b[0]);
  const merged: [number, number][] = [];
  for (const m of out) { const l = merged[merged.length - 1]; if (l && m[0] <= l[1]) l[1] = Math.max(l[1], m[1]); else merged.push([...m] as [number, number]); }
  return merged;
}
