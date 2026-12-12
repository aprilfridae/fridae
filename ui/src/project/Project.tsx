/* The project details drawer (#pd): sticky header with project icon/kind/folder actions,
   inline icon & color picker, and Source Control -> History -> Remote -> Delete cards. */
import { useEffect, useRef } from "preact/hooks";
import { api } from "../api";
import { host } from "../host";
import { cell, store, useStore, type Project } from "../store";
import { closeSetup, openSetup } from "../windows";
import { baseName, frontProj, isGame, isPage, projOf } from "./kind";
import { ghAct, ghProj, loadGithub, setPanelPath } from "./github";
import { apps, filesName, loadApps, openIn } from "./apps";
import { bare, machineOf } from "../remote/route";
import { projectBadgeFor } from "../sidebar/ProjectBar";
import {
  imageFileToIconDataUrl,
  PresetGlyph,
  PROJECT_COLORS,
  PROJECT_ICON_PRESETS,
  ProjectBadgeMark,
} from "../ui/projectIcon";
import "./project.css";

type Git = {
  installed: boolean;
  repo: boolean;
  branch?: string;
  changes: string[];
  commits: { hash: string; when: string; subject: string }[];
  identity?: boolean;
  remote?: string;
  ahead_by?: number;
  behind_by?: number;
  upstream?: string;
  branches?: string[];
};

const pd = cell({
  open: false,
  path: "",
  name: "Project",
  out: "",
  warn: false,
  git: null as Git | null,
  del: false,
  delOut: "",
  delBusy: false,
  n: 0,
  writing: false,
  br: "" as "" | "switch" | "new",
  brBusy: false,
  iconOpen: false,
  iconBusy: false,
  iconErr: "",
  remoteOpen: false,
  copiedPath: false,
});

const set = (patch: Partial<ReturnType<typeof pd.get>>) => pd.set({ ...pd.get(), ...patch });
const ghLine: Record<string, { ok: boolean; text: string } | undefined> = {};
const ghName: Record<string, string> = {};

let gitAsked = 0;
let gitShown = 0;
async function git(action: string, extra?: Record<string, unknown>) {
  const path = pd.get().path || frontProj()?.path;
  if (!path) return null;
  const mine = ++gitAsked;
  let r: any = null;
  try {
    r = await api("/api/git", Object.assign({ path, action }, extra || {}));
  } catch (e) {
    r = null;
  }
  if (!pd.get().open || pd.get().path !== path) return r;
  if (!r) {
    if (action !== "status") set({ out: "Could not reach the app", warn: true });
    return null;
  }
  const patch: any = {};
  if (r.state && mine > gitShown) {
    patch.git = r.state;
    gitShown = mine;
  }
  if (action !== "status" && r.text !== undefined) {
    patch.out = r.text;
    patch.warn = !r.ok;
  }
  set(patch);
  if (r.state) loadGithub(path);
  return r;
}

const bodyCls = () => document.body.classList;

export function openProject(opts?: { path?: string; pickIcon?: boolean }) {
  const targetPath = opts?.path;
  const pr = targetPath ? projOf(targetPath) || { path: targetPath, name: baseName(targetPath) } : frontProj();
  if (!pr || (!targetPath && isPage(store.get().nav.view))) return;
  closeSetup();
  setPanelPath(pr.path);
  set({
    open: true,
    path: pr.path,
    name: pr.name,
    out: "",
    warn: false,
    git: null,
    del: false,
    delOut: "",
    delBusy: false,
    n: pd.get().n + 1,
    writing: false,
    br: "",
    brBusy: false,
    iconOpen: !!opts?.pickIcon,
    iconBusy: false,
    iconErr: "",
    remoteOpen: false,
    copiedPath: false,
  });
  loadApps();
  bodyCls().add("pd-open");
  host.panelOpened(document.getElementById("pd-close"));
  git("status");
  host.loadProjects();
}

export function closeProject() {
  if (!bodyCls().contains("pd-open")) return;
  bodyCls().remove("pd-open");
  setPanelPath("");
  set({ open: false, iconOpen: false });
  host.panelClosed();
}

