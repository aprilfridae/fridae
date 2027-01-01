/* A Bot's widget, drawn with fridae's own parts: cards, tables, charts, lists and forms. Its buttons send a message of the user's,
   which the chat shows like any other; the Bot hears which one it was. */
import { useEffect, useRef, useState } from "preact/hooks";
import type { ComponentChildren, JSX } from "preact";
import { Check, stroke, X } from "../ui/icons";
import { useStore } from "../store";
import { quiet } from "../util";
import { acts, chart, choices, DAYS, fields, first, kids, num, own, sending, str, ticks, web, type Act, type Field, type Node, type Series, type Values, type Widget } from "./widgetModel";
import { md } from "./md";
import "./botWidget.css";

type Style = Record<string, string | number | undefined>;
type Form = {
  values: Values; other: Record<string, string>; set: (name: string, v: string | boolean) => void; say: (name: string, v: string | null) => void;
  press: (ref: string) => void; acts: Map<string, Act>; locked: boolean; sending: string; missing: string; named: Set<string>; uid: string;
};

const px = (v: unknown) => (v === "full" ? "100%" : typeof v === "number" ? v + "px" : undefined);
const FLEX: Record<string, string> = { start: "flex-start", end: "flex-end", between: "space-between", around: "space-around", evenly: "space-evenly" };
const flex = (v: unknown) => (typeof v === "string" ? FLEX[v] || v : undefined);
function box(n: Node): Style {
  const p = Array.isArray(n.padding) ? n.padding.map((x) => (Number(x) || 0) + "px").join(" ") : undefined;
  return {
    gap: px(n.gap), padding: p, alignItems: flex(n.align), justifyContent: flex(n.justify), flexWrap: n.wrap === true ? "wrap" : undefined, flexGrow: num(n, "flex"), flexBasis: num(n, "flex") ? 0 : undefined,
    width: px(n.width), height: px(n.height), minWidth: px(n.minWidth), maxWidth: px(n.maxWidth), minHeight: px(n.minHeight), maxHeight: px(n.maxHeight), aspectRatio: num(n, "aspectRatio"), borderRadius: px(n.radius),
  };
}
const tone = (n: Node) => (str(n, "color") ? " c-" + str(n, "color") : "");
function words(n: Node): Style {
  const most = num(n, "maxLines");
  return { textAlign: (str(n, "textAlign") || undefined) as any, width: px(n.width), fontWeight: ({ normal: 400, medium: 500, semibold: 600, bold: 600 } as any)[str(n, "weight")], ...(most ? { display: "-webkit-box", WebkitLineClamp: most, WebkitBoxOrient: "vertical", overflow: "hidden" } : {}) };
}

