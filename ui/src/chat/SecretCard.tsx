import { useRef, useState } from "preact/hooks";
import { CardFold, CardWaits } from "./CardFold";
import { fresh, type Part } from "./chatStore";
import { openPage, OUTCOME } from "./appTools";
import { siteOf } from "./doing";
import { halt, quiet } from "../util";
import "./cards.css";

/** What a card asks for that no chat may hold: the server keeps it in a file for the chat that asked. */
export type Private = { fields: { label: string; lines?: boolean; /** no secret itself, as a user name */ plain?: boolean }[]; url: string; /** a sign-in on the Bot's own computer (SignInCard): the site */ site?: string };

/** What is typed stays in the fields until it is sent, and is in nothing the page keeps. `chat`: the one that asks. `by`: another way it goes. */
export function SecretCard({ pt, chat, by, waiting }: { pt: Part; chat: string; waiting: boolean; by?: (body: Record<string, unknown>) => Promise<any> }) {
  const ask: Private = pt.private, done = pt.said || pt.shut, hid = "s-h-" + pt.card;
  const [busy, setBusy] = useState(false), [err, setErr] = useState(""), [full, setFull] = useState(false);
  const form = useRef<HTMLFormElement>(null);
  const boxes = () => [...form.current!.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>("input, textarea")];

  const send = async (path: string, body: Record<string, unknown>) => {
    if (busy) return;
    setBusy(true); setErr("");
    const r = await (by ? by(body.values ? body : { allow: false }) : quiet(path, { agent: chat, card: pt.card, ...body }));
    if (r?.ok) { form.current?.reset(); return; }
    setBusy(false); setErr(r?.error || "That didn't reach the app. Try again.");
  };
  const save = (e: Event) => {
    halt(e);
    const all = boxes(), empty = all.find((b) => !b.value.trim());
    empty ? empty.focus() : void send("/api/app-secret", { values: all.map((b) => b.value) });
  };

  const one = ask.fields.length === 1, button = <button class="pill main" type="submit" disabled={busy || !full}>{pt.allow}</button>;
  return (
    <CardFold face={done ? "done" : waiting ? "wait" : "open"} arrive={fresh(pt.born)}>
      {done ? <span class="tag appcard-done">{pt.title + " · " + (OUTCOME[pt.said] || "closed")}</span>
        : waiting ? <CardWaits title={pt.title} />
        : <div class="ask q-card s-card" role="group" aria-labelledby={hid}>
            <h4 id={hid}>{pt.title}</h4>
            <p class="why">{pt.text}{ask.url && <> <a href={ask.url} onClick={(e) => { halt(e); openPage(ask.url); }}>{siteOf(ask.url)}</a></>}</p>
            <form ref={form} class={"q-other" + (one ? "" : " s-many")} autocomplete="off" onSubmit={save} onInput={() => setFull(boxes().every((b) => b.value.trim()))}>
              {ask.fields.map((f) => {
                const same = { "aria-label": f.label, placeholder: one ? "Paste it here" : "", disabled: busy, spellcheck: false, "data-1p-ignore": true, "data-lpignore": "true", "data-bwignore": true };
                const box = f.lines ? <textarea rows={2} autocomplete="off" autocapitalize="off" {...same} /> : <input type={(f.plain ? "text" : "password") as "text"} autocomplete="off" {...same} />;
                return one ? box : <label key={f.label}><span>{f.label}</span>{box}</label>;
              })}
              {button}
            </form>
            {err && <p class="q-err" role="alert">{err}</p>}
            <div class="q-foot">
              <span>Saved in a private file for a day, never in the chat</span>
              <button type="button" class="linkish" disabled={busy} title="It goes on without it, or says what is blocked" onClick={() => void send("/api/app-card", { answer: "decline" })}>Not now</button>
            </div>
          </div>}
    </CardFold>
  );
}