/* ---------- Icons ---------- */
const IcoClose = <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><path d="M18 6 6 18M6 6l12 12" /></svg>;
const IcoFolder = <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z" /></svg>;
const IcoCopy = <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect width="14" height="14" x="8" y="8" rx="2" /><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2" /></svg>;
const IcoCheck = <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12" /></svg>;
const IcoTerminal = <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><polyline points="4 17 10 11 4 5" /><line x1="12" x2="20" y1="19" y2="19" /></svg>;
const IcoCode = <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><polyline points="16 18 22 12 16 6" /><polyline points="8 6 2 12 8 18" /></svg>;
const IcoFileText = <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z" /><path d="M14 2v4a2 2 0 0 0 2 2h4" /></svg>;
const IcoBranch = <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><line x1="6" x2="6" y1="3" y2="15" /><circle cx="18" cy="6" r="3" /><circle cx="6" cy="18" r="3" /><path d="M18 9a9 9 0 0 1-9 9" /></svg>;
const IcoChevDown = <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="m6 9 6 6 6-6" /></svg>;
const IcoChevUp = <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="m18 15-6-6-6 6" /></svg>;
const IcoChevRight = <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="m9 18 6-6-6-6" /></svg>;
const IcoPlus = <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><path d="M12 5v14M5 12h14" /></svg>;
const IcoPen = <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M12 20h9" /><path d="M16.376 3.622a1 1 0 0 1 3.002 3.002L7.368 18.635a2 2 0 0 1-.855.506l-2.872.838a.5.5 0 0 1-.62-.62l.838-2.872a2 2 0 0 1 .506-.854z" /></svg>;
const IcoPenTiny = <svg width="9" height="9" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4Z" /></svg>;
const IcoUser = <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="8" r="4" /><path d="M20 21a8 8 0 0 0-16 0" /></svg>;
const IcoCommit = <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3" /><line x1="3" x2="9" y1="12" y2="12" /><line x1="15" x2="21" y1="12" y2="12" /></svg>;
const IcoLock = <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect width="18" height="11" x="3" y="11" rx="2" /><path d="M7 11V7a5 5 0 0 1 10 0v4" /></svg>;
const IcoPull = <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M12 5v14" /><path d="m19 12-7 7-7-7" /></svg>;
const IcoPush = <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M12 19V5" /><path d="m5 12 7-7 7 7" /></svg>;
const IcoArrowUpRight = <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M7 17 17 7" /><path d="M7 7h10v10" /></svg>;
const IcoTrash = <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3 6h18" /><path d="M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6" /><path d="M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2" /></svg>;
const IcoUpload = <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" /><polyline points="17 8 12 3 7 8" /><line x1="12" x2="12" y1="3" y2="15" /></svg>;
const IcoGithub = <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor"><path d="M12 2C6.477 2 2 6.484 2 12.017c0 4.425 2.865 8.18 6.839 9.504.5.092.682-.217.682-.483 0-.237-.008-.868-.013-1.703-2.782.605-3.369-1.343-3.369-1.343-.454-1.158-1.11-1.466-1.11-1.466-.908-.62.069-.608.069-.608 1.003.07 1.53 1.032 1.53 1.032.892 1.53 2.341 1.088 2.91.832.092-.647.35-1.088.636-1.338-2.22-.253-4.555-1.113-4.555-4.951 0-1.093.39-1.988 1.029-2.688-.103-.253-.446-1.272.098-2.65 0 0 .84-.27 2.75 1.026A9.564 9.564 0 0 1 12 6.844a9.59 9.59 0 0 1 2.504.337c1.909-1.296 2.747-1.027 2.747-1.027.546 1.379.202 2.398.1 2.651.64.7 1.028 1.595 1.028 2.688 0 3.848-2.339 4.695-4.566 4.943.359.309.678.92.678 1.855 0 1.338-.012 2.419-.012 2.747 0 .268.18.58.688.482A10.02 10.02 0 0 0 22 12.017C22 6.484 17.522 2 12 2z" /></svg>;

function appIconFor(id: string) {
  if (id === "terminal") return IcoTerminal;
  return IcoCode;
}

function shortPathLabel(raw: string): string {
  const b = bare(raw);
  return b.replace(/^\/(?:Users|home)\/[^/]+(?=\/|$)/, "~");
}