/* the ones a Bot uses most; any other is a dot */
const ICONS: Record<string, string> = {
  check: "M3.5 8.5l3 3 6-7", "check-circle": "M14 8A6 6 0 1 1 2 8a6 6 0 0 1 12 0M5.5 8.2l1.8 1.8 3.4-3.8", "empty-circle": "M14 8A6 6 0 1 1 2 8a6 6 0 0 1 12 0", close: "M4 4l8 8M12 4l-8 8", plus: "M8 3v10M3 8h10",
  clock: "M14 8A6 6 0 1 1 2 8a6 6 0 0 1 12 0M8 4.800V8l2.200 1.500", calendar: "M2.500 4h11v9.500h-11zM2.500 7h11M5.500 2.500V5M10.500 2.500V5", warning: "M8 2.500l6 10.500H2zM8 6.500v3M8 11.200v.1", info: "M14 8A6 6 0 1 1 2 8a6 6 0 0 1 12 0M8 7.500v3M8 5.300v.1",
  star: "M8 2.300l1.700 3.600 3.900.5-2.900 2.700.8 3.900L8 11.100 4.500 13l.8-3.900L2.400 6.400l3.900-.5z", search: "M11.200 7A4.200 4.200 0 1 1 2.800 7a4.200 4.200 0 0 1 8.400 0M10.200 10.200l3.300 3.300", mail: "M2.500 4h11v8.500h-11zM2.500 4.500L8 9l5.500-4.500",
  link: "M6.500 9.500l3-3M7 4.500l1.200-1.200a2.700 2.700 0 0 1 3.800 3.800L10.800 8.300M9 11.500l-1.200 1.200A2.700 2.700 0 0 1 4 8.900l1.200-1.200", "external-link": "M6 3.500H3v9.500h9.500v-3M9 3h4v4M13 3L7.500 8.500", lock: "M3.500 7.500h9v6h-9zM5.500 7.500V5.300a2.500 2.500 0 0 1 5 0v2.200", bell: "M4 11V7.300a4 4 0 0 1 8 0V11l1 1.500H3zM6.800 14h2.400",
  user: "M10.500 5.500a2.500 2.500 0 1 1-5 0a2.500 2.500 0 0 1 5 0M3 13.500c.5-2.600 2.500-4 5-4s4.500 1.400 5 4", file: "M4 2.500h5l3 3v8H4zM9 2.500v3h3", document: "M4 2.500h5l3 3v8H4zM9 2.500v3h3", folder: "M2.500 4h4l1.500 1.800h5.500v6.700h-11z", download: "M8 2.500v7.500M5 7.300L8 10.200l3-2.900M3 13.200h10", upload: "M8 10.500V3M5 5.700L8 2.800l3 2.900M3 13.200h10",
  "arrow-right": "M3 8h10M9.500 4.500L13 8l-3.500 3.500", "chevron-right": "M6 3.500L10.500 8 6 12.500", phone: "M5 2.500h6v11H5zM7.500 11.500h1", globe: "M14 8A6 6 0 1 1 2 8a6 6 0 0 1 12 0M2 8h12M8 2c2.200 2 2.200 10 0 12M8 2c-2.200 2-2.200 10 0 12", "map-pin": "M12.500 6.500C12.500 9.800 8 14 8 14S3.500 9.800 3.500 6.500a4.500 4.500 0 0 1 9 0M9.500 6.500a1.500 1.500 0 1 1-3 0a1.500 1.500 0 0 1 3 0",
  chart: "M3 13V8M8 13V3M13 13V6", reload: "M13 8a5 5 0 1 1-1.500-3.600M13 2.500v3h-3", "pull-request": "M5.200 4a1.400 1.400 0 1 1-2.800 0a1.400 1.400 0 0 1 2.800 0M5.200 12a1.400 1.400 0 1 1-2.800 0a1.400 1.400 0 0 1 2.800 0M13.600 12a1.400 1.400 0 1 1-2.800 0a1.400 1.400 0 0 1 2.800 0M3.800 5.400v5.200M12.200 10.600V6.500c0-1.400-.8-2.200-2.200-2.200H8",
};
const SIZE: Record<string, number> = { xs: 12, sm: 14, md: 16, lg: 20, xl: 24, "2xl": 28, "3xl": 32 };
const Icon = ({ name, size = 16 }: { name: string; size?: number }) => (ICONS[name] ? stroke(size, 16, 1.5, ICONS[name]) : <i class="bw-dot" aria-hidden="true" />);

