/* Small parts and async helpers of the Integrations screen. */
import type { ComponentChildren } from "preact";
import { useCallback, useState } from "preact/hooks";
import { valOf } from "../util";

export function usePending() {
  const [pending, setPending] = useState<Record<string, boolean>>({});
  const run = useCallback(async <T,>(key: string, fn: () => Promise<T>): Promise<T> => {
    setPending((p) => ({ ...p, [key]: true }));
    try {
      return await fn();
    } finally {
      setPending((p) => {
        const next = { ...p };
        delete next[key];
        return next;
      });
    }
  }, []);
  const isBusy = (...keys: string[]) => keys.some((k) => !!pending[k]);
  return { pending, run, isBusy };
}

export function FormField(p: { id?: string; label: string; children: ComponentChildren }) {
  return (
    <div class="ag-field">
      <label for={p.id}>{p.label}</label>
      {p.children}
    </div>
  );
}

export function Banners(p: { err?: string; ok?: string }) {
  return (
    <>
      {p.err && <div class="ag-err-banner" role="alert">{p.err}</div>}
      {p.ok && <div class="ag-ok-banner" role="status">{p.ok}</div>}
    </>
  );
}

/** One labelled line of text; `mono` for what a computer reads. */
export function TextField(p: { id: string; label: string; mono?: boolean; placeholder: string; value: string; onText: (text: string) => void }) {
  return (
    <FormField id={p.id} label={p.label}>
      <input id={p.id} class={"field" + (p.mono ? " ag-mono-in" : "")} placeholder={p.placeholder} value={p.value} onInput={(e) => p.onText(valOf(e))} />
    </FormField>
  );
}
