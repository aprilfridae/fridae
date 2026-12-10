import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { useStore } from "../store";
import { host } from "../host";
import { still } from "../chat/PullBar";
import { projectBadge, type ProjectBadge } from "./badge";
import { ProjectBadgeMark } from "../ui/projectIcon";
import { BOXES, boxOfProject, nameKey } from "./model";
import {
  ALL_PROJECTS,
  actionProjectPath,
  closeSidebarTray,
  openSidebarTray,
  projectScope,
  projectSwitcherOpen,
  setProjectScope,
  sidebarSearch,
  sidebarTray,
  type SidebarTray,
} from "./scope";
import { askDelete } from "./DeleteProject";
import { apps, loadApps, openIn } from "../project/apps";
import { openProject } from "../project/Project";
import { needsCount, needsStrong } from "../review/model";
import { isHome, machineOf, nameOf, troubleOf } from "../remote/route";
import { choose } from "../remote/remote";

export type ProjectGroup = {
  key: string; name: string; primary: any; paths: string[]; badge: ProjectBadge; where: string;
};

export function projectBadgeFor(projects: any[], projPath?: string | null, fallbackName?: string | null): ProjectBadge {
  const norm = (p: string) => p.replace(/[\\/]+$/, "");
  const list = projects || [];
  const hit = projPath ? list.find((x: any) => x.path === projPath || norm(x.path) === norm(projPath)) : null;
  const rawName = (hit?.name || fallbackName || "").trim();
  const key = hit ? nameKey(hit) : rawName.toLowerCase();
  const siblings = key ? list.filter((x: any) => nameKey(x) === key) : hit ? [hit] : [];
  const ordered = hit ? [hit, ...siblings.filter((x: any) => x !== hit)] : siblings;
  const icon = ordered.map((x: any) => (x?.icon || "").trim()).find(Boolean) || "";
  const color = ordered.map((x: any) => (x?.icon_color || "").trim()).find(Boolean) || "";
  return projectBadge(rawName || projPath || "", icon || undefined, color || undefined);
}

export function groupProjects(projects: any[], machines: any[]): ProjectGroup[] {
  const byName = new Map<string, any[]>();
  for (const x of projects || []) {
    const k = nameKey(x), list = byName.get(k);
    if (list) list.push(x); else byName.set(k, [x]);
  }
  const out: ProjectGroup[] = [];
  for (const [key, g] of byName) {
    const here = g.filter((x) => !x.machine);
    const sorted = here.concat(g.filter((x) => !!x.machine));
    const primary = sorted[0], mId = here.length ? "" : primary.machine;
    const m = mId ? (machines || []).find((x: any) => x.id === mId) : null;
    const where = m ? m.name + (troubleOf(mId) ? " · offline" : "") : "";
    const name = primary.name || primary.path;
    const icon = sorted.map((x) => (x.icon || "").trim()).find(Boolean) || "";
    const iconColor = sorted.map((x) => (x.icon_color || "").trim()).find(Boolean) || "";
    out.push({ key, name, primary, paths: sorted.map((y) => y.path), badge: projectBadge(name, icon || undefined, iconColor || undefined), where });
  }
  return out;
}

export function resolveActiveScope(scope: string, groups: ProjectGroup[], navProj: string | null): string {
  if (scope === ALL_PROJECTS) return ALL_PROJECTS;
  if (scope && groups.some((g) => g.key === scope)) return scope;
  if (navProj && !isHome(navProj)) {
    const hit = groups.find((g) => g.paths.includes(navProj));
    if (hit) return hit.key;
  }
  return groups[0]?.key || ALL_PROJECTS;
}

