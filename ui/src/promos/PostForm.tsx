/* Schedule & Post: send one short to any number of connected accounts, now or at a set time. Each account is its own
   post, so a short can go to two YouTube channels, Instagram Reels and TikTok in one go. */
import { useEffect, useState } from "preact/hooks";
import { openSetup } from "../windows";
import { Grow } from "../ui/MorphPane";
import { SlideTabs } from "../ui/SlideTabs";
import { connections, schedule } from "./data";
import { promoName, type Card } from "./lib";
import { dayTimeIn, say, shortsOpen, type Posts } from "./library";
import { CAPTION_MAX, connectionId, connectionReady, PLATFORM_POST, platformName, scheduleBody, type Connection, type TikTokMode } from "./model";
import { byService, handleOf } from "./PromoNav";
import { PlatformIcon } from "./platforms";

const TICK = <svg width="10" height="10" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2.5 6.4l2.4 2.4 4.6-5.3" /></svg>;
const WHEN = [{ id: "now" as const, label: "Now" }, { id: "later" as const, label: "Schedule" }];
const TIKTOK: { id: TikTokMode; label: string; title: string }[] = [
  { id: "direct", label: "Post directly", title: "Goes live on TikTok" },
  { id: "inbox", label: "Send as draft", title: "Lands in the account’s TikTok inbox, to finish and post in the app" },
];
const pad = (n: number) => String(n).padStart(2, "0");
/* The value a datetime-local input wants, in this computer's time. */
const local = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
const tomorrowAt9 = () => { const d = new Date(); d.setDate(d.getDate() + 1); d.setHours(9, 0, 0, 0); return local(d); };
const accountsWord = (n: number) => (n === 1 ? "1 account" : n + " accounts");

