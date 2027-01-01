/* What was connected to a server before there were Connected apps: programs its chats can use, where alerts go, what starts work
   from outside, and saved website logins. They go on working. Here they are looked after: tried, switched off, changed and
   removed. New ones are not made here, and where there are none this is not there either. */
import { useCallback, useEffect, useState } from "preact/hooks";
import { api } from "../api";
import { useHeadlessServers } from "../agents/servers";
import { at } from "../remote/route";
import { useStore } from "../store";
import { Switch } from "../ui/Switch";
import { ago, copyText, valOf } from "../util";
import { Fold } from "./Fold";

type Kind = "mcp" | "outbound" | "inbound" | "cred";
type One = { id: string; name?: string; enabled?: boolean; label?: string; domain?: string; login_url?: string; username?: string; notes?: string; has_totp?: boolean; description?: string; transport?: string; url?: string; command?: string;
  kind?: string; telegram_chat_id?: string; last_error?: string | null; last_sent_at?: number | null; endpoint_path?: string; hits?: number; deliveries?: { at: number; event: string; status: string; note?: string | null }[] };
type All = Record<Kind, One[]>;
const LISTS: Record<Kind, string> = { mcp: "mcp_servers", outbound: "outbound", inbound: "inbound", cred: "site_credentials" };
const TITLES: Record<Kind, string> = { mcp: "Programs for chats", outbound: "Alerts", inbound: "Webhooks", cred: "Website logins" };
const KINDS = Object.keys(LISTS) as Kind[];
/** The lists in an answer, or null when it is none. */
export const listsOf = (r: any): All | null => (!r || r.ok === false ? null : Object.fromEntries(KINDS.map((k) => [k, Array.isArray(r[LISTS[k]]) ? r[LISTS[k]] : []])) as All);
export const nameOfOne = (k: Kind, x: One) => (k === "cred" ? x.label || x.domain || "" : x.name || "");
/** What one is, in a line. Never a secret: the server sends none. */
export function lineOf(k: Kind, x: One): string {
  if (k === "cred") return [x.domain, x.username, x.has_totp && "two-step code", x.notes].filter(Boolean).join(" · ");
  if (k === "inbound") return `${x.endpoint_path || "/api/hooks/in/" + x.id} · came ${x.hits || 0} times`;
  if (k === "outbound") return x.last_error || (x.kind === "telegram" ? `Telegram chat ${x.telegram_chat_id || ""}` : x.kind || "") + (x.last_sent_at ? ` · last sent ${ago(x.last_sent_at)}` : "");
  return x.description || (x.transport === "http" ? x.url : x.command) || "";
}

