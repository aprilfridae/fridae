/* The server's page, Overview: what needs the user, the server itself, and how each of the other pages stands. */
import { useEffect, useState } from "preact/hooks";
import { host } from "../host";
import { useStore } from "../store";
import { post } from "../util";
import { byBot, managers } from "../manager/model";
import { installs } from "../settings/catalog";
import { fmtBytes } from "../settings/Cleanup";
import { showPage } from "../settings/state";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { CopyBtn, Press } from "../ui/controls";
import { Chevron } from "../ui/icons";
import { line, loadRoutines, restart, routines, server, type Server } from "./data";
import { accounts } from "./accounts";
import { failed, plural, runsFor, stopWords, workWords } from "./words";
import { updateWords } from "./Updates";

/** A computer that asks to be paired with this server. */
function Asking({ a }: { a: { req: string; name: string; addr: string } }) {
  const [said, setSaid] = useState("");
  const reply = async (allow: boolean) => {
    const r = await post("/api/remote/answer", { req: a.req, allow });
    setSaid(r?.ok ? "" : r?.error || "Could not answer. Try again.");
    await host.refresh();
  };
  return <SettingsRow title={a.name + " wants to connect"}
    desc={`It asks from ${a.addr}, on your network. Allowed, it can use this server's fridae as you do.`}
    ctl={<><Press cls="pill sm" onPress={() => reply(false)}>Don't allow</Press><Press cls="pill sm main" onPress={() => reply(true)}>Allow</Press></>}>
    {said && <p class="sr-status rm-error" role="alert">{said}</p>}
  </SettingsRow>;
}

function NeedsYou({ s }: { s: Server }) {
  const status = useStore("status"), ais = useStore("ais"), asks: any[] = Array.isArray(status.remote_asks) ? status.remote_asks : [];
  const out = accounts(status.ai, ais).filter((a) => a.needs), low = s.disk.total_bytes > 0 && s.disk.free_bytes < s.disk.total_bytes * 0.05;
  if (!asks.length && !out.length && !low) return null;
  return <Group id="cn-needs" title="Needs you">
    {asks.map((a) => <Asking key={a.req} a={a} />)}
    {out.map((a) => <SettingsRow key={a.id} title={a.title} desc={a.why} ctl={<button type="button" class="pill sm main" onClick={() => showPage("ais")}>{a.waiting ? "Finish signing in" : "Sign in"}</button>} />)}
    {low && <SettingsRow title="The disk is almost full" desc={`${fmtBytes(s.disk.free_bytes)} left. Leftovers of old chats and builds can go.`}
      ctl={<button type="button" class="pill sm main" onClick={() => showPage("cleanup")}>Clean up</button>} />}
  </Group>;
}

/** Whether it runs, and starting it again: now, after saying what that stops, or once nothing works. */
export function Running({ s }: { s: Server }) {
  const [ask, setAsk] = useState(false), [said, setSaid] = useState(""), how = line.use(), works = s.working.length > 0, waits = s.restart.waiting;
  const tell = async (when: "idle" | "now" | "cancel") => { setSaid(await restart(when)); setAsk(false); };
  useEffect(() => { if (how) setAsk(false); }, [how]);
  if (how === "restarting") return <SettingsRow id="cn-running" title="Restarting" desc="This page comes back by itself in a few seconds." />;
  const facts = [`fridae ${s.version}`, `running for ${runsFor(s.now - s.started_at)}`, works ? workWords(s.working) + " working" : "nothing working"].join(" · ");
  return <SettingsRow id="cn-running" title={waits ? "Restarts when nothing is working" : "Running"} desc={facts}
    ctl={s.restart.can ? <>
      <button type="button" class="pill sm" id="cn-now" aria-expanded={ask} aria-controls="cn-ask" onClick={() => setAsk(!ask)}>Restart now…</button>
      {waits ? <Press cls="pill sm" onPress={() => tell("cancel")}>Don't restart</Press>
        : works && <Press cls="pill sm" id="cn-idle" title="It waits until every chat and script is done." onPress={() => tell("idle")}>Restart when idle</Press>}
    </> : undefined}
    after={<div class={"wg-grow" + (ask ? " open" : "")} inert={!ask}><div class="wg-grow-in"><div class="cn-ask" id="cn-ask" role="group" aria-label="Restart the server">
      <span>{works ? `This stops ${stopWords(s.working)}. Chats keep what they have so far.` : "Nothing is working. It is back in a few seconds."}</span>
      <span class="act"><button type="button" class="pill sm" onClick={() => setAsk(false)}>Cancel</button><Press cls="pill sm danger" id="cn-sure" onPress={() => tell("now")}>Restart now</Press></span>
    </div></div></div>}>
    {said && <p class="sr-status rm-error" role="alert">{said}</p>}
  </SettingsRow>;
}

const Go = ({ id, name, hint, bad }: { id: string; name: string; hint?: string; bad?: boolean }) =>
  <button type="button" class="sf-jump cn-go" data-go={id} onClick={() => showPage(id)}><span>{name}</span>{hint && <small class={bad ? "bad" : ""}>{hint}</small>}{Chevron}</button>;

function Rest({ s }: { s: Server }) {
  const status = useStore("status"), ais = useStore("ais"), all = managers.use(), list = routines.use(), plugins = Object.keys(installs.use()).length;
  const mine = accounts(status.ai, ais), bots = Object.values(all).filter((m) => byBot(m) && !m.twin).length, on = (list || []).filter((r) => r.enabled).length, bad = (list || []).filter(failed).length;
  return <Group id="cn-rest" title="Everything else">
    <Go id="ais" name="AIs" hint={mine.length ? `${mine.filter((a) => a.ok).length} of ${mine.length} signed in` : "None installed"} />
    <Go id="bots" name="Bots & routines" bad={bad > 0} hint={bad ? `${plural(bad, "routine")} failed` : [plural(bots, "Bot"), list && `${plural(on, "routine")} on`].filter(Boolean).join(" · ")} />
    <Go id="plugins" name="Plugins" hint={`${plugins} installed`} />
    <Go id="computers" name="Computers" hint={s.paired ? `${s.paired} paired` : "None paired yet"} />
    <Go id="updates" name="Updates" hint={updateWords(status.update, s.version).short} />
    <Go id="logs" name="Log" bad={s.errors > 0} hint={s.errors ? `${plural(s.errors, "error")} since it started` : "No errors since it started"} />
  </Group>;
}

export function Overview({ onReady }: { onReady?: () => void }) {
  const s = server.use();
  useEffect(() => { if (s) onReady?.(); }, [!s]);
  useEffect(() => { void loadRoutines(); }, []);
  if (!s) return <p class="sub" role="status">{line.use() === "gone" ? "The server does not answer. Trying again…" : "Asking the server…"}</p>;
  const disk = s.disk, used = disk.total_bytes ? Math.min(100, (1 - disk.free_bytes / disk.total_bytes) * 100) : 0;
  return <>
    <NeedsYou s={s} />
    <Group id="cn-server" title="Server">
      <Running s={s} />
      <SettingsRow id="cn-address" title="Address" desc={location.origin} ctl={<CopyBtn text={location.origin} />} />
      {disk.total_bytes > 0 && <SettingsRow id="cn-disk" title="Disk" desc={`${fmtBytes(disk.free_bytes)} free of ${fmtBytes(disk.total_bytes)}`}
        ctl={<i class="cn-bar" role="img" aria-label={`${Math.round(used)}% used`}><b style={{ width: used + "%" }} /></i>} />}
    </Group>
    <Rest s={s} />
  </>;
}