function parseGitChange(line: string): { code: string; cls: string; dir: string; file: string; kind: string } {
  const x = line[0] || " ";
  const y = line[1] || " ";
  let path = line.length > 3 && line[2] === " " ? line.slice(3) : line.trim();
  if (path.startsWith('"') && path.endsWith('"')) path = path.slice(1, -1).replace(/\\"/g, '"');
  let code = "M";
  let cls = "m";
  if (x === "?" || y === "?") { code = "U"; cls = "u"; }
  else if (x === "R" || y === "R") { code = "R"; cls = "r"; }
  else if (x === "D" || y === "D") { code = "D"; cls = "d"; }
  else if (x === "A" || y === "A") { code = "A"; cls = "a"; }
  const isDir = path.endsWith("/");
  const clean = isDir ? path.slice(0, -1) : path;
  const slash = Math.max(clean.lastIndexOf("/"), clean.lastIndexOf("\\"));
  const dir = slash >= 0 ? clean.slice(0, slash + 1) : "";
  const file = (slash >= 0 ? clean.slice(slash + 1) : clean) + (isDir ? "/" : "");
  return { code, cls, dir, file, kind: isDir ? "Folder" : "" };
}

/* ---------- Icon Picker Card ---------- */
function IconPicker({ pr, initials, activeBg }: { pr: Project; initials: string; activeBg: string }) {
  const p = pd.use();
  const fileRef = useRef<HTMLInputElement>(null);
  const curIcon = (pr.icon || "").trim();
  const curColor = (pr.icon_color || "").trim().toUpperCase();
  const hasCustom = !!curIcon || !!curColor;

  const saveIcon = async (payload: { icon?: string; color?: string }) => {
    set({ iconBusy: true, iconErr: "" });
    let r: any = null;
    try {
      r = await api("/api/project", { action: "icon", path: p.path, ...payload });
    } catch (e) {
      r = { ok: false, error: "Could not reach the app" };
    }
    set({ iconBusy: false });
    if (!r || !r.ok) {
      set({ iconErr: (r && r.error) || "Could not update project icon" });
      return;
    }
    await host.loadProjects();
  };

  const onFile = async (ev: Event) => {
    const inp = ev.currentTarget as HTMLInputElement;
    const f = inp.files && inp.files[0];
    inp.value = "";
    if (!f) return;
    set({ iconBusy: true, iconErr: "" });
    try {
      const dataUrl = await imageFileToIconDataUrl(f);
      await saveIcon({ icon: dataUrl });
    } catch (err: any) {
      set({ iconBusy: false, iconErr: err?.message || "Could not load that image" });
    }
  };

  return (
    <div
      class={"pd-grow" + (p.iconOpen ? " open" : "")}
      id="pd-icon-picker"
      inert={!p.iconOpen}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.stopPropagation();
          set({ iconOpen: false });
        }
      }}
    >
      <div class="pd-in">
        <div class="pd-icon-card pd-grow-inner">
          <div class="pd-icon-top">
            <span class="pd-icon-top-t">Project icon</span>
            <button type="button" class="pd-btn sm quiet" onClick={() => set({ iconOpen: false })}>Done</button>
          </div>

          <div class="pd-swatches" role="group" aria-label="Badge color">
            {PROJECT_COLORS.map((hex) => {
              const on = curColor === hex.toUpperCase() || (!curColor && activeBg.toUpperCase() === hex.toUpperCase());
              return (
                <button
                  type="button"
                  key={hex}
                  class={"pd-swatch" + (on ? " on" : "")}
                  style={{ background: hex }}
                  aria-label={"Color " + hex}
                  aria-pressed={on ? "true" : "false"}
                  disabled={p.iconBusy}
                  onClick={() => void saveIcon({ color: hex })}
                >
                  {on && <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12" /></svg>}
                </button>
              );
            })}
          </div>

          <div class="pd-presets" role="group" aria-label="Preset icons">
            <button
              type="button"
              class={"pd-preset-btn" + (!curIcon ? " on" : "")}
              title="Monogram initials"
              aria-label="Monogram initials"
              disabled={p.iconBusy}
              onClick={() => void saveIcon({ icon: "" })}
            >
              <span class="pd-preset-mono">{initials}</span>
            </button>
            {PROJECT_ICON_PRESETS.map((preset) => {
              const val = "preset:" + preset.id;
              const on = curIcon === val;
              return (
                <button
                  type="button"
                  key={preset.id}
                  class={"pd-preset-btn" + (on ? " on" : "")}
                  title={preset.label}
                  aria-label={preset.label}
                  data-preset={preset.id}
                  disabled={p.iconBusy}
                  onClick={() => void saveIcon({ icon: val })}
                >
                  <PresetGlyph id={preset.id} size={15} />
                </button>
              );
            })}
          </div>

          <div class="pd-icon-foot">
            <input ref={fileRef} id="pd-icon-file" type="file" accept="image/*" hidden onChange={onFile} />
            <button type="button" class="pd-btn sm" id="pd-icon-upload" disabled={p.iconBusy} onClick={() => fileRef.current?.click()}>
              {IcoUpload}
              <span>Upload image…</span>
            </button>
            <button type="button" class="pd-btn sm quiet" id="pd-icon-reset" disabled={p.iconBusy || !hasCustom} onClick={() => void saveIcon({ icon: "", color: "" })}>
              Reset
            </button>
          </div>

          {p.iconErr && <p class="pd-icon-err">{p.iconErr}</p>}
        </div>
      </div>
    </div>
  );
}

/* ---------- GitHub & Remote ---------- */
const ghRepoName = (name: string) =>
  (name || "").trim().replace(/[^A-Za-z0-9._-]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 100) || "my-project";

function ghWhen(at: number) {
  const d = new Date(at * 1000);
  const today = new Date().toDateString() === d.toDateString();
  return today
    ? d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })
    : d.toLocaleString([], { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });
}

async function ghStart(path: string, action: string, extra?: Record<string, unknown>) {
  ghLine[path] = undefined;
  pd.poke();
  const r = await ghAct(action, Object.assign({ project: path }, extra || {}));
  if (r && r.busy) return;
  if (!r) ghLine[path] = { ok: false, text: "Could not reach the app" };
  else if (!r.ok) ghLine[path] = { ok: false, text: r.text };
  pd.poke();
  if (r && r.ok) git("status");
}

function aheadBehind(st: Git) {
  if (!st.upstream) return "";
  const a = st.ahead_by || 0;
  const b = st.behind_by || 0;
  return a || b ? [a ? a + " ahead" : "", b ? b + " behind" : ""].filter(Boolean).join(" · ") : "Up to date";
}