export function Earlier() {
  const { primary } = useHeadlessServers(), open = useStore((s) => s.settings.open);
  return primary && open ? <List key={primary.id} m={primary.id} name={primary.name} /> : null;
}
function List({ m, name }: { m: string; name: string }) {
  const [all, setAll] = useState<All | null>(null);
  const load = useCallback(async () => { const l = listsOf(await api(at(m, "/api/hooks")).catch(() => null)); if (l) setAll(l); }, [m]);
  useEffect(() => { void load(); }, [load]);
  if (!all || !KINDS.some((k) => all[k].length)) return null;
  const tell = async (body: Record<string, unknown>) => { const r: any = await api(at(m, "/api/hooks"), body).catch(() => null); if (r?.ok) void load(); return r || { ok: false, error: "The server can't be reached right now." }; };
  return <Fold id="set-earlier" title="Earlier connections" hint={m ? name : undefined}>
    <p class="sub er-lede">Set up before there were Connected apps. They go on working, and you can change or remove them here.</p>
    {KINDS.filter((k) => all[k].length).map((k) => <section key={k} class="er-part" aria-label={TITLES[k]}><h4>{TITLES[k]}</h4><ul>{all[k].map((x) => <Row key={x.id} k={k} x={x} tell={tell} />)}</ul></section>)}
  </Fold>;
}
function Row({ k, x, tell }: { k: Kind; x: One; tell(body: Record<string, unknown>): Promise<any> }) {
  const [busy, setBusy] = useState(false), [said, setSaid] = useState<{ ok: boolean; text: string } | null>(null), [view, setView] = useState<"" | "remove" | "edit" | "came">("");
  const name = nameOfOne(k, x);
  const go = async (body: Record<string, unknown>, done = "") => {
    setBusy(true); setSaid(null);
    const r = await tell({ id: x.id, ...body });
    setBusy(false);
    if (!r.ok) setSaid({ ok: false, text: r.error || "That did not work." }); else { if (done) setSaid({ ok: true, text: r.message || done }); setView(""); }
  };
  const pill = (words: string, f: () => void, cls = "") => <button type="button" class={"pill sm" + cls} disabled={busy} aria-label={`${words}: ${name}`} onClick={f}>{words}</button>;
  return <li>
    <div class="er-row">
      <div class="er-text"><b>{name}</b><small>{lineOf(k, x)}</small></div>
      <div class="er-acts">
        {(k === "mcp" || k === "outbound") && pill("Test", () => void go({ action: "test_" + k }, k === "mcp" ? "It answers." : "Sent."))}
        {k === "inbound" && <>{!!x.deliveries?.length && pill("What came", () => setView(view === "came" ? "" : "came"))}{pill("Copy address", () => void copyText(x.endpoint_path || "/api/hooks/in/" + x.id).then((ok) => setSaid({ ok, text: ok ? "Copied. Your server's own web address goes before it." : "It could not be copied." })))}</>}
        {k === "cred" && pill("Edit", () => setView(view === "edit" ? "" : "edit"))}
        {pill("Remove", () => setView("remove"))}
        {k !== "cred" && <Switch label={`${name} is on`} on={!!x.enabled} disabled={busy} onChange={(on) => void go({ action: "toggle_" + k, enabled: on })} />}
      </div>
    </div>
    {view === "remove" && <div class="er-ask" role="group" aria-label={`Remove ${name}?`}><span>Remove “{name}”? This can't be undone.</span><button type="button" class="pill sm" autofocus onClick={() => setView("")}>Keep</button><button type="button" class="pill sm main" disabled={busy} onClick={() => void go({ action: "delete_" + k })}>{busy ? "Removing…" : "Remove"}</button></div>}
    {view === "came" && <ul class="er-came">{x.deliveries!.map((d, i) => <li key={i}><b>{d.event}</b><span>{d.status + (d.note ? ": " + d.note : "")}</span><time>{ago(d.at)}</time></li>)}</ul>}
    {view === "edit" && <Login x={x} busy={busy} save={(body) => void go(body, "Saved.")} />}
    {said && <p class={"er-said" + (said.ok ? "" : " bad")} role="status">{said.text}</p>}
  </li>;
}
function Login({ x, busy, save }: { x: One; busy: boolean; save(body: Record<string, unknown>): void }) {
  const [v, setV] = useState<Record<string, string>>({ label: x.label || "", domain: x.domain || "", login_url: x.login_url || "", username: x.username || "", password: "", totp_secret: "", notes: x.notes || "" });
  const line = (key: string, words: string, secret?: boolean) => <label><span>{words}</span><input class="field" type={(secret ? "password" : "text") as "text"} autocomplete="off" value={v[key]} onInput={(e) => setV({ ...v, [key]: valOf(e) })} /></label>;
  const { password, totp_secret, ...rest } = v;
  return <form class="er-form" onSubmit={(e) => { e.preventDefault(); save({ action: "update_cred", ...rest, ...(password ? { password } : {}), ...(totp_secret.trim() ? { totp_secret: totp_secret.trim() } : {}) }); }}>
    {line("label", "Name")}{line("domain", "Website")}{line("login_url", "Sign-in page")}{line("username", "Username or email")}{line("password", "New password (empty keeps it)", true)}{line("totp_secret", "New two-step secret (empty keeps it)", true)}{line("notes", "Notes")}
    <button type="submit" class="pill sm main" disabled={busy || !v.domain.trim() || !v.username.trim()}>{busy ? "Saving…" : "Save"}</button>
  </form>;
}