export function BotWidget({ pt, chat }: { pt: { widget: Widget; text: string }; chat: string }) {
  const w = pt.widget, root = w.root, done = w.settled || null;
  const [edits, edit] = useState<Values>({}), [typed, type] = useState<Record<string, string>>({}), [busy, setBusy] = useState(""), [err, setErr] = useState(""), [missing, setMissing] = useState(""), [open, setOpen] = useState(false);
  const frame = useRef<HTMLDivElement>(null);
  /* drawn anew by the Bot, it starts over */
  useEffect(() => { edit({}); type({}); setErr(""); setMissing(""); setBusy(""); }, [w.rev]);
  useEffect(() => { if (done) setBusy(""); }, [!!done]);
  /* the chat is done and the card is still open: the press came to nothing, and can be made again */
  const idle = useStore((s) => !s.chats.find((c) => c.id === chat)?.busy);
  useEffect(() => { if (!idle || !busy) return; const t = setTimeout(() => setBusy(""), 2500); return () => clearTimeout(t); }, [idle, busy]);
  const all = acts(root), values = { ...first(root), ...edits, ...done?.values }, other = done ? done.other || {} : typed;
  const press = async (ref: string) => {
    const a = all.get(ref);
    if (!a || busy) return;
    if (a.url) { window.open(a.url, "_blank", "noopener,noreferrer"); return; }
    if (done) return;
    const s = sending(root, a, values, other);
    if ("missing" in s) {
      setMissing(s.missing.name); setErr(`${s.missing.label} is still empty.`);
      frame.current?.querySelector<HTMLElement>(`[data-f="${CSS.escape(s.missing.name)}"] :is(input,select,textarea,button)`)?.focus();
      return;
    }
    setBusy(ref); setErr(""); setMissing("");
    const r = await quiet("/api/openmausbot", { action: "press", chat, id: w.id, ref, rev: w.rev, values: s.values, other: s.other, text: s.text });
    // (a button that closes the card waits for the Bot to have it)
    if (!r?.ok || !a.tone) setBusy("");
    if (!r?.ok) setErr(r?.error || "That didn't reach the Bot. Try again.");
  };
  const f: Form = {
    values, other, acts: all, press, locked: !!done || !!busy, sending: busy, missing, uid: "bw-" + w.id, named: new Set(),
    set: (name, v) => { edit((e) => ({ ...e, [name]: v })); type(({ [name]: _, ...rest }) => rest); if (missing === name) { setMissing(""); setErr(""); } },
    say: (name, v) => { if (v !== null) edit((e) => ({ ...e, [name]: "" })); type(({ [name]: _, ...rest }) => (v === null ? rest : { ...rest, [name]: v })); if (missing === name) { setMissing(""); setErr(""); } },
  };
  for (const n of fields(root)) if (hasLabel(root, n.name)) f.named.add(n.name);

  const title = str(root, "title"), caption = str(root, "caption"), meta = str(root, "meta"), status: any = root.status;
  const card = (
    <div class={"ask q-card bw bw-" + (str(root, "size") || "lg") + (done ? " done" : "")} ref={frame} role="group" aria-label={title || pt.text.slice(0, 120)} aria-busy={!!busy}>
      {(title || caption || meta || str(status, "text")) && <header class="bw-head">
        <div>{str(status, "text") && <p class="bw-status">{str(status, "icon") && <Icon name={str(status, "icon")} size={14} />}{str(status, "text")}</p>}{title && <h4>{title}</h4>}{caption && <p class="why">{caption}</p>}</div>
        {meta && <span class="bw-meta">{meta}</span>}
      </header>}
      <div class="bw-body" style={{ gap: px(root.gap) }}>{root.type === "ListView" ? <List n={root} f={f} bare /> : kids(root).map((n) => <Draw key={n.id} n={n} f={f} />)}</div>
      {err && <p class="q-err" role="alert">{err}</p>}
      {!done && (all.has("confirm") || all.has("cancel")) && <div class="bw-foot">
        {all.has("cancel") && <button type="button" class="pill" disabled={!!busy} onClick={() => void press("cancel")}>{all.get("cancel")!.label}</button>}
        {all.has("confirm") && <button type="button" class="pill main" disabled={!!busy} onClick={() => void press("confirm")}>{busy === "confirm" ? "Sending…" : all.get("confirm")!.label}</button>}
      </div>}
    </div>
  );
  if (!done) return card;
  return <div class="bw-settled">
    <div class="q-done" role="note"><span>{done.tone === "cancel" ? X : Check} {title ? <>{title} · </> : null}<b>{done.label}</b></span><button type="button" class="linkish" aria-expanded={open} onClick={() => setOpen(!open)}>{open ? "Hide" : "Show"}</button></div>
    {open && card}
  </div>;
}
function hasLabel(n: Node, name: string): boolean { return (n.type === "Label" && str(n, "fieldName") === name) || kids(n).some((k) => hasLabel(k, name)); }

