import type { ComponentChildren } from "preact";
import { SearchBar } from "./SearchBar";
import { useEffect, useMemo, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { store, useStore } from "../store";
import { host } from "../host";
import { useTrayMotion } from "./useTrayMotion";
import { Drop, DropHead, DropMark } from "../phone/Drop";
import { goTab } from "../phone/nav";
import { ChatMark } from "../phone/marks";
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
} from "./scope";
import { askDelete } from "./DeleteProject";
import { MenuRows, closeMenu, menu } from "./ProjectMenu";
import { apps, loadApps, openIn } from "../project/apps";
import { openProject } from "../project/strip";
import { isHome, machineOf, nameOf, troubleOf } from "../remote/route";
import { solid, stroke } from "../ui/icons";
import { halt, listen, noSlash, quiet, valOf } from "../util";
import { fullName } from "../phone/said";

export type ProjectGroup = {
  key: string; name: string; primary: any; paths: string[]; badge: ProjectBadge; where: string;
};

export function projectBadgeFor(projects: any[], projPath?: string | null, fallbackName?: string | null): ProjectBadge {
  const list = projects || [];
  const hit = projPath ? list.find((x: any) => x.path === projPath || noSlash(x.path) === noSlash(projPath)) : null;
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

/** Decide whether clicking New chat starts a project, opens a chat directly, or shows the project picker. */
export function newChatBehavior(projectCount: number, activeGroup: ProjectGroup | null, shiftKey = false): "new-project" | "direct" | "picker" {
  if (!projectCount) return "new-project";
  if (activeGroup || shiftKey) return "direct";
  return "picker";
}

/** The projects as the list groups them, and the one it is narrowed to (`group` is null while it shows all of them). */
export function useScope() {
  const projects = useStore("projects"), machines = useStore("machines"), proj = useStore((s) => s.nav.proj), scope = projectScope.use();
  const groups = useMemo(() => groupProjects(projects, machines), [projects, machines]);
  const key = useMemo(() => resolveActiveScope(scope, groups, proj), [scope, groups, proj]);
  return { groups, key, group: key === ALL_PROJECTS ? null : groups.find((g) => g.key === key) || null };
}

const draftIn = (path: string) => { closeSidebarTray(); host.newChat(path); };
const chatPathFor = (group: ProjectGroup) => {
  const { proj } = store.get().nav;
  return proj && group.paths.includes(proj) ? proj : group.primary.path;
};
/** A press on New chat, wherever its button is: a chat in the project the list shows, or the tray to pick one. */
export function pressNewChat(groups: ProjectGroup[], group: ProjectGroup | null, shiftKey = false) {
  const { projects, nav } = store.get(), mode = newChatBehavior(projects.length, group, shiftKey);
  if (mode === "new-project") { closeSidebarTray(); host.showNewProject(); return; }
  if (mode === "picker") { if (sidebarTray.get() === "newchat") closeSidebarTray(); else openSidebarTray("newchat"); return; }
  if (group) draftIn(chatPathFor(group));
  else if (nav.proj && !isHome(nav.proj) && projects.some((p: any) => p.path === nav.proj)) draftIn(nav.proj);
  else draftIn(groups[0]?.primary.path || projects[0].path);
}

const FOLDER_PATH = "M1.8 4.2A1.4 1.4 0 0 1 3.2 2.8h3l1.3 1.4h5.3a1.4 1.4 0 0 1 1.4 1.4v6.2a1.4 1.4 0 0 1-1.4 1.4H3.2a1.4 1.4 0 0 1-1.4-1.4z";
const FolderIcon = stroke(15, 16, 1.35, FOLDER_PATH);
const ComposeIcon = stroke(14, 16, 1.35, <><path d="M7.5 2.5H3.8A1.5 1.5 0 0 0 2.3 4v8.2a1.5 1.5 0 0 0 1.5 1.5H12a1.5 1.5 0 0 0 1.5-1.5V8.5" /><path d="M11.6 2.1a1.2 1.2 0 0 1 1.7 1.7L7.8 9.3 5.7 9.8l.5-2.1z" /></>);
const PlusIcon = stroke(12, 14, 1.6, "M7 2.5v9M2.5 7h9");
const MoreIcon = solid(13, 12, <><circle cx="2" cy="6" r="1.1" /><circle cx="6" cy="6" r="1.1" /><circle cx="10" cy="6" r="1.1" /></>);
const BackIcon = stroke(14, 16, 1.6, "M10 3.5 5.5 8 10 12.5");
const EditIcon = stroke(13, 16, 1.4, "M11.4 2.4a1.4 1.4 0 0 1 2 2L5.6 12.2 2.5 13l.8-3.1z");
const IconGlyph = stroke(13, 16, 1.4, <><rect x="2.5" y="2.5" width="11" height="11" rx="2.5" /><circle cx="6.2" cy="6.2" r="1" /><path d="m13.5 10.2-2.6-2.6L4.5 13.5" /></>);
const ExtIcon = stroke(13, 16, 1.4, <><path d="M6.5 3.5H3.8A1.3 1.3 0 0 0 2.5 4.8v7.4a1.3 1.3 0 0 0 1.3 1.3h7.4a1.3 1.3 0 0 0 1.3-1.3V9.5" /><path d="M9.5 2.5h4v4M13.3 2.7 7.5 8.5" /></>);
const TrashIcon = stroke(13, 16, 1.4, "M2.8 4.5h10.4M6 4.5V3a1 1 0 0 1 1-1h2a1 1 0 0 1 1 1v1.5M4.5 4.5l.6 8.2a1.2 1.2 0 0 0 1.2 1.1h3.4a1.2 1.2 0 0 0 1.2-1.1l.6-8.2");

export async function moveProjectBox(path: string, box: string, label: string) {
  const r = await quiet("/api/project", { action: "box", path, box });
  if (!r?.ok) { host.sayTop(r?.error || "Could not move the project to " + label + "."); return; }
  await host.loadProjects();
  return true;
}

/** The search field with its project and new-chat buttons, and the tray that grows out of it. `up`: on a phone it is part
 *  of the bar at the foot of the screen (phone/Console.tsx), which says what stands under the tray: the search, or the
 *  tools of another place. The tray grows upwards, New chat is the bar's own round button, and picking a project only
 *  narrows the list. */
export function ProjectBar({ up }: { up?: (search: ComponentChildren) => ComponentChildren }) {
  const projects = useStore("projects");
  const chats = useStore("chats");
  const nav = useStore("nav");
  const openWith = apps.use();

  const query = sidebarSearch.use();
  const { groups, key: activeScope, group: activeGroup } = useScope();
  const tray = sidebarTray.use();
  const actionPath = actionProjectPath.use();
  const popOpenCompat = projectSwitcherOpen.use();

  const [projFilter, setProjFilter] = useState("");
  const about = menu.use(), trayRef = useRef(tray);
  trayRef.current = tray;
  const { renderedTray, trayWrapRef, trayInnerRef } = useTrayMotion(up ? "closed" : tray, (inner) => {
    const body = inner.closest(".side-body-wrap");
    return body ? Math.max(160, body.clientHeight - 58) : 440;
  });
  const shown = !up ? renderedTray : about.on ? "row" : tray;
  const [renaming, setRenaming] = useState(false);
  const [renameVal, setRenameVal] = useState("");

  const searchInpRef = useRef<HTMLInputElement>(null);
  const renameInpRef = useRef<HTMLInputElement>(null);

  // Keep external projectSwitcherOpen.set(false) calls synchronized with sidebarTray
  useEffect(() => {
    if (!popOpenCompat && trayRef.current !== "closed") {
      sidebarTray.set("closed");
      actionProjectPath.set("");
    }
  }, [popOpenCompat]);

  const isAll = activeScope === ALL_PROJECTS;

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
        halt(ev);
        setRenaming(false);
        return;
      }
      halt(ev);
      if (trayRef.current === "actions") {
        openSidebarTray("projects");
      } else {
        const wasNew = trayRef.current === "newchat";
        closeSidebarTray();
        document.getElementById(wasNew ? "t3-new-chat" : "t3-proj-btn")?.focus();
      }
    };
    const offs = [listen(document, "mousedown", onDown), listen(window, "keydown", onKey, true)];
    return () => offs.forEach((off) => off());
  }, [tray, renaming]);

  const open = tray !== "closed";
  const projOn = tray === "projects" || tray === "actions";
  const newOn = tray === "newchat";
  const searchIsProj = !up && (tray === "projects" || tray === "actions");
  const currentQuery = searchIsProj ? projFilter : query;

  const pickProject = (g: ProjectGroup) => {
    setProjectScope(g.key);
    closeSidebarTray();
    if (up) { goTab("chats"); return; }
    if (nav.proj && g.paths.includes(nav.proj)) {
      if (nav.view !== "chat") host.setView("chat");
      return;
    }
    const hasOpen = (path: string) => chats.some((c) => !c.helper && (c.started || c.busy) && c.project === path);
    host.showProject(hasOpen(g.primary.path) ? g.primary.path : g.paths.find(hasOpen) || g.primary.path, "chat");
  };

  const toggleProjects = () => {
    closeMenu(false);
    if (projOn) {
      closeSidebarTray();
    } else {
      openSidebarTray("projects");
      if (!up) setTimeout(() => searchInpRef.current?.focus(), 0);
    }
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
    if (!r?.ok) host.sayTop(r?.error || "Could not rename the project.");
    else await host.projectRenamed(path, clean);
  };

  const newLabel = activeGroup ? `New chat in ${activeGroup.name}` : !projects.length ? "Create a project" : "New chat";

  // Render active tray body (kept mounted while closing until spring finishes)
  let trayBody: any = null;
  if (shown === "projects") {
    trayBody = (
      <div class="sb-view" key="projects" role="dialog" aria-label="Projects">
        {up && <DropHead mark={<DropMark>{FolderIcon}</DropMark>} title="Projects" sub={groups.length === 1 ? "1 project" : groups.length + " projects"} />}
        {up && groups.length > 8 && <div class="sb-morph sf-search"><SearchBar label="Filter projects" placeholder="Filter projects…" clearLabel="Clear project filter" value={projFilter} onValue={setProjFilter} /></div>}
        <div class="pm-top-row">
          <button
            type="button" id="t3-all-projs" class={"pm-all-btn" + (isAll ? " on" : "")}
            role="option" aria-selected={isAll}
            title="All projects"
            onClick={() => { setProjectScope(ALL_PROJECTS); closeSidebarTray(); if (up) goTab("chats"); }}
          >
            {FolderIcon}
            <span>All</span>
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
            return (
              <div
                key={g.key} class={"pm-row-wrap" + (on ? " on" : "")} data-k={"p:" + g.primary.path}
                onContextMenu={(ev) => { ev.preventDefault(); openSidebarTray("actions", g.primary.path); }}
              >
                <button
                  type="button" class="pm-row"
                  role="option" aria-selected={on}
                  title={g.paths.length > 1 ? `${g.name} · ${[...new Set(g.paths.map((p) => nameOf(machineOf(p))))].join(", ")}` : g.where ? `${g.primary.path} (${g.where})` : g.primary.path}
                  onClick={() => pickProject(g)}
                >
                  <ProjectBadgeMark badge={g.badge} size="sm" />
                  <span class="pm-name">{g.name}</span>
                  {g.where && <span class="pm-where">{g.where}</span>}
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
  } else if (shown === "actions" && actionProj) {
    const path = actionProj.path;
    const local = path !== "" && !machineOf(path) && !up; // on a phone these would open on the computer
    const hereBox = boxOfProject(actionProj);
    const badge = actionGroup ? actionGroup.badge : projectBadge(actionProj.name, actionProj.icon, actionProj.icon_color);
    const where = actionGroup?.where || (machineOf(path) ? nameOf(machineOf(path)) : "");

    const title = renaming ? (
      <input
        ref={renameInpRef}
        type="text"
        class="pa-rename-inp"
        maxLength={80}
        value={renameVal}
        aria-label="Project name"
        onInput={(e) => setRenameVal(valOf(e))}
        onKeyDown={(e) => {
          e.stopPropagation();
          if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); void commitInlineRename(); }
          else if (e.key === "Escape") { e.preventDefault(); setRenaming(false); }
        }}
        onBlur={() => void commitInlineRename()}
      />
    ) : (
      <span>{actionProj.name}</span>
    );

    trayBody = (
      <div class="sb-view" key={"actions:" + path} role="dialog" aria-label={`Actions for ${actionProj.name}`}>
        {up ? <>
          <DropHead mark={<ProjectBadgeMark badge={badge} size="xl" />} title={title} sub={where || BOXES.find(([b]) => b === hereBox)?.[1]} />
          <button type="button" class="pd-btn quiet" onClick={() => openSidebarTray("projects")}>‹ Projects</button>
        </> : <div class="pa-head">
            <button type="button" class="pa-back" title="Back to projects" aria-label="Back to projects" onClick={() => openSidebarTray("projects")}>
              {BackIcon}
            </button>
            <div class="pa-title">
              <ProjectBadgeMark badge={badge} size="sm" />
              {title}
            </div>
            {!renaming && where && <span class="pa-host">{where}</span>}
          </div>}

        <div class="pa-sec">
          <button type="button" class="pa-act" data-open-main="" onClick={() => draftIn(path)}>
            {ComposeIcon}<span>New chat</span>
          </button>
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
                aria-pressed={hereBox === b}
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
  } else if (shown === "newchat") {
    trayBody = (
      <div class="sb-view" key="newchat" role="dialog" aria-label="New chat">
        {up ? <DropHead mark={<DropMark>{ComposeIcon}</DropMark>} title="New chat" sub="Pick its project" /> : <div class="nc-head">
          <span>New chat</span>
          <small>Pick project</small>
        </div>}
        <div class="nc-proj-grid">
          {groups.map((g) => (
            <button
              key={g.key}
              type="button"
              class="nc-proj-pill"
              onClick={() => draftIn(chatPathFor(g))}
            >
              <ProjectBadgeMark badge={g.badge} size="xs" />
              <span class="nc-proj-name">{g.name}</span>
            </button>
          ))}
        </div>
        {!groups.length && (
          <button type="button" class="pa-act" data-open-main="" onClick={() => { closeSidebarTray(); host.showNewProject(); }}>
            {PlusIcon}<span>Create a project</span>
          </button>
        )}
      </div>
    );
  }

  else if (shown === "row") {
    const of = chats.find((c) => c.id === about.path)?.project, rowSub = groups.find((g) => g.paths.includes(of))?.name || "Chat";
    trayBody = (
      <div class="sb-view" key={"row:" + about.kind + about.path}>
        <DropHead mark={<DropMark>{ChatMark}</DropMark>} title={fullName(about.path, about.name)} sub={rowSub} />
        <div class="menu ctx on" id="proj-menu" role="menu" aria-label={about.name}><MenuRows /></div>
      </div>
    );
  }

  const trayBox = (
    <div class="sb-tray-wrap" ref={trayWrapRef}>
      <div class="sb-tray-inner" ref={trayInnerRef}>
        {trayBody}
      </div>
    </div>
  );
  const bar = (
          <SearchBar
            inputRef={searchInpRef} id="t3-search" value={currentQuery}
            label={searchIsProj ? "Filter projects" : "Search chats"}
            placeholder={searchIsProj ? "Filter projects…" : "Search"}
            clearLabel={searchIsProj ? "Clear project filter" : "Clear search"}
            onValue={val => {
              if (searchIsProj) {
                if (val && tray === "actions") openSidebarTray("projects");
                setProjFilter(val);
              } else sidebarSearch.set(val);
            }}
            onKeyDown={e => {
              if (e.key !== "Escape" || e.isComposing) return;
              e.stopPropagation();
              if (currentQuery) {
                if (searchIsProj) setProjFilter("");
                else sidebarSearch.set("");
              } else if (tray === "actions") openSidebarTray("projects");
              else if (open) closeSidebarTray();
              else searchInpRef.current?.blur();
            }}
          >
            <div class="sb-acts">
              <div
                class={"sb-act-hi" + (projOn || (newOn && !up) ? " on" : "")}
                style={{ transform: newOn && !up ? "translateX(32px)" : "translateX(0px)" }}
                aria-hidden="true"
              />
              <button
                type="button"
                id="t3-proj-btn"
                class={"sb-btn" + (projOn ? " on" : "")}
                aria-expanded={projOn}
                aria-haspopup="dialog"
                title={activeGroup ? `Project: ${activeGroup.name}` : "All projects"}
                aria-label={activeGroup ? `Switch project (${activeGroup.name})` : "Switch project (All projects)"}
                onClick={toggleProjects}
              >
                {activeGroup ? <ProjectBadgeMark badge={activeGroup.badge} size="xs" /> : FolderIcon}
              </button>
              {!up && <button
                type="button"
                id="t3-new-chat" data-open-main={!projects.length || !!activeGroup ? "" : undefined}
                class={"sb-btn" + (newOn ? " on" : "")}
                aria-expanded={activeGroup || !projects.length ? undefined : newOn ? "true" : "false"}
                aria-haspopup={activeGroup || !projects.length ? undefined : "dialog"}
                title={newLabel}
                aria-label={newLabel}
                onClick={(ev) => pressNewChat(groups, activeGroup, ev.shiftKey)}
              >
                {ComposeIcon}
              </button>}
            </div>
          </SearchBar>
  );
  const shut = () => { closeMenu(false); closeSidebarTray(); };
  if (up) return <><Drop open={shown !== "closed"} shut={shut} id="tray-drop" kind={shown + (shown === "row" ? about.kind : actionPath)}><div class="sky-panel">{trayBody}</div></Drop>{up(bar)}</>;
  return (
    <>
      <div class={"sb-dim" + (open ? " on" : "")} aria-hidden="true" onMouseDown={() => closeSidebarTray()} />
      <div class="sb-overlay-host">
        <div id="sb-morph" class={"sb-morph" + (open ? " open" : "")}>{bar}{trayBox}</div>
      </div>
    </>
  );
}
