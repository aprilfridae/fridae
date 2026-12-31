/* Where the Bots' logins may come from besides the saved ones: 1Password, Bitwarden, and the mailbox that sign-in codes go to
   (app-rs/src/computer/vaults.rs). A key goes to the server once and never comes back. */
import { useEffect, useState } from "preact/hooks";
import { api } from "../api";
import { at } from "../remote/route";
import { quiet } from "../util";
import { ConnectedRow, FieldList } from "./integrationsCatalog";
import { Banners } from "./shared";

type Kind = "onepassword" | "bitwarden" | "mailbox";
type Store = { linked: boolean; logins: number | null; error: string; reading: boolean };
type Reply = { ok: boolean; able: boolean; onepassword: Store; bitwarden: Store; mailbox: { linked: boolean; address: string; app: boolean } };
type Field = { key: string; label: string; placeholder: string; secret?: boolean };

const KINDS: { kind: Kind; name: string; about: string; how: preact.ComponentChildren; fields: Field[] }[] = [
  { kind: "onepassword", name: "1Password", about: "Bots sign in with the logins of the vaults you choose.",
    how: <>On 1password.com open Developer, then Service Accounts, and make one that can only read a vault you keep for your Bots. Paste its token here.</>,
    fields: [{ key: "token", label: "Service account token", placeholder: "ops_…", secret: true }] },
  { kind: "bitwarden", name: "Bitwarden", about: "Bots sign in with the logins of your vault.",
    how: <>In Bitwarden's web vault open Settings, Security, Keys, and press View API key. Every login in this account is open to your Bots, so an account of their own is safer.</>,
    fields: [{ key: "client_id", label: "client_id", placeholder: "user.…" }, { key: "client_secret", label: "client_secret", placeholder: "", secret: true }, { key: "password", label: "Master password", placeholder: "", secret: true },
      { key: "server", label: "Server (only if it isn't bitwarden.com)", placeholder: "https://vault.example.com" }] },
  { kind: "mailbox", name: "Codes from your email", about: "When a site mails a sign-in code, it is typed in for the Bot.",
    how: <>Use an app password, not your usual one: Gmail, iCloud, Yahoo and Fastmail make them in their security settings. The Bot never sees your mail or the code.</>,
    fields: [{ key: "address", label: "Email address", placeholder: "you@example.com" }, { key: "password", label: "App password", placeholder: "", secret: true }, { key: "host", label: "IMAP server (found by itself for most)", placeholder: "imap.example.com" }] },
];

export function Vaults({ machine }: { machine: string }) {
  const [r, setR] = useState<Reply | null>(null), [form, setForm] = useState<Kind | "">(""), [vals, setVals] = useState<Record<string, string>>({}), [busy, setBusy] = useState(""), [err, setErr] = useState("");
  const take = (x: any) => { if (x?.ok && x.mailbox) setR(x); };
  useEffect(() => { setR(null); setForm(""); void api(at(machine, "/api/vaults")).then(take, () => {}); }, [machine]);
  /* a list that is being read for the first time shows its number once it is there */
  const reading = !!r && (["onepassword", "bitwarden"] as const).some((k) => r[k].linked && r[k].reading);
  useEffect(() => { if (!reading) return; const t = setTimeout(() => void api(at(machine, "/api/vaults")).then(take, () => {}), 2500); return () => clearTimeout(t); }, [reading, r]);
  if (!r?.able) return null;
  const send = async (action: "link" | "unlink" | "refresh", kind: Kind, more = {}) => {
    if (busy) return;
    setBusy(action + kind); setErr("");
    const x = await quiet(at(machine, "/api/vaults"), { action, kind, ...more });
    setBusy("");
    if (x?.ok) { take(x); if (action === "link") { setForm(""); setVals({}); } } else setErr(x?.error || "The server didn't answer. Try again.");
  };
  const open = (kind: Kind) => { setErr(""); setVals({}); setForm(form === kind ? "" : kind); };
  return (
    <div class="cn-connected cn-vaults">
      {!form && <Banners err={err} />}
      {KINDS.map((k) => {
        const mail = k.kind === "mailbox", s = mail ? null : r[k.kind as "onepassword"], on = mail ? r.mailbox.linked : s!.linked;
        const says = !on ? k.about : mail ? r.mailbox.address + (r.mailbox.app ? " · from your Gmail connection" : "") : s!.error || (s!.reading ? "Reading your logins…" : `${s!.logins ?? 0} ${s!.logins === 1 ? "login" : "logins"} with a website`);
        return (
          <ConnectedRow key={k.kind} dot={on ? (s?.error ? "is-err" : "ok") : "paused"} title={k.name} subtitle={says}
            acts={<>
              {on && !mail && <button type="button" class="pill sm quiet" disabled={!!busy} onClick={() => void send("refresh", k.kind)}>{busy === "refresh" + k.kind ? "Reading…" : "Read again"}</button>}
              {on && !(mail && r.mailbox.app) ? <button type="button" class="pill sm ag-danger-btn" disabled={!!busy} onClick={() => void send("unlink", k.kind)}>Unlink</button>
                : <button type="button" class="pill sm quiet" aria-expanded={form === k.kind} disabled={!!busy} onClick={() => open(k.kind)}>{on ? "Use another" : "Link"}</button>}
            </>}
            below={form === k.kind && (
              <form class="cn-vault-form" onSubmit={(e) => { e.preventDefault(); void send("link", k.kind, vals); }}>
                <p class="cn-hint">{k.how}</p>
                <Banners err={err} />
                <div class="cn-setup-fields"><FieldList prefix={"cn-v-" + k.kind + "-"} fields={k.fields} vals={vals} onChange={(key, v) => setVals((x) => ({ ...x, [key]: v }))} /></div>
                <div class="cn-setup-foot">
                  <button type="button" class="pill sm quiet" onClick={() => open(k.kind)}>Cancel</button>
                  <button type="submit" class="pill sm main" disabled={!!busy}>{busy ? (mail ? "Trying it…" : "Reading your logins…") : "Link " + (mail ? "mailbox" : k.name)}</button>
                </div>
              </form>
            )}
          />
        );
      })}
    </div>
  );
}