function Draw({ n, f }: { n: Node; f: Form }): JSX.Element | null {
  const inside = () => kids(n).map((k) => <Draw key={k.id} n={k} f={f} />);
  const area = (cls: string, row: boolean) => <div class={cls + (str(n, "background") ? " bg-" + str(n, "background") : "") + (n.border ? " edge" : "")} style={{ ...box(n), flexDirection: row ? "row" : "column" }}>{inside()}</div>;
  switch (n.type) {
    case "Row": return area("bw-row", true);
    case "Col": return area("bw-col", false);
    case "Box": return area(str(n, "direction") === "row" ? "bw-row" : "bw-col", str(n, "direction") === "row");
    case "Form": return <form class={"bw-form " + (str(n, "direction") === "row" ? "bw-row" : "bw-col")} style={box(n)} onSubmit={(e) => { e.preventDefault(); const b = [...f.acts.values()].find((a) => a.tone === "submit" && a.form === n); if (b) f.press(b.ref); }}>{inside()}</form>;
    case "Transition": return <>{inside()}</>;
    case "Spacer": return <div class="bw-spacer" style={{ minWidth: px(n.minSize), minHeight: px(n.minSize) }} />;
    case "Divider": return <hr class="bw-hr" style={{ marginBlock: px(n.spacing) }} />;
    case "Title": return <div class={"bw-title s-" + (str(n, "size") || "md") + tone(n) + (n.truncate ? " cut" : "")} style={words(n)}>{str(n, "value")}</div>;
    case "Text": return <div class={"bw-text s-" + (str(n, "size") || "md") + tone(n) + (n.truncate ? " cut" : "") + (n.italic ? " it" : "") + (n.lineThrough ? " gone" : "")} style={words(n)}>{str(n, "value")}</div>;
    case "Caption": return <div class={"bw-cap" + tone(n) + (n.truncate ? " cut" : "")} style={words(n)}>{str(n, "value")}</div>;
    case "Label": return <label class={"bw-label" + tone(n)} for={str(n, "fieldName") ? `${f.uid}-${str(n, "fieldName")}` : undefined} style={words(n)}>{str(n, "value")}</label>;
    case "Markdown": return <div class="bw-md prose" dangerouslySetInnerHTML={{ __html: md(str(n, "value")) }} />;
    case "Icon": return <span class={"bw-icon" + tone(n)}><Icon name={str(n, "name")} size={SIZE[str(n, "size")] || 16} /></span>;
    case "Badge": return <span class={`bw-badge v-${str(n, "variant") || "soft"} c-${str(n, "color") || "secondary"}`}>{str(n, "variant") === "dot" && <i />}{str(n, "label")}</span>;
    case "Progress": { const v = Math.min(1, Math.max(0, num(n, "value") || 0)), label = str(n, "label"); return <div class={"bw-prog" + (label ? "" : " bare")} role="progressbar" aria-valuenow={Math.round(v * 100)} aria-valuemin={0} aria-valuemax={100} aria-label={label || "Progress"}>
      <div class="bw-track"><div style={{ width: v * 100 + "%" }} /></div><span>{label && <em>{label}</em>}<b>{Math.round(v * 100)}%</b></span></div>; }
    case "Image": return <Picture n={n} />;
    case "Chart": return <Plot n={n} />;
    case "Table": return <div class="bw-scroll"><table class="bw-table"><tbody>{kids(n).map((r) => <tr key={r.id} class={r.header ? "head" : ""}>{kids(r).map((c) => {
      const Cell = r.header ? "th" : "td";
      return <Cell key={c.id} scope={r.header ? "col" : undefined} colSpan={num(c, "colSpan")} rowSpan={num(c, "rowSpan")} style={{ textAlign: (str(c, "align") || undefined) as any, width: px(c.width) }}>{kids(c).map((k) => <Draw key={k.id} n={k} f={f} />)}</Cell>;
    })}</tr>)}</tbody></table></div>;
    case "ListView": return <List n={n} f={f} />;
    case "ListViewItem": return <Item n={n} f={f} />;
    case "Button": return <Press n={n} f={f} />;
    default: return str(n, "name") ? <Input n={n} f={f} /> : kids(n).length ? <>{inside()}</> : null;
  }
}

function Press({ n, f }: { n: Node; f: Form }) {
  const a = f.acts.get(n.id), look = str(n, "style"), label = str(n, "label");
  if (!a && n.disabled !== true) return null;
  const icon = (k: string) => str(n, k) && <Icon name={str(n, k)} size={14} />;
  return <button type="button" class={"pill" + (look === "primary" ? " main" : "") + (look === "danger" ? " danger" : "") + (look === "quiet" ? " quiet" : "") + (n.block ? " block" : "")} disabled={!a || (f.locked && !a.url)} title={a?.url ? new URL(a.url).host : undefined} aria-label={a?.label || label} onClick={() => f.press(n.id)}>
    {icon("iconStart")}{f.sending === n.id ? "Sending…" : label}{icon("iconEnd")}
  </button>;
}

