/* Settings, Appearance: the colour theme, light or dark (each theme's two circles), or the computer's own (one switch);
   text size; the sidebar's width; and live-reloaded custom themes/CSS & desktop integration (user_theme.rs). */
import { useEffect, useState } from "preact/hooks";
import { useAgain, useStore } from "../store";
import { host } from "../host";
import { api } from "../api";
import { post } from "../util";
import { setSideW } from "../sidebar/width";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { Segmented } from "../ui/Segmented";
import { Switch } from "../ui/Switch";

type UserThemeItem = { id: string; name: string; file: string };
type UserThemeState = {
  dir: string;
  themes: UserThemeItem[];
  active: string;
  has_theme_css: boolean;
  has_custom_css: boolean;
  transparent: boolean;
  transparent_env: boolean;
  frameless_linux: boolean;
  frameless_linux_env: boolean;
  tiling_wm: boolean;
  is_linux: boolean;
  template: string;
};

/* A theme's swatch, after T3 Code's theme circles (ThemePreviewCircles.tsx and packages/shared/src/themePreview.ts;
   MIT, see THIRD_PARTY.md): the theme's background, a little lighter or darker, with two soft blurred glows on it, one
   in its accent colour and one in its send button's, at opposite corners. */
const SPEC: Record<string, { target: string; accent: [number, number]; action: [number, number]; mid: number }> = {
  light: { target: "#ffffff", accent: [72, 22], action: [18, 82], mid: 72 },
  dark: { target: "#09090b", accent: [28, 78], action: [82, 18], mid: 62 },
};
function swatchStyle(c: any, mode: string) {
  const s = SPEC[mode];
  return {
    backgroundColor: `color-mix(in oklab, ${c.canvas} 80%, ${s.target})`,
    backgroundImage: `radial-gradient(circle at ${s.accent[0]}% ${s.accent[1]}%, ${c.accent} 0%, color-mix(in oklab, ${c.accent} ${s.mid}%, transparent) 28%, transparent 58%), radial-gradient(circle at ${s.action[0]}% ${s.action[1]}%, color-mix(in oklab, ${c.messageAction} 45%, transparent) 0%, transparent 55%)`,
  };
}
const SUN = <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" aria-hidden="true"><circle cx="6" cy="6" r="2.2" /><path d="M6 1v1.2M6 9.8V11M1 6h1.2M9.8 6H11M2.5 2.5l.8.8M8.7 8.7l.8.8M2.5 9.5l.8-.8M8.7 3.3l.8-.8" /></svg>;
const MOON = <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round" aria-hidden="true"><path d="M9.8 7.4A4 4 0 0 1 4.6 2.2a4 4 0 1 0 5.2 5.2Z" /></svg>;
/* The ring round the circle in use, bent out round its sun or moon the way the bars' line runs round their tabs: right on
   the circle's edge (the swatch is 56px across in the middle of the 68px button; the 2px ring covers its outermost 2px)
   and right round the badge (20px, 2px in from the button's corner), joined by two small round curves where the ring
   leaves the circle. Worked out once. */
