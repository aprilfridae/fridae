/* Pairing, in Settings › Other computers (`PairGroup`): one card, Your computers. First the computers this one is
   paired with (online or what is wrong, Pair again when one needs it, Forget), then the ones found on this network
   that let others connect and are not paired yet (looked for again every 3 s while that page is in front), then a
   dashed "+ Add by name or address" row that grows into its field in place (a Tailscale name works). Pair asks that
   computer to let this one in, with no code: a headless one with nothing paired lets the first to ask in at once;
   otherwise its user (or a computer already paired with it) presses Allow, and the card waits for that in place. A
   code is still there for a computer with an older Fridae, or one that needs pairing again. It used to be a dialog
   over the chat; it belongs with the other settings for other computers, so the chat's computer picker only links
   here. Also here: the prompt that says a computer asks to connect to this one, or to one paired with it (`Asks`). */
import { useEffect, useRef, useState } from "preact/hooks";
import { cell, store, useStore, type Machine } from "../store";
import { host } from "../host";
import { post, quiet } from "../util";
import { choose, forget, loadMachines, repaired } from "./remote";
import { openSetup } from "../windows";
import { Group } from "../ui/Group";
import { at, nameOf, TROUBLE_LINE, troubleOf } from "./route";

/* `saved`: for a machine paired before, the certificate it had (its fingerprint) */
type Found = { id: string; name: string; addr: string; port?: number; fp?: string; paired?: boolean; saved?: string };
/* `why`: a machine paired before that needs pairing again, in a few words before the code is asked for;
   `forgetting`: the paired machine whose Forget was pressed, asking first */
/* `open`: the settings page is in front, so finding runs */
/* `mode`: "ask" (no code: waiting for the other computer's Allow) or "code"; `waiting`: what the ask handed back, asked
   again until there is an answer */
type Pairing = { open: boolean; to: Found | null; found: Found[]; looked: boolean; code: string; error: string; busy: boolean; why: string; forgetting: string; mode: "ask" | "code"; waiting: any };
const closed: Pairing = { open: false, to: null, found: [], looked: false, code: "", error: "", busy: false, why: "", forgetting: "", mode: "ask", waiting: null };
const pair = cell<Pairing>(closed);
const put = (patch: Partial<Pairing>) => pair.set({ ...pair.get(), ...patch });

/* "abcdefg" -> "ABCDE-FG": capitals, no spaces, the dash after the fifth letter */
export const showCode = (typed: string) => { const c = typed.toUpperCase().replace(/[^A-Z0-9]/g, "").slice(0, 10); return c.length > 5 ? c.slice(0, 5) + "-" + c.slice(5) : c; };

/* Pair a computer… (from the chat's computer picker: Settings › Other computers opens), or (`again`) a paired
   machine that needs pairing again: straight to its code. When finding hears
   it with the certificate it had, pairing is held to that certificate there; otherwise it is a fresh pairing at its
   saved address, which the other computer passes only by showing it knows the code too (the app checks that). */
export function openPair(again?: Machine) {
  const why = !again ? "" : again.trouble === "changed" ? again.name + "'s identity changed. Pair it again to be sure it is yours. "
    : again.trouble === "unpaired" ? again.name + " no longer knows this computer. " : "";
  const s = pair.get();
  pair.set({ ...closed, found: s.found, looked: s.looked, open: true, why, mode: "code", to: again ? { id: again.id, name: again.name, addr: again.addr, port: again.port, saved: again.fp } : null });
  /* (Settings as a whole, so its screen shows: not only its page chosen) */
  openSetup("remote"); look();
}
/* back to the list of computers, from a step for one of them */
function back() { put({ to: null, code: "", error: "", busy: false, why: "", waiting: null }); }
/* the page is in front (finding runs) or no longer is */
export function pairShown(on: boolean) { put({ open: on }); if (on) look(); }

/* each look takes about a second and a half (the app waits for answers); the next starts 3 s after it ends */
let looking = false, looked: (() => void)[] = [];
async function look() {
  if (looking) return;
  looking = true;
  while (pair.get().open) {
    const r = await post("/api/remote/discover", {});
    if (!pair.get().open) break;
    if (r && Array.isArray(r.found)) put({ found: r.found, looked: true });
    else put({ looked: true });
    looked.splice(0).forEach((f) => f());
    await new Promise((ok) => setTimeout(ok, 3000));
  }
  looking = false;
}
/* the first look's answers, waited for at most `ms` */
const firstLook = (ms: number) => pair.get().looked ? Promise.resolve() : new Promise<void>((ok) => { looked.push(ok); setTimeout(ok, ms); });