function RemoteCard({ st, pr }: { st: Git; pr: Project }) {
  const p = pd.use();
  const gh = useStore((s) => s.gh) || {};
  const busy = useStore((s) => s.ghBusy);
  const at = ghProj.use();
  const priv = useRef<HTMLInputElement>(null);
  const remote = useRef<HTMLInputElement>(null);

  useEffect(() => {
    const r = remote.current;
    if (r && document.activeElement !== r) r.value = st.remote || "";
  });

  const path = p.path;
  const info = at.path === path ? at.info : null;
  const ghAvailable = gh.configured !== undefined && gh.configured !== false;
  const said = ghLine[path];
  const last = info && info.last_push;
  const running = !!(last && last.state === "running");
  const ab = aheadBehind(st);

  if (ghName[path] === undefined) ghName[path] = ghRepoName(pr.name || p.name);

  const hasGhRepo = !!(ghAvailable && gh.connected && info && info.repo);
  const hasCommits = (st.commits || []).length > 0;
  const canPublishGh = !!(ghAvailable && gh.connected && !hasGhRepo && hasCommits);
  const showDisclosure = hasGhRepo || canPublishGh;
  const urlExpanded = showDisclosure ? p.remoteOpen : true;

  const headerStatus = hasGhRepo
    ? (ab || "Connected")
    : canPublishGh && gh.login
      ? "@" + gh.login
      : st.remote
        ? (ab || "Custom remote")
        : "Not connected";
  const statusDotCls = hasGhRepo || st.remote ? "pd-dot green" : "pd-dot muted";

  const outText = said ? said.text : running ? last.text : last ? "Last push " + ghWhen(last.at) + " · " + last.text : "";
  const outWarn = said ? true : !running && last ? !last.ok : false;

  return (
    <section class="pd-card">
      <div class="pd-card-head">
        <h3 class="pd-card-h">Remote</h3>
        <span class="pd-meta-stat">
          {(hasGhRepo || st.remote) && <i class={statusDotCls} />}
          {headerStatus}
        </span>
      </div>

      <div class="pd-remote-body">
        <div id="pd-gh">
          {!ghAvailable ? null : !gh.connected ? (
            <div class="pd-lock-note" style="justify-content: space-between;">
              <span>Connect GitHub in Settings to publish with one click</span>
              <button type="button" class="pd-btn sm" disabled={busy} onClick={() => openSetup("tools")}>Settings</button>
            </div>
          ) : hasGhRepo ? (
            <div class="pd-repo-row">
              <div class="pd-repo-l">
                <div class="pd-gh-ico">{IcoGithub}</div>
                <div>
                  <div class="pd-repo-name">{info.repo}</div>
                  {outText && <div class={"pd-repo-sub" + (outWarn ? " warn" : "")}>{outText}</div>}
                </div>
              </div>
              <button type="button" class="pd-btn sm" disabled={busy} onClick={() => api("/api/github/open", { what: "repo", project: path })}>
                <span>Open</span>
                {IcoArrowUpRight}
              </button>
            </div>
          ) : !hasCommits ? (
            <div class="pd-lock-note">
              {IcoLock}
              <span>Commit your files first to publish to GitHub</span>
            </div>
          ) : (
            <div style="display:flex;flex-direction:column;gap:10px;">
              <div class="pd-field-grp">
                <label class="pd-field-lbl" for="pd-gh-name">Repository name on GitHub</label>
                <div class="pd-keyrow">
                  <input
                    type="text"
                    class="pd-input"
                    id="pd-gh-name"
                    autocomplete="off"
                    spellcheck={false}
                    value={ghName[path]}
                    onInput={(e) => { ghName[path] = (e.target as HTMLInputElement).value; }}
                  />
                  <button
                    type="button"
                    class="pd-btn primary"
                    id="pd-gh-put"
                    disabled={running || busy}
                    onClick={() => ghStart(path, "put", { name: (ghName[path] || "").trim(), private: !!priv.current?.checked })}
                  >
                    Put on GitHub
                  </button>
                </div>
              </div>
              <label class="pd-sw-row">
                <span>Private repository — only you can see it</span>
                <input type="checkbox" class="sw" ref={priv} defaultChecked />
              </label>
              {outText && <p class={"sub" + (outWarn ? " warn" : "")}>{outText}</p>}
            </div>
          )}
        </div>

        {(hasGhRepo || !canPublishGh) && (
          <div class="pd-sync-pair">
            <button
              type="button"
              class="pd-btn"
              id="pd-pull"
              disabled={!st.remote}
              onClick={() => { set({ out: "Pulling...", warn: false }); git("pull"); }}
            >
              {IcoPull}
              <span>Pull</span>
            </button>
            <button
              type="button"
              class={"pd-btn" + (hasGhRepo || (st.ahead_by || 0) > 0 ? " soft-accent" : "")}
              id="pd-push"
              title="Uploads commits to the remote copy"
              disabled={!st.remote || (hasGhRepo && (running || busy))}
              onClick={() => {
                if (hasGhRepo) ghStart(path, "push");
                else { set({ out: "Pushing...", warn: false }); git("push"); }
              }}
            >
              {IcoPush}
              <span>{(st.ahead_by || 0) > 0 ? "Push · " + st.ahead_by : "Push"}</span>
            </button>
          </div>
        )}
        {ab && <span id="pd-ab" hidden>{ab}</span>}

        {!showDisclosure && (
          <div class="pd-field-grp">
            <label class="pd-field-lbl" for="pd-remote">Custom remote URL</label>
            <div class="pd-keyrow">
              <input type="text" class="pd-input" id="pd-remote" ref={remote} placeholder="https://github.com/you/project.git" autocomplete="off" spellcheck={false} />
              <button type="button" class="pd-btn" id="pd-remote-save" onClick={() => git("remote", { url: remote.current!.value })}>Save</button>
            </div>
          </div>
        )}
      </div>

      {showDisclosure && (
        <>
          <button
            type="button"
            class="pd-disclosure"
            id="pd-remote-toggle"
            aria-expanded={urlExpanded ? "true" : "false"}
            onClick={() => set({ remoteOpen: !p.remoteOpen })}
          >
            <span>{hasGhRepo ? "Edit remote URL" : "Or paste a custom remote URL"}</span>
            {IcoChevRight}
          </button>
          <div class={"pd-grow" + (urlExpanded ? " open" : "")} inert={!urlExpanded}>
            <div class="pd-in">
              <div class="pd-remote-extra pd-field-grp">
                <label class="pd-field-lbl" for="pd-remote">Custom remote URL</label>
                <div class="pd-keyrow">
                  <input type="text" class="pd-input" id="pd-remote" ref={remote} placeholder="https://github.com/you/project.git" autocomplete="off" spellcheck={false} />
                  <button type="button" class="pd-btn" id="pd-remote-save" onClick={() => git("remote", { url: remote.current!.value })}>Save</button>
                </div>
              </div>
            </div>
          </div>
        </>
      )}
    </section>
  );
}

