import { useEffect, useState } from "preact/hooks";
import { at } from "../remote/route";
import { api } from "../api";
import { cell } from "../store";
import type { Connection, Guide, Schedule } from "./model";

// Both Settings and Publish use the same account snapshot, including after a disconnect.
function resource<T>(path: string, field: string, machine="") {
  const items = cell<T[]>([]), error = cell(""), pending = cell(false), loaded = cell(false);
  let seq = 0, inflight = 0;
  const request = async (body?: unknown) => {
    const id = ++seq, isMutation = body !== undefined;
    inflight++;
    pending.set(true); error.set("");
    try {
      const r = await api(at(machine,"/api/shorts/" + path), body);
      if (!r || r.ok === false || !Array.isArray(r[field])) {
        if (id === seq || isMutation) error.set(r?.error || "Could not load " + path + ".");
        return r || { ok: false, error: "Could not load " + path + "." };
      }
      if (id === seq || isMutation) {
        items.set(r[field]);
        loaded.set(true);
      }
      return r;
    } catch {
      if (id === seq || isMutation) error.set("Could not reach Fridae.");
      return { ok: false, error: "Could not reach Fridae." };
    } finally {
      inflight = Math.max(0, inflight - 1);
      if (inflight === 0) pending.set(false);
    }
  };
  let subscribers = 0;
  function use(active = true) {
    const [loading, setLoading] = useState(active);
    useEffect(() => {
      if (!active) { setLoading(false); return; }
      subscribers++;
      setLoading(true);
      void request().finally(() => setLoading(false));
      return () => { subscribers--; };
    }, [active]);
    return { items: items.use(), error: error.use(), busy: pending.use(), loading };
  }
  /* watch() reads the snapshot without asking for it: for a view whose owner already loads the data. */
  const watch = () => ({ items: items.use(), error: error.use(), busy: pending.use() });
  return { use, watch, request, current: items.get, loaded: loaded.get, refresh: () => { if (subscribers && !pending.get()) void request(); } };
}

export const guides = resource<Guide>("guides", "guides");
export const connections = resource<Connection>("connections", "connections");
export const forMachine = (machine:string) => machine ? resource<Connection>("connections","connections",machine) : connections;
export const schedule = resource<Schedule>("schedule", "items");
