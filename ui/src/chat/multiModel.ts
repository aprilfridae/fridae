/* Sending one prompt to several models at once, each in its own Git worktree (T3 Code's comparison flow.
   This module only holds the draft's selected targets and the small pure helpers around them; the backend
   /api/multi-send creates the chats and worktrees. Kept free of UI imports so the rules can be unit tested. */
import type { AgentComposer } from "./compose";

export type MultiTarget = {
  key: string;
  ai: string;
  model: string;
  effort?: string;
  account?: string;
  label: string;
};

export const MAX_MULTI_MODELS = 6;

let targets: MultiTarget[] = [];
let compare = false;
let scope = "";
let notify: () => void = () => {};
let hostGet: () => any = () => ({});
let treeProbe: (proj: string) => boolean = () => false;

/** The app binds poke() here so changes redraw the composer; tests leave it as a no-op. */
export function setMultiNotifier(fn: () => void) {
  notify = typeof fn === "function" ? fn : () => {};
}

/** Access the live chat host (H). Accepts a getter so the host can be swapped in on boot. */
export function setMultiHost(h: any) {
  hostGet = typeof h === "function" ? h : () => h;
}

/** Tree.tsx registers its cached worktree-support check here (avoids importing the picker from this module). */
export function registerTreeProbe(fn: (proj: string) => boolean) {
  treeProbe = typeof fn === "function" ? fn : () => false;
}

export const multiTargetKey = (ai: string, model: string) => `${ai}:${model}`;

export function multiTargets(): MultiTarget[] {
  return targets.slice();
}

export function compareMode(): boolean {
  return compare;
}

export function isMultiMode(): boolean {
  return compare || targets.length >= 2;
}

function emit() {
  notify();
}

function copyTarget(t: MultiTarget): MultiTarget {
  return {
    key: t.key || multiTargetKey(t.ai, t.model),
    ai: t.ai,
    model: t.model,
    effort: t.effort || undefined,
    account: t.account || undefined,
    label: t.label || t.model || t.ai,
  };
}

function sameModel(a: { ai: string; model: string }, b: { ai: string; model: string }) {
  return a.ai === b.ai && a.model === b.model;
}

export function hasTarget(ai: string, model: string): boolean {
  return targets.some((t) => t.ai === ai && t.model === model);
}

export function setCompareMode(on: boolean) {
  const next = !!on;
  if (next === compare) return;
  compare = next;
  if (!compare && targets.length < 2) targets = [];
  emit();
}

/**
 * Add or remove a model in the comparison list. The first Shift-click on a model seeds the current single
 * model as the first target too, so two clicks give [current, second] exactly like T3 Code.
 */
export function toggleTarget(target: MultiTarget, currentPrimary?: MultiTarget) {
  const existing = targets.findIndex((t) => sameModel(t, target));
  if (existing >= 0) {
    targets = targets.filter((_, i) => i !== existing);
    if (targets.length === 1 && !compare) targets = [];
    emit();
    return;
  }
  if (!target || !target.ai || !target.model) return;
  if (targets.length >= MAX_MULTI_MODELS) {
    hostGet()?.say?.("Compare up to 6 models at once.");
    return;
  }
  const next = copyTarget(target);
  const primary = currentPrimary && currentPrimary.ai && currentPrimary.model ? copyTarget(currentPrimary) : null;
  if (!targets.length && primary && !sameModel(primary, next)) {
    targets = [primary, next];
  } else {
    targets = targets.concat(next);
  }
  emit();
}

export function removeTarget(key: string) {
  const before = targets.length;
  targets = targets.filter((t) => t.key !== key);
  if (targets.length === before) return;
  if (targets.length === 1 && !compare) targets = [];
  emit();
}

export function clearMultiTargets() {
  if (!targets.length) return;
  targets = [];
  emit();
}

/** Clear the draft's targets when leaving it for a started chat or changing project. */
export function syncMultiDraft(proj: string, started: boolean) {
  if (started || !proj) {
    if (targets.length || compare || scope) {
      scope = "";
      targets = [];
      compare = false;
      emit();
    }
    return;
  }
  if (scope && scope !== proj) {
    scope = proj;
    targets = [];
    compare = false;
    emit();
    return;
  }
  scope = proj;
}

function canTree(proj: string): boolean {
  try {
    return !!treeProbe(proj);
  } catch {
    return false;
  }
}

/** Compare mode is only offered for a fresh draft in a Git project that can make worktrees. */
export function canMultiModel(p: any, agent?: AgentComposer): boolean {
  if (agent) return false;
  if (p && p.started) return false;
  const h = hostGet() || {};
  const proj = h.curProj;
  if (!proj || typeof proj !== "string") return false;
  const home = typeof h.isHome === "function" ? !!h.isHome(proj) : /~$/.test(proj);
  if (home) return false;
  return canTree(proj);
}