const RING = (() => {
  const C1 = 34, R = 27, C2 = 56, rb = 11, f = 3;
  const d = Math.SQRT2 * (C2 - C1), ux = Math.SQRT1_2, uy = Math.SQRT1_2;
  const a = ((R + f) ** 2 - (rb + f) ** 2 + d * d) / (2 * d), h = Math.sqrt((R + f) ** 2 - a * a);
  const at = (cx: number, cy: number, tx: number, ty: number, r: number) => { const L = Math.hypot(tx - cx, ty - cy); return [cx + (tx - cx) / L * r, cy + (ty - cy) / L * r]; };
  /* the two curves' middles: one on the circle's right (A), one on its bottom (B) */
  const Fa = [C1 + a * ux + h * uy, C1 + a * uy - h * ux], Fb = [C1 + a * ux - h * uy, C1 + a * uy + h * ux];
  const T1a = at(C1, C1, Fa[0], Fa[1], R), T1b = at(C1, C1, Fb[0], Fb[1], R);
  const T2a = at(C2, C2, Fa[0], Fa[1], rb), T2b = at(C2, C2, Fb[0], Fb[1], rb);
  /* the badge's arc runs clockwise from A's side to B's, round its outside */
  const ang = (x: number, y: number) => Math.atan2(y - C2, x - C2);
  let sweep = ang(T2b[0], T2b[1]) - ang(T2a[0], T2a[1]); if (sweep < 0) sweep += 2 * Math.PI;
  const p = (v: number[]) => v[0].toFixed(2) + " " + v[1].toFixed(2);
  return `M${p(T1b)}A${R} ${R} 0 1 1 ${p(T1a)}A${f} ${f} 0 0 0 ${p(T2a)}A${rb} ${rb} 0 ${sweep > Math.PI ? 1 : 0} 1 ${p(T2b)}A${f} ${f} 0 0 0 ${p(T1b)}Z`;
})();
const Ring = () => <svg class="th-ring" viewBox="0 0 68 68" aria-hidden="true"><path d={RING} /></svg>;
function Swatch({ c, mode }: { c: any; mode: string }) {
  return <span class={"th-sw " + (mode === "light" ? "sw-l" : "sw-d")} aria-hidden="true"><i style={swatchStyle(c, mode)} /></span>;
}