async function send() {
  let s = pair.get(); if (!s.to || s.busy) return;
  /* a computer paired before: whether finding hears it with its own certificate is known after the first look */
  if (s.to.saved && !s.looked) { put({ busy: true, error: "" }); await firstLook(4000); s = pair.get(); put({ busy: false }); if (!s.to) return; }
  const re = s.to.saved ? s.found.find((f) => f.id === s.to!.id && f.fp === s.to!.saved) : undefined;
  const to: Found = re ? { ...s.to, addr: re.addr, port: re.port, fp: re.fp } : s.to;
  const code = s.code.replace(/-/g, "");
  if (code.length !== 10) { put({ error: "The code has ten letters and numbers." }); return; }
  put({ busy: true, error: "" });
  const body: any = { addr: to.addr, code };
  if (to.port) body.port = to.port;
  if (to.fp) body.fp = to.fp;
  const r = await post("/api/remote/pair", body);
  if (pair.get().to !== s.to) return;
  if (!r || !r.ok) { put({ busy: false, error: (r && r.error) || "Could not pair. Try again." }); return; }
  paired(r);
}

/* Paired: back to the list, where it now shows as paired, and the message box runs on it */
async function paired(r: any) {
  back();
  if (r.machine && r.machine.id) repaired(r.machine.id);
  await loadMachines();
  if (r.machine && r.machine.id) choose(r.machine.id);
}
/* Pair with no code: ask that computer, then wait for its answer (asked again every 1.5 s while it waits) */
async function ask(to: Found) {
  put({ to, mode: "ask", busy: true, error: "", waiting: null });
  const body: any = { addr: to.addr };
  if (to.port) body.port = to.port;
  if (to.fp) body.fp = to.fp;
  let r = await post("/api/remote/ask", body);
  // a request lasts as long as the other computer keeps it (life), and a little longer for the last look
  const until = Date.now() + (((r && r.life) || 120) + 15) * 1000;
  while (pair.get().to === to && r && r.waiting) {
    if (Date.now() > until) { r = { error: "Nobody answered on " + (to.name || to.addr) + " in time. Try again, or use a code instead." }; break; }
    if (r.req) put({ waiting: r, busy: false });
    await new Promise((ok) => setTimeout(ok, 1500));
    const w = pair.get().waiting;
    if (pair.get().to !== to || !w) return;
    r = await post("/api/remote/ask-wait", w);
  }
  if (pair.get().to !== to) return;
  if (r && r.ok) return paired(r);
  put({ busy: false, waiting: null, error: (r && r.error) || "Could not pair. Try again." });
}

/* Forget, once asked: this computer stops using that one (its chats stay there) */
async function drop(id: string) {
  put({ busy: true });
  const ok = await forget(id);
  put({ busy: false, forgetting: "", error: ok ? "" : "Couldn't forget that computer. Try again." });
  /* its row is gone: the keyboard stays in the group */
  setTimeout(() => document.getElementById("pair-add")?.focus());
}
/* the row's own Forget again, after Cancel */
const forgetButton = (id: string) => setTimeout(() => (document.querySelector('#pair-machines [data-m="' + id + '"] button') as HTMLElement | null)?.focus());

const needsPairing = (id: string) => { const x = store.get().machines.find((m) => m.id === id); return !!x && (x.trouble === "unpaired" || x.trouble === "changed"); };