/* ---------- Branch & Source Control ---------- */
const BLANK: Git = { installed: true, repo: false, changes: [], commits: [], identity: true, remote: "" };

const fit = (el: HTMLTextAreaElement | null) => {
  if (!el) return;
  el.style.height = "auto";
  el.style.height = Math.min(el.scrollHeight + 2, 180) + "px";
};

function BranchControls({ st }: { st: Git }) {
  const p = pd.use();
  const others = (st.branches || []).filter((b) => b !== st.branch);
  const toggle = (what: "switch" | "new") => {
    set({ br: p.br === what ? "" : what });
    if (what === "new" && p.br !== "new") setTimeout(() => document.getElementById("pd-br-name")?.focus(), 0);
  };
  return (
    <div class="pd-card-title-grp" id="pd-branch">
      <button
        type="button"
        class={"pd-branch-btn" + (p.br === "switch" ? " on" : "")}
        id="pd-switch"
        aria-expanded={p.br === "switch" ? "true" : "false"}
        aria-controls="pd-branches"
        disabled={!others.length}
        title={others.length ? "Switch branch" : "Only one branch in this repository"}
        onClick={() => toggle("switch")}
      >
        {IcoBranch}
        <span>{st.branch || "main"}</span>
        {others.length > 0 && (p.br === "switch" ? IcoChevUp : IcoChevDown)}
      </button>
      <button
        type="button"
        class={"pd-btn sm" + (p.br === "new" ? " soft-accent" : "")}
        id="pd-new-branch"
        aria-expanded={p.br === "new" ? "true" : "false"}
        aria-controls="pd-branch-new"
        onClick={() => toggle("new")}
      >
        {IcoPlus}
        <span>New</span>
      </button>
    </div>
  );
}

