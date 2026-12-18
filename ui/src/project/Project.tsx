import { Switch } from "../ui/Switch";
/* Project strip in the chat pull bar. The sidebar can also open an icon chooser for another project. */
import type { ComponentType } from "preact";
import { useEffect, useRef, useState, useLayoutEffect } from "preact/hooks";
import { Skyline } from "./Skyline";
import { refreshRepository } from "./Repository";
import { api } from "../api";
import { host } from "../host";
import { cell, store, useStore, type Project } from "../store";
import { closeSetup } from "../windows";
import { baseName, frontProj, isGame, isPage, projOf } from "./kind";
import { apps, filesName, loadApps, openIn } from "./apps";
import { openProjectDoc } from "./projectDoc";
import { bare, machineOf } from "../remote/route";
import { projectBadgeFor } from "../sidebar/ProjectBar";
import { imageFileToIconDataUrl, PresetGlyph, PROJECT_COLORS, PROJECT_ICON_PRESETS, ProjectBadgeMark } from "../ui/projectIcon";
import "./project.css";
import "./panels.css";

let IssuesCached: ComponentType<{ project: string; back: () => void }> | null = null;
let ScriptsCached: ComponentType<{ project: string; chatId?: string }> | null = null;
function LazyIssues(props: { project: string; back: () => void }) {
  const [Comp, setComp] = useState(() => IssuesCached);
  useEffect(() => {
    if (IssuesCached) return;
    let alive = true;
    void import("./Issues").then((m) => { IssuesCached = m.Issues; if (alive) setComp(() => m.Issues); });
    return () => { alive = false; };
  }, []);
  return Comp ? <Comp {...props} /> : null;
}
function LazyProjectScripts(props: { project: string; chatId?: string }) {
  const [Comp, setComp] = useState(() => ScriptsCached);
  useEffect(() => {
    if (ScriptsCached) return;
    let alive = true;
    void import("./ProjectScripts").then((m) => { ScriptsCached = m.ProjectScripts; if (alive) setComp(() => m.ProjectScripts); });
    return () => { alive = false; };
  }, []);
  return Comp ? <Comp {...props} /> : null;
}

const pd = cell({
  open: false,
  path: "",
  name: "Project",
  out: "",
  del: false,
  delOut: "",
  delBusy: false,
  iconOpen: false,
  iconBusy: false,
  iconErr: "",
  copiedPath: false,
});

const set = (patch: Partial<ReturnType<typeof pd.get>>) => pd.set({ ...pd.get(), ...patch });
export const stripOpen = cell<false | "project" | "chat" | "jobs">(false);
const bodyCls = () => document.body.classList;

export function openProject(opts?: { path?: string; pickIcon?: boolean }) {
  const targetPath = opts?.path;
  const pr = targetPath ? projOf(targetPath) || { path: targetPath, name: baseName(targetPath) } : frontProj();
  if (!targetPath && isPage(store.get().nav.view)) return;
  if (!pr) {
    stripOpen.set("chat");
    return;
  }
  closeSetup();

  set({
    open: true,
    path: pr.path,
    name: pr.name,
    out: "",
    del: false,
    delOut: "",
    delBusy: false,
    iconOpen: !!opts?.pickIcon,
    iconBusy: false,
    iconErr: "",
    copiedPath: false,
  });
  loadApps();
  if (!opts?.pickIcon) {
    stripOpen.set("project");
    return;
  }
  stripOpen.set(false);
  bodyCls().add("pd-open");
  requestAnimationFrame(() => {
    if (bodyCls().contains("pd-open")) host.panelOpened(document.getElementById("pd-close"));
  });

  host.loadProjects();
}

export function closeProject() {
  stripOpen.set(false);
  set({ open: false, iconOpen: false });
  if (!bodyCls().contains("pd-open")) return;
  bodyCls().remove("pd-open");

  host.panelClosed();
}