const FEW = 6;
function List({ n, f, bare }: { n: Node; f: Form; bare?: boolean }) {
  const all = kids(n), most = num(n, "limit") || FEW, [whole, show] = useState(false), rows = whole || all.length <= most + 1 ? all : all.slice(0, most), name = str(n, "name");
  const title = bare ? "" : str(n, "title");
  return <div class={"bw-list" + (f.missing === name && name ? " miss" : "")} role={name ? "radiogroup" : undefined} aria-label={title || undefined} data-f={name || undefined}>
    {title && <div class="bw-label">{title}</div>}
    {rows.map((r) => <Item key={r.id} n={r} f={f} pick={name} />)}
    {rows.length < all.length && <button type="button" class="linkish bw-more" onClick={() => show(true)}>Show {all.length - rows.length} more</button>}
    {name && own(n) && <Own name={name} f={f} />}
  </div>;
}
function Item({ n, f, pick }: { n: Node; f: Form; pick?: string }) {
  const a = f.acts.get(n.id), value = str(n, "value"), on = !!pick && !!value && f.values[pick] === value;
  const inside = kids(n).map((k) => <Draw key={k.id} n={k} f={f} />), style = { gap: px(n.gap), alignItems: flex(n.align) };
  /* (a button may hold no other, so a row with buttons of its own is no button) */
  const holds = (x: Node): boolean => kids(x).some((k) => k.type === "Button" || holds(k));
  if (pick && value) return <button type="button" role="radio" aria-checked={on} class={"bw-item press" + (on ? " on" : "")} disabled={f.locked} style={style} onClick={() => f.set(pick, value)}>{inside}<span class="bw-tick" aria-hidden="true">{on && Check}</span></button>;
  if (a && !holds(n)) return <button type="button" class="bw-item press" disabled={f.locked && !a.url} style={style} onClick={() => f.press(n.id)}>{inside}</button>;
  return <div class="bw-item" style={style}>{inside}</div>;
}

/* (no value a Bot can give: it has a space at its start) */
const OWN = " own";
const Own = ({ name, f, auto }: { name: string; f: Form; auto?: boolean }) => <input class="field" autofocus={auto} type="text" maxLength={2000} placeholder="Or say it your way…" aria-label="Your own answer" disabled={f.locked} value={f.other[name] ?? ""} onInput={(e) => f.say(name, e.currentTarget.value || (auto ? "" : null))} />;

function Input({ n, f }: { n: Node; f: Form }) {
  const name = str(n, "name"), id = `${f.uid}-${name}`, label = str(n, "label"), v = f.values[name], off = f.locked || n.disabled === true;
  const as = { id, class: "field", disabled: off, "aria-invalid": f.missing === name || undefined, "aria-label": f.named.has(name) || label ? undefined : name, value: String(v ?? ""), placeholder: str(n, "placeholder") || undefined };
  const put = (e: { currentTarget: { value: string } }) => f.set(name, e.currentTarget.value);
  let inner: ComponentChildren;
  switch (n.type) {
    case "Checkbox": return <label class={"bw-check" + (f.missing === name ? " miss" : "")} data-f={name}><input type="checkbox" checked={v === true} disabled={off} onChange={(e) => f.set(name, e.currentTarget.checked)} /><span>{label || name}</span></label>;
    case "Select": inner = <><select {...as} value={name in f.other ? OWN : as.value} onChange={(e) => { const to = e.currentTarget.value; if (to === OWN) f.say(name, ""); else f.set(name, to); }}><option value="">{str(n, "placeholder") || "Choose…"}</option>{choices(n).map((o) => <option key={o.value} value={o.value}>{o.label}</option>)}{own(n) && <option value={OWN}>Something else…</option>}</select>{name in f.other && <Own name={name} f={f} auto />}</>; break;
    case "RadioGroup": inner = <><div class={"bw-radios" + (str(n, "direction") === "col" ? " col" : "")} role="radiogroup" aria-label={str(n, "ariaLabel") || label || name}>{choices(n).map((o) => <button key={o.value} type="button" role="radio" aria-checked={v === o.value} class={"bw-opt" + (v === o.value ? " on" : "")} disabled={off} onClick={() => f.set(name, o.value)}>{o.label}</button>)}</div>{own(n) && <Own name={name} f={f} />}</>; break;
    case "DayPicker": { const on = String(v || "").split(",").filter(Boolean); inner = <div class="bw-radios" role="group" aria-label={label || name}>{DAYS.map((d) => <button key={d} type="button" aria-pressed={on.includes(d)} class={"bw-opt" + (on.includes(d) ? " on" : "")} disabled={off} onClick={() => f.set(name, DAYS.filter((x) => (x === d ? !on.includes(d) : on.includes(x))).join(","))}>{d[0].toUpperCase() + d.slice(1)}</button>)}</div>; break; }
    case "DatePicker": inner = <input {...as} type="date" min={str(n, "min") || undefined} max={str(n, "max") || undefined} onInput={put} />; break;
    case "TimePicker": inner = <input {...as} type="time" min={str(n, "min") || undefined} max={str(n, "max") || undefined} step={(num(n, "step") || 1) * 60} onInput={put} />; break;
    case "Textarea": inner = <textarea {...as} rows={Math.min(12, num(n, "rows") || 3)} maxLength={2000} onInput={put} />; break;
    default: inner = <input {...as} type={["number", "email", "tel", "url"].includes(str(n, "inputType")) ? (str(n, "inputType") as "text") : "text"} maxLength={2000} onInput={put} />;
  }
  return <div class={"bw-field" + (f.missing === name ? " miss" : "")} data-f={name}>{label && !f.named.has(name) && <label class="bw-label" for={id}>{label}{n.required === true && <span class="bw-must"> · needed</span>}</label>}{inner}</div>;
}

