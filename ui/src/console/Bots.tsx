/* The server's page, Bots & routines: the projects' Bots, what runs by the clock, and what new Bots run on (Settings' own). */
import { useEffect, useState } from "preact/hooks";
import { engines } from "../bots/page";
import { bots } from "../settings/bots";
import { BotEngine, BotList, BotServices, BotStart, othersToo } from "../settings/BotSettings";
import { RequestLimits } from "../settings/RequestLimits";
import { managers } from "../manager/model";
import { Fold } from "../settings/Fold";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { Press } from "../ui/controls";
import { Switch } from "../ui/Switch";
import { loadRoutines, routines, tellRoutine, type Routine } from "./data";
import { failed, routineWords } from "./words";

function Row({ r }: { r: Routine }) {
  const [said, setSaid] = useState("");
  const tell = async (action: "toggle" | "run_now" | "stop", on?: boolean) => setSaid(await tellRoutine(r.id, action, on));
  return <SettingsRow id={"rt-" + r.id} title={r.name} descCls={failed(r) ? "cn-failed" : undefined} desc={routineWords(r, Date.now() / 1000)}
    ctl={<>
      {r.running ? <Press cls="pill sm" say={"Stop " + r.name} onPress={() => tell("stop")}>Stop</Press> : <Press cls="pill sm" say={"Run " + r.name + " now"} onPress={() => tell("run_now")}>Run now</Press>}
      <Switch id={"rt-on-" + r.id} label={r.name} on={r.enabled} onChange={(on) => void tell("toggle", on)} />
    </>}>
    {said && <p class="sr-status rm-error" role="alert">{said}</p>}
  </SettingsRow>;
}

export function Bots() {
  const list = routines.use(), here = !!engines.use()[""], others = !here || othersToo(bots.use()), limits = Object.values(managers.use()).some((m) => m.on && !m.twin && m.limits);
  useEffect(() => {
    void loadRoutines();
    const t = setInterval(() => { if (!document.hidden) void loadRoutines(); }, 15000);
    return () => clearInterval(t);
  }, []);
  return <>
    <Group id="set-bots" title="Bots"><div class="cn-bots"><BotList none={<p class="st-note">No project has a Bot yet.</p>} /><BotStart /><BotEngine /></div></Group>
    <Group id="cn-routines" title="Routines">
      {list === null ? <SettingsRow title="Reading the list…" /> : list.length ? list.map((r) => <Row key={r.id} r={r} />)
        : <SettingsRow title="No routines" desc="Ask a Bot, or any chat, to do something every day or when a webhook comes. It is listed here then." />}
    </Group>
    {(others || limits) && <Group id="cn-bot-more" title="Setup">
      {others && <Fold title="Services and CLIs that can be a Bot"><div class="sg"><BotServices /></div></Fold>}
      {limits && <Fold title="Request limits"><RequestLimits /></Fold>}
    </Group>}
  </>;
}
