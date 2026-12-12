/* Pairing in Settings › Other computers (PairGroup) and incoming connection requests (Asks). */
import { useEffect, useRef, useState } from "preact/hooks";
import { cell, store, useStore, type Machine } from "../store";
import { host } from "../host";
import { post, quiet } from "../util";
import { choose, forget, loadMachines, repaired } from "./remote";
import { openSetup } from "../windows";
import { useExits } from "../ui/useExits";
import { Group } from "../ui/Group";
import { at, nameOf, TROUBLE_LINE, troubleOf } from "./route";

type Found = { id: string; name: string; addr: string; port?: number; fp?: string; paired?: boolean; saved?: string };
type Pairing = { open: boolean; to: Found | null; found: Found[]; looked: boolean; code: string; error: string; busy: boolean; why: string; forgetting: string; mode: "ask" | "code"; waiting: any };
const closed: Pairing = { open: false, to: null, found: [], looked: false, code: "", error: "", busy: false, why: "", forgetting: "", mode: "ask", waiting: null };
const pair = cell<Pairing>(closed);
const put = (patch: Partial<Pairing>) => pair.set({ ...pair.get(), ...patch });
const targetBody = (to: Found, extra?: Record<string, any>) => ({ addr: to.addr, ...(to.port ? { port: to.port } : {}), ...(to.fp ? { fp: to.fp } : {}), ...extra });
const focusAdd = () => setTimeout(() => document.getElementById("pair-add")?.focus());
const showCode = (typed: string) => { const c = typed.toUpperCase().replace(/[^A-Z0-9]/g, "").slice(0, 10); return c.length > 5 ? c.slice(0, 5) + "-" + c.slice(5) : c; };

export function openPair(again?: Machine) {
  const why = !again ? "" : again.trouble === "changed" ? `${again.name}'s identity changed. Pair it again to be sure it is yours. ` : again.trouble === "unpaired" ? `${again.name} no longer knows this computer. ` : "";
  const s = pair.get();
  pair.set({ ...closed, found: s.found, looked: s.looked, open: true, why, mode: "code", to: again ? { id: again.id, name: again.name, addr: again.addr, port: again.port, saved: again.fp } : null });
  openSetup("remote");
  look();
}

const back = () => put({ to: null, code: "", error: "", busy: false, why: "", waiting: null });
export function pairShown(on: boolean) { put({ open: on }); if (on) look(); }

let looking = false, looked: (() => void)[] = [];
async function look() {
  if (looking) return;
  looking = true;
  while (pair.get().open) {
    const r = await post("/api/remote/discover", {});
    if (!pair.get().open) break;
    put(Array.isArray(r?.found) ? { found: r.found, looked: true } : { looked: true });
    looked.splice(0).forEach((f) => f());
    await new Promise((ok) => setTimeout(ok, 3000));
  }
  looking = false;
}
const firstLook = (ms: number) => pair.get().looked ? Promise.resolve() : new Promise<void>((ok) => { looked.push(ok); setTimeout(ok, ms); });

async function paired(r: any) {
  back();
  if (r.machine?.id) repaired(r.machine.id);
  await loadMachines();
  if (r.machine?.id) choose(r.machine.id, { loose: true });
}

async function send() {
  let s = pair.get(); if (!s.to || s.busy) return;
  if (s.to.saved && !s.looked) { put({ busy: true, error: "" }); await firstLook(4000); s = pair.get(); put({ busy: false }); if (!s.to) return; }
  const re = s.to.saved ? s.found.find((f) => f.id === s.to!.id && f.fp === s.to!.saved) : undefined;
  const to: Found = re ? { ...s.to, addr: re.addr, port: re.port, fp: re.fp } : s.to, code = s.code.replace(/-/g, "");
  if (code.length !== 10) { put({ error: "The code has ten letters and numbers." }); return; }
  put({ busy: true, error: "" });
  const r = await post("/api/remote/pair", targetBody(to, { code }));
  if (pair.get().to !== s.to) return;
  if (!r?.ok) put({ busy: false, error: r?.error || "Could not pair. Try again." }); else paired(r);
}

async function ask(to: Found) {
  put({ to, mode: "ask", busy: true, error: "", waiting: null });
  let r = await post("/api/remote/ask", targetBody(to));
  const until = Date.now() + ((r?.life || 120) + 15) * 1000;
  while (pair.get().to === to && r?.waiting) {
    if (Date.now() > until) { r = { error: `Nobody answered on ${to.name || to.addr} in time. Try again, or use a code instead.` }; break; }
    if (r.req) put({ waiting: r, busy: false });
    await new Promise((ok) => setTimeout(ok, 1500));
    const w = pair.get().waiting;
    if (pair.get().to !== to || !w) return;
    r = await post("/api/remote/ask-wait", w);
  }
  if (pair.get().to !== to) return;
  if (r?.ok) return paired(r);
  put({ busy: false, waiting: null, error: r?.error || "Could not pair. Try again." });
}