export function Appearance() {
  const again = useAgain();
  const theme = useStore((s) => s.theme), scale = useStore((s) => s.scale), sideW = useStore((s) => s.sideW);
  const t = host.themes();
  useEffect(() => {
    const fn = (window as any).loadExtraThemes;
    if (typeof fn === "function") void fn().then(() => again());
  }, []);
  const [ut, setUt] = useState<UserThemeState | null>(null);
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<{ where: "css" | "transparent" | "frameless"; text: string } | null>(null);

  const syncUt = (r: any) => {
    if (!r || !r.ok) return;
    setUt({
      dir: r.dir || "",
      themes: Array.isArray(r.themes) ? r.themes : [],
      active: r.active || "",
      has_theme_css: !!r.has_theme_css,
      has_custom_css: !!r.has_custom_css,
      transparent: !!r.transparent,
      transparent_env: !!r.transparent_env,
      frameless_linux: !!r.frameless_linux,
      frameless_linux_env: !!r.frameless_linux_env,
      tiling_wm: !!r.tiling_wm,
      is_linux: !!r.is_linux,
      template: r.template || "",
    });
  };

  useEffect(() => {
    api("/api/user-theme").then(syncUt, () => {});
    const onLive = (ev: Event) => syncUt((ev as CustomEvent).detail);
    window.addEventListener("usertheme", onLive);
    return () => window.removeEventListener("usertheme", onLive);
  }, []);

  const act = async (body: Record<string, any>, note?: string, where: "css" | "transparent" | "frameless" = "css") => {
    setBusy(true);
    setSaid(null);
    try {
      const r = await post("/api/user-theme", body);
      if (r && r.ok) {
        syncUt(r);
        if (typeof (window as any).__applyUserCss === "function") (window as any).__applyUserCss(r);
        if (note) setSaid({ where, text: note });
      } else if (r && r.error) {
        setSaid({ where, text: r.error });
      }
    } catch {
      setSaid({ where, text: "Could not update theme files." });
    }
    setBusy(false);
  };

  const copyTemplate = async () => {
    if (!ut || !ut.template) return;
    try {
      await navigator.clipboard.writeText(ut.template);
      setSaid({ where: "css", text: "Copied CSS token template." });
    } catch {
      setSaid({ where: "css", text: "Could not copy to clipboard." });
    }
  };

  const statusParts: string[] = [];
  if (ut) {
    if (ut.has_theme_css) statusParts.push("theme.css active");
    if (ut.has_custom_css) statusParts.push("custom.css active");
    if (!statusParts.length) statusParts.push("No user stylesheets yet");
  }

  return (
    <>
      <section class="st-sec" id="set-theme" data-find="colour color palette theme">
        <div class="st-sec-head"><h2>Theme</h2></div>
        <div class="th-grid" id="th-grid">
          {t && t.ORDER.filter((id) => !!t.THEMES[id]).map((id) => {
            const on = theme.id === id, name = t.THEMES[id].name;
            /* the card picks the theme and keeps the mode; a circle picks the theme in that mode only */
            return <div class={"th-card" + (on ? " on" : "")} data-theme={id} onClick={() => host.setTheme({ id, mode: theme.mode })}>
              <span class="th-sws">{["light", "dark"].map((mode) => {
                const picked = on && (theme.mode === mode || theme.mode === "system");
                return <button class="th-swb" type="button" aria-pressed={picked ? "true" : "false"} aria-label={"Use " + name + " in " + mode + " mode" + (picked ? ", in use now" : "")} title={"Use " + name + " in " + mode + " mode only"}
                  onClick={(ev) => { ev.stopPropagation(); host.setTheme({ id, mode }); }}>
                  <Swatch c={t.colors(id, mode)} mode={mode} />{picked && <Ring />}{picked && <span class="th-badge">{mode === "light" ? SUN : MOON}</span>}</button>;
              })}</span>
              <span class="th-name"><button type="button" aria-pressed={on ? "true" : "false"} aria-label={"Use the " + name + " theme" + (on ? ", in use now" : "")} onClick={(ev) => { ev.stopPropagation(); host.setTheme({ id, mode: theme.mode }); }}>{name}</button>{id === "fridae" && <small>Fridae's own</small>}</span></div>;
          })}
        </div>
        <div class="sg"><SettingsRow id="set-mode" find="light dark system appearance mode follow computer" title="Match the computer" desc="Light or dark as your computer is set. Off: the circle you picked."
          ctl={<Switch id="th-system" on={theme.mode === "system"} onChange={(on) => host.setTheme({ id: theme.id, mode: on ? "system" : (matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light") })} />} /></div>
      </section>
      <Group id="set-text" title="Text">
        <SettingsRow id="set-text-size" find="zoom font bigger smaller scale" title="Text size" desc="Ctrl (Cmd on a Mac) and + or - does the same; 0 resets it."
          ctl={<div class="scale-row"><button class="pill" id="sc-down" aria-label="Smaller" onClick={() => host.setScale(scale - 10)}>A&minus;</button><input type="range" id="sc-range" min="70" max="200" step="5" aria-label="Text size" value={scale} onInput={(e) => host.setScale(+(e.target as HTMLInputElement).value)} /><button class="pill" id="sc-up" aria-label="Bigger" onClick={() => host.setScale(scale + 10)}>A+</button><output id="sc-val">{scale + "%"}</output><button class="linkish" id="sc-reset" onClick={() => host.setScale(100)}>Reset</button></div>} />
      </Group>
      <Group id="set-side" title="Sidebar">
        <SettingsRow id="set-side-width" find="sidebar width resize narrow wide projects list" title="Sidebar width" desc="Or drag the sidebar's right edge. A double-click there puts it back."
          ctl={<Segmented id="side-w-seg" label="Sidebar width" pressed value={sideW} onPick={(w) => setSideW(w, true)}
            options={[{ value: 200, label: "Narrow", data: { "data-w": "200" } }, { value: 232, label: "Default", data: { "data-w": "232" } }, { value: 320, label: "Wide", data: { "data-w": "320" } }]} />} />
      </Group>
      <Group id="set-rice" title="Custom & Desktop">
        {ut && ut.themes.length > 0 && (
          <SettingsRow id="set-user-themes" find="custom theme css dotfiles rice matugen pywal wallust" title="Drop-in theme" desc="CSS files found in your themes/ folder. Applied before theme.css."
            after={
              <div class="ut-picks" role="group" aria-label="Drop-in user themes">
                <button type="button" class={"pill sm" + (!ut.active ? " on" : "")} aria-pressed={!ut.active ? "true" : "false"} disabled={busy} onClick={() => act({ action: "set", active: "" })}>None</button>
                {ut.themes.map((item) => (
                  <button key={item.id} type="button" class={"pill sm" + (ut.active === item.id ? " on" : "")} aria-pressed={ut.active === item.id ? "true" : "false"} disabled={busy} title={item.file} onClick={() => act({ action: "set", active: item.id })}>{item.name}</button>
                ))}
              </div>
            } />
        )}
        <SettingsRow id="set-user-css" find="custom css theme.css dotfiles rice matugen pywal wallust hyprland niri" title="Live stylesheets"
          desc="Changes to theme.css or custom.css hot-reload automatically (or on SIGUSR2). Point matugen, wallust, pywal, or your dotfiles here."
          after={
            <div class="ut-box">
              <div class="ut-meta">
                <code>{ut ? ut.dir : "~/.config/fridae"}</code>
                <span class="ut-stat">{statusParts.join(" · ")}</span>
              </div>
              <div class="ut-acts">
                <button type="button" class="pill sm" id="ut-open" disabled={busy} onClick={() => act({ action: "open" })}>Open folder</button>
                <button type="button" class="pill sm" id="ut-init" disabled={busy} onClick={() => act({ action: "init", open: true }, "Starter theme.css and custom.css ready.")}>{ut && ut.has_theme_css ? "Ensure templates" : "Create template"}</button>
                <button type="button" class="pill sm" id="ut-copy" disabled={!ut} onClick={copyTemplate}>Copy tokens</button>
                <button type="button" class="pill sm" id="ut-reload" disabled={busy} onClick={() => act({ action: "reload" }, "Reloaded.")}>Reload</button>
              </div>
              {said && said.where === "css" && <p class="sub ut-said" role="status">{said.text}</p>}
            </div>
          } />
        <SettingsRow id="set-transparent" find="transparent blur glass hyprland niri compositor acrylic mica wallpaper" title="Window transparency"
          desc="Allow compositor blur or wallpaper to show through translucent --bg colors in theme.css. Takes effect after restart."
          ctl={<input type="checkbox" class="sw" role="switch" id="ut-transparent" disabled={busy || !ut || ut.transparent_env} checked={!!(ut && ut.transparent)} onChange={(e) => act({ action: "set", transparent: (e.target as HTMLInputElement).checked }, "Restart Fridae to apply window transparency.", "transparent")} />}
          after={ut && ut.transparent_env ? <p class="sub ut-said" role="status">Forced on by FRIDAE_TRANSPARENT.</p> : said && said.where === "transparent" ? <p class="sub ut-said" role="status">{said.text}</p> : undefined} />
        {ut && (ut.is_linux || ut.tiling_wm || ut.frameless_linux) && (
          <SettingsRow id="set-frameless-linux" find="frameless titlebar csd decorations hyprland niri sway i3 tiling" title="Hide Linux titlebar"
            desc="Turn off GTK window decorations for Hyprland, niri, Sway, and other tiling WMs. Takes effect after restart."
            ctl={<input type="checkbox" class="sw" role="switch" id="ut-frameless" disabled={busy || !ut || ut.frameless_linux_env} checked={ut.frameless_linux} onChange={(e) => act({ action: "set", frameless_linux: (e.target as HTMLInputElement).checked }, "Restart Fridae to apply window decorations.", "frameless")} />}
            after={ut.frameless_linux_env ? <p class="sub ut-said" role="status">Forced on by FRIDAE_NO_CSD.</p> : said && said.where === "frameless" ? <p class="sub ut-said" role="status">{said.text}</p> : undefined} />
        )}
      </Group>
    </>
  );
}