const SearchIcon = <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true"><circle cx="7" cy="7" r="4.6" /><path d="M10.5 10.5 14 14" /></svg>;
const FOLDER_PATH = "M1.8 4.2A1.4 1.4 0 0 1 3.2 2.8h3l1.3 1.4h5.3a1.4 1.4 0 0 1 1.4 1.4v6.2a1.4 1.4 0 0 1-1.4 1.4H3.2a1.4 1.4 0 0 1-1.4-1.4z";
const FolderIcon = <svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d={FOLDER_PATH} /></svg>;
const ComposeIcon = <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M7.5 2.5H3.8A1.5 1.5 0 0 0 2.3 4v8.2a1.5 1.5 0 0 0 1.5 1.5H12a1.5 1.5 0 0 0 1.5-1.5V8.5" /><path d="M11.6 2.1a1.2 1.2 0 0 1 1.7 1.7L7.8 9.3 5.7 9.8l.5-2.1z" /></svg>;
const PlusIcon = <svg width="12" height="12" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" aria-hidden="true"><path d="M7 2.5v9M2.5 7h9" /></svg>;
const CheckIcon = <svg width="13" height="13" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2.8 7.4 5.7 10.3 11.4 4.2" /></svg>;
const MoreIcon = <svg width="13" height="13" viewBox="0 0 12 12" fill="currentColor" aria-hidden="true"><circle cx="2" cy="6" r="1.1" /><circle cx="6" cy="6" r="1.1" /><circle cx="10" cy="6" r="1.1" /></svg>;
const BackIcon = <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M10 3.5 5.5 8 10 12.5" /></svg>;
const EditIcon = <svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M11.4 2.4a1.4 1.4 0 0 1 2 2L5.6 12.2 2.5 13l.8-3.1z" /></svg>;
const IconGlyph = <svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="2.5" y="2.5" width="11" height="11" rx="2.5" /><circle cx="6.2" cy="6.2" r="1" /><path d="m13.5 10.2-2.6-2.6L4.5 13.5" /></svg>;
const ExtIcon = <svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M6.5 3.5H3.8A1.3 1.3 0 0 0 2.5 4.8v7.4a1.3 1.3 0 0 0 1.3 1.3h7.4a1.3 1.3 0 0 0 1.3-1.3V9.5" /><path d="M9.5 2.5h4v4M13.3 2.7 7.5 8.5" /></svg>;
const TrashIcon = <svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2.8 4.5h10.4M6 4.5V3a1 1 0 0 1 1-1h2a1 1 0 0 1 1 1v1.5M4.5 4.5l.6 8.2a1.2 1.2 0 0 0 1.2 1.1h3.4a1.2 1.2 0 0 0 1.2-1.1l.6-8.2" /></svg>;

const RATE_OPEN = 20, RATE_CLOSE = 24, RATE_OP = 26;

async function moveProjectBox(path: string, box: string, label: string) {
  let r: any;
  try { r = await api("/api/project", { action: "box", path, box }); } catch { r = null; }
  if (!r?.ok) { host.say(r?.error || "Could not move the project to " + label + "."); return; }
  await host.loadProjects();
}