async function drop(id: string) {
  put({ busy: true });
  const ok = await forget(id);
  put({ busy: false, forgetting: "", error: ok ? "" : "Couldn't forget that computer. Try again." });
  focusAdd();
}
const forgetButton = (id: string) => setTimeout(() => (document.querySelector(`#pair-machines [data-m="${id}"] button`) as HTMLElement | null)?.focus());
const needsPairing = (id: string) => { const x = store.get().machines.find((m) => m.id === id); return !!x && (x.trouble === "unpaired" || x.trouble === "changed"); };

export function PairGroup() {
  const s = pair.use(), machines = useStore((st) => st.machines), [adding, setAdding] = useState(false);
  const addr = useRef<HTMLInputElement>(null), code = useRef<HTMLInputElement>(null);
  useEffect(() => { if (s.to && s.mode === "code") code.current?.focus(); }, [!!s.to, s.mode]);
  useEffect(() => { if (adding) setTimeout(() => addr.current?.focus(), 60); }, [adding]);

  const keys = (ev: KeyboardEvent) => {
    if (ev.key !== "Escape") return;
    if (s.to) { ev.preventDefault(); ev.stopPropagation(); back(); }
    else if (adding) { ev.preventDefault(); ev.stopPropagation(); setAdding(false); focusAdd(); }
  };
  const byAddress = () => {
    const v = (addr.current?.value || "").trim(), m = /^([^:]+):(\d{1,5})$/.exec(v);
    if (!v) { addr.current?.focus(); return; }
    setAdding(false); if (addr.current) addr.current.value = "";
    ask(m ? { id: "", name: m[1], addr: m[1], port: +m[2] } : { id: "", name: v, addr: v });
  };
  const found = s.found.filter((f) => !machines.some((m) => m.id === f.id));

  return (
    <Group id="set-remote-pair-with" find="pair another computer network tailscale address server headless" title="Your computers" bare>
      <div class={"sg pair" + (s.to ? " stepping" : "")} id="pair" onKeyDown={keys}>
        {!s.to ? <>
          {machines.length > 0 && <div class="pair-list" id="pair-machines">
            {machines.map((x) => s.forgetting === x.id ? (
              <div class="pair-row" data-m={x.id}><span class="pair-q">{`Forget ${x.name}? Its chats stay on ${x.name}. You can pair it again any time.`}</span>
                <span class="pair-acts"><button class="pill sm main" disabled={s.busy} onClick={() => drop(x.id)}>Forget</button><button class="pill sm" onClick={() => { put({ forgetting: "" }); forgetButton(x.id); }}>Cancel</button></span></div>
            ) : (
              <div class="pair-row" data-m={x.id}><span class={"pair-dot " + (troubleOf(x.id) ? "trouble" : "on")} aria-hidden="true" />
                <span class="pair-t"><b>{x.name}</b><small class="pair-st">{(TROUBLE_LINE[troubleOf(x.id)] || "Online") + (x.addr ? " · " + x.addr : "")}</small></span>
                <span class="pair-acts">{needsPairing(x.id) && <button class="pill sm main" onClick={() => openPair(x)}>Pair again</button>}<button class="pill sm" aria-label={"Forget " + x.name} onClick={() => put({ forgetting: x.id, error: "" })}>Forget</button></span></div>
            ))}
          </div>}
          {found.length > 0 && <div class="pair-list" id="pair-found">
            {found.map((f) => (
              <div class="pair-row"><span class="pair-dot new" aria-hidden="true" />
                <span class="pair-t"><b>{f.name}</b><small class="pair-st">{"Found on this network · " + f.addr}</small></span>
                {f.paired ? <span class="pair-done">Paired</span> : <button class="pill sm main" onClick={() => ask(f)}>Pair</button>}</div>
            ))}
          </div>}
          {!machines.length && !found.length && <p class="pair-none">{s.looked ? "No computers found on this network yet." : "Looking on this network…"}</p>}
          <div class={"pair-add-box" + (adding ? " open" : "")}>
            <button class="pair-add" id="pair-add" hidden={adding} aria-expanded={adding} onClick={() => setAdding(true)}>+ Add by name or address</button>
            <div class="pair-grow"><div>
              <div class="keyrow">
                <input class="field" id="pair-addr" type="text" ref={addr} placeholder="Computer name or address" aria-label="Computer name or address" autocomplete="off" spellcheck={false} tabIndex={adding ? undefined : -1} onKeyDown={(ev) => { if (ev.key === "Enter") { ev.preventDefault(); byAddress(); } }} />
                <button class="pill main" id="pair-next" tabIndex={adding ? undefined : -1} onClick={byAddress}>Pair</button>
                <button class="pill" tabIndex={adding ? undefined : -1} onClick={() => { setAdding(false); focusAdd(); }}>Cancel</button>
              </div>
              <p class="pair-hint">Tailscale names and ports work too, e.g. desktop:47531.</p>
            </div></div>
          </div>
          {s.error && <p class="pair-err" role="alert">{s.error}</p>}
        </> : s.mode === "ask" ? <>
          <h3 class="pair-h3 pair-step" id="pair-h">{"Pair with " + s.to.name}</h3>
          {s.error ? <p class="pair-err" role="alert">{s.error}</p>
            : <div class="pair-wait" role="status"><span class="pair-dots" aria-hidden="true"><i /><i /><i /></span><span>{s.waiting ? `Waiting for ${s.to.name}. Press Allow there, or on a computer already paired with it.` : `Asking ${s.to.name}…`}</span></div>}
          <div class="act"><button class="pill" onClick={back}>Back</button><button class="pill" onClick={() => put({ mode: "code", code: "", error: "", busy: false, waiting: null })}>Use a code instead</button></div>
        </> : <>
          <h3 class="pair-h3 pair-step" id="pair-h">{"Pair with " + s.to.name}</h3>
          <p class="sub">{`${s.why}Type the code ${s.to.name} shows in its Settings › Other computers. It works once, for five minutes.`}</p>
          <input class="field pair-code" id="pair-code" type="text" ref={code} value={s.code} placeholder="ABCDE-FGHJK" aria-label="Pairing code" autocomplete="off" spellcheck={false} maxLength={11}
            onInput={(ev) => { const v = showCode(ev.currentTarget.value); ev.currentTarget.value = v; put({ code: v, error: "" }); }}
            onKeyDown={(ev) => { if (ev.key === "Enter") { ev.preventDefault(); send(); } }} />
          <p class="pair-err" id="pair-err" role="alert">{s.error}</p>
          <div class="act"><button class="pill" id="pair-back" onClick={back}>Back</button><button class="pill main" id="pair-go" disabled={s.busy || s.code.replace(/-/g, "").length !== 10} onClick={send}>{s.busy ? "Pairing…" : "Pair"}</button></div>
        </>}
      </div>
      {!s.to && <p class="st-note">Open fridae on the other computer and turn on <strong>Let my other computers connect</strong>. Select <strong>Pair</strong> here, then <strong>Allow</strong> there.</p>}
      {!s.to && <details class="moreinfo"><summary>Pairing a headless server</summary><p>Headless servers already accept pairing requests. Select Pair here, then approve on the server or a computer paired with it.</p></details>}
    </Group>
  );
}

