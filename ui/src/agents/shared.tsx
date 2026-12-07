/* Shared UI primitives, icons, and async helpers for Always-On Agents & Routines views. */
import type { ComponentChildren, JSX } from "preact";
import { Fragment } from "preact";
import { useCallback, useMemo, useState } from "preact/hooks";
import { api } from "../api";
import { at, bare } from "../remote/route";
import { useStore } from "../store";
import { Lens, X } from "../ui/icons";

export type ProjectOption = { path: string; name: string };

export const svgIcon = (d: JSX.Element, size = 14, sw = 1.5, vb = "0 0 16 16") => (
  <svg width={size} height={size} viewBox={vb} fill="none" stroke="currentColor" stroke-width={sw} stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    {d}
  </svg>
);

export const AG_ICONS = {
  plus: svgIcon(<path d="M8 3v10M3 8h10" />),
  plusSm: svgIcon(<path d="M8 3.5v9M3.5 8h9" />),
  chat: svgIcon(<path d="M2.5 4A1.5 1.5 0 0 1 4 2.5h8A1.5 1.5 0 0 1 13.5 4v5.5A1.5 1.5 0 0 1 12 11H7l-3 2.5V11a1.5 1.5 0 0 1-1.5-1.5z" />),
  agent: svgIcon(<><rect x="2.5" y="3" width="11" height="8.5" rx="1.5" /><path d="M5.5 7.25h.01M10.5 7.25h.01M6 13.5h4M8 11.5v2" /></>),
  branch: svgIcon(<><circle cx="4.5" cy="4" r="1.5" /><circle cx="4.5" cy="12" r="1.5" /><circle cx="11.5" cy="6.5" r="1.5" /><path d="M4.5 5.5v5M11.5 8c0 2-2.5 2-7 2" /></>),
  refresh: svgIcon(<><path d="M13 8a5 5 0 1 1-1.3-3.4" /><path d="M13 2.5v2.8h-2.8" /></>),
  refreshSm: svgIcon(<path d="M12 7a5 5 0 1 1-1.3-3.4M12 2.5v2.6H9.4" />, 13, 1.5, "0 0 14 14"),
  back: svgIcon(<path d="M10 3.5 5.5 8 10 12.5" />),
  copy: svgIcon(<><rect x="5.2" y="5.2" width="8" height="8" rx="1.4" /><path d="M10.5 5.2V3.3A1.3 1.3 0 0 0 9.2 2H3.3A1.3 1.3 0 0 0 2 3.3v5.9a1.3 1.3 0 0 0 1.3 1.3h1.9" /></>, 16, 1.45),
  copySm: svgIcon(<><rect x="4.5" y="4.5" width="7.5" height="7.5" rx="1.4" /><path d="M9.5 4.5V2.8A1.3 1.3 0 0 0 8.2 1.5H2.8A1.3 1.3 0 0 0 1.5 2.8v5.4a1.3 1.3 0 0 0 1.3 1.3h1.7" /></>, 12, 1.4, "0 0 14 14"),
  check: svgIcon(<path d="M3 8.2 6.3 11.5 13 4.5" />, 16, 1.45),
  checkSm: svgIcon(<path d="M2.5 7.3L5.6 10.4L11.5 3.6" />, 12, 1.7, "0 0 14 14"),
  eye: svgIcon(<><path d="M1.4 7s2.1-3.6 5.6-3.6S12.6 7 12.6 7s-2.1 3.6-5.6 3.6S1.4 7 1.4 7Z" /><circle cx="7" cy="7" r="1.6" /></>, 12, 1.4, "0 0 14 14"),
  download: svgIcon(<path d="M7 2v7.2M4.3 6.7L7 9.4l2.7-2.7M2.2 11.5h9.6" />, 12, 1.5, "0 0 14 14"),
  shieldOk: svgIcon(<><path d="M7 1.4L11.8 3.2V6.7C11.8 9.6 9.8 11.7 7 12.6C4.2 11.7 2.2 9.6 2.2 6.7V3.2L7 1.4Z" /><path d="M4.8 7.1L6.3 8.6L9.4 5.4" /></>, 13, 1.5, "0 0 14 14"),
  shieldWarn: svgIcon(<><path d="M7 1.4L11.8 3.2V6.7C11.8 9.6 9.8 11.7 7 12.6C4.2 11.7 2.2 9.6 2.2 6.7V3.2L7 1.4Z" /><path d="M7 4.7V7.4M7 9.6h.01" /></>, 13, 1.5, "0 0 14 14"),
  pkg: svgIcon(<><path d="M8 1.8L13.5 4.8v6.4L8 14.2 2.5 11.2V4.8L8 1.8Z" /><path d="M2.5 4.8L8 7.8l5.5-3M8 7.8v6.4" /></>, 16, 1.4),
};

