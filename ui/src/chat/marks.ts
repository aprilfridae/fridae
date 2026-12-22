/* Words marked in a chat without touching its text (CSS highlights). Their rules match every element, so they only
   count while there is something marked (.marks in the stylesheets). */
const all = typeof CSS !== "undefined" && (CSS as any).highlights, Marks = (globalThis as any).Highlight;
export const canMark = !!all && typeof Marks === "function";
export function mark(name: string, ranges: Range[]) {
  if (!canMark) return;
  if (ranges.length) all.set(name, new Marks(...ranges)); else all.delete(name);
  document.documentElement.classList.toggle("marks", all.size > 0);
}
