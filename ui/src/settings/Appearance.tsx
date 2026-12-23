import { Fold } from "./Fold";
/* Settings, Appearance: theme swatches, text size, sidebar width, and live-reloaded custom themes/CSS. */
import { useEffect, useState } from "preact/hooks";
import { useAgain, useStore } from "../store";
import { host } from "../host";
import { api } from "../api";
import { post } from "../util";
import { BASE, MIN, setSideW } from "../sidebar/width";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { Segmented } from "../ui/Segmented";
import { Switch } from "../ui/Switch";
import { motion, setMotion } from "../motion";

type UserThemeState = {
  dir: string; themes: { id: string; name: string; file: string }[]; active: string;
  has_theme_css: boolean; has_custom_css: boolean; transparent: boolean; transparent_env: boolean;
  frameless_linux: boolean; frameless_linux_env: boolean; tiling_wm: boolean; is_linux: boolean; template: string;
};

const SPEC: Record<string, { target: string; accent: [number, number]; action: [number, number]; mid: number }> = {
  light: { target: "#ffffff", accent: [72, 22], action: [18, 82], mid: 72 },
  dark: { target: "#09090b", accent: [28, 78], action: [82, 18], mid: 62 },
};
function swatchStyle(c: { canvas: string; accent: string; messageAction: string }, mode: "light" | "dark") {
  const s = SPEC[mode];
  return {
    backgroundColor: `color-mix(in oklab, ${c.canvas} 80%, ${s.target})`,
    backgroundImage: `radial-gradient(circle at ${s.accent[0]}% ${s.accent[1]}%, ${c.accent} 0%, color-mix(in oklab, ${c.accent} ${s.mid}%, transparent) 28%, transparent 58%), radial-gradient(circle at ${s.action[0]}% ${s.action[1]}%, color-mix(in oklab, ${c.messageAction} 45%, transparent) 0%, transparent 55%)`,
  };
}

const SUN = <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" aria-hidden="true"><circle cx="6" cy="6" r="2.2" /><path d="M6 1v1.2M6 9.8V11M1 6h1.2M9.8 6H11M2.5 2.5l.8.8M8.7 8.7l.8.8M2.5 9.5l.8-.8M8.7 3.3l.8-.8" /></svg>;
const MOON = <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round" aria-hidden="true"><path d="M9.8 7.4A4 4 0 0 1 4.6 2.2a4 4 0 1 0 5.2 5.2Z" /></svg>;
const syncUtObj = (r: any): UserThemeState => ({
  dir: r.dir || "", themes: Array.isArray(r.themes) ? r.themes : [], active: r.active || "",
  has_theme_css: !!r.has_theme_css, has_custom_css: !!r.has_custom_css, transparent: !!r.transparent, transparent_env: !!r.transparent_env,
  frameless_linux: !!r.frameless_linux, frameless_linux_env: !!r.frameless_linux_env, tiling_wm: !!r.tiling_wm, is_linux: !!r.is_linux, template: r.template || "",
});