export async function postApiJson<T extends { ok?: boolean; error?: string } = any>(
  machine: string,
  path: string,
  body?: Record<string, unknown>,
  fallbackError = "Could not reach server."
): Promise<T> {
  try {
    const r = await api(at(machine, path), body);
    return (r || { ok: false, error: fallbackError }) as T;
  } catch {
    return { ok: false, error: fallbackError } as T;
  }
}

export async function copyText(text: string): Promise<boolean> {
  try {
    if (navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {}
  try {
    const ta = document.createElement("textarea");
    ta.value = text;
    ta.style.position = "fixed";
    ta.style.opacity = "0";
    document.body.appendChild(ta);
    ta.select();
    const ok = document.execCommand("copy");
    document.body.removeChild(ta);
    return ok;
  } catch {
    return false;
  }
}

export function shortPathName(path: string, known: ProjectOption[]): string {
  const clean = bare(path);
  const found = known.find((p) => p.path === clean);
  if (found) return found.name;
  const parts = clean.split(/[\\/]/).filter(Boolean);
  return parts.length ? parts[parts.length - 1] : clean;
}

export function useMachineProjects(machine: string): ProjectOption[] {
  const projects = useStore((s) => s.projects);
  return useMemo(
    () =>
      projects
        .filter((p) => (machine ? p.machine === machine : !p.machine))
        .map((p) => ({ path: bare(p.path), name: p.name })),
    [projects, machine]
  );
}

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

export const onEnter = (fn: () => void) => (e: KeyboardEvent) => {
  if (e.key === "Enter") {
    e.preventDefault();
    fn();
  }
};

export function FormField(p: { id?: string; label: string; children: ComponentChildren }) {
  return (
    <div class="ag-field">
      <label for={p.id}>{p.label}</label>
      {p.children}
    </div>
  );
}

export function SearchBox(p: {
  value: string;
  onInput(value: string): void;
  placeholder: string;
  label: string;
}) {
  return (
    <div class="mp-search-box">
      <span class="mp-search-ico">{Lens}</span>
      <input
        type="search"
        class="field mp-search-in"
        placeholder={p.placeholder}
        aria-label={p.label}
        value={p.value}
        onInput={(e) => p.onInput((e.target as HTMLInputElement).value)}
      />
      {p.value && (
        <button type="button" class="mp-search-clear" aria-label="Clear search" onClick={() => p.onInput("")}>
          {X}
        </button>
      )}
    </div>
  );
}

export function Banners(p: { err?: string; warn?: string; ok?: string }) {
  return (
    <>
      {p.err && <div class="ag-err-banner" role="alert">{p.err}</div>}
      {p.warn && <div class="hk-warn-banner" role="status">{p.warn}</div>}
      {p.ok && <div class="ag-ok-banner" role="status">{p.ok}</div>}
    </>
  );
}

export function MetaItems(p: {
  items: Array<ComponentChildren | false | null | undefined>;
  sepCls?: string;
}) {
  const valid = p.items.filter((x) => x !== false && x !== null && x !== undefined && x !== "");
  return (
    <>
      {valid.map((item, i) => (
        <Fragment key={i}>
          {i > 0 && (p.sepCls ? <span class={p.sepCls} aria-hidden="true">·</span> : <span>·</span>)}
          {item}
        </Fragment>
      ))}
    </>
  );
}
