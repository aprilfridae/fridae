/** The observed Page address, including older replies saved as Markdown. Keep
 * the original link intact. Do not turn an arbitrary URL into an embed. */
export function canvasLinks(text: string) {
  const pages = new Map<string, string>();
  if (text.includes("https://cursor.com/canvas/")) {
    const re = /(?:\[([^\]\n]{1,140})\]\(|^|[\s<(])(https:\/\/cursor\.com\/canvas\/[\w-]{42}\/[\da-f]{8}(?:-[\da-f]{4}){3}-[\da-f]{12})(?=[\s)>]|[.,!?]?(?:\s|$))/gi;
    for (const [, label, url] of text.matchAll(re)) {
      if (!pages.has(url)) pages.set(url, label || "Grok Page");
      if (pages.size === 8) break;
    }
  }
  return Array.from(pages, ([url, title]) => ({ title, url }));
}

export type Step = { prompt: string; options: string[]; multi: boolean; custom: boolean };
export function questionSteps(card: any): Step[] {
  const steps = card?.steps;
  return Array.isArray(steps) && steps.length <= 12 && steps.every(s =>
    typeof s?.prompt === "string" && s.prompt.trim() && Array.isArray(s.options) && s.options.length && s.options.length <= 40 &&
    s.options.every((o: unknown) => typeof o === "string" && o.trim()) &&
    typeof s.multi === "boolean" && typeof s.custom === "boolean") ? steps : [];
}

export function replyText(steps: Step[], picks: number[][], custom: string[]) {
  const lines: string[] = [];
  for (const [i, step] of steps.entries()) {
    const values = (picks[i] || []).map(n => step.options[n]).filter(Boolean);
    if (step.custom && custom[i]?.trim()) values.push(custom[i].trim());
    if (!values.length) return "";
    lines.push(step.prompt + " — " + values.join(", "));
  }
  return lines.join("\n");
}

export const grokAgent = (id: unknown) => typeof id === "string" && /^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$/i.test(id);

export const legacyGrok = (text: string) =>
  /^It sent something fridae cannot show \([a-z0-9 _-]{1,64}\)\. Have a look in Grok Bot\.$/i.test(text);