export function PairGroup() {
  const s = pair.use(), machines = useStore((st) => st.machines), addr = useRef<HTMLInputElement>(null), code = useRef<HTMLInputElement>(null);
  const [adding, setAdding] = useState(false);
  /* a step for one computer (asked for from the chat): the keyboard goes to its code */
  useEffect(() => { if (s.to && s.mode === "code") code.current?.focus(); }, [!!s.to, s.mode]);
  /* the dashed row grows into its field: the keyboard goes there as it opens */
  useEffect(() => { if (adding) setTimeout(() => addr.current?.focus(), 60); }, [adding]);
  const keys = (ev: KeyboardEvent) => {
    if (ev.key !== "Escape") return;
    if (s.to) { ev.preventDefault(); ev.stopPropagation(); back(); }
    else if (adding) { ev.preventDefault(); ev.stopPropagation(); setAdding(false); setTimeout(() => document.getElementById("pair-add")?.focus()); }
  };
  /* "desktop" or "100.64.0.7", and a port after a colon when it is not the usual one ("desktop:47531") */
  const byAddress = () => {
    const v = (addr.current?.value || "").trim(), at = /^([^:]+):(\d{1,5})$/.exec(v);
    if (!v) { addr.current?.focus(); return; }
    setAdding(false); if (addr.current) addr.current.value = "";
    ask(at ? { id: "", name: at[1], addr: at[1], port: +at[2] } : { id: "", name: v, addr: v });
  };
  /* found on this network and not one of the paired computers above */
  const found = s.found.filter((f) => !machines.some((m) => m.id === f.id));
  return (
    <Group id="set-remote-pair-with" find="pair another computer network tailscale address server headless" title="Your computers" bare>
      <div class={"sg pair" + (s.to ? " stepping" : "")} id="pair" onKeyDown={keys}>
        {!s.to ? <>
          {machines.length > 0 && <div class="pair-list" id="pair-machines">
            {machines.map((x) => s.forgetting === x.id ? (
              <div class="pair-row" data-m={x.id}>
                <span class="pair-q">{"Forget " + x.name + "? Its chats stay on " + x.name + ". You can pair it again any time."}</span>
                <span class="pair-acts"><button class="pill sm main" disabled={s.busy} onClick={() => drop(x.id)}>Forget</button><button class="pill sm" onClick={() => { put({ forgetting: "" }); forgetButton(x.id); }}>Cancel</button></span>
              </div>
            ) : (
              <div class="pair-row" data-m={x.id}>
                <span class={"pair-dot " + (troubleOf(x.id) ? "trouble" : "on")} aria-hidden="true"></span>
                <span class="pair-t"><b>{x.name}</b><small class="pair-st">{(TROUBLE_LINE[troubleOf(x.id)] || "Online") + (x.addr ? " · " + x.addr : "")}</small></span>
                <span class="pair-acts">
                  {needsPairing(x.id) && <button class="pill sm main" onClick={() => openPair(x)}>Pair again</button>}
                  <button class="pill sm" aria-label={"Forget " + x.name} onClick={() => put({ forgetting: x.id, error: "" })}>Forget</button>
                </span>
              </div>
            ))}
          </div>}
          {found.length > 0 && <div class="pair-list" id="pair-found">
            {found.map((f) => (
              <div class="pair-row">
                <span class="pair-dot new" aria-hidden="true"></span>
                <span class="pair-t"><b>{f.name}</b><small class="pair-st">{"Found on this network · " + f.addr}</small></span>
                {f.paired ? <span class="pair-done">Paired</span> : <button class="pill sm main" onClick={() => ask(f)}>Pair</button>}
              </div>
            ))}
          </div>}
          {!machines.length && !found.length && <p class="pair-none">{s.looked ? "No computers found on this network yet. One shows here once Fridae is open there with Let my other computers connect on." : "Looking on this network…"}</p>}
          <div class={"pair-add-box" + (adding ? " open" : "")}>
            <button class="pair-add" id="pair-add" hidden={adding} aria-expanded={adding} onClick={() => setAdding(true)}>+ Add by name or address</button>
            <div class="pair-grow"><div>
              <div class="keyrow">
                <input class="field" id="pair-addr" type="text" ref={addr} placeholder="desktop, 100.64.0.7 or desktop:47531" aria-label="Computer name or address" autocomplete="off" spellcheck={false} tabIndex={adding ? undefined : -1}
                  onKeyDown={(ev) => { if (ev.key === "Enter") { ev.preventDefault(); byAddress(); } }} />
                <button class="pill main" id="pair-next" tabIndex={adding ? undefined : -1} onClick={byAddress}>Pair</button>
                <button class="pill" tabIndex={adding ? undefined : -1} onClick={() => { setAdding(false); setTimeout(() => document.getElementById("pair-add")?.focus()); }}>Cancel</button>
              </div>
              <p class="pair-hint">A Tailscale name works too.</p>
            </div></div>
          </div>
          {s.error && <p class="pair-err" role="alert">{s.error}</p>}
        </> : s.mode === "ask" ? <>
          <h3 class="pair-h3 pair-step" id="pair-h">{"Pair with " + s.to.name}</h3>
          {s.error ? <p class="pair-err" role="alert">{s.error}</p>
            : <div class="pair-wait" role="status"><span class="pair-dots" aria-hidden="true"><i></i><i></i><i></i></span>
                <span>{s.waiting ? "Waiting for " + s.to.name + ". Press Allow there, or on a computer already paired with it." : "Asking " + s.to.name + "…"}</span></div>}
          <div class="act">
            <button class="pill" onClick={back}>Back</button>
            <button class="pill" onClick={() => put({ mode: "code", code: "", error: "", busy: false, waiting: null })}>Use a code instead</button>
          </div>
        </> : <>
          <h3 class="pair-h3 pair-step" id="pair-h">{"Pair with " + s.to.name}</h3>
          <p class="sub">{s.why + "Type the code " + s.to.name + " shows in its Settings › Other computers. It works once, for five minutes."}</p>
          <input class="field pair-code" id="pair-code" type="text" ref={code} value={s.code} placeholder="ABCDE-FGHJK" aria-label="Pairing code" autocomplete="off" spellcheck={false} maxLength={11}
            onInput={(ev) => { const v = showCode(ev.currentTarget.value); ev.currentTarget.value = v; put({ code: v, error: "" }); }}
            onKeyDown={(ev) => { if (ev.key === "Enter") { ev.preventDefault(); send(); } }} />
          <p class="pair-err" id="pair-err" role="alert">{s.error}</p>
          <div class="act">
            <button class="pill" id="pair-back" onClick={back}>Back</button>
            <button class="pill main" id="pair-go" disabled={s.busy || s.code.replace(/-/g, "").length !== 10} onClick={send}>{s.busy ? "Pairing…" : "Pair"}</button>
          </div>
        </>}
      </div>
      {!s.to && <p class="st-note">The other computer needs Fridae open with Let my other computers connect on (a server running Fridae headless always is). Press Pair, then Allow there.</p>}
    </Group>
  );
}

