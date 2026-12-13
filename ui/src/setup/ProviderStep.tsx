import { useEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { host } from "../host";
import { store, useStore, type Ai } from "../store";
import { linkLine, noticeOf, openLink, pressOpenCode, pressSignIn, signInConfirm, watchSignIns } from "../ai";
import { firstDefault, providerAction, readyProviders, setupBusy, setupChoices } from "../providerSetup";
import { AiLogo } from "../ui/AiLogo";
import { Arrow, Chevron } from "../ui/icons";
import { CopyBtn, Press } from "../ui/controls";

const tick = <svg aria-hidden="true" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><path d="M2.5 8.5 6 12 13 4" /></svg>;
const label = { install: "Install", retry: "Try again", queued: "Queued", installing: "Installing…", checking: "Checking…",
  login: "Sign in", resume: "Resume", verify: "Verify", pending: "Finishing…", connected: "Connected", manual: "Details" };

function Handoff({ provider: [id, name], ai, busy, act, back, error }: {
  provider: Ai; ai: any; busy: boolean; act: (action: string) => Promise<void>; back: () => void; error: string;
}) {
  const oc = id === "opencode";
  const s = (oc ? ai.opencode : ai.sign_in?.[id]) || {}, login = s.login || {};
  const [paste, setPaste] = useState(""), [issue, setIssue] = useState("");
  const waiting = login.state === "waiting", confirm = !oc && !!signInConfirm(id);
  const pending = providerAction(ai, id) === "checking" || s.pending;
  const code = waiting && !!login.url && login.code, needsPaste = waiting && login.paste && !login.pasted;
  const note = noticeOf(id);
  const send = async () => {
    if (!paste.trim()) return;
    try {
      const r = await api("/api/signin", { ai: id, action: "paste", text: paste.trim() });
      if (!r?.ok) { setIssue(r?.error || "The code wasn't accepted. Try again."); return; }
      setPaste(""); setIssue("");
      await host.refresh(); watchSignIns();
    } catch { setIssue("Couldn't reach fridae. Try again."); }
  };
  const message = waiting && (login.link || oc)
    ? (code ? "Enter this code in your browser. This window will update when you’re signed in." : linkLine(id, login, true))
    : pending ? "Checking your account…"
    : busy ? "Starting sign-in…" : note?.text || "Sign in to connect this account.";
  return <>
    <div class="ob-body ob-auth">
      <AiLogo ai={id} size={38} />
      <h1 id="ob-title" tabIndex={-1}>Sign in to {name}</h1>
      <p role="status">{message}</p>
      {code && <div class="ob-token"><code>{code}</code><CopyBtn text={code} label="Copy code" /></div>}
      {waiting && login.url && !login.pasted && <Press cls="pill main" onPress={() => openLink(login.url)}>Open sign-in page {Arrow}</Press>}
      {needsPaste && <div class="ob-paste">
        <input class="field" type="text" value={paste} autoComplete="off" spellcheck={false} maxLength={4096} aria-label="Sign-in code or link" placeholder="Paste the code or link here" onInput={e => setPaste(e.currentTarget.value)} />
        <Press disabled={!paste.trim()} onPress={send}>Done</Press>
      </div>}
      {waiting && <small>{login.pasted ? "Checking your code…" : "Waiting for sign-in…"}</small>}
      {!waiting && !pending && !busy && !s.verify && <button class="pill main" onClick={() => act(confirm ? "sure" : "login")}>{confirm ? "Sign in anyway" : "Try again"}</button>}
      {(issue || error) && <p class="ob-issue" role="alert">{issue || error}</p>}
    </div>
    <footer>
      <button class="ob-link" disabled={busy && !waiting} onClick={() => waiting ? act("cancel") : back()}>{Chevron}{waiting ? "Cancel" : "Back"}</button>
      {waiting && <button class="ob-link" disabled={busy} onClick={() => act("retry")}>Try again</button>}
      {s.verify && <Press onPress={async () => { await api("/api/signin", { ai: id, action: "check" }); await host.refresh(); watchSignIns(); }}>Check again</Press>}
    </footer>
  </>;
}

export function ProviderStep({ preview, next }: { preview: boolean; next: () => void }) {
  const ai = useStore(s => s.status.ai), mine = useStore(s => s.ais);
  const providers = setupChoices(ai, mine), ready = readyProviders(ai || {});
  const [active, setActive] = useState(""), [selected, setSelected] = useState("");
  const [busy, setBusy] = useState(""), [error, setError] = useState("");
  const [manual, setManual] = useState(""), [checked, setChecked] = useState(false);
  const attempt = useRef(0);
  const provider = providers.find(([id]) => active === id);
  const running = setupBusy(ai), connected = provider && providerAction(ai, active) === "connected";
  useEffect(() => { if (running) watchSignIns(); }, [running]);
  useEffect(() => {
    if (connected && !busy && (active === "opencode" || !signInConfirm(active))) {
      setSelected(active); setActive(""); setError("");
    }
  }, [connected, active, busy]);
  const act = async (id: string, action: string) => {
    if (busy && action !== "cancel") return;
    const seq = ++attempt.current;
    setBusy(id); setError(""); setManual(""); setChecked(false);
    try {
      if (action === "manual") { setManual(manual === id ? "" : id); return; }
      if (action === "install") {
        const r = await api("/api/ais/install", { ais: [id] });
        if (!r?.ok || r.not_here?.length) setError(r?.error || r?.not_here?.join(" ") || "Couldn't start the installer.");
        await host.refresh(); watchSignIns();
        return;
      }
      if (action === "check") {
        await host.refresh();
        const a = store.get().status.ai;
        await Promise.all(providers.filter(([i]) => i !== "opencode" && a?.installed?.[i] &&
          a.sign_in?.[i]?.offered && ["verify", "login"].includes(providerAction(a, i)))
          .map(([i]) => api("/api/signin", { ai: i, action: "check" })));
        await host.refresh(); watchSignIns(); setChecked(true);
        return;
      }
      if (action === "continue") {
        if (!preview && id && ai.default !== id) {
          const r = await api("/api/ai", { choice: id });
          if (r?.ok === false) { setError(r.error || "Couldn't change the default AI."); return; }
          await host.refresh();
        }
        next(); return;
      }
      setActive(id);
      if (action === "resume" || action === "verify") return;
      const press = (a: string) => id === "opencode" ? pressOpenCode(a) : pressSignIn(id, a);
      if (action === "retry" || action === "cancel") {
        await press("cancel");
        if (seq !== attempt.current) return;
        const a = store.get().status.ai;
        if (providerAction(a, id) === "resume") { setError("Couldn't cancel. Try again."); return; }
        if (action === "cancel") { setActive(""); return; }
      }
      await press(action === "sure" ? "sure" : "login");
    } catch { if (seq === attempt.current) setError("Couldn't reach fridae. Try again."); }
    finally { if (seq === attempt.current) setBusy(""); }
  };
  if (provider) return <Handoff key={active} provider={provider} ai={ai} act={action => act(active, action)}
    error={error} busy={!!busy} back={() => { setActive(""); setError(""); }} />;
  const chosen = firstDefault(ready, ai?.default || "", selected);
  const current = providers.find(x => x[0] === chosen);
  const check = <button class="ob-link" disabled={!!busy} onClick={() => act("refresh", "check")}>
    {busy === "refresh" ? "Checking…" : "Check again"}
  </button>;
  return <>
    <div class="ob-body" id="ob-step-ai">
      <h1 id="ob-title" tabIndex={-1}>{ready.length ? "Your AI is connected" : "Connect your first AI"}</h1>
      <p>{chosen && !preview ? "New chats will start with " + current?.[1] + "." : "Choose one to start. You can add the others later in Settings."}</p>
      {!ai && <p role="status">Checking this computer…</p>}
      {providers.map(([id, name, , how]) => {
        const action = providerAction(ai, id);
        const choose = !preview && ready.length > 1 && ready.includes(id);
        const available = ["install", "retry", "login", "manual", "resume", "verify"].includes(action);
        const sub = id === "cursor" && ai?.offered && !ai.offered.includes(id) ? "Command line only on Windows"
          : choose ? "Connected" : action === "login" ? "Installed" : action === "manual" ? "Manual setup"
          : id === "chatgpt" ? "Codex" : id === "gemini" ? "Antigravity" : "";
        const note = manual === id ? (ai?.installed?.[id] ? "Update fridae on this computer to sign in here." : how)
          : action === "retry" ? ai.install?.done?.[id]?.note : "";
        return <div key={id} class="ob-provider" data-ai={id}>
          <div class="ob-row">
            <AiLogo ai={id} size={22} />
            <div class="ob-grow">{name}{sub && <small>{sub}</small>}</div>
            {choose ? <button disabled={!!busy} class={"pill" + (chosen === id ? " is-default" : "")}
              aria-label={"Use " + name + " for new chats"} aria-pressed={chosen === id} onClick={() => setSelected(id)}>
              {chosen === id ? <>{tick}Default</> : "Use"}
            </button> : available ? <button disabled={!!busy} class={"pill" + (action === "login" || action === "resume" ? " main" : "")}
              aria-label={label[action] + " " + name} onClick={() => act(id, action === "retry" ? "install" : action)}>
              {busy === id ? "Starting…" : label[action]}</button>
              : <span class={"ob-state" + (action === "connected" ? " is-ready" : "")} role="status">{action === "connected" && tick}{label[action]}</span>}
          </div>
          {note && <p class="ob-hint" role="status">{note}</p>}
        </div>;
      })}
      {error && <p class="ob-issue" role="alert">{error}</p>}
    </div>
    <footer>
      {chosen ? check : <button class="ob-link" disabled={!!busy} onClick={next}>Set up later</button>}
      {chosen ? <button class="pill main" disabled={!!busy} onClick={() => act(chosen, "continue")}>Continue{Chevron}</button>
        : <div class="ob-recheck"><small>{checked ? "Checked this computer" : "Already installed?"}</small>{check}</div>}
    </footer>
  </>;
}