export function ProjectBar() {
  const projects = useStore((s) => s.projects);
  const machines = useStore((s) => s.machines);
  const chats = useStore((s) => s.chats);
  const nav = useStore((s) => s.nav);
  const review = useStore((s) => s.review);
  const reviewDone = useStore((s) => s.reviewDone);
  const openWith = apps.use();

  const query = sidebarSearch.use();
  const scope = projectScope.use();
  const tray = sidebarTray.use();
  const actionPath = actionProjectPath.use();
  const popOpenCompat = projectSwitcherOpen.use();

  const [projFilter, setProjFilter] = useState("");
  const [renderedTray, setRenderedTray] = useState<SidebarTray>("closed");
  const [renaming, setRenaming] = useState(false);
  const [renameVal, setRenameVal] = useState("");
  const [ncKey, setNcKey] = useState("");
  const [ncMachine, setNcMachine] = useState("");

  const hostRef = useRef<HTMLDivElement>(null);
  const trayWrapRef = useRef<HTMLDivElement>(null);
  const trayInnerRef = useRef<HTMLDivElement>(null);
  const searchInpRef = useRef<HTMLInputElement>(null);
  const renameInpRef = useRef<HTMLInputElement>(null);
  const animRef = useRef({ h: 0, op: 0, raf: 0, targetH: 0, targetOp: 0 });
  const trayRef = useRef<SidebarTray>(tray);
  trayRef.current = tray;

  // Keep external projectSwitcherOpen.set(false) calls synchronized with sidebarTray
  useEffect(() => {
    if (!popOpenCompat && trayRef.current !== "closed") {
      sidebarTray.set("closed");
      actionProjectPath.set("");
    }
  }, [popOpenCompat]);

  const groups = useMemo(() => groupProjects(projects, machines), [projects, machines]);
  const activeScope = useMemo(() => resolveActiveScope(scope, groups, nav.proj), [scope, groups, nav.proj]);
  const activeGroup = activeScope === ALL_PROJECTS ? null : groups.find((g) => g.key === activeScope) || null;
  const isAll = activeScope === ALL_PROJECTS;

  const onlineMachines = useMemo(() => (machines || []).filter((x: any) => !troubleOf(x.id)), [machines]);

  const filteredGroups = useMemo(() => {
    const q = projFilter.trim().toLowerCase();
    return q ? groups.filter((g) => g.name.toLowerCase().includes(q) || g.primary.path.toLowerCase().includes(q)) : groups;
  }, [groups, projFilter]);

  const actionProj = useMemo(
    () => (actionPath ? projects.find((x: any) => x.path === actionPath) || null : null),
    [projects, actionPath],
  );
  const actionGroup = useMemo(
    () => (actionPath ? groups.find((g) => g.paths.includes(actionPath)) || null : null),
    [groups, actionPath],
  );

  // If action project disappeared (e.g. deleted), return smoothly to projects list
  useEffect(() => {
    if (tray === "actions" && !actionProj) openSidebarTray("projects");
  }, [tray, actionProj]);

  // Load local open-in apps when entering actions
  useEffect(() => {
    if (tray === "actions") loadApps();
    if (tray !== "actions") setRenaming(false);
  }, [tray, actionPath]);

  // Focus inline rename input when activated
  useEffect(() => {
    if (renaming && renameInpRef.current) {
      renameInpRef.current.focus();
      renameInpRef.current.select();
    }
  }, [renaming]);

  // Reset project filter when closing
  useEffect(() => {
    if (tray === "closed") setProjFilter("");
  }, [tray]);

  // Sync renderedTray immediately on open/switch; closing waits for spring settle
  if (tray !== "closed" && renderedTray !== tray) {
    setRenderedTray(tray);
  }

  // Smooth monotonic ease-out (zero overshoot by construction)
  const animateTo = (targetH: number, targetOp: number) => {
    const st = animRef.current;
    const wrap = trayWrapRef.current;
    st.targetH = targetH;
    st.targetOp = targetOp;
    if (!wrap) return;
    if (still()) {
      cancelAnimationFrame(st.raf);
      st.raf = 0;
      st.h = targetH; st.op = targetOp;
      wrap.style.height = targetH > 0 ? targetH + "px" : "0px";
      wrap.style.opacity = String(targetOp);
      if (targetH === 0 && trayRef.current === "closed") setRenderedTray("closed");
      return;
    }
    if (st.raf) return;
    let last = performance.now();
    const step = (now: number) => {
      st.raf = 0;
      const el = trayWrapRef.current;
      if (!el) return;
      const dt = Math.min(0.05, Math.max(0.001, (now - last) / 1000));
      last = now;
      const rateH = st.targetH === 0 ? RATE_CLOSE : RATE_OPEN;
      st.h += (st.targetH - st.h) * (1 - Math.exp(-rateH * dt));
      st.op += (st.targetOp - st.op) * (1 - Math.exp(-RATE_OP * dt));
      const done = Math.abs(st.targetH - st.h) < 0.45 && Math.abs(st.targetOp - st.op) < 0.015;
      if (done) {
        st.h = st.targetH; st.op = st.targetOp;
        el.style.height = st.targetH > 0 ? st.targetH + "px" : "0px";
        el.style.opacity = String(st.targetOp);
        if (st.targetH === 0 && trayRef.current === "closed") setRenderedTray("closed");
        return;
      }
      el.style.height = Math.max(0, st.h).toFixed(2) + "px";
      el.style.opacity = Math.max(0, Math.min(1, st.op)).toFixed(3);
      st.raf = requestAnimationFrame(step);
    };
    st.raf = requestAnimationFrame(step);
  };

  const measureAndSpring = () => {
    const inner = trayInnerRef.current;
    const hostEl = hostRef.current;
    if (trayRef.current === "closed") {
      animateTo(0, 0);
      return;
    }
    if (!inner) return;
    const bodyWrap = hostEl?.closest(".side-body-wrap") as HTMLElement | null;
    const maxH = bodyWrap ? Math.max(160, bodyWrap.clientHeight - 58) : 440;
    const h = Math.min(maxH, Math.ceil(inner.scrollHeight));
    animateTo(h, 1);
  };

  const measureRef = useRef(measureAndSpring);
  measureRef.current = measureAndSpring;

  useLayoutEffect(() => {
    measureRef.current();
  }, [tray, renderedTray, filteredGroups.length, actionPath, renaming, openWith.length, onlineMachines.length, ncKey, ncMachine]);

  useEffect(() => {
    const inner = trayInnerRef.current;
    if (!inner || renderedTray === "closed") return;
    const ro = new ResizeObserver(() => measureRef.current());
    ro.observe(inner);
    const onResize = () => measureRef.current();
    window.addEventListener("resize", onResize, { passive: true });
    return () => { ro.disconnect(); window.removeEventListener("resize", onResize); };
  }, [renderedTray]);

  useEffect(() => () => { cancelAnimationFrame(animRef.current.raf); }, []);

  // Outside click & Escape handling
  useEffect(() => {
    if (tray === "closed") return;
    const onDown = (ev: MouseEvent) => {
      const t = ev.target as Element | null;
      if (t && !t.closest("#sb-morph, .dlg-wrap, [role=dialog], #proj-menu")) {
        closeSidebarTray();
      }
    };
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key !== "Escape") return;
      if (document.querySelector(".dlg-wrap:not([hidden]), #proj-menu.on")) return;
      if (renaming) {
        ev.preventDefault(); ev.stopPropagation();
        setRenaming(false);
        return;
      }
      ev.preventDefault(); ev.stopPropagation();
      if (trayRef.current === "actions") {
        openSidebarTray("projects");
      } else {
        const wasNew = trayRef.current === "newchat";
        closeSidebarTray();
        document.getElementById(wasNew ? "t3-new-chat" : "t3-proj-btn")?.focus();
      }
    };
    document.addEventListener("mousedown", onDown);
    window.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("mousedown", onDown);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [tray, renaming]);

  const open = tray !== "closed";
  const projOn = tray === "projects" || tray === "actions";
  const newOn = tray === "newchat";
  const searchIsProj = tray === "projects" || tray === "actions";
  const currentQuery = searchIsProj ? projFilter : query;

  const pickProject = (g: ProjectGroup) => {
    setProjectScope(g.key);
    closeSidebarTray();
    if (nav.proj && g.paths.includes(nav.proj)) {
      if (nav.view !== "chat") host.setView("chat");
      return;
    }
    const hasOpen = (path: string) => chats.some((c) => !c.helper && (c.started || c.busy) && c.project === path);
    host.showProject(hasOpen(g.primary.path) ? g.primary.path : g.paths.find(hasOpen) || g.primary.path, "chat");
  };

  const quickNewChat = () => {
    if (!projects.length) { host.showNewProject(); return; }
    if (activeGroup) {
      host.newChat(nav.proj && activeGroup.paths.includes(nav.proj) ? nav.proj : activeGroup.primary.path);
      return;
    }
    if (nav.proj && !isHome(nav.proj) && projects.some((p: any) => p.path === nav.proj)) { host.newChat(nav.proj); return; }
    host.newChat(groups[0]?.primary.path || projects[0].path);
  };

  const toggleProjects = () => {
    if (projOn) {
      closeSidebarTray();
    } else {
      openSidebarTray("projects");
      setTimeout(() => searchInpRef.current?.focus(), 0);
    }
  };

  const toggleNewChat = (ev: MouseEvent) => {
    if (!projects.length) { closeSidebarTray(); host.showNewProject(); return; }
    if (ev.shiftKey) { closeSidebarTray(); quickNewChat(); return; }
    if (newOn) { closeSidebarTray(); return; }
    const defGroup = activeGroup || groups[0];
    if (defGroup) {
      setNcKey(defGroup.key);
      const curPath = nav.proj && defGroup.paths.includes(nav.proj) ? nav.proj : defGroup.primary.path;
      const m = machineOf(curPath);
      setNcMachine(m && !troubleOf(m) ? m : "");
    }
    openSidebarTray("newchat");
  };

  const commitInlineRename = async () => {
    if (!actionProj) { setRenaming(false); return; }
    const clean = renameVal.replace(/\s+/g, " ").trim();
    const path = actionProj.path;
    const prev = actionProj.name;
    setRenaming(false);
    if (!clean || clean === prev) return;
    let r: any;
    try { r = await api("/api/project", { action: "rename", path, name: clean }); } catch { r = null; }
    if (!r?.ok) host.say(r?.error || "Could not rename the project.");
    else await host.projectRenamed(path, clean);
  };

  const startChatOn = (targetM: string, path: string, group?: ProjectGroup | null) => {
    closeSidebarTray();
    const match = group?.paths.find((p) => machineOf(p) === targetM);
    if (match) { host.newChat(match); return; }
    if (machineOf(path) === targetM) { host.newChat(path); return; }
    (choose as (m: string, opts?: { sourcePath?: string }) => void)(targetM, { sourcePath: path });
  };

  const startChatFromTray = () => {
    const g = groups.find((x) => x.key === ncKey) || activeGroup || groups[0];
    if (!g) { closeSidebarTray(); host.showNewProject(); return; }
    const hasMulti = onlineMachines.length > 0 || !!machineOf(g.primary.path);
    if (hasMulti) startChatOn(ncMachine, g.primary.path, g);
    else { closeSidebarTray(); host.newChat(g.primary.path); }
  };

  const newLabel = activeGroup ? `New chat in ${activeGroup.name} (Shift+click for instant)` : !projects.length ? "Create a project" : "New chat";

  // Render active tray body (kept mounted while closing until spring finishes)
  let trayBody: any = null;
  if (renderedTray === "projects") {
    trayBody = (
      <div class="sb-view" key="projects" role="dialog" aria-label="Projects">
        <div class="pm-top-row">
          <button
            type="button" id="t3-all-projs" class={"pm-all-btn" + (isAll ? " on" : "")}
            role="option" aria-selected={isAll ? "true" : "false"}
            title="All projects"
            onClick={() => { setProjectScope(ALL_PROJECTS); closeSidebarTray(); }}
          >
            {FolderIcon}
            <span>All</span>
            {isAll && <span class="pm-chk">{CheckIcon}</span>}
          </button>
          <button
            type="button" id="t3-add-proj" class="pm-add-pill"
            onClick={() => { closeSidebarTray(); host.showNewProject(); }}
          >
            {PlusIcon}<span>New</span>
          </button>
        </div>
        <div class="pm-list" role="listbox" aria-label="Project list">
          {filteredGroups.map((g) => {
            const on = !isAll && activeScope === g.key;
            const waitCount = g.paths.reduce((acc, path) => acc + needsCount(review[path], reviewDone), 0);
            const strong = g.paths.some((path) => needsStrong(review[path], reviewDone));
            return (
              <div
                key={g.key} class={"pm-row-wrap" + (on ? " on" : "")} data-k={"p:" + g.primary.path}
                onContextMenu={(ev) => { ev.preventDefault(); openSidebarTray("actions", g.primary.path); }}
              >
                <button
                  type="button" class="pm-row"
                  role="option" aria-selected={on ? "true" : "false"}
                  title={g.paths.length > 1 ? `${g.name} · ${[...new Set(g.paths.map((p) => nameOf(machineOf(p))))].join(", ")}` : g.where ? `${g.primary.path} (${g.where})` : g.primary.path}
                  onClick={() => pickProject(g)}
                >
                  <ProjectBadgeMark badge={g.badge} size="sm" />
                  <span class="pm-name">{g.name}</span>
                  {g.where && <span class="pm-where">{g.where}</span>}
                  {waitCount > 0 && <span class={"need sm" + (strong ? " strong" : "")}>{waitCount}</span>}
                  {on && <span class="pm-chk">{CheckIcon}</span>}
                </button>
                <button
                  type="button" class="pm-more" title={`Options for ${g.name}`} aria-label={`Options for ${g.name}`}
                  onClick={(ev) => { ev.stopPropagation(); openSidebarTray("actions", g.primary.path); }}
                >
                  {MoreIcon}
                </button>
              </div>
            );
          })}
          {!filteredGroups.length && projFilter.trim() && <div class="t3-pop-empty">No matching projects</div>}
        </div>
        <div class="pm-hint">
          <span>Right-click or ··· for actions</span>
          <span class="sb-kbd">Esc</span>
        </div>
      </div>
    );
  } else if (renderedTray === "actions" && actionProj) {
    const path = actionProj.path;
    const local = path !== "" && !machineOf(path);
    const hereBox = boxOfProject(actionProj);
    const badge = actionGroup ? actionGroup.badge : projectBadge(actionProj.name, actionProj.icon, actionProj.icon_color);
    const where = actionGroup?.where || (machineOf(path) ? nameOf(machineOf(path)) : "");
    const multiMachine = onlineMachines.length > 0 || !local;
    const localLabel = nameOf("");

    trayBody = (
      <div class="sb-view" key={"actions:" + path} role="dialog" aria-label={`Actions for ${actionProj.name}`}>
        <div class="pa-head">
          <button type="button" class="pa-back" title="Back to projects" aria-label="Back to projects" onClick={() => openSidebarTray("projects")}>
            {BackIcon}
          </button>
          <div class="pa-title">
            <ProjectBadgeMark badge={badge} size="sm" />
            {renaming ? (
              <input
                ref={renameInpRef}
                type="text"
                class="pa-rename-inp"
                maxLength={80}
                value={renameVal}
                aria-label="Project name"
                onInput={(e) => setRenameVal((e.target as HTMLInputElement).value)}
                onKeyDown={(e) => {
                  e.stopPropagation();
                  if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); void commitInlineRename(); }
                  else if (e.key === "Escape") { e.preventDefault(); setRenaming(false); }
                }}
                onBlur={() => void commitInlineRename()}
              />
            ) : (
              <span>{actionProj.name}</span>
            )}
          </div>
          {!renaming && where && <span class="pa-host">{where}</span>}
        </div>

        <div class="pa-sec">
          {multiMachine ? (
            <>
              <div class="pa-label"><span>New chat on</span></div>
              <div class="pa-chip-row">
                <button type="button" class="pa-chip" onClick={() => startChatOn("", path, actionGroup)}>
                  <span class="pa-dot" aria-hidden="true" /><span>{localLabel}</span>
                </button>
                {onlineMachines.map((m: any) => (
                  <button key={m.id} type="button" class="pa-chip" onClick={() => startChatOn(m.id, path, actionGroup)}>
                    <span class="pa-dot" aria-hidden="true" /><span>{m.name}</span>
                  </button>
                ))}
              </div>
            </>
          ) : (
            <button type="button" class="pa-act" onClick={() => { closeSidebarTray(); host.newChat(path); }}>
              {ComposeIcon}<span>New chat</span>
            </button>
          )}
        </div>

        <div class="pa-sec">
          <button type="button" class="pa-act" onClick={() => { setRenameVal(actionProj.name || ""); setRenaming(true); }}>
            {EditIcon}<span>Rename</span>
          </button>
          <button type="button" class="pa-act" onClick={() => { closeSidebarTray(); openProject({ path, pickIcon: true }); }}>
            {IconGlyph}<span>Change icon…</span>
          </button>
          {local && (
            <button type="button" class="pa-act" onClick={() => { closeSidebarTray(); void api("/api/project", { action: "open", path, what: "folder" }); }}>
              {ExtIcon}<span>Open folder</span>
            </button>
          )}
          {local && openWith.map((a) => (
            <button key={a.id} type="button" class="pa-act" onClick={() => { closeSidebarTray(); openIn(path, a.id); }}>
              {ExtIcon}<span>Open in {a.name}</span>
            </button>
          ))}
        </div>

        <div class="pa-sec">
          <div class="pa-label">
            <span>Category</span>
            {actionProj.box_set && (
              <button type="button" class="pa-auto-btn" onClick={() => void moveProjectBox(path, "auto", "where its files put it")}>
                Auto
              </button>
            )}
          </div>
          <div class="pa-cat-seg" role="group" aria-label="Project category">
            {BOXES.map(([b, label]) => (
              <button
                key={b}
                type="button"
                class={hereBox === b ? "on" : ""}
                aria-pressed={hereBox === b ? "true" : "false"}
                onClick={() => { if (hereBox !== b) void moveProjectBox(path, b, label); }}
              >
                {label}
              </button>
            ))}
          </div>
        </div>

        <div class="pa-sec">
          <button type="button" class="pa-act danger" onClick={() => { closeSidebarTray(); askDelete(path); }}>
            {TrashIcon}<span>Delete project…</span>
          </button>
        </div>
      </div>
    );
  } else if (renderedTray === "newchat") {
    const selGroup = groups.find((g) => g.key === ncKey) || activeGroup || groups[0] || null;
    const showMachines = onlineMachines.length > 0 || (selGroup ? !!machineOf(selGroup.primary.path) : false);
    const localLabel = nameOf("");
    const targetMachineLabel = ncMachine ? (onlineMachines.find((m: any) => m.id === ncMachine)?.name || nameOf(ncMachine)) : localLabel;

    trayBody = (
      <div class="sb-view" key="newchat" role="dialog" aria-label="New chat">
        <div class="nc-head">
          <span>New chat</span>
          <small>{showMachines ? "Pick project & host" : "Pick project"}</small>
        </div>
        <div class="nc-proj-grid">
          {groups.map((g) => {
            const sel = selGroup?.key === g.key;
            return (
              <button
                key={g.key}
                type="button"
                class={"nc-proj-pill" + (sel ? " on" : "")}
                aria-pressed={sel ? "true" : "false"}
                onClick={() => {
                  setNcKey(g.key);
                  const m = machineOf(g.primary.path);
                  setNcMachine(m && !troubleOf(m) ? m : "");
                }}
              >
                <ProjectBadgeMark badge={g.badge} size="xs" />
                <span class="nc-proj-name">{g.name}</span>
              </button>
            );
          })}
        </div>
        {showMachines && (
          <div class="pa-sec nc-mach-sec">
            <div class="pa-label"><span>Run on computer</span></div>
            <div class="pa-chip-row">
              <button
                type="button"
                class={"pa-chip" + (ncMachine === "" ? " on" : "")}
                aria-pressed={ncMachine === "" ? "true" : "false"}
                onClick={() => setNcMachine("")}
              >
                <span class="pa-dot" aria-hidden="true" /><span>{localLabel}</span>
              </button>
              {onlineMachines.map((m: any) => (
                <button
                  key={m.id}
                  type="button"
                  class={"pa-chip" + (ncMachine === m.id ? " on" : "")}
                  aria-pressed={ncMachine === m.id ? "true" : "false"}
                  onClick={() => setNcMachine(m.id)}
                >
                  <span class="pa-dot" aria-hidden="true" /><span>{m.name}</span>
                </button>
              ))}
            </div>
          </div>
        )}
        <button type="button" class="nc-go" onClick={startChatFromTray}>
          {selGroup
            ? showMachines ? `Start in ${selGroup.name} · ${targetMachineLabel}` : `Start in ${selGroup.name}`
            : "Create a project"}
        </button>
      </div>
    );
  }

  return (
    <>
      <div class={"sb-dim" + (open ? " on" : "")} aria-hidden="true" onMouseDown={() => closeSidebarTray()} />
      <div class="sb-overlay-host" ref={hostRef}>
        <div id="sb-morph" class={"sb-morph" + (open ? " open" : "")}>
          <div class="sb-bar">
            <label class="sb-search" aria-label={searchIsProj ? "Filter projects" : "Search chats"}>
              <span class="sb-search-ico">{SearchIcon}</span>
              <input
                ref={searchInpRef}
                id="t3-search"
                type="text"
                value={currentQuery}
                placeholder={searchIsProj ? "Filter projects…" : "Search"}
                autocomplete="off"
                spellcheck={false}
                aria-label={searchIsProj ? "Filter projects" : "Search chats"}
                onInput={(e) => {
                  const val = (e.target as HTMLInputElement).value;
                  if (searchIsProj) {
                    if (tray === "actions") openSidebarTray("projects");
                    setProjFilter(val);
                  } else {
                    sidebarSearch.set(val);
                  }
                }}
                onKeyDown={(e) => {
                  if (e.key !== "Escape") return;
                  e.stopPropagation();
                  if (currentQuery) {
                    if (searchIsProj) setProjFilter("");
                    else sidebarSearch.set("");
                  } else if (tray === "actions") {
                    openSidebarTray("projects");
                  } else if (open) {
                    closeSidebarTray();
                  } else {
                    (e.currentTarget as HTMLInputElement).blur();
                  }
                }}
              />
              {currentQuery && (
                <button
                  type="button"
                  class="sb-search-clear"
                  title={searchIsProj ? "Clear project filter" : "Clear search"}
                  aria-label={searchIsProj ? "Clear project filter" : "Clear search"}
                  onClick={() => {
                    if (searchIsProj) setProjFilter("");
                    else sidebarSearch.set("");
                    searchInpRef.current?.focus();
                  }}
                >
                  ×
                </button>
              )}
            </label>
            <div class="sb-acts">
              <div
                class={"sb-act-hi" + (projOn || newOn ? " on" : "")}
                style={{ transform: newOn ? "translateX(32px)" : "translateX(0px)" }}
                aria-hidden="true"
              />
              <button
                type="button"
                id="t3-proj-btn"
                class={"sb-btn" + (projOn ? " on" : "")}
                aria-expanded={projOn ? "true" : "false"}
                aria-haspopup="dialog"
                title={activeGroup ? `Project: ${activeGroup.name}` : "All projects"}
                aria-label={activeGroup ? `Switch project (${activeGroup.name})` : "Switch project (All projects)"}
                onClick={toggleProjects}
              >
                {activeGroup ? <ProjectBadgeMark badge={activeGroup.badge} size="xs" /> : FolderIcon}
              </button>
              <button
                type="button"
                id="t3-new-chat"
                class={"sb-btn" + (newOn ? " on" : "")}
                aria-expanded={newOn ? "true" : "false"}
                aria-haspopup="dialog"
                title={newLabel}
                aria-label={newLabel}
                onClick={toggleNewChat}
              >
                {ComposeIcon}
              </button>
            </div>
          </div>
          <div class="sb-tray-wrap" ref={trayWrapRef}>
            <div class="sb-tray-inner" ref={trayInnerRef}>
              {trayBody}
            </div>
          </div>
        </div>
      </div>
    </>
  );
}