export function PostForm({ card, posts, preset, onDone }: { card: Card; posts: Posts; preset?: string; onDone?: () => void }) {
  const accounts = byService(connections.watch().items), busy = schedule.watch().busy;
  /* an account that already has this short live, queued or sending cannot take it twice; a failed one can try again */
  const taken = new Map(posts.all.filter((x) => x.status !== "failed").map((x) => [x.account || "", x.status]));
  const usable = (a: Connection) => connectionReady(a) && !taken.has(connectionId(a));
  const start = () => (preset && accounts.some((a) => connectionId(a) === preset && usable(a)) ? [preset] : []);
  const [picked, setPicked] = useState<string[]>(start);
  const [title, setTitle] = useState(promoName(card)), [caption, setCaption] = useState(card.caption_text ?? card.caption ?? "");
  const [when, setWhen] = useState<"now" | "later">("later"), [at, setAt] = useState(tomorrowAt9), [err, setErr] = useState("");
  const [tiktok, setTikTok] = useState<TikTokMode>("direct");
  useEffect(() => { setPicked(start()); setTitle(promoName(card)); setCaption(card.caption_text ?? card.caption ?? ""); setErr(""); }, [card.id]);

  const chosen = picked.filter((id) => accounts.some((a) => connectionId(a) === id && usable(a)));
  const goesTo = (platform: string) => chosen.some((id) => accounts.find((a) => connectionId(a) === id)?.platform === platform);
  const hasYouTube = goesTo("youtube"), hasTikTok = goesTo("tiktok");
  const toggle = (id: string) => { setErr(""); setPicked((p) => (p.includes(id) ? p.filter((x) => x !== id) : [...p, id])); };
  const send = async () => {
    const time = when === "later" ? new Date(at) : null;
    if (time && !(time.getTime() > Date.now())) { setErr("Pick a time in the future."); return; }
    setErr("");
    const r = await schedule.request(scheduleBody(card, promoName(card), chosen, time ? time.toISOString() : "", caption.trim(), hasYouTube ? title.trim() : "", tiktok));
    if (!r?.ok) { setErr(r?.error || "Could not send this short. Try again."); return; }
    const sent = chosen.slice();
    if (time) say(`Scheduled for ${dayTimeIn(time.getTime())} on ${accountsWord(sent.length)}`, async () => {
      const u = await schedule.request({ action: "cancel", short_id: card.id, accounts: sent });
      say(u?.ok ? "Schedule undone" : (u?.error || "Could not undo schedule."));
    });
    else say(`Posting to ${accountsWord(sent.length)}`);
    setPicked([]); onDone?.();
  };

  if (!accounts.length) return (
    <div class="sh-none">
      <p>No accounts connected yet. Connect YouTube, Instagram Reels or TikTok once, and every short can post to them.</p>
      <button type="button" class="pill sm" onClick={() => { shortsOpen.set(""); openSetup("connections"); }}>Open Connections</button>
    </div>
  );
  return (
    <form class="sh-form" onSubmit={(e) => { e.preventDefault(); if (chosen.length && !busy) void send(); }}>
      <div class="sh-accts" role="group" aria-label="Accounts to post to">
        {accounts.map((a) => {
          const id = connectionId(a), state = taken.get(id), ok = usable(a), on = ok && picked.includes(id);
          const note = state === "posted" ? "Posted" : state === "scheduled" ? "Scheduled" : state === "posting" ? "Posting…" : !connectionReady(a) ? (a.expired ? "Sign-in expired" : "Not connected") : "";
          return (
            <div class={"sh-acct" + (ok ? "" : " off")} key={id}>
              <button type="button" role="checkbox" aria-checked={on ? "true" : "false"} disabled={!ok} data-acct={id} onClick={() => toggle(id)}
                title={ok ? PLATFORM_POST[a.platform] || platformName(a.platform) : `${platformName(a.platform)} ${handleOf(a)}: ${note.toLowerCase()}`}>
                <span class="sh-box" aria-hidden="true">{on && TICK}</span>
                <span class="sh-acct-mark" aria-hidden="true"><PlatformIcon id={a.platform} size={14} /></span>
                <span class="sh-acct-id"><b>{handleOf(a)}</b><small>{PLATFORM_POST[a.platform] || platformName(a.platform)}</small></span>
                {note && connectionReady(a) && <span class="sh-acct-note">{note}</span>}
              </button>
              {!connectionReady(a) && <button type="button" class="pill sm sh-fix" onClick={() => { shortsOpen.set(""); openSetup("connections"); }}>{a.expired ? "Reconnect" : "Connect"}</button>}
            </div>
          );
        })}
      </div>
      <Grow open={hasYouTube} cls="sh-grow">
        <label class="sh-field"><span class="sh-label">Title<small>YouTube</small></span>
          <input class="field" type="text" maxLength={100} value={title} onInput={(e) => setTitle(e.currentTarget.value)} />
        </label>
      </Grow>
      <Grow open={hasTikTok} cls="sh-grow">
        <div class="sh-field"><span class="sh-label" id="sh-tt-l">TikTok</span>
          <SlideTabs<TikTokMode> id="sh-tt" cls="compact" labelledBy="sh-tt-l" value={tiktok} onChange={setTikTok} items={TIKTOK} />
        </div>
      </Grow>
      <label class="sh-field"><span class="sh-label">Caption</span>
        <textarea class="field sh-text" rows={3} maxLength={CAPTION_MAX} value={caption} onInput={(e) => setCaption(e.currentTarget.value)} placeholder="What goes under the short" />
      </label>
      <div class="sh-field">
        <span class="sh-label" id="sh-when-l">When</span>
        <div class="sh-when">
          <SlideTabs<"now" | "later"> id="sh-when" cls="compact" labelledBy="sh-when-l" value={when} onChange={(v) => { setWhen(v); setErr(""); }} items={WHEN} />
          <Grow open={when === "later"} cls="sh-grow sh-at">
            <input class="field" type="datetime-local" aria-label="Day and time" value={at} min={local(new Date())} onInput={(e) => { setAt(e.currentTarget.value); setErr(""); }} />
          </Grow>
        </div>
      </div>
      <div class="sh-go">
        <button type="submit" class="pill main" disabled={!chosen.length || busy}>
          {busy ? "Sending…" : !chosen.length ? "Choose an account" : when === "now" ? `Post to ${accountsWord(chosen.length)}` : `Schedule for ${accountsWord(chosen.length)}`}
        </button>
        {err && <span class="sh-err" role="alert">{err}</span>}
      </div>
    </form>
  );
}