/* A computer asks to connect: to this one (the app's status, `remote_asks`), or to one this one is paired with (each
   one's own list, read every 8 s, so a headless server's requests can be allowed from here). One card at the top for
   each, with Allow and Don't allow. */
type Asking = { m: string; req: string; name: string; addr: string };
export function Asks() {
  const mine = useStore((st) => (st.status || {}).remote_asks), machines = useStore((st) => st.machines);
  const [theirs, setTheirs] = useState<Record<string, any[]>>({}), [gone, setGone] = useState<Record<string, string>>({});
  const key = machines.filter((m) => m.online && !m.trouble).map((m) => m.id).join(",");
  useEffect(() => {
    if (!key) { setTheirs({}); return; }
    let live = true;
    const read = () => key.split(",").forEach(async (m) => {
      const r = await quiet(at(m, "/api/remote/asks"));
      if (live) setTheirs((t) => ({ ...t, [m]: Array.isArray(r) ? r : [] }));
    });
    read(); const t = setInterval(read, 8000);
    return () => { live = false; clearInterval(t); };
  }, [key]);
  const list: Asking[] = [
    ...(Array.isArray(mine) ? mine : []).map((a: any) => ({ m: "", ...a })),
    ...Object.entries(theirs).filter(([m]) => key.split(",").includes(m)).flatMap(([m, l]) => l.map((a: any) => ({ m, ...a }))),
  ].filter((a) => a.req && gone[a.req] !== "x");
  if (!list.length) return null;
  /* answered, the card goes; an answer that did not land says why on the card */
  const reply = async (a: Asking, allow: boolean) => {
    setGone((g) => ({ ...g, [a.req]: "…" }));
    const r = await post(at(a.m, "/api/remote/answer"), { req: a.req, allow });
    setGone((g) => ({ ...g, [a.req]: r && r.ok ? "x" : (r && r.error) || "Couldn't answer. Try again." }));
    host.refresh();
  };
  return (
    <div class="asks" role="region" aria-label="Computers asking to connect">
      {list.map((a) => (
        <div class="ask-card" role="alertdialog" aria-label={a.name + " wants to connect"}>
          <span class="ask-t"><b>{a.name + " wants to connect" + (a.m ? " to " + nameOf(a.m) : "")}</b><small>{a.addr + " · on your home network. Allowed, it can use " + (a.m ? nameOf(a.m) : "this computer") + "'s Fridae as you do."}</small></span>
          {gone[a.req] && gone[a.req] !== "…" && <small class="ask-err" role="alert">{gone[a.req]}</small>}
          <span class="ask-acts">
            <button class="pill sm main" disabled={gone[a.req] === "…"} onClick={() => reply(a, true)}>{"Allow " + a.name}</button>
            <button class="pill sm" disabled={gone[a.req] === "…"} onClick={() => reply(a, false)}>Don't allow</button>
          </span>
        </div>
      ))}
    </div>
  );
}
