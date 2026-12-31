import { useRef, useState } from "preact/hooks";
import { CardFold, CardWaits } from "./CardFold";
import { fresh, type Part } from "./chatStore";
import { OUTCOME } from "./appTools";
import { H } from "./host";
import { act, look, openView } from "../computer/state";
import { halt, quiet } from "../util";
import "./cards.css";

/** A Bot stands at a sign-in page and needs the user: they do it on its screen, or save a login it may use from now on.
    `chat`: the one that asks, which a Bot shows for its jobs too. `by`: another way the answer goes. */
export function SignInCard({ pt, chat, by, waiting }: { pt: Part; chat: string; waiting: boolean; by?: (body: Record<string, unknown>) => Promise<any> }) {
  const done = pt.said || pt.shut, hid = "si-h-" + pt.card, form = useRef<HTMLFormElement>(null);
  const [saving, setSaving] = useState(false), [busy, setBusy] = useState(""), [err, setErr] = useState(""), [full, setFull] = useState(false);
  const has = look.use().has;
  const boxes = () => [...form.current!.querySelectorAll<HTMLInputElement>("input")];

  const send = async (what: string, path: string, body: Record<string, unknown>) => {
    if (busy) return;
    setBusy(what); setErr("");
    const r = await (by ? by(body.values ? body : { allow: what === "done" }) : quiet(path, { agent: chat, card: pt.card, ...body }));
    if (r?.ok) { form.current?.reset(); return; }
    setBusy(""); setErr(r?.error || "That didn't reach the app. Try again.");
  };
  const open = async () => {
    /* (a job's computer is its Bot's, whose chat this may be) */
    const front = H.current || chat;
    setBusy("open"); setErr("");
    openView(front);
    const r = await act(front, "take");
    setBusy("");
    if (!r?.ok) setErr(r?.error || "The computer didn't answer. Try again.");
  };

  return (
    <CardFold face={done ? "done" : waiting ? "wait" : saving ? "save" : "open"} arrive={fresh(pt.born)}>
      {done ? <span class="tag appcard-done">{pt.title + " · " + (pt.said === "allowed" ? "done" : pt.said === "given" ? "login saved" : OUTCOME[pt.said] || "closed")}</span>
        : waiting ? <CardWaits title={pt.title} />
        : <div class="ask q-card s-card si-card" role="group" aria-labelledby={hid}>
            <h4 id={hid}>{pt.title}</h4>
            {saving ? <>
              <p class="why">The server types it in for the Bot, on {pt.private.site} only. The Bot never sees the password.</p>
              <form ref={form} class="q-other s-many" autocomplete="off" onSubmit={(e) => { halt(e); if (full) void send("save", "/api/app-secret", { values: boxes().map((b) => b.value) }); }}
                onInput={() => setFull(boxes().every((b) => !b.required || !!b.value.trim()))}>
                {pt.private.fields.map((f: { label: string; plain?: boolean }, i: number) => (
                  <label key={f.label}><span>{f.label}</span><input type={(f.plain ? "text" : "password") as "text"} required={i < 2} disabled={!!busy} autocomplete="off" autocapitalize="off" spellcheck={false} ref={(el) => { if (!i && el && !el.value) el.focus(); }} /></label>
                ))}
                <button class="pill main" disabled={!!busy || !full}>{busy === "save" ? "Saving…" : "Save and go on"}</button>
              </form>
            </> : <>
              <p class="why">{pt.text}</p>
              <div class="act">
                {has && <button type="button" class="pill main" disabled={!!busy} onClick={() => void open()}>{busy === "open" ? "Opening…" : "Open its screen"}</button>}
                <button type="button" class="pill" disabled={!!busy} onClick={() => setSaving(true)}>Save a login…</button>
                <button type="button" class="pill" disabled={!!busy} onClick={() => void send("done", "/api/app-card", { answer: "allow" })}>I'm done</button>
              </div>
            </>}
            {err && <p class="q-err" role="alert">{err}</p>}
            <div class="q-foot">
              <span>{saving ? "You can change it in Agents, Connections, Website Logins" : "What you type on its screen is never in the chat"}</span>
              {saving ? <button type="button" class="linkish" disabled={!!busy} onClick={() => { setSaving(false); setErr(""); }}>Back</button>
                : <button type="button" class="linkish" disabled={!!busy} title="It goes on without it, or says what is blocked" onClick={() => void send("skip", "/api/app-card", { answer: "decline" })}>Skip</button>}
            </div>
          </div>}
    </CardFold>
  );
}
