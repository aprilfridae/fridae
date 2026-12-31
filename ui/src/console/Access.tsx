/* The server's page, Sign-in: who may open this page, and from where. */
import { useState } from "preact/hooks";
import { api } from "../api";
import { copyText } from "../util";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { CopyBtn, Press } from "../ui/controls";
import { server } from "./data";
import { makeLink } from "./loginLink";
import { plural } from "./words";

const COMMAND = "fridae-headless --web-url";

/** A link that signs another browser in, once: copied, and only shown when it can't be. */
function Link() {
  const [said, setSaid] = useState(""), [shown, setShown] = useState("");
  const make = async () => {
    setSaid(""); setShown("");
    const r = await makeLink();
    if ("error" in r) { setSaid(r.error); return; }
    const copied = await copyText(r.link);
    setSaid(`${copied ? "Copied." : "Copy it from here."} It works once, within ${plural(r.minutes, "minute")}.`);
    if (!copied) setShown(r.link);
  };
  return <SettingsRow id="cn-link" title="Sign-in link" desc="Signs in one more browser, such as your phone's, without the token. Whoever opens it first is signed in, so send it only to yourself."
    ctl={<Press cls="pill sm main" id="cn-make-link" onPress={make}>Copy a sign-in link</Press>}>
    {said && <p class="sr-status" role="status">{said}</p>}
    {shown && <input class="field cn-link" readOnly aria-label="Sign-in link" value={shown} onFocus={(e) => e.currentTarget.select()} />}
  </SettingsRow>;
}

export function Access() {
  const web = server.use()?.web, [ask, setAsk] = useState(false), [said, setSaid] = useState("");
  const out = async (everywhere: boolean) => {
    let r: any = null;
    try { r = await api("/api/web-signout", { everywhere }); } catch {}
    if (r?.ok) location.replace("/"); else setSaid("Could not sign out. Try again.");
  };
  return <>
    <Group id="cn-browsers" title="Browsers">
      <SettingsRow id="set-web-signout" title="This browser" desc="It stays signed in, also when the server restarts. After 30 days without a visit it has to sign in again."
        ctl={<Press cls="pill sm" onPress={() => out(false)}>Sign out</Press>} />
      <SettingsRow id="cn-everywhere" title="Every browser" desc={web ? `${plural(web.signed_in, "browser")} signed in.` : undefined}
        ctl={<button type="button" class="pill sm" aria-expanded={ask} onClick={() => setAsk(!ask)}>Sign out everywhere…</button>}
        after={<div class={"wg-grow" + (ask ? " open" : "")} inert={!ask}><div class="wg-grow-in"><div class="cn-ask" role="group" aria-label="Sign out everywhere">
          <span>Every browser has to sign in again, this one too. Paired computers stay connected.</span>
          <span class="act"><button type="button" class="pill sm" onClick={() => setAsk(false)}>Cancel</button><Press cls="pill sm danger" onPress={() => out(true)}>Sign out everywhere</Press></span>
        </div></div></div>}>
        {said && <p class="sr-status rm-error" role="alert">{said}</p>}
      </SettingsRow>
    </Group>
    <Group id="cn-way-in" title="Signing in">
      <Link />
      <SettingsRow id="cn-token" title="Access token" desc={<>Run <code>{COMMAND}</code> on the server. It prints the address, a sign-in link and the token, which is new each time the server starts.</>} ctl={<CopyBtn text={COMMAND} label="Copy command" />} />
      {web && <SettingsRow id="cn-listens" title="Reached from" desc={web.listens === "network" ? `Every network this server is on, port ${web.port}.` : web.listens === "here" ? `This server itself only, port ${web.port}. From elsewhere it takes an SSH tunnel.` : `One network address, port ${web.port}.`}
        more={<><p>{web.urls.join(", ")}{web.hosts.length ? `. Also as ${web.hosts.join(", ")}` : ""}</p><p>FRIDAE_WEB_HOST, FRIDAE_WEB_PORT and FRIDAE_WEB_ALLOWED_HOSTS in the server's service set this, from its next start.</p></>} />}
    </Group>
  </>;
}
