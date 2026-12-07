/* Settings, AIs › Advanced: Lead/expert models & swarm ceiling, allowed programs, and Gemini image/texture settings. */
import { useState } from "preact/hooks";
import { api } from "../api";
import { cell, useStore } from "../store";
import { host } from "../host";
import { post } from "../util";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { Switch } from "../ui/Switch";
import { Segmented } from "../ui/Segmented";
import { Field, ListRow } from "../ui/controls";
import { whenShown } from "./state";

const experts = cell<{ list: any; asked: boolean }>({ list: null, asked: false });
async function loadExperts(body?: unknown) {
  const r = await api("/api/experts", body || {});
  if (r && r.ok === false) alert(r.error || "Could not save that.");
  experts.set({ list: r?.list || experts.get().list, asked: true });
}
whenShown(["experts"], () => loadExperts());

function ExpertRow({ x, list }: { x: any; list: any }) {
  const [q, setQ] = useState("");
  const ais: any[] = list.ais || [], pick = (list.table || {})[x.id] || {}, ai: string = pick.ai || "", info = ais.find((a) => a.id === ai);
  const models: [string, string][] = info?.models || [], dflt = info?.default, dn = models.find((m) => m[0] === dflt)?.[1];
  const note = (ai && (list.gaps || {})[ai]) || "", job = (x.job || "").trim(), word = q.trim().toLowerCase(), keep = pick.model || "";
  const all: [string, string][] = !ai ? [["", "Same as the Lead"]] : [["", "Its default" + (dn || dflt ? ` (${dn || dflt})` : "")], ...models, ...(keep && !models.some((m) => m[0] === keep) ? [[keep, `${keep} (not offered now)`] as [string, string]] : [])];
  return (
    <div class="xp-tr"><b>{x.name}</b>
      {ai && models.length > 12 && <input class="r-sel xp-filter" type="search" placeholder="Filter models" aria-label={x.name + ": filter models"} value={q} onInput={(e) => setQ((e.target as HTMLInputElement).value)} />}
      <select class="r-sel" aria-label={x.name + ": AI"} value={ai} onChange={(e) => loadExperts({ expert: x.id, ai: (e.target as HTMLSelectElement).value, model: "" })}>
        <option value="">Same as the Lead</option>
        {ais.filter((a) => a.installed || a.id === ai).map((a) => <option value={a.id}>{a.name + (a.installed ? "" : " (not installed)")}</option>)}
      </select>
      <select class="r-sel" aria-label={x.name + ": model"} disabled={!ai} value={keep} onChange={(e) => loadExperts({ expert: x.id, ai, model: (e.target as HTMLSelectElement).value })}>
        {all.filter(([id, name], i) => i === 0 || !word || id === keep || (name + " " + id).toLowerCase().includes(word)).map(([id, name]) => <option value={id}>{name}</option>)}
      </select>
      <small>{job + (job && !/[.!?]$/.test(job) ? "." : "") + (note ? " " + note : "")}</small>
    </div>
  );
}

function Ceiling() {
  const status = useStore((s) => s.status), [want, setWant] = useState(0), [note, setNote] = useState("");
  const v = want || (typeof status.swarm_ceiling === "number" ? status.swarm_ceiling : 4);
  const pick = async (n: number) => {
    if (want) return;
    setWant(n);
    const r = await post("/api/swarm", { action: "ceiling", value: n });
    if (r?.ok) { if (typeof r.ceiling === "number") host.swarmCeiling(r.ceiling); setNote(""); }
    else setNote(r?.error || "Could not change it.");
    setWant(0);
  };
  return (
    <SettingsRow id="set-swarm" find="swarm ceiling parallel at once" title="Most experts working at once" titleId="sw-cap-title" desc="1 means one at a time; more get it done sooner and use up your plan's usage faster."
      ctl={<Segmented id="sw-cap" labelledBy="sw-cap-title" pressed busy={!!want} value={v} onPick={pick}
        options={[1, 2, 3, 4, 5, 6, 7, 8].map((n) => ({ value: n, label: String(n), say: n === 1 ? "One at a time" : n + " at once", data: { "data-n": String(n) } }))} />}>
      <p class="sr-status" id="sw-cap-note" role="status" hidden={!note}>{note}</p>
    </SettingsRow>
  );
}

