import { useEffect, useState } from "preact/hooks";
import { api } from "../api";
import { cell } from "../store";
import type { Connection, Guide, Schedule } from "./model";

// Both Settings and Publish use the same account snapshot, including after a disconnect.
function resource<T>(path: string, field: string) {
  const items = cell<T[]>([]), error = cell(""), pending = cell(false);
  let seq = 0;
  const request = async (body?: unknown) => {
    const id = ++seq;
    pending.set(true); error.set("");
    try {
      const r = await api("/api/shorts/" + path, body);
      if (id !== seq) return;
      if (r.ok === false || !Array.isArray(r[field])) error.set(r.error || "Could not load " + path + ".");
      else { items.set(r[field]); return r; }
    } catch { if (id === seq) error.set("Could not reach Fridae."); }
    finally { if (id === seq) pending.set(false); }
  };
  let subscribers = 0;
  function use() {
    const [loading, setLoading] = useState(true);
    useEffect(() => {
      subscribers++;
      void request().finally(() => setLoading(false));
      return () => { subscribers--; };
    }, []);
    return { items: items.use(), error: error.use(), busy: pending.use(), loading };
  }
  return { use, request, current: items.get, refresh: () => { if (subscribers && !pending.get()) void request(); } };
}

export const guides = resource<Guide>("guides", "guides");
export const connections = resource<Connection>("connections", "connections");
export const schedule = resource<Schedule>("schedule", "items");