export function Appearance() {
  const again = useAgain(), theme = useStore((s) => s.theme), scale = useStore((s) => s.scale), sideW = useStore((s) => s.sideW), moves = motion.use(), t = host.themes();
  useEffect(() => { const fn = (window as any).loadExtraThemes; if (typeof fn === "function") void fn().then(() => again()); }, []);
  const [ut, setUt] = useState<UserThemeState | null>(null), [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<{ where: "css" | "transparent" | "frameless"; text: string } | null>(null);

  const syncUt = (r: any) => { if (r?.ok) setUt(syncUtObj(r)); };
  useEffect(() => {
    api("/api/user-theme").then(syncUt, () => {});
    const onLive = (ev: Event) => syncUt((ev as CustomEvent).detail);
    window.addEventListener("usertheme", onLive);
    return () => window.removeEventListener("usertheme", onLive);
  }, []);

  const act = async (body: Record<string, any>, note?: string, where: "css" | "transparent" | "frameless" = "css") => {
    setBusy(true); setSaid(null);
    try {
      const r = await post("/api/user-theme", body);
      if (r?.ok) {
        syncUt(r);
        if (typeof (window as any).__applyUserCss === "function") (window as any).__applyUserCss(r);
        if (note) setSaid({ where, text: note });
      } else if (r?.error) setSaid({ where, text: r.error });
    } catch { setSaid({ where, text: "Could not update theme files." }); }
    setBusy(false);
  };
  const copyTemplate = async () => {
    if (!ut?.template) return;
    try { await navigator.clipboard.writeText(ut.template); setSaid({ where: "css", text: "Copied CSS token template." }); }
    catch { setSaid({ where: "css", text: "Could not copy to clipboard." }); }
  };
  const statusParts = ut ? [ut.has_theme_css && "theme.css active", ut.has_custom_css && "custom.css active"].filter(Boolean) as string[] : [];
  if (ut && !statusParts.length) statusParts.push("No user stylesheets yet");

  const restartToggle = (id: string, inputId: string, find: string, title: string, desc: string, field: "transparent" | "frameless_linux", envKey: "transparent_env" | "frameless_linux_env", envName: string, where: "transparent" | "frameless", restartMsg: string) => (
    <SettingsRow id={id} find={find} title={title} desc={desc} labelFor={inputId}
      ctl={<Switch id={inputId} disabled={busy || !ut || ut[envKey]} on={!!ut?.[field]}
        onChange={on => act({ action: "set", [field]: on }, restartMsg, where)} />}
      after={ut?.[envKey] ? <p class="sub ut-said" role="status">Forced on by {envName}.</p> : said?.where === where ? <p class="sub ut-said" role="status">{said.text}</p> : undefined} />
  );

  return (
    <>
      <Group id="set-palette" title="Color theme" bare act={
        <label class="th-system">Follow system
          <Switch id="th-system" on={theme.mode === "system"} onChange={on => host.setTheme({
            id: theme.id,
            mode: on ? "system" : matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light",
          })} />
        </label>
      }>
        <div class="th-grid" id="th-grid">
          {t && t.ORDER.filter(id => !!t.THEMES[id]).map(id => {
            const on = theme.id === id, name = t.THEMES[id].name;
            return <div key={id} role="group" aria-label={name} class={"th-card" + (on ? " on" : "")} data-theme={id}>
              <div class="th-sws">
                {(["light", "dark"] as const).map(mode => {
                  const picked = on && (theme.mode === mode || theme.mode === "system");
                  const label = name + " " + mode;
                  return <button key={mode} class="th-swb" type="button" data-mode={mode} aria-pressed={picked}
                    aria-label={label} title={label} onClick={() => host.setTheme({ id, mode })}>
                    <span class="th-sw" aria-hidden="true" style={swatchStyle(t.colors(id, mode), mode)} />
                    {picked && <span class="th-badge">{mode === "light" ? SUN : MOON}</span>}
                  </button>;
                })}
              </div>
              <button type="button" class="th-name" aria-pressed={on}
                title={name} onClick={() => host.setTheme({ id, mode: theme.mode })}>{name}</button>
            </div>;
          })}
        </div>
      </Group>
      <Group id="set-side" title="Workspace">
        <SettingsRow id="set-text-size" find="zoom font bigger smaller scale" title="Text size"
          ctl={<div class="scale-row">
            <button class="pill sm" id="sc-down" aria-label="Smaller text" disabled={scale <= 70} onClick={() => host.setScale(scale - 10)}>A&minus;</button>
            <input type="range" id="sc-range" min="70" max="200" step="5" aria-label="Text size" value={scale} onInput={(e) => host.setScale(+(e.target as HTMLInputElement).value)} />
            <button class="pill sm" id="sc-up" aria-label="Larger text" disabled={scale >= 200} onClick={() => host.setScale(scale + 10)}>A+</button>
            <output id="sc-val">{scale + "%"}</output>
            <button class="pill sm" id="sc-reset" disabled={scale === 100} onClick={() => host.setScale(100)}>Reset</button>
          </div>} />
        <SettingsRow id="set-side-width" find="sidebar width resize narrow wide projects list" title="Sidebar width"
          ctl={<Segmented id="side-w-seg" label="Sidebar width" pressed value={sideW} onPick={(w) => setSideW(w, true, true)}
            options={[{ value: MIN, label: "Narrow", data: { "data-w": String(MIN) } }, { value: BASE, label: "Default", data: { "data-w": String(BASE) } }, { value: 320, label: "Wide", data: { "data-w": "320" } }]} />} />
        <SettingsRow id="set-motion" find="animations motion movement reduced effects performance slow lag cpu battery" title="Animations" desc="Off uses the least power. Text and lists then appear at once."
          ctl={<Segmented id="motion-seg" label="Animations" pressed value={moves} onPick={setMotion}
            options={[{ value: "system", label: "System" }, { value: "on", label: "On" }, { value: "off", label: "Off" }]} />} />
        <Fold id="set-rice" title="Custom themes and desktop">
          <div class="sg">
            {ut && ut.themes.length > 0 && (
              <SettingsRow id="set-user-themes" find="custom theme css dotfiles rice matugen pywal wallust" title="Drop-in theme" desc="CSS files found in your themes/ folder. Applied before theme.css."
                after={<div class="ut-picks" role="group" aria-label="Drop-in user themes">
                  <button type="button" class={"pill sm" + (!ut.active ? " on" : "")} aria-pressed={!ut.active ? "true" : "false"} disabled={busy} onClick={() => act({ action: "set", active: "" })}>None</button>
                  {ut.themes.map((item) => <button key={item.id} type="button" class={"pill sm" + (ut.active === item.id ? " on" : "")} aria-pressed={ut.active === item.id ? "true" : "false"} disabled={busy} title={item.file} onClick={() => act({ action: "set", active: item.id })}>{item.name}</button>)}
                </div>} />
            )}
            <SettingsRow id="set-user-css" find="custom css theme.css dotfiles rice matugen pywal wallust hyprland niri" title="Live stylesheets"
              desc="Changes to theme.css and custom.css apply immediately."
              after={<div class="ut-box">
                <div class="ut-meta"><code>{ut ? ut.dir : "~/.config/fridae"}</code><span class="ut-stat">{statusParts.join(" · ")}</span></div>
                <div class="ut-acts">
                  <button type="button" class="pill sm" id="ut-open" disabled={busy} onClick={() => act({ action: "open" })}>Open folder</button>
                  <button type="button" class="pill sm" id="ut-init" disabled={busy} onClick={() => act({ action: "init", open: true }, "Starter theme.css and custom.css ready.")}>{ut?.has_theme_css ? "Ensure templates" : "Create template"}</button>
                  <button type="button" class="pill sm" id="ut-copy" disabled={!ut} onClick={copyTemplate}>Copy tokens</button>
                  <button type="button" class="pill sm" id="ut-reload" disabled={busy} onClick={() => act({ action: "reload" }, "Reloaded.")}>Reload</button>
                </div>
                {said?.where === "css" && <p class="sub ut-said" role="status">{said.text}</p>}
              </div>} />
            {restartToggle("set-transparent", "ut-transparent", "transparent blur glass hyprland niri compositor acrylic mica wallpaper", "Window transparency",
              "Show blur or wallpaper through a translucent theme background. Restart to apply.", "transparent", "transparent_env", "FRIDAE_TRANSPARENT", "transparent", "Restart fridae to apply window transparency.")}
            {ut && (ut.is_linux || ut.tiling_wm || ut.frameless_linux) && restartToggle("set-frameless-linux", "ut-frameless", "frameless titlebar csd decorations hyprland niri sway i3 tiling", "Hide Linux titlebar",
              "Remove window decorations for tiling window managers. Restart to apply.", "frameless_linux", "frameless_linux_env", "FRIDAE_NO_CSD", "frameless", "Restart fridae to apply window decorations.")}
          </div>
        </Fold>
      </Group>
    </>
  );
}
