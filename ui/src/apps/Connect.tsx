/* Connecting one app: the sign-in to Composio when there was none yet, then the app's own. Both are pages of their own in the
   browser; this waits beside them and goes on by itself. */
import type { ComponentChildren } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { openPage } from "../chat/appTools";
import { useStore } from "../store";
import { Check, X } from "../ui/icons";
import { listen, valOf } from "../util";
import { Mark } from "./Mark";
import { Who } from "./Who";
import { look, tell, type May, type Account, type App, type Said, type State } from "./model";

type Step = { at: "ask" } | { at: "composio" | "app"; url: string; account: string; /** the browser kept the page from opening */ blocked: boolean } | { at: "done" };

export function Connect({ m, app, old, state, reload, onClose }: { m: string; app: App; old?: Account; state: State; reload(): Promise<unknown>; onClose(): void }) {
  const web = useStore((s) => !!s.status?.web_mode), box = useRef<HTMLDivElement>(null);
  const [step, setStep] = useState<Step>({ at: "ask" }), [busy, setBusy] = useState(false), [error, setError] = useState(""), [label, setLabel] = useState(""), [may, setMay] = useState<May>(state.may?.[app.slug] || {});
  const has = (state.services?.[app.slug] || []).filter((a) => a.id !== old?.id && a.state === "on"), more = has.length > 0 && !old;
  const first = state.state === "new" || state.state === "signing" || !!state.again, choose = state.state === "choose";
  const [wasFirst] = useState(first || choose);
  const waits = step.at === "composio" || step.at === "app";

  /* (a browser only lets a page open a tab while the press lasts) */
  const go = async (at: "composio" | "app", body: Record<string, unknown>) => {
    setBusy(true); setError("");
    const tab = web ? window.open("about:blank", "_blank") : null;
    const r: Said = await tell(m, body);
    setBusy(false);
    if (!r.ok || !r.url) { tab?.close(); setError(r.error || "That did not work. Try again."); return; }
    if (tab) { tab.opener = null; tab.location.href = r.url; } else if (!web) openPage(r.url);
    setStep({ at, url: r.url, account: r.account || "", blocked: web && !tab });
  };
  const next = () => {
    if (first) return go("composio", { do: "sign-in" });
    if (more && !label.trim()) { setError("Give this account a name, so that you and your Bots can tell them apart."); box.current?.querySelector("input")?.focus(); return; }
    return go("app", { do: "connect", app: app.slug, name: app.name, label: label.trim(), account: old?.id || "", ...(old ? {} : { bots: may }) });
  };

  /* what came of the page: asked every few seconds, and at once when the user is back here */
  useEffect(() => {
    if (!waits) return;
    let live = true, asking = false;
    const ask = async () => {
      if (asking) return;
      asking = true;
      try {
        if (step.at === "composio") await reload();
        else if (step.at === "app") {
          const now = await look(m, app.slug, step.account);
          if (!live || now === "waiting") return;
          if (now === "on") setStep({ at: "done" }); else { setError(`The sign-in to ${app.name} wasn't finished.`); setStep({ at: "ask" }); }
          void reload();
        }
      } finally { asking = false; }
    };
    const t = setInterval(() => void ask(), 2500), off = listen(window, "focus", () => void ask());
    return () => { live = false; clearInterval(t); off(); };
  }, [step]);
  useEffect(() => { if (step.at === "composio" && state.state !== "signing" && !state.again) { if (state.error && state.state === "new") setError(state.error); setStep({ at: "ask" }); } }, [state]);
  useLayoutEffect(() => { box.current?.querySelector<HTMLElement>("[data-first]")?.focus(); }, [step.at, state.state]);

  const keys = (e: KeyboardEvent) => {
    e.stopPropagation();
    if (e.key === "Escape") { e.preventDefault(); onClose(); return; }
    if (e.key !== "Tab") return;
    const stops = [...box.current!.querySelectorAll<HTMLElement>("button:not(:disabled), input, select, a[href]")], i = stops.indexOf(document.activeElement as HTMLElement);
    e.preventDefault();
    stops[(i + (e.shiftKey ? stops.length - 1 : 1)) % stops.length]?.focus();
  };
  const cancel = async () => {
    if (step.at === "composio") await tell(m, { do: "stop" });
    else if (step.at === "app" && step.account) await tell(m, { do: "disconnect", app: app.slug, name: app.name, account: step.account });
    onClose(); void reload();
  };
  const pick = async (place: string) => { setBusy(true); const r = await tell(m, { do: "place", place }); setBusy(false); if (!r.ok) setError(r.error!); await reload(); };

  const title = step.at === "done" ? `${app.name} is connected` : old ? `Sign in to ${app.name} again` : more ? `Add a ${app.name} account` : `Connect ${app.name}`;
  const Row = (p: { n: number; on: boolean; done: boolean; title: string; children: ComponentChildren }) => (
    <li class={p.done ? "done" : p.on ? "on" : ""} aria-current={p.on ? "step" : undefined}><span class="ba-n">{p.done ? Check : p.n}</span><div><b>{p.title}</b><small>{p.children}</small></div></li>
  );
  const waiting = waits && <div class="ba-wait" role="status"><span class="pair-dots" aria-hidden="true"><i /><i /><i /></span><span>{step.blocked ? "Your browser kept the page from opening. Open it here, and this goes on by itself." : "Finish on the page that opened. This goes on by itself."}</span><a href={step.url} target="_blank" rel="noopener noreferrer" onClick={(e) => { if (!web) { e.preventDefault(); openPage(step.url); } }}>{step.blocked ? "Open it" : "Open it again"}</a></div>;
  return (
    <div class="dlg-wrap" ref={box} onKeyDown={keys} onMouseDown={(e) => { if (e.target === box.current && !waits) onClose(); }}>
      <div class="dlg ba-dlg" role="dialog" aria-modal="true" aria-labelledby="ba-h">
        <button type="button" class="icon ba-x" aria-label="Close" onClick={onClose}>{X}</button>
        <div class={"ba-top" + (step.at === "done" ? " done" : "")}><Mark slug={app.slug} name={app.name} size={44} />{step.at === "done" && <i>{Check}</i>}</div>
        <h2 id="ba-h">{title}</h2>
        {step.at === "done" ? <p class="sub" role="status">{old || Object.keys(may).length ? "Just ask the Bot for what you need." : "No Bot may use it yet. Pick one with Bots, beside the app."}</p>
          : choose ? <><p class="sub">You have more than one workspace at Composio. Which one should keep your apps?</p>
            <div class="ba-places">{(state.places || []).map((p, i) => <button key={p.id} type="button" class="pill" data-first={i === 0 || undefined} disabled={busy} onClick={() => void pick(p.id)}>{p.name}</button>)}</div></>
          : wasFirst ? <ol class="ba-steps">
            <Row n={1} on={first} done={!first} title="Sign in to Composio">Only this once. It keeps the sign-ins of all your apps, so neither fridae nor your Bots ever see a password.</Row>
            <Row n={2} on={!first} done={false} title={`Sign in to ${app.name}`}>On its own page, which says what you allow.</Row>
          </ol>
          : <p class="sub">{old ? "The sign-in ran out. Do it once more and your Bots can go on." : `You sign in on ${app.name}'s own page, which says what you allow.`}</p>}
        {more && step.at === "ask" && !first && !choose && <div class="ba-label"><label for="ba-name">Name this account</label><input id="ba-name" class="field" data-first maxLength={40} placeholder="Work" autocomplete="off" value={label} onInput={(e) => { setLabel(valOf(e)); setError(""); }} onKeyDown={(e) => { if (e.key === "Enter" && !e.isComposing) void next(); }} /></div>}
        {!old && !first && !choose && step.at === "ask" && <div class="ba-pick"><h3>Which Bots may use it?</h3><Who bots={state.bots || []} may={may} asked={state.asked?.[app.slug]} onPick={setMay} /></div>}
        {waiting}
        {error && <div class="notice coffee-inline" role="alert">{error}</div>}
        {!choose && <div class="act">
          {step.at === "done" ? <button type="button" class="pill main" data-first onClick={onClose}>Done</button>
            : <><button type="button" class="pill" onClick={() => void (waits ? cancel() : onClose())}>Cancel</button>
              {!waits && <button type="button" class="pill main" data-first={!more || first || undefined} disabled={busy} onClick={() => void next()}>{busy ? "Opening…" : first ? "Continue" : `Continue to ${app.name}`}</button>}</>}
        </div>}
      </div>
    </div>
  );
}
