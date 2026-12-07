/* T3 Code-style sidebar top toolbar (Search, Project Switcher button, Compose new chat) and floating Project Switcher popover. */
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";
import { useStore } from "../store";
import { host } from "../host";
import { cssZoom } from "../util";
import { projectBadge, type ProjectBadge } from "./badge";
import { ProjectBadgeMark } from "../ui/projectIcon";
import { ALL_PROJECTS, projectScope, projectSwitcherOpen, setProjectScope, sidebarSearch } from "./scope";
import { openMenu } from "./ProjectMenu";
import { needsCount, needsStrong } from "../review/model";
import { isHome, troubleOf } from "../remote/route";

export type ProjectGroup = {
  key: string;
  name: string;
  primary: any;
  paths: string[];
  badge: ProjectBadge;
  where: string;
};

const normNameKey = (x: { name?: string; path: string }) => (x.name || "").trim().toLowerCase() || x.path;

export function groupProjects(projects: any[], machines: any[]): ProjectGroup[] {
  const byName = new Map<string, any[]>();
  for (const x of projects || []) {
    const k = normNameKey(x);
    const list = byName.get(k);
    if (list) list.push(x);
    else byName.set(k, [x]);
  }
  const machine = (id?: string) => (machines || []).find((m: any) => m.id === id);
  const out: ProjectGroup[] = [];
  for (const [key, g] of byName) {
    const here = g.filter((x) => !x.machine);
    const sorted = here.concat(g.filter((x) => !!x.machine));
    const primary = sorted[0];
    const mId = here.length ? "" : primary.machine;
    const m = mId ? machine(mId) : null;
    const t = mId ? troubleOf(mId) : "";
    const where = m ? m.name + (t ? " · offline" : "") : "";
    out.push({
      key,
      name: primary.name || primary.path,
      primary,
      paths: sorted.map((y) => y.path),
      badge: projectBadge(primary.name || primary.path, primary.icon, primary.icon_color),
      where,
    });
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

const SearchIcon = (
  <svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true">
    <circle cx="7" cy="7" r="4.8" />
    <path d="M10.7 10.7 14 14" />
  </svg>
);

const FolderIcon = (
  <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M1.8 4.2A1.4 1.4 0 0 1 3.2 2.8h3l1.3 1.4h5.3a1.4 1.4 0 0 1 1.4 1.4v6.2a1.4 1.4 0 0 1-1.4 1.4H3.2a1.4 1.4 0 0 1-1.4-1.4z" />
  </svg>
);

const FolderAddIcon = (
  <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M1.8 4.2A1.4 1.4 0 0 1 3.2 2.8h3l1.3 1.4h5.3a1.4 1.4 0 0 1 1.4 1.4v6.2a1.4 1.4 0 0 1-1.4 1.4H3.2a1.4 1.4 0 0 1-1.4-1.4z" />
    <path d="M8 6.8v3.6M6.2 8.6h3.6" />
  </svg>
);

const ComposeIcon = (
  <svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M7.5 2.5H3.8A1.5 1.5 0 0 0 2.3 4v8.2a1.5 1.5 0 0 0 1.5 1.5H12a1.5 1.5 0 0 0 1.5-1.5V8.5" />
    <path d="M11.6 2.1a1.2 1.2 0 0 1 1.7 1.7L7.8 9.3 5.7 9.8l.5-2.1z" />
  </svg>
);

const MoreIcon = (
  <svg width="13" height="13" viewBox="0 0 12 12" fill="currentColor" aria-hidden="true">
    <circle cx="2" cy="6" r="1.1" />
    <circle cx="6" cy="6" r="1.1" />
    <circle cx="10" cy="6" r="1.1" />
  </svg>
);

export function ProjectBar() {
  const projects = useStore((s) => s.projects);
  const machines = useStore((s) => s.machines);
  const nav = useStore((s) => s.nav);
  const query = sidebarSearch.use();
  const scope = projectScope.use();
  const popOpen = projectSwitcherOpen.use();

  const groups = useMemo(() => groupProjects(projects, machines), [projects, machines]);
  const activeScope = useMemo(() => resolveActiveScope(scope, groups, nav.proj), [scope, groups, nav.proj]);
  const activeGroup = activeScope === ALL_PROJECTS ? null : groups.find((g) => g.key === activeScope) || null;

  const newChatTarget = () => {
    if (projects.length === 0) {
      host.showNewProject();
      return;
    }
    if (activeGroup) {
      host.newChat(activeGroup.primary.path);
      return;
    }
    if (nav.proj && !isHome(nav.proj) && projects.some((p: any) => p.path === nav.proj)) {
      host.newChat(nav.proj);
      return;
    }
    host.newChat(groups[0]?.primary.path || projects[0].path);
  };

  return (
    <div class="t3-bar">
      <label class="t3-search" aria-label="Search chats">
        <span class="t3-search-ico">{SearchIcon}</span>
        <input
          id="t3-search"
          type="text"
          value={query}
          placeholder="Search"
          autocomplete="off"
          spellcheck={false}
          aria-label="Search chats"
          onInput={(e) => sidebarSearch.set((e.target as HTMLInputElement).value)}
          onKeyDown={(e) => {
            if (e.key === "Escape") {
              e.stopPropagation();
              if (query) sidebarSearch.set("");
              else (e.currentTarget as HTMLInputElement).blur();
            }
          }}
        />
        {query && (
          <button
            type="button"
            class="t3-search-clear"
            title="Clear search"
            aria-label="Clear search"
            onClick={() => {
              sidebarSearch.set("");
              document.getElementById("t3-search")?.focus();
            }}
          >
            ×
          </button>
        )}
      </label>
      <div class="t3-actions">
        <button
          type="button"
          id="t3-proj-btn"
          class={"t3-icon-btn" + (popOpen || activeGroup ? " on" : "")}
          aria-expanded={popOpen ? "true" : "false"}
          aria-haspopup="dialog"
          title={activeGroup ? `Project: ${activeGroup.name}` : "All projects"}
          aria-label={activeGroup ? `Switch project (${activeGroup.name})` : "Switch project (All projects)"}
          onClick={() => projectSwitcherOpen.set(!popOpen)}
        >
          {FolderIcon}
          {activeGroup && <span class="t3-proj-dot" style={{ background: activeGroup.badge.bg }} aria-hidden="true" />}
        </button>
        <button
          type="button"
          id="t3-new-chat"
          class="t3-icon-btn"
          title={activeGroup ? `New chat in ${activeGroup.name}` : projects.length === 0 ? "Create a project" : "New chat"}
          aria-label={activeGroup ? `New chat in ${activeGroup.name}` : projects.length === 0 ? "Create a project" : "New chat"}
          onClick={newChatTarget}
        >
          {ComposeIcon}
        </button>
      </div>
    </div>
  );
}

export function ProjectSwitcher() {
  const open = projectSwitcherOpen.use();
  const projects = useStore((s) => s.projects);
  const machines = useStore((s) => s.machines);
  const chats = useStore((s) => s.chats);
  const nav = useStore((s) => s.nav);
  const review = useStore((s) => s.review);
  const reviewDone = useStore((s) => s.reviewDone);
  const scope = projectScope.use();

  const [filter, setFilter] = useState("");
  const popRef = useRef<HTMLDivElement>(null);
  const inpRef = useRef<HTMLInputElement>(null);

  const groups = useMemo(() => groupProjects(projects, machines), [projects, machines]);
  const activeScope = useMemo(() => resolveActiveScope(scope, groups, nav.proj), [scope, groups, nav.proj]);

  const filtered = useMemo(() => {
    const q = filter.trim().toLowerCase();
    if (!q) return groups;
    return groups.filter((g) => g.name.toLowerCase().includes(q) || g.primary.path.toLowerCase().includes(q));
  }, [groups, filter]);

  useEffect(() => {
    if (!open) {
      setFilter("");
      return;
    }
    const timer = setTimeout(() => inpRef.current?.focus(), 0);
    const onDown = (ev: MouseEvent) => {
      const t = ev.target as Element | null;
      if (!t) return;
      if (t.closest("#t3-proj-pop") || t.closest("#t3-proj-btn") || t.closest("#proj-menu") || t.closest(".dlg-wrap")) return;
      projectSwitcherOpen.set(false);
    };
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key === "Escape") {
        const menuOpen = document.querySelector("#proj-menu.on");
        if (menuOpen) return;
        ev.preventDefault();
        ev.stopPropagation();
        projectSwitcherOpen.set(false);
        document.getElementById("t3-proj-btn")?.focus();
      }
    };
    document.addEventListener("mousedown", onDown);
    window.addEventListener("keydown", onKey, true);
    return () => {
      clearTimeout(timer);
      document.removeEventListener("mousedown", onDown);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [open]);

  useLayoutEffect(() => {
    const el = popRef.current;
    const btn = document.getElementById("t3-proj-btn");
    if (!open || !el || !btn) return;
    const place = () => {
      const z = cssZoom();
      const br = btn.getBoundingClientRect();
      const w = el.offsetWidth || 280;
      const h = el.offsetHeight || 220;
      /* Left-aligned directly under the folder button, gracefully overlapping the sidebar seam like T3 Code */
      const left = Math.max(8, Math.min(br.left / z, innerWidth / z - w - 8));
      const top = Math.max(8, Math.min(br.bottom / z + 6, innerHeight / z - h - 8));
      el.style.left = left + "px";
      el.style.top = top + "px";
    };
    place();
    window.addEventListener("resize", place);
    return () => window.removeEventListener("resize", place);
  }, [open, filtered.length]);

  if (!open) return null;

  const isAll = activeScope === ALL_PROJECTS;

  const pickProject = (g: ProjectGroup) => {
    setProjectScope(g.key);
    projectSwitcherOpen.set(false);
    if (nav.proj && g.paths.includes(nav.proj)) {
      if (nav.view !== "chat") host.setView("chat");
      return;
    }
    const hasOpenChat = (path: string) =>
      chats.some((c) => !c.helper && (c.started || c.busy) && c.project === path);
    const targetPath = hasOpenChat(g.primary.path)
      ? g.primary.path
      : g.paths.find(hasOpenChat) || g.primary.path;
    host.showProject(targetPath, "chat");
  };

  const pickAll = () => {
    setProjectScope(ALL_PROJECTS);
    projectSwitcherOpen.set(false);
  };

  const addProj = () => {
    projectSwitcherOpen.set(false);
    host.showNewProject();
  };

  return (
    <div id="t3-proj-pop" class="t3-pop" ref={popRef} role="dialog" aria-label="Projects">
      <div class="t3-pop-search">
        <span class="t3-pop-s-ico">{SearchIcon}</span>
        <input
          ref={inpRef}
          id="t3-proj-filter"
          type="text"
          value={filter}
          placeholder="Search projects..."
          autocomplete="off"
          spellcheck={false}
          aria-label="Search projects"
          onInput={(e) => setFilter((e.target as HTMLInputElement).value)}
        />
      </div>
      <div class="t3-pop-list" role="listbox" aria-label="Project list">
        <button type="button" class="t3-pop-row" id="t3-add-proj" onClick={addProj}>
          <span class="t3-pop-ico">{FolderAddIcon}</span>
          <span class="t3-pop-name">Add project</span>
        </button>
        <button
          type="button"
          id="t3-all-projs"
          class={"t3-pop-row" + (isAll ? " on" : "")}
          role="option"
          aria-selected={isAll ? "true" : "false"}
          onClick={pickAll}
        >
          <span class="t3-pop-ico all-wrap">
            {FolderIcon}
            {isAll && (
              <span class="t3-pop-check-badge" aria-hidden="true">
                <svg width="8" height="8" viewBox="0 0 10 10" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
                  <path d="M2 5.2 4.2 7.4 8.2 3" />
                </svg>
              </span>
            )}
          </span>
          <span class="t3-pop-name">All projects</span>
        </button>
        {filtered.map((g) => {
          const on = !isAll && activeScope === g.key;
          const waitCount = g.paths.reduce((acc, path) => acc + needsCount(review[path], reviewDone), 0);
          const strong = g.paths.some((path) => needsStrong(review[path], reviewDone));
          return (
            <div
              key={g.key}
              class={"t3-pop-proj-wrap" + (on ? " on" : "")}
              data-k={"p:" + g.primary.path}
              onContextMenu={(ev) => {
                ev.preventDefault();
                openMenu(g.primary.path, { x: ev.clientX, y: ev.clientY });
              }}
            >
              <button
                type="button"
                class={"t3-pop-row t3-pop-proj" + (on ? " on" : "")}
                role="option"
                aria-selected={on ? "true" : "false"}
                title={g.where ? `${g.primary.path} (${g.where})` : g.primary.path}
                onClick={() => pickProject(g)}
              >
                <ProjectBadgeMark badge={g.badge} size="sm" />
                <span class="t3-pop-name">{g.name}</span>
                {g.where && <span class="t3-pop-where">{g.where}</span>}
                {waitCount > 0 && <span class={"need sm" + (strong ? " strong" : "")}>{waitCount}</span>}
                {on && (
                  <span class="t3-pop-sel-mark" aria-hidden="true">
                    <svg width="13" height="13" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
                      <path d="M2.8 7.4 5.7 10.3 11.4 4.2" />
                    </svg>
                  </span>
                )}
              </button>
              <button
                type="button"
                class="t3-pop-more"
                title={`Options for ${g.name}`}
                aria-label={`Options for ${g.name}`}
                onClick={(ev) => {
                  ev.stopPropagation();
                  openMenu(g.primary.path, ev.currentTarget as Element);
                }}
              >
                {MoreIcon}
              </button>
            </div>
          );
        })}
        {filtered.length === 0 && filter.trim() && (
          <div class="t3-pop-empty">No matching projects</div>
        )}
      </div>
    </div>
  );
}