const IcoClose = <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><path d="M18 6 6 18M6 6l12 12" /></svg>;
const IcoFolder = <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z" /></svg>;
const IcoCopy = <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect width="14" height="14" x="8" y="8" rx="2" /><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2" /></svg>;
const IcoCheck = <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12" /></svg>;
const IcoTerminal = <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><polyline points="4 17 10 11 4 5" /><line x1="12" x2="20" y1="19" y2="19" /></svg>;
const IcoCode = <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><polyline points="16 18 22 12 16 6" /><polyline points="8 6 2 12 8 18" /></svg>;
const IcoFileText = <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z" /><path d="M14 2v4a2 2 0 0 0 2 2h4" /></svg>;
const IcoPenTiny = <svg width="9" height="9" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4Z" /></svg>;
const IcoTrash = <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3 6h18" /><path d="M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6" /><path d="M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2" /></svg>;
const IcoUpload = <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" /><polyline points="17 8 12 3 7 8" /><line x1="12" x2="12" y1="3" y2="15" /></svg>;
function appIconFor(id: string) {
  if (id === "terminal") return IcoTerminal;
  return IcoCode;
}

function shortPathLabel(raw: string): string {
  const b = bare(raw);
  return b.replace(/^\/(?:Users|home)\/[^/]+(?=\/|$)/, "~");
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

/* ---------- Panel Root ---------- */
function ProjectTitle({ path, name }: { path: string; name: string }) {
  const [editing, edit] = useState(false);
  const [saving, save] = useState(false);
  const [error, warn] = useState("");
  const input = useRef<HTMLInputElement>(null);
  useLayoutEffect(() => { if (editing) { input.current?.focus(); input.current?.select(); } }, [editing]);
  if (!editing) return (
    <button class="project-rename" title="Rename project" onClick={() => { warn(""); edit(true); }}>
      <span>{name}</span>{IcoPenTiny}
    </button>
  );
  return <form class="project-name-edit" onKeyDown={e => {
    if (e.key === "Escape") { e.stopPropagation(); e.preventDefault(); edit(false); }
  }} onSubmit={async e => {
    e.preventDefault();
    const next = input.current?.value.trim();
    if (!next || saving) return;
    if (next === name) { edit(false); return; }
    save(true);
    try {
      const r = await api("/api/project", { action: "rename", path, name: next });
      if (!r?.ok) { warn(r?.error || "Could not rename the project."); return; }
      await host.projectRenamed(path, next);
      edit(false);
    } catch { warn("Could not rename the project."); }
    finally { save(false); }
  }}>
    <input class="pd-input" aria-label="Project name" ref={input} defaultValue={name} required />
    <button type="submit" class="pd-btn sm" disabled={saving} aria-label="Save project name">{IcoCheck}</button>
    <button type="button" class="pd-btn sm" disabled={saving} aria-label="Cancel rename" onClick={() => edit(false)}>{IcoClose}</button>
    {error && <small role="alert">{error}</small>}
  </form>;
}

export function ProjectStrip() {
  const p = pd.use();
  const [savingShorts, setSavingShorts] = useState(false);
  const [showIssues, setShowIssues] = useState(false);
  const openWith = apps.use();
  const projectsList = useStore((s) => s.projects);
  const navChat = useStore((s) => s.nav.chat);
  const chats = useStore((s) => s.chats);
  const bodyRef = useRef<HTMLDivElement>(null);

  const pr: Project = projOf(p.path) || { path: p.path, name: p.name };
  const chatRow = navChat ? chats.find((c) => c.id === navChat) : null;
  const scriptChatId = chatRow && pr.path && (chatRow.project === pr.path || bare(chatRow.project) === bare(pr.path)) ? chatRow.id : undefined;
  const plain = !isGame(pr);
  const found = pr.kind_set === false && !plain;

  const badge = projectBadgeFor(projectsList, pr.path, pr.name || p.name);
  const no = useRef<HTMLButtonElement>(null);
  const del = useRef<HTMLButtonElement>(null);

  const kind = async (k: string) => {
    const r = await api("/api/project", { action: "kind", path: p.path, kind: k });
    if (!r.ok) {
      set({ out: r.error || "That did not work" });
      return;
    }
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
      setTimeout(() => {
        if (pd.get().path === p.path) set({ copiedPath: false });
      }, 1600);
    } catch {}
  };

  if (showIssues) return <LazyIssues key={p.path} project={p.path} back={() => setShowIssues(false)} />;
  const toggleIconPicker = () => {
    const next = !p.iconOpen;
    set({ iconOpen: next, iconErr: "" });
    if (next && bodyRef.current) bodyRef.current.scrollTop = 0;
  };

  return (
    <div class="sky-panel project-strip" ref={bodyRef} role="region" aria-label="Project details">
      <Skyline>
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
          <span class="pd-ico-edit" aria-hidden="true">
            {IcoPenTiny}
          </span>
        </button>

        <div class="sky-title">
          <div class="pd-title" id="pd-name">
            <ProjectTitle key={p.path} path={p.path} name={pr.name || p.name} />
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
        </div>
      </Skyline>
      <div class="pd-quick">
        <button type="button" class="pd-btn sm" id="pd-folder" onClick={() => openIn(p.path, "folder")}>
          {IcoFolder}
          <span>{filesName || "Folder"}</span>
        </button>
        {!machineOf(p.path) &&
          openWith.map((a) => (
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
          onClick={() => openProjectDoc(p.path, pr.name || p.name)}
        >
          {IcoFileText}
          <span>PROJECT.md</span>
        </button>
        <button class="pd-btn sm" onClick={toggleIconPicker} aria-expanded={p.iconOpen}>
          {IcoPenTiny} Change icon
        </button>
      </div>
      <IconPicker pr={pr} initials={badge.initials} activeBg={badge.bg} />
      <div class="ps-settings">
          <div class="ps-line">
            <span>Project type</span>
            <div
              class="pd-seg"
              id="pd-kind"
              role="radiogroup"
              aria-label="Project kind"
              title="A Roblox game also gets Roblox Studio tools and guides."
            >
              {(
                [
                  ["plain", "Project"],
                  ["game", "Roblox game"],
                ] as const
              ).map(([k, label]) => {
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
          </div>
          <div class="ps-line">
            <label for="pd-shorts">Shorts panel</label><span class="grow" />
            <Switch id="pd-shorts" on={!!pr.shorts} disabled={savingShorts} onChange={async on => {
              setSavingShorts(true);
              try {
                const r = await api("/api/project", { action: "shorts", path: p.path, on });
                if (!r.ok) set({ out: r.error || "Could not update Shorts." });
                else await host.loadProjects();
              } catch { set({ out: "Could not update Shorts." }); }
              finally { setSavingShorts(false); }
            }} />
          </div>
      </div>
      <div class="ps-settings"><div class="ps-line"><span class="ps-label">Issue tracking</span><span class="grow" /><button class="pd-btn sm" id="project-issues" onClick={() => setShowIssues(true)}>Issues ›</button></div></div>
      <LazyProjectScripts project={p.path} chatId={scriptChatId} />
      <div class="ps-settings">
          <div class="ps-line">
            <div id="pd-del-start" hidden={p.del}>
              <button type="button" class="pd-danger-bar" id="pd-del" ref={del} onClick={() => ask(true)}>
                <span class="pd-danger-l">
                  {IcoTrash}
                  <span>Remove project</span>
                </span>
              </button>
            </div>
          </div>
          <section class="pd-danger-open" id="pd-del-ask" hidden={!p.del}>
            <div class="pd-danger-title">
              {IcoTrash}
              <span>Remove project</span>
            </div>
            <p class="pd-danger-copy">Remove it from fridae and keep its files, or move its folder to the Trash. Existing chats stay in your history.</p>
            <div class="pd-danger-acts">
              <button type="button" class="pd-btn sm" id="pd-del-list" disabled={p.delBusy} onClick={() => void remove(false)}>
                Remove from fridae
              </button>
              <button type="button" class="pd-btn sm danger-fill" id="pd-del-trash" disabled={p.delBusy} onClick={() => void remove(true)}>
                Move to Trash
              </button>
              <button type="button" class="pd-btn sm quiet" id="pd-del-no" ref={no} onClick={() => ask(false)}>
                Cancel
              </button>
            </div>
          </section>

          <p class="sub" id="pd-del-out" hidden={!p.delOut}>
            {p.delOut}
          </p>
          {p.out && <p role="alert">{p.out}</p>}
      </div>
    </div>
  );
}

export function ProjectPanel() {
  const p = pd.use(),
    projects = useStore((s) => s.projects);
  const inline = stripOpen.use(),
    active = p.open && !inline;
  useEffect(() => {
    if (active && !p.iconOpen) closeProject();
  }, [active, p.iconOpen]);
  if (!active || !p.iconOpen) return null;
  const badge = projectBadgeFor(projects, p.path, p.name);
  return (
    <div class="plate">
      <button class="pd-close-btn" id="pd-close" aria-label="Close" onClick={closeProject}>
        {IcoClose}
      </button>
      <IconPicker pr={projOf(p.path) || { path: p.path, name: p.name }} initials={badge.initials} activeBg={badge.bg} />
    </div>
  );
}
export const project = { open: openProject, close: closeProject, done: refreshRepository };