function SourceControlCard({ st }: { st: Git | null }) {
  const p = pd.use();
  const msg = useRef<HTMLTextAreaElement>(null);
  const uname = useRef<HTMLInputElement>(null);
  const email = useRef<HTMLInputElement>(null);
  const brName = useRef<HTMLInputElement>(null);
  const committing = useRef(false);

  const cur = st || BLANK;
  const n = cur.changes.length;
  const others = (cur.branches || []).filter((b) => b !== cur.branch);
  const dirty = n > 0;

  const commit = async () => {
    if (committing.current) return;
    committing.current = true;
    try {
      const r = await git("commit", { message: msg.current?.value || "" });
      if (r && r.ok && msg.current) {
        msg.current.value = "";
        fit(msg.current);
      }
    } finally {
      committing.current = false;
    }
  };

  const write = async () => {
    const forPath = pd.get().path;
    set({ writing: true, out: "Writing a commit message from your changes...", warn: false });
    try {
      const r = await git("message");
      if (r && r.ok && r.message && msg.current && pd.get().open && pd.get().path === forPath) {
        msg.current.value = r.message;
        fit(msg.current);
        msg.current.focus();
      }
    } finally {
      set({ writing: false });
    }
  };

  const goBranch = async (action: string, extra: Record<string, unknown>) => {
    set({ brBusy: true });
    let r: any = null;
    try {
      r = await git(action, extra);
      if (r && r.ok && brName.current) brName.current.value = "";
    } finally {
      set({ brBusy: false, br: r && r.ok ? "" : pd.get().br });
    }
  };

  const makeBranch = () => goBranch("branch", { name: (brName.current?.value || "").trim() });

  if (st && (!st.installed || !st.repo)) {
    return (
      <section class="pd-card">
        <div class="pd-card-head">
          <h3 class="pd-card-h">Source control</h3>
          <span class="pd-meta-stat">{!st.installed ? "Git missing" : "Not initialized"}</span>
        </div>
        <div class="pd-note-pad">
          <p class="sub" id="pd-git" style="margin:0;">
            {!st.installed
              ? "Git is not installed, so this project has no version history. Install git from git-scm.com and reopen the app."
              : "This folder is not a git repository yet."}
          </p>
          <div id="pd-norepo" hidden={!(st.installed && !st.repo)}>
            <button type="button" class="pd-btn primary" id="pd-init" onClick={() => git("init")}>Start a git repository</button>
          </div>
          {p.out && <pre id="pd-out" class={"pd-out-msg" + (p.warn ? " warn" : "")}>{p.out}</pre>}
        </div>
      </section>
    );
  }

  return (
    <section class="pd-card" id="pd-repo">
      <div class="pd-card-head">
        {st ? <BranchControls st={st} /> : <h3 class="pd-card-h">Source control</h3>}
        <span class="pd-meta-stat" id="pd-git">
          {st ? (
            <>
              <i class={"pd-dot " + (n ? "amber" : "green")} />
              {n ? n + " changed" : "Clean"}
            </>
          ) : "Checking…"}
        </span>
      </div>

      {/* Expandable branch switcher */}
      <div class={"pd-grow" + (p.br === "switch" ? " open" : "")} id="pd-branches" inert={p.br !== "switch"}>
        <div class="pd-in">
          <div class="pd-branch-panel">
            {dirty && (
              <div class="pd-branch-warn" id="pd-br-dirty">
                {IcoLock}
                <span>Commit changes before switching branches</span>
              </div>
            )}
            <div class="pd-branch-list" role="group" aria-label="Branches">
              <div class="pd-branch-item cur">
                <span class="pd-branch-item-l">{IcoCheck}<span>{cur.branch || "main"}</span></span>
                <span class="pd-branch-tag">Current</span>
              </div>
              {others.map((b) => (
                <button
                  type="button"
                  key={b}
                  class="pd-branch-item"
                  title={"Switch to " + b}
                  disabled={dirty || p.brBusy}
                  onClick={() => void goBranch("switch", { branch: b })}
                >
                  <span class="pd-branch-item-l"><span style="width:14px;" /><span>{b}</span></span>
                </button>
              ))}
            </div>
          </div>
        </div>
      </div>

      {/* Expandable branch creator */}
      <div class={"pd-grow" + (p.br === "new" ? " open" : "")} id="pd-branch-new" inert={p.br !== "new"}>
        <div class="pd-in">
          <div class="pd-branch-panel">
            <span class="pd-field-lbl">{"Branch from " + (cur.branch || "main") + (dirty ? " (carries uncommitted changes)" : "")}</span>
            <div class="pd-keyrow">
              <input
                type="text"
                class="pd-input"
                id="pd-br-name"
                ref={brName}
                placeholder="fix-the-menu"
                autocomplete="off"
                spellcheck={false}
                aria-label="New branch name"
                onKeyDown={(e) => {
                  if (e.key === "Enter" && !e.isComposing) makeBranch();
                  else if (e.key === "Escape") { e.stopPropagation(); set({ br: "" }); }
                }}
              />
              <button type="button" class="pd-btn primary" id="pd-br-make" disabled={p.brBusy} onClick={makeBranch}>Make branch</button>
            </div>
          </div>
        </div>
      </div>

      {/* Changed files or Clean indicator */}
      {n > 0 ? (
        <div class="pd-files" id="pd-changes">
          {cur.changes.slice(0, 40).map((line) => {
            const c = parseGitChange(line);
            return (
              <div class="pd-file-row" key={line}>
                <span class={"pd-st-badge " + c.cls}>{c.code}</span>
                <span class="pd-file-path">
                  {c.dir && <span class="pd-file-dir">{c.dir}</span>}
                  <span class="pd-file-name">{c.file}</span>
                </span>
                {c.kind && <span class="pd-file-kind">{c.kind}</span>}
              </div>
            );
          })}
          {n > 40 && <div class="pd-files-more">{"+ " + (n - 40) + " more files"}</div>}
        </div>
      ) : (
        <>
          <div id="pd-changes" />
          {cur.commits.length > 0 && (
            <div class="pd-clean-bar">
              {IcoCheck}
              <span>{"All changes are committed on " + (cur.branch || "main")}</span>
            </div>
          )}
        </>
      )}

      {/* Integrated Commit Composer (shown when dirty or repo has no commits yet) */}
      {(n > 0 || cur.commits.length === 0) && (
        <div class="pd-composer-wrap">
          <div class="pd-composer">
            <textarea
              id="pd-msg"
              ref={msg}
              rows={1}
              placeholder="What changed?"
              autocomplete="off"
              aria-label="What changed"
              onInput={(e) => fit(e.currentTarget)}
              onKeyDown={(e) => { if (e.key === "Enter" && !e.shiftKey && !e.isComposing) { e.preventDefault(); void commit(); } }}
            />
            <div class="pd-composer-bar">
              <button
                type="button"
                class="pd-btn sm quiet"
                id="pd-write"
                disabled={!n || p.writing}
                title={n ? "Write commit message from your changes" : "No uncommitted changes"}
                onClick={() => void write()}
              >
                {IcoPen}
                <span>{p.writing ? "Drafting…" : "Draft message"}</span>
              </button>
              <button type="button" class="pd-btn sm primary" id="pd-commit" onClick={() => void commit()}>Commit</button>
            </div>
          </div>
        </div>
      )}

      {/* Inline Git author callout when identity missing */}
      <div class="pd-author-box" id="pd-ident" hidden={!!cur.identity}>
        <div class="pd-author-top">
          {IcoUser}
          <div class="pd-author-copy">
            <span class="pd-author-title">Git author required</span>
            <span class="pd-author-sub">Saved only inside this project for commits</span>
          </div>
        </div>
        <div class="pd-author-fields">
          <input type="text" class="pd-input" id="pd-uname" ref={uname} placeholder="Your name" autocomplete="off" aria-label="Your name" />
          <input type="text" class="pd-input" id="pd-email" ref={email} placeholder="Email" autocomplete="off" aria-label="Email" />
          <button type="button" class="pd-btn" id="pd-ident-save" onClick={() => git("identity", { name: uname.current!.value, email: email.current!.value })}>Save</button>
        </div>
      </div>

      {p.out && <pre id="pd-out" class={"pd-out-msg" + (p.warn ? " warn" : "")}>{p.out}</pre>}
    </section>
  );
}