type Asking = { m: string; req: string; name: string; addr: string };
export function Asks() {
  const mine = useStore((st) => (st.status || {}).remote_asks), machines = useStore((st) => st.machines);
  const [theirs, setTheirs] = useState<Record<string, any[]>>({}), [gone, setGone] = useState<Record<string, string>>({});
  const key = machines.filter((m) => m.online && !m.trouble).map((m) => m.id).join(",");
  useEffect(() => {
    if (!key) { setTheirs({}); return; }
    let live = true;
    const read = () => key.split(",").forEach(async (m) => { const r = await quiet(at(m, "/api/remote/asks")); if (live) setTheirs((t) => ({ ...t, [m]: Array.isArray(r) ? r : [] })); });
    read(); const t = setInterval(read, 8000);
    return () => { live = false; clearInterval(t); };
  }, [key]);
  const ids = new Set(key ? key.split(",") : []);
  const list: Asking[] = [...(Array.isArray(mine) ? mine : []).map((a: any) => ({ m: "", ...a })), ...Object.entries(theirs).filter(([m]) => ids.has(m)).flatMap(([m, l]) => l.map((a: any) => ({ m, ...a })))].filter((a) => a.req && gone[a.req] !== "x");
  // Each computer's first poll restores any requests already on screen.
  const polls = useStore((st) => st.polls > 0);
  const loaded = useRef(new Set<string>());
  const shown = useExits(list, (a) => a.req, (a) => loaded.current.has(a.m));
  if (polls) loaded.current.add("");
  for (const m of Object.keys(theirs)) loaded.current.add(m);
  if (!shown.length) return null;

  const reply = async (a: Asking, allow: boolean) => {
    setGone((g) => ({ ...g, [a.req]: "…" }));
    const r = await post(at(a.m, "/api/remote/answer"), { req: a.req, allow });
    setGone((g) => ({ ...g, [a.req]: r?.ok ? "x" : r?.error || "Couldn't answer. Try again." }));
    host.refresh();
  };
  return (
    <div class="asks" role="region" aria-label="Computers asking to connect">
      {shown.map(({ item: a, enter, onExit }) => (
        <div key={a.req} class={"ask-slot" + (onExit ? " leaving" : enter ? " arriving" : "")} inert={!!onExit} onAnimationEnd={onExit}>
          <div><div class="ask-card" role="alertdialog" aria-label={a.name + " wants to connect"}>
            <span class="ask-t"><b>{a.name + " wants to connect" + (a.m ? " to " + nameOf(a.m) : "")}</b><small>{`${a.addr} · on your home network. Allowed, it can use ${a.m ? nameOf(a.m) : "this computer"}'s fridae as you do.`}</small></span>
            {!onExit && gone[a.req] && gone[a.req] !== "…" && <small class="ask-err" role="alert">{gone[a.req]}</small>}
            <span class="ask-acts"><button class="pill sm main" disabled={gone[a.req] === "…"} onClick={() => reply(a, true)}>{"Allow " + a.name}</button><button class="pill sm" disabled={gone[a.req] === "…"} onClick={() => reply(a, false)}>Don't allow</button></span>
          </div></div>
        </div>
      ))}
    </div>
  );
}
