/* Incoming connection requests, over whatever screen is in front, and the way in to pairing (Pair.tsx, part of Settings). */
import { useEffect, useRef, useState } from "preact/hooks";
import { useStore, type Machine } from "../store";
import { host } from "../host";
import { post, quiet } from "../util";
import { useExits } from "../ui/useExits";
import { at, nameOf } from "./route";

export const openPair = (again?: Machine) => void import("./Pair").then((m) => m.openPair(again));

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