/* ---------- Commit History Rail ---------- */
function HistoryCard({ st }: { st: Git }) {
  const n = st.commits.length;
  return (
    <section class="pd-card">
      <div class="pd-card-head">
        <h3 class="pd-card-h">History</h3>
        <span class="pd-meta-stat">{n === 0 ? "0 commits" : n === 1 ? "1 commit" : n + " recent"}</span>
      </div>
      {n > 0 ? (
        <div class="pd-commits" id="pd-log">
          {st.commits.map((c, idx) => (
            <div class="pd-commit" key={c.hash + "-" + idx}>
              <div class="pd-rail"><span class="pd-node" /></div>
              <div class="pd-commit-body">
                <div class="pd-commit-top">
                  <span class="pd-commit-msg">{c.subject}</span>
                  <span class="pd-commit-when">{c.when}</span>
                </div>
                <div class="pd-commit-meta">
                  <span class="pd-hash">{c.hash}</span>
                  {idx === 0 && <span>HEAD</span>}
                </div>
              </div>
            </div>
          ))}
        </div>
      ) : (
        <>
          <div id="pd-log" />
          <div class="pd-empty" id="pd-nolog">
            <div class="pd-empty-ico">{IcoCommit}</div>
            <div>
              <div class="pd-empty-title">No commits yet</div>
              <div class="pd-empty-sub">Make your first commit above to start tracking history</div>
            </div>
          </div>
        </>
      )}
    </section>
  );
}

