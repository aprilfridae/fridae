/* A widget that a Bot shows (OpenMausBot's cards, app-rs/src/openmausbot/talk.rs): what can be pressed and filled in, and what is sent.
   The tree was checked where it was made. Here every value is still taken for what it may be: anything. */
export type Node = { type: string; id: string; children?: Node[]; [k: string]: unknown };
export type Values = Record<string, string | boolean>;
export type Settled = { ref: string; label: string; tone: string; values?: Values; other?: Record<string, string> };
export type Widget = { id: string; root: Node; rev: number; settled?: Settled | null };
export type Act = { ref: string; label: string; tone?: "confirm" | "cancel" | "submit"; /** a page that opens here, and nothing that is sent */ url?: string; form: Node };
export type Field = { name: string; type: string; label: string; node: Node };

const FIELDS = new Set(["Select", "DatePicker", "TimePicker", "DayPicker", "Checkbox", "RadioGroup", "Input", "Textarea"]);
export const DAYS = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
const isNode = (v: any): v is Node => !!v && typeof v === "object" && typeof v.type === "string";
export const kids = (n: Node): Node[] => (Array.isArray(n.children) ? n.children.filter(isNode) : []);
export const str = (n: any, k: string): string => (typeof n?.[k] === "string" ? n[k] : typeof n?.[k] === "number" ? String(n[k]) : "");
export const num = (n: any, k: string): number | undefined => (typeof n?.[k] === "number" && Number.isFinite(n[k]) ? n[k] : undefined);
export const web = (v: unknown, only = /^https?:\/\//i): string => (typeof v === "string" && v.length < 2000 && only.test(v) && URL.canParse(v) ? v : "");

/* (deep enough for any widget, and an end for one that is not) */
function walk(n: Node, see: (n: Node, over: Node[]) => void, over: Node[] = []) {
  if (over.length > 14) return;
  see(n, over);
  for (const k of kids(n)) walk(k, see, [...over, n]);
}
export function firstText(n: Node): string {
  let t = "";
  walk(n, (x) => { if (!t && (x.type === "Text" || x.type === "Title") && typeof x.width !== "number") t = str(x, "value").replace(/\s+/g, " ").trim().slice(0, 80); });
  return t;
}
const nearest = (over: Node[], ...types: string[]) => [...over].reverse().find((n) => types.includes(n.type));

/** Everything that can be pressed, by its ref. */
export function acts(root: Node): Map<string, Act> {
  const all: (Act & { row: string })[] = [], add = (ref: string, label: string, a: any, more: Partial<Act & { row: string }> = {}) => {
    const url = a?.type === "open_url" ? web(a.payload?.url) : "";
    // (what opens a place in the engine's own app has nothing to open here)
    if (!a || typeof a !== "object" || a.type === "open_thread" || a.type === "open_phone_pairing" || (a.type === "open_url" && !url)) return;
    all.push({ ref, label, form: root, row: "", ...more, ...(url ? { url } : {}) });
  };
  walk(root, (n, over) => {
    const form = nearest(over, "Form"), row = nearest(over, "ListViewItem", "Table.Row", "Row");
    if (n.type === "Button" && n.disabled !== true) add(n.id, str(n, "label"), n.onClickAction || (n.submit === true && form?.onSubmitAction), { form: form || root, row: row ? firstText(row) : "", ...(n.submit === true ? { tone: "submit" } : {}) });
    else if (n.type === "ListViewItem" && n.onClickAction) add(n.id, firstText(n), n.onClickAction, { form: form || root });
  });
  for (const k of ["confirm", "cancel"] as const) { const b: any = root[k]; if (b) add(k, str(b, "label"), b.action, { tone: k }); }
  // two that read the same are told apart by the row they stand in
  const same = (l: string) => all.filter((a) => a.label === l).length > 1;
  return new Map(all.map(({ row, ...a }) => [a.ref, { ...a, label: row && a.label && same(a.label) ? `${a.label}: ${row}` : a.label }]));
}

export function fields(scope: Node, root: Node = scope): Field[] {
  const names = new Map<string, string>(), all: Field[] = [];
  walk(root, (n) => { if (n.type === "Label" && str(n, "fieldName")) names.set(str(n, "fieldName"), str(n, "value")); });
  walk(scope, (n) => { const name = str(n, "name"); if (name && (FIELDS.has(n.type) || n.type === "ListView")) all.push({ name, type: n.type, node: n, label: names.get(name) || str(n, n.type === "ListView" ? "title" : "label") || name }); });
  return all;
}
export const choices = (n: Node): { label: string; value: string }[] => (n.type === "ListView"
  ? kids(n).map((r) => ({ value: str(r, "value"), label: firstText(r) || str(r, "value") }))
  : (Array.isArray(n.options) ? n.options : []).map((o: any) => ({ value: str(o, "value"), label: str(o, "label") || str(o, "value") }))).filter((o) => o.value);
export const own = (n: Node) => n.allowOther === true && ["Select", "RadioGroup", "ListView"].includes(n.type);
export const first = (root: Node): Values => Object.fromEntries(fields(root).map((f) => [f.name, f.type === "Checkbox" ? f.node.defaultChecked === true : str(f.node, "defaultValue")]));

const day = (d: string) => d[0].toUpperCase() + d.slice(1);
const said = (f: Field, v: string) => (f.type === "DayPicker" ? v.split(",").map(day).join(", ") : choices(f.node).find((o) => o.value === v)?.label || v);
export type Sent = { values: Values; other: Record<string, string>; text: string } | { missing: Field };
/** What a press sends, and the same in words: that is the user's message in the chat. `other`: answers in their own words. */
export function sending(root: Node, a: Act, values: Values, other: Record<string, string>): Sent {
  if (a.tone === "cancel") return { values: {}, other: {}, text: a.label };
  const all = fields(a.form, root), must = a.tone === "confirm" || a.tone === "submit";
  const out: { values: Values; other: Record<string, string> } = { values: {}, other: {} }, lines = [a.label || "Sent"];
  for (const f of all) {
    const typed = own(f.node) && f.name in other ? other[f.name].trim() : "", v = values[f.name];
    if (must && f.node.required === true && !typed && !(f.type === "Checkbox" ? v === true : String(v || "").trim())) return { missing: f };
    if (typed) { out.values[f.name] = ""; out.other[f.name] = typed; lines.push(`${f.label}: ${typed}`); continue; }
    if (f.type === "Checkbox") { out.values[f.name] = v === true; if (v === true) lines.push(`${f.label}: yes`); continue; }
    const s = String(v || "").trim();
    out.values[f.name] = s;
    if (s) lines.push(`${f.label}: ${said(f, s)}`);
  }
  return { ...out, text: lines.join("\n") };
}

export type Series = { type: "bar" | "line" | "area"; key: string; label: string; stack: string };
export type Chart = { x: string[]; series: Series[]; rows: (number | null)[][]; low: number; high: number };
/** A chart's numbers: for each row one value for each series, and how far the axis goes. */
export function chart(n: Node): Chart | null {
  const data = (Array.isArray(n.data) ? n.data : []).filter((r: any) => r && typeof r === "object").slice(0, 100) as any[], xKey = str(n.xAxis, "dataKey");
  const series = (Array.isArray(n.series) ? n.series : []).filter((s: any) => str(s, "dataKey")).slice(0, 4).map((s: any): Series => ({ type: s.type === "line" || s.type === "area" ? s.type : "bar", key: str(s, "dataKey"), label: str(s, "label") || str(s, "dataKey"), stack: str(s, "stack") }));
  if (!data.length || !series.length) return null;
  const rows = data.map((r) => series.map((s) => num(r, s.key) ?? null));
  let low = 0, high = 0;
  for (const r of rows) {
    const up = new Map<string, number>(), down = new Map<string, number>();
    r.forEach((v, i) => { if (v === null) return; const k = series[i].type === "bar" && series[i].stack ? "s:" + series[i].stack : "i:" + i, m = v < 0 ? down : up; m.set(k, (m.get(k) || 0) + v); });
    high = Math.max(high, ...up.values()); low = Math.min(low, ...down.values());
  }
  return { x: data.map((r) => str(r, xKey)), series, rows, low, high: high === low ? low + 1 : high };
}
/** Round steps for the axis: 3 to 5 of them, 0 always one. */
export function ticks(low: number, high: number): number[] {
  const raw = (high - low) / 4, pow = 10 ** Math.floor(Math.log10(raw)), step = [1, 2, 2.5, 5, 10].map((m) => m * pow).find((s) => s >= raw)!;
  const all: number[] = [];
  for (let i = Math.ceil(low / step - 1e-9); i * step <= high + step * 1e-9; i++) all.push(+(i * step).toPrecision(12));
  return all;
}