/* a picture is somewhere on the web: loading it tells that place, so it is the user's to say */
const SEEN = new Set<string>();
function Picture({ n }: { n: Node }) {
  const src = web(n.src, /^https:\/\//i), host = src && new URL(src).host, [ok, allow] = useState(SEEN.has(host)), [bad, fail] = useState(false);
  if (!src) return null;
  if (!ok || bad) return <button type="button" class="bw-pic ask" disabled={bad} onClick={() => { SEEN.add(host); allow(true); }}><Icon name="download" /><span>{bad ? "The picture didn't load" : "Show the picture"}</span><small>{str(n, "alt") || host}</small></button>;
  return <img class="bw-pic" src={src} alt={str(n, "alt")} referrerpolicy="no-referrer" loading="lazy" style={{ ...box(n), objectFit: (str(n, "fit") || "cover") as any }} onError={() => fail(true)} />;
}

const PAD = { l: 4, r: 4, t: 10, b: 20 };
const COLORS = ["var(--ai-claude)", "var(--ai-gemini)", "var(--ai-chatgpt)", "var(--ai-cursor)"];
const short = new Intl.NumberFormat(undefined, { notation: "compact", maximumFractionDigits: 1 }), full = new Intl.NumberFormat(undefined, { maximumFractionDigits: 2 });
function Plot({ n }: { n: Node }) {
  const c = chart(n), [at, point] = useState(-1), [W, measure] = useState(520), host = useRef<HTMLElement>(null);
  /* drawn as wide as it is shown, so its words keep their size */
  useEffect(() => { const el = host.current; if (!el) return; const o = new ResizeObserver(() => { const w = Math.round(el.clientWidth); if (w > 120) measure(w); }); o.observe(el); return () => o.disconnect(); }, [!!c]);
  if (!c) return null;
  const H = Math.min(320, Math.max(110, num(n, "height") || (num(n, "aspectRatio") ? W / num(n, "aspectRatio")! : 170))), steps = ticks(c.low, c.high), top = Math.max(c.high, steps[steps.length - 1]), bottom = Math.min(c.low, steps[0]);
  const axis = 30, x0 = PAD.l + axis, step = (W - x0 - PAD.r) / c.x.length, y = (v: number) => PAD.t + ((top - v) / (top - bottom || 1)) * (H - PAD.t - PAD.b), mid = (i: number) => x0 + step * (i + 0.5);
  const groups = [...new Set(c.series.map((s, i) => (s.type === "bar" ? s.stack || "i" + i : "")).filter(Boolean))], wide = Math.min(30, (step * 0.66 - 2 * (groups.length - 1)) / Math.max(1, groups.length));
  const bars = c.rows.flatMap((r, i) => { const up = new Map<string, number>(), down = new Map<string, number>(); return c.series.flatMap((s, k) => {
    const v = r[k]; if (s.type !== "bar" || v === null) return [];
    const g = s.stack || "i" + k, m = v < 0 ? down : up, from = m.get(g) || 0; m.set(g, from + v);
    const a = y(Math.max(from, from + v)), h = Math.abs(y(from) - y(from + v)), x = mid(i) - (groups.length * wide + 2 * (groups.length - 1)) / 2 + groups.indexOf(g) * (wide + 2);
    const last = !c.series.some((t, j) => j > k && t.type === "bar" && t.stack && t.stack === s.stack && r[j] !== null && r[j]! < 0 === v < 0);
    return [<path key={i + "-" + k} d={bar(x, a, Math.max(1, wide), Math.max(0.5, h - (s.stack && from ? 2 : 0)), last ? Math.min(4, wide / 2, h) : 0, v < 0)} fill={COLORS[k]} opacity={at < 0 || at === i ? 1 : 0.45} />];
  }); });
  const line = (k: number) => { const runs: [number, number][][] = [[]]; c.rows.forEach((r, i) => (r[k] === null ? runs.push([]) : runs[runs.length - 1].push([mid(i), y(r[k]!)]))); return runs.filter((r) => r.length); };
  const every = Math.ceil(c.x.length / Math.max(1, Math.floor((W - x0) / 62))), legend = n.showLegend !== false && c.series.length > 1;
  const say = (i: number) => c.series.map((s, k) => `${s.label} ${c.rows[i][k] === null ? "nothing" : full.format(c.rows[i][k]!)}`).join(", ");
  return <figure class="bw-chart" ref={host}>
    <svg viewBox={`0 0 ${W} ${H}`} role="img" aria-label={c.x.map((x, i) => `${x}: ${say(i)}`).join(". ").slice(0, 1500)} onPointerLeave={() => point(-1)}
      onPointerMove={(e) => { const b = e.currentTarget.getBoundingClientRect(), i = Math.floor((((e.clientX - b.left) / b.width) * W - x0) / step); point(i >= 0 && i < c.x.length ? i : -1); }}>
      {steps.map((v) => <g key={v}>{n.showGrid !== false && <line x1={x0} x2={W - PAD.r} y1={y(v)} y2={y(v)} class={"grid" + (v === 0 ? " zero" : "")} />}<text x={x0 - 6} y={y(v) + 3.5} text-anchor="end">{short.format(v)}</text></g>)}
      {c.x.map((x, i) => i % every === 0 && <text key={i} x={mid(i)} y={H - 5} text-anchor="middle">{x.length > 11 ? x.slice(0, 10) + "…" : x}</text>)}
      {at >= 0 && c.series.some((s) => s.type !== "bar") && <line class="at" x1={mid(at)} x2={mid(at)} y1={PAD.t} y2={H - PAD.b} />}
      {bars}
      {c.series.map((s, k) => s.type !== "bar" && line(k).map((r, j) => <g key={k + "-" + j}>
        {s.type === "area" && <path d={`M${r[0][0]} ${y(0)}L${r.map((p) => p.join(" ")).join("L")}L${r[r.length - 1][0]} ${y(0)}Z`} fill={COLORS[k]} opacity="0.14" />}
        <path d={"M" + r.map((p) => p.join(" ")).join("L")} fill="none" stroke={COLORS[k]} stroke-width="2" stroke-linejoin="round" stroke-linecap="round" />
        {(r.length === 1 || c.rows.length <= 12) && r.map((p) => <circle key={p[0]} cx={p[0]} cy={p[1]} r="4" fill={COLORS[k]} class="dot" />)}
      </g>))}
    </svg>
    {at >= 0 && <div class="bw-tip" style={{ left: `${(mid(at) / W) * 100}%` }} role="status"><b>{c.x[at]}</b>{c.series.map((s: Series, k) => <span key={k}><i style={{ background: COLORS[k] }} />{s.label}<em>{c.rows[at][k] === null ? "–" : full.format(c.rows[at][k]!)}</em></span>)}</div>}
    {legend && <figcaption>{c.series.map((s, k) => <span key={k}><i style={{ background: COLORS[k] }} />{s.label}</span>)}</figcaption>}
  </figure>;
}
/** A bar with its far end rounded, and its foot flat on the line. */
function bar(x: number, y: number, w: number, h: number, r: number, under: boolean) {
  return under ? `M${x} ${y}h${w}v${h - r}q0 ${r} ${-r} ${r}h${-(w - 2 * r)}q${-r} 0 ${-r} ${-r}z` : `M${x} ${y + h}v${-(h - r)}q0 ${-r} ${r} ${-r}h${w - 2 * r}q${r} 0 ${r} ${r}v${h - r}z`;
}