/* ---------- Panel Root ---------- */
export function ProjectPanel() {
  const p = pd.use();
  const openWith = apps.use();
  const projectsList = useStore((s) => s.projects);
  const bodyRef = useRef<HTMLDivElement>(null);

  const pr: Project = projOf(p.path) || { path: p.path, name: p.name };
  const plain = !isGame(pr);
  const found = pr.kind_set === false && !plain;
  const st = p.git;
  const badge = projectBadgeFor(projectsList, pr.path, pr.name || p.name);
  const no = useRef<HTMLButtonElement>(null);
  const del = useRef<HTMLButtonElement>(null);

  const kind = async (k: string) => {
    const r = await api("/api/project", { action: "kind", path: p.path, kind: k });
    if (!r.ok) { set({ out: r.error || "That did not work", warn: true }); return; }
    await host.loadProjects();
  };

  const ask = (on: boolean) => {
    set({ del: on, delOut: on ? "" : pd.get().delOut });
    setTimeout(() => (on ? no : del).current?.focus(), 0);
  };

  const remove = async (trash: boolean) => {
    const path = p.path;
    const name = pr.name || p.name;
    set({ delBusy: true });
    let r: any;
    try {
      r = await api("/api/project", { action: "delete", path, trash });
    } catch (e) {
      r = { ok: false, error: "The app did not answer" };
    }
    set({ delBusy: false });
    if (!r.ok) {
      set({ delOut: r.error || "That did not work" });
      return;
    }
    set({ del: false });
    closeProject();
    await host.projectDeleted(path);
    host.sayTop((name || "The project") + (trash ? " is in the Trash." : " is no longer in fridae. Its folder is untouched."));
  };

  const copyPath = async () => {
    try {
      await navigator.clipboard.writeText(p.path);
      set({ copiedPath: true });
      setTimeout(() => { if (pd.get().path === p.path) set({ copiedPath: false }); }, 1600);
    } catch {}
  };

  const toggleIconPicker = () => {
    const next = !p.iconOpen;
    set({ iconOpen: next, iconErr: "" });
    if (next && bodyRef.current) bodyRef.current.scrollTop = 0;
  };

  return (
    <div class="plate">
      {/* Sticky Frosted Header */}
      <div class="pd-head">
        <div class="pd-title-row">
          <button
            type="button"
            class="pd-ico-trigger"
            id="pd-icon-btn"
            title="Change project icon"
            aria-label="Change project icon"
            aria-expanded={p.iconOpen ? "true" : "false"}
            onClick={toggleIconPicker}
          >
            <ProjectBadgeMark badge={badge} size="xl" />
            <span class="pd-ico-edit" aria-hidden="true">{IcoPenTiny}</span>
          </button>

          <h2 class="pd-title" id="pd-name">{pr.name || p.name}</h2>

          <div
            class="pd-seg"
            id="pd-kind"
            role="radiogroup"
            aria-label="Project kind"
            title="A Roblox game also gets Roblox Studio tools, guides, and Promos."
          >
            {([["plain", "Project"], ["game", "Roblox game"]] as const).map(([k, label]) => {
              const on = k === (plain ? "plain" : "game");
              return (
                <button
                  type="button"
                  role="radio"
                  data-k={k}
                  class={on ? "on" : ""}
                  aria-checked={on ? "true" : "false"}
                  title={k === "game" && found ? "Detected Roblox project files automatically" : undefined}
                  onClick={() => void kind(k)}
                >
                  {label}
                </button>
              );
            })}
          </div>

          <button type="button" class="pd-close-btn" id="pd-close" aria-label="Close" onClick={closeProject}>
            {IcoClose}
          </button>
        </div>

        <div class="pd-path-row" id="pd-path" title={p.path}>
          {IcoFolder}
          <span class="pd-path-text">{shortPathLabel(p.path)}</span>
          <button
            type="button"
            class={"pd-copy-btn" + (p.copiedPath ? " ok" : "")}
            id="pd-copy-path"
            title={p.copiedPath ? "Copied" : "Copy path"}
            aria-label="Copy path"
            onClick={() => void copyPath()}
          >
            {p.copiedPath ? IcoCheck : IcoCopy}
          </button>
        </div>

        <div class="pd-quick">
          <button type="button" class="pd-btn sm" id="pd-folder" onClick={() => openIn(p.path, "folder")}>
            {IcoFolder}
            <span>{filesName || "Folder"}</span>
          </button>
          {!machineOf(p.path) && openWith.map((a) => (
            <button type="button" class="pd-btn sm" data-app={a.id} onClick={() => openIn(p.path, a.id)}>
              {appIconFor(a.id)}
              <span>{a.name}</span>
            </button>
          ))}
          <button
            type="button"
            class="pd-btn sm"
            id="pd-bible"
            hidden={!pr.bible}
            onClick={() => api("/api/project", { action: "open", path: p.path, what: "bible" })}
          >
            {IcoFileText}
            <span>PROJECT.md</span>
          </button>
        </div>
      </div>

      {/* Scrollable Body */}
      <div class="pd-body" ref={bodyRef}>
        <IconPicker pr={pr} initials={badge.initials} activeBg={badge.bg} />

        <SourceControlCard st={st} />

        {st && st.repo && (
          <>
            <HistoryCard st={st} />
            <RemoteCard st={st} pr={pr} />
          </>
        )}

        <div id="pd-del-start" hidden={p.del}>
          <button type="button" class="pd-danger-bar" id="pd-del" ref={del} onClick={() => ask(true)}>
            <span class="pd-danger-l">{IcoTrash}<span>Delete project…</span></span>
            {IcoChevRight}
          </button>
        </div>

        <section class="pd-danger-open" id="pd-del-ask" hidden={!p.del}>
          <div class="pd-danger-title">{IcoTrash}<span>Delete project</span></div>
          <p class="pd-danger-copy">Remove it from fridae and keep its files, or move its folder to the Trash. Existing chats stay in your history.</p>
          <div class="pd-danger-acts">
            <button type="button" class="pd-btn sm" id="pd-del-list" disabled={p.delBusy} onClick={() => void remove(false)}>Remove from fridae</button>
            <button type="button" class="pd-btn sm danger-fill" id="pd-del-trash" disabled={p.delBusy} onClick={() => void remove(true)}>Move to Trash</button>
            <button type="button" class="pd-btn sm quiet" id="pd-del-no" ref={no} onClick={() => ask(false)}>Cancel</button>
          </div>
        </section>

        <p class="sub" id="pd-del-out" hidden={!p.delOut}>{p.delOut}</p>
      </div>
    </div>
  );
}

export const project = {
  open: openProject,
  close: closeProject,
  done(path: string) { if (pd.get().open && pd.get().path === path) git("status"); },
};