export function Experts() {
  const status = useStore((s) => s.status), { list, asked } = experts.use(), known = "ai" in status;
  return (
    <>
      <Group id="set-lead" title="The Lead and its experts">
        <SettingsRow id="set-lead-picks" title="The Lead may pick an AI for a job" labelFor="xp-lead-picks" desc="Now and then the Lead may start an expert on another AI or model; your rows here always win."
          more="Now and then the Lead may start an expert on another AI or model; your rows here always win. An expert on Same as the Lead uses the Lead's model, so a Lead on a big model uses up that plan faster. Once you pick an AI, the expert uses that AI's default model unless you pick one. Only AIs installed on this computer are offered."
          ctl={<Switch id="xp-lead-picks" on={!!list && list.lead_may_pick !== false} onChange={(on) => loadExperts({ lead_may_pick: on })} />} />
        <SettingsRow id="set-strong-lead" title="Keep the Lead on a strong model" labelFor="xp-strong-lead" desc="A run's Lead plans and splits the work, so it never runs on DeepSeek or GLM. Turn off to let it."
          ctl={<Switch id="xp-strong-lead" on={known && status.strong_lead !== false} onChange={async (on) => { await api("/api/strong-lead", { on }); await host.refresh(); }} />} />
        <Ceiling />
      </Group>
      <Group id="set-expert-ais" find="model roster" title="Each expert's AI">
        <div id="xp-table" class="sg-list su-block">{list ? (list.experts || []).map((x: any) => <ExpertRow x={x} list={list} />) : asked ? "Loading..." : null}</div>
      </Group>
    </>
  );
}

export function Permissions() {
  const status = useStore((s) => s.status), list: string[] = status.commands || [], [name, setName] = useState("");
  const add = async () => { const n = name.trim(); if (!n) return; await host.allowCommands([n], true); setName(""); };
  return (
    <Group id="set-commands" find="allow command run" title="Programs agents may run">
      <div class="sg-list" id="cmd-list">
        {list.map((n) => <ListRow name={n} line="Runs without asking."><button class="pill sm" aria-label={"Remove " + n} onClick={() => host.allowCommands([n], false)}>Remove</button></ListRow>)}
      </div>
      <SettingsRow id="set-allow" title="Allow a program" labelFor="cmd-name" desc="It then runs in every chat without asking."
        ctl={<Field id="cmd-name" value={name} onInput={setName} onEnter={add} placeholder="A program name, like git or python" label="A program to allow"><button class="pill" id="cmd-add" onClick={add}>Allow</button></Field>} />
    </Group>
  );
}

export function Images() {
  const status = useStore((s) => s.status), [key, setKey] = useState("");
  const set = async (body: unknown) => { await api("/api/gemini", body); await host.refresh(); };
  const how = ((status.ai || {}).installed || {}).gemini ? "Made through Antigravity on your own Google account, at no extra cost. If that fails, " + (status.gemini_api ? "your API key is used." : "you get the prompt to run in Gemini yourself.")
    : status.gemini_api ? "Made automatically with your API key. Google charges for each one." : "Made through your own Gemini chat, at no extra cost." + (status.gemini ? " A key is saved but switched off." : "");
  const known = "ai" in status || "gemini" in status;
  return (
    <>
      <Group id="set-ai-images" title="AI images">
        <SettingsRow id="set-gem-images" find="icons thumbnail art gemini antigravity" title="Agents may generate images with Gemini" labelFor="gem-images" desc="Icons, thumbnail art and UI art, each using some of your Gemini plan. Off: agents ask you first."
          more="Icons, thumbnail art and UI art are made through Antigravity, and each picture uses some of your Gemini plan. One chat may start 12 an hour and one project's team 30, textures included. Off: agents ask you first."
          ctl={<Switch id="gem-images" on={status.gemini_images !== false} onChange={(on) => set({ images: on })} />} />
      </Group>
      <Group id="set-textures" title="Textures">
        <SettingsRow id="set-texture-how" title="How textures are made" desc={known ? how : ""} descId="gem-state"
          more="Without Antigravity, you get the prompt, make the image in your own Gemini chat, and it is picked up when you copy it. A key is only used if you switch it on below; Google then charges about 3 cents an image. The /texture, /particle and /decal commands always use your own chat. Textures only: never UI, icons or lettering. Cursor chats use only a key saved here, not one set in your computer's environment." />
        <SettingsRow id="set-gem-key" find="api key google" title="Gemini API key" labelFor="gem-key" desc="Only used if you switch it on below."
          ctl={<Field id="gem-key" type="password" value={key} onInput={setKey} placeholder="Gemini API key" label="Gemini API key">
            <button class="pill" id="gem-save" onClick={async () => { const k = key.trim(); if (!k) return; await api("/api/gemini", { key: k }); setKey(""); host.refresh(); }}>Save</button>
            <button class="pill" id="gem-clear" style={known && !status.gemini ? "display: none;" : undefined} onClick={() => set({ key: "" })}>Remove key</button></Field>} />
        <SettingsRow id="set-gem-api" title="Use my API key" desc="Google charges for each image, about 3 cents."
          ctl={<Switch id="gem-api" label="Use my API key (Google charges per image)" hidden={known && !status.gemini} on={!!status.gemini_api} onChange={(on) => set({ use_api: on })} />} />
      </Group>
    </>
  );
}
