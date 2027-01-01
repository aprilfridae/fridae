import { useState } from "preact/hooks";
import { askManager, managers, type Manager } from "../manager/model";
import { limitsOf, type Limits } from "../manager/requestLimits";

export function RequestLimits() {
  const bots = Object.values(managers.use()).filter(m => m.on && !m.twin && m.limits);
  const [key, choose] = useState("");
  const bot = bots.find(m => m.key === key) || bots[0];
  if (!bot) return null;
  return <div class="gb-all gb-start gb-budget">
    <div class="gb-may">
      <label for="gb-limit-owner"><span>Request limits</span><small>New worker starts and retries wait when a limit is reached. Blank means off.</small></label>
      <select class="r-sel" id="gb-limit-owner" value={bot.key} onChange={e => choose(e.currentTarget.value)}>
        {bots.map(m => <option value={m.key} key={m.key}>{m.project.split(/[\\/]/).pop()} · {m.name || "Bot"}</option>)}
      </select>
    </div>
    <Fields key={bot.key} bot={bot} />
  </div>;
}

function Fields({bot}:{bot:Manager}) {
  const [values, set] = useState(() => ({
    usd:String(bot.limits?.usd || ""), attempts:String(bot.limits?.attempts || ""), minutes:String(bot.limits?.minutes || "")
  }));
  const [busy, saving] = useState(false), [message, say] = useState("");
  const limits = limitsOf(values.usd, values.attempts, values.minutes);
  async function save() {
    if (!limits || busy) return;
    saving(true);
    const r = await askManager(bot.key, {action:"limits", limits});
    saving(false);
    say(r?.ok ? "Limits saved" : r?.error || "Unable to save these limits.");
  }
  function field(k:keyof Limits, name:string) {
    return <div class="gb-may">
      <label for={"gb-limit-"+k}>{name}</label>
      <input class="r-sel" id={"gb-limit-"+k} placeholder="Off" type="number" min="0" step={k === "usd" ? "any" : "1"}
        disabled={busy} value={values[k]} onInput={e=>{ set({...values,[k]:e.currentTarget.value}); say(""); }} />
    </div>;
  }
  return <>
    {field("usd","API value ($)")}
    {field("attempts","Worker attempts")}
    {field("minutes","Elapsed minutes")}
    <div class="gb-may">
      <small role="status">{!limits ? "Use positive numbers and whole attempts and minutes." : message ||
        "Includes reported and estimated API value. Late or unpriced usage can exceed this limit. Active work continues."}</small>
      <button class="pd-btn sm primary" disabled={busy || !limits} onClick={save}>Save limits</button>
    </div>
  </>;
}
