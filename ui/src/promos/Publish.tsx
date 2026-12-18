import { useState } from "preact/hooks";
import { host } from "../host";
import { cell, useStore } from "../store";
import { text, setText } from "../chat/compose";
import { openSetup } from "../windows";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { Segmented } from "../ui/Segmented";
import { connections, schedule } from "./data";
import { lib, promoName, promoWhen, promoPick, type Card } from "./lib";
import { connectionReady, modes, scheduleBody, type Schedule } from "./model";

const chosen = cell("");
export function scheduleShort(c: Card) {
  chosen.set(c.id);
  promoPick.set("publish");
}
export function askInChat(prompt: string, agent?: string) {
  if (agent) host.openChatById(agent);
  else host.setView("chat");
  setText([text(), prompt].filter(Boolean).join("\n\n"), true);
}
function nextHour() {
  const d = new Date();
  d.setHours(d.getHours() + 1, 0, 0, 0);
  return new Date(d.getTime() - d.getTimezoneOffset() * 60000).toISOString().slice(0, 16);
}
const dateOf = (at: string) => new Date(at).toLocaleString([], { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });
const upcoming = (item: Schedule) => ["scheduled", "queued", "pending"].includes(item.status);

export function Publish() {
  const platforms = connections.use(), queue = schedule.use(), active = useStore(s => s.nav.chat);
  const cards = [...lib.use().values()].sort((a,b) => promoWhen(b) - promoWhen(a));
  const id = chosen.use(), card = cards.find(c => c.id === id) || cards.find(c => c.agent === active) || cards[0];
  const [platform, setPlatform] = useState(""), [when, setWhen] = useState(nextHour), [now, setNow] = useState(false);
  const [mode, setMode] = useState("direct"), [url, setUrl] = useState(""), [caption, setCaption] = useState<string | null>(null);
  const [note, setNote] = useState("");
  const available = platforms.items.filter(connectionReady);
  const dest = available.find(c => c.platform === platform) || available[0];
  const tiktok = dest?.platform === "tiktok", reels = dest?.platform === "instagram";
  const instant = now || (tiktok && mode === "inbox");
  const title = (id: string) => platforms.items.find(c => c.platform === id)?.name || id;
  const upcomingItems = queue.items.filter(upcoming).sort((a,b) => Date.parse(a.publish_at) - Date.parse(b.publish_at));
  const history = queue.items.filter(s => !upcoming(s)).sort((a,b) => Date.parse(b.publish_at) - Date.parse(a.publish_at));
  const copy = caption ?? card?.caption_text ?? card?.caption ?? "";
  const submit = async () => {
    setNote("");
    if (!instant && !(Date.parse(when) > Date.now())) { setNote("Choose a future date and time."); return; }
    if (reels && !/^https:\/\/[^/\s]+\//i.test(url)) { setNote("Enter a public HTTPS video link for Instagram."); return; }
    const at = instant ? "" : new Date(when).toISOString();
    const r = await schedule.request({ ...scheduleBody(card, promoName(card), dest.platform, at, copy, mode),
      handle: dest.handle, video_url: reels ? url.trim() : "" });
    if (r) setNote(instant ? "Added to the queue." : "Scheduled for " + dateOf(at) + ".");
  };
  const ask = () => {
    const time = instant ? " now" : Number.isFinite(Date.parse(when)) ? " for " + new Date(when).toISOString() : "";
    const delivery = !tiktok ? "" : mode === "inbox" ? " Send a draft to my mobile inbox." : " Use Direct Post.";
    askInChat([
      `Please schedule “${promoName(card)}” (short ${card.id})${dest ? " on " + dest.name : ""}${time}.${delivery}`,
      reels && url ? "Reel URL: " + url : "",
      copy ? "Caption: " + copy : "",
    ].filter(Boolean).join("\n"));
  };
  const row = (s: Schedule) => <SettingsRow key={s.id} title={s.short_title}
    desc={[title(s.platform), s.handle, dateOf(s.publish_at), s.status, s.error].filter(Boolean).join(" · ")}
    ctl={upcoming(s) && <button class="pill sm" disabled={queue.busy} onClick={async () => {
      setNote(""); await schedule.request({ action: "cancel", id: s.id });
    }}>Cancel</button>} />;
  return <div class="pr-new">
    <div class="pr-title"><h2>Publish &amp; schedule</h2><button class="pill" onClick={() => openSetup("connections")}>Settings › Connections</button></div>
    <div class="sg pr-platforms">
      {platforms.items.map(c => <div key={c.platform}>
        <b><span class={"dot" + (connectionReady(c) ? " ok" : "")} />{c.name}</b>
        <span>{connectionReady(c) ? c.handle || "Connected" : "Not connected"}</span>
        <small>{modes[c.platform]}</small>
      </div>)}
    </div>
    {platforms.error && <div role="alert">{platforms.error}</div>}
    <Group title="Schedule a short">
      {!card ? <SettingsRow title="No finished shorts yet" ctl={<button class="pill" onClick={() => promoPick.set("new")}>New short</button>} /> : <>
        <SettingsRow title="Short" labelFor="pr-video" ctl={<select class="r-sel" id="pr-video" value={card.id} onChange={e => {
          chosen.set(e.currentTarget.value); setCaption(null); setUrl(""); setNote("");
        }}>{cards.map(c => <option value={c.id}>{promoName(c)}</option>)}</select>} />
        {dest ? <>
          <SettingsRow title="Platform" labelFor="pr-platform" ctl={<select class="r-sel" id="pr-platform" value={dest.platform}
            onChange={e => { setPlatform(e.currentTarget.value); setNote(""); }}>
            {available.map(c => <option value={c.platform}>{c.name} {c.handle}</option>)}
          </select>} />
          {reels && <SettingsRow title="Public video URL" desc="Instagram fetches this video when your Reel is due." labelFor="pr-public"
            ctl={<input type="url" id="pr-public" class="field" placeholder="https://…" value={url} onInput={e => { setUrl(e.currentTarget.value); setNote(""); }} />} />}
          {tiktok && <SettingsRow title="Delivery" ctl={<Segmented label="Delivery" value={mode} onPick={v => { setMode(v); setNote(""); }}
            options={[{value:"direct", label:"Direct Post"}, {value:"inbox", label:"Mobile Inbox Draft"}]} />} />}
          {!(tiktok && mode === "inbox") && <SettingsRow title="When" desc={!now ? Intl.DateTimeFormat().resolvedOptions().timeZone : undefined} ctl={<>
            <Segmented label="Publish time" value={now} onPick={v => { setNow(v); setNote(""); }} options={[{value:false,label:"Schedule"}, {value:true,label:"Now"}]} />
            {!now && <input aria-label="Local date and time" class="field" type="datetime-local" value={when} onInput={e => { setWhen(e.currentTarget.value); setNote(""); }} />}
          </>} />}
        </> : !platforms.loading && <SettingsRow title="Connect a publishing account to continue." />}
        <div class="pr-copy"><label class="pr-label" for="pr-caption">Caption</label>
          <textarea id="pr-caption" rows={3} maxLength={2200} class="pr-text" value={copy} onInput={e => setCaption(e.currentTarget.value)} />
          <div class="act"><button class="pill main" disabled={!dest || queue.busy || copy.length > 2200} onClick={submit}>
            {tiktok && mode === "inbox" ? "Send draft" : instant ? "Publish now" : "Schedule short"}
          </button>
          <button class="pill" onClick={ask}>Ask AI in chat to schedule</button>
          <span class="sub" role="status">{note}</span></div>
        </div>
      </>}
    </Group>
    {queue.error && <div role="alert">{queue.error}</div>}
    <Group title="Upcoming">{upcomingItems.length ? upcomingItems.map(row) : <SettingsRow title={queue.loading ? "Loading…" : "Nothing scheduled yet."} />}</Group>
    {!!history.length && <Group title="Recent">{history.map(row)}</Group>}
  </div>;
}
