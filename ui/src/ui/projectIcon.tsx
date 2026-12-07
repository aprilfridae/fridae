/* Project icons and monogram/preset/image badge marks shared across the sidebar, switcher, top bar, palette, and inspector. */
import { projectBadge, type ProjectBadge } from "../sidebar/badge";
import type { Project } from "../store";

export const isGame = (p?: Pick<Project, "kind" | "type"> | null) => !!p && (p.kind || p.type) === "game";

export const PROJECT_COLORS = [
  "#27272A", /* graphite */
  "#52525B", /* slate */
  "#D9463E", /* coral */
  "#D97706", /* amber */
  "#10B981", /* emerald */
  "#0D9488", /* teal */
  "#3B82F6", /* cobalt */
  "#6366F1", /* indigo */
  "#8B5CF6", /* violet */
  "#E11D48", /* crimson */
];

export type PresetIcon = { id: string; label: string; paths: any };

export const PROJECT_ICON_PRESETS: PresetIcon[] = [
  { id: "folder", label: "Folder", paths: <path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z" /> },
  { id: "code", label: "Code", paths: <><polyline points="16 18 22 12 16 6" /><polyline points="8 6 2 12 8 18" /></> },
  { id: "terminal", label: "Terminal", paths: <><polyline points="4 17 10 11 4 5" /><line x1="12" x2="20" y1="19" y2="19" /></> },
  { id: "music", label: "Audio / Music", paths: <><path d="M9 18V5l12-2v13" /><circle cx="6" cy="18" r="3" /><circle cx="18" cy="16" r="3" /></> },
  { id: "sliders", label: "Synth / Mix", paths: <><line x1="4" x2="4" y1="21" y2="14" /><line x1="4" x2="4" y1="10" y2="3" /><line x1="12" x2="12" y1="21" y2="12" /><line x1="12" x2="12" y1="8" y2="3" /><line x1="20" x2="20" y1="21" y2="16" /><line x1="20" x2="20" y1="12" y2="3" /><line x1="2" x2="6" y1="14" y2="14" /><line x1="10" x2="14" y1="8" y2="8" /><line x1="18" x2="22" y1="16" y2="16" /></> },
  { id: "headphones", label: "Sound", paths: <><path d="M3 14h3a2 2 0 0 1 2 2v3a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-7a9 9 0 0 1 18 0v7a2 2 0 0 1-2 2h-1a2 2 0 0 1-2-2v-3a2 2 0 0 1 2-2h3" /></> },
  { id: "gamepad", label: "Game", paths: <><line x1="6" x2="10" y1="11" y2="11" /><line x1="8" x2="8" y1="9" y2="13" /><line x1="15" x2="15.01" y1="12" y2="12" /><line x1="18" x2="18.01" y1="10" y2="10" /><path d="M17.32 5H6.68a4 4 0 0 0-3.978 3.59c-.006.052-.01.101-.017.152C2.604 9.416 2 14.456 2 16a3 3 0 0 0 3 3c1 0 1.5-.5 2-1l1.414-1.414A2 2 0 0 1 9.828 16h4.344a2 2 0 0 1 1.414.586L17 18c.5.5 1 1 2 1a3 3 0 0 0 3-3c0-1.545-.604-6.584-.685-7.258-.007-.05-.011-.1-.017-.151A4 4 0 0 0 17.32 5z" /></> },
  { id: "globe", label: "Web", paths: <><circle cx="12" cy="12" r="10" /><path d="M12 2a14.5 14.5 0 0 0 0 20 14.5 14.5 0 0 0 0-20" /><path d="M2 12h20" /></> },
  { id: "cpu", label: "Compute", paths: <><rect width="16" height="16" x="4" y="4" rx="2" /><rect width="6" height="6" x="9" y="9" rx="1" /><path d="M15 2v2M15 20v2M2 15h2M2 9h2M20 15h2M20 9h2M9 2v2M9 20v2" /></> },
  { id: "flask", label: "Notebook / Lab", paths: <><path d="M10 2v7.31" /><path d="M14 9.3V1.99" /><path d="M8.5 2h7" /><path d="M14 9.3a6.5 6.5 0 1 1-4 0" /><path d="M5.52 16h12.96" /></> },
  { id: "palette", label: "Design", paths: <><circle cx="13.5" cy="6.5" r=".5" fill="currentColor" /><circle cx="17.5" cy="10.5" r=".5" fill="currentColor" /><circle cx="8.5" cy="7.5" r=".5" fill="currentColor" /><circle cx="6.5" cy="12.5" r=".5" fill="currentColor" /><path d="M12 2C6.5 2 2 6.5 2 12s4.5 10 10 10c.926 0 1.648-.746 1.648-1.688 0-.437-.18-.835-.437-1.125-.29-.289-.438-.652-.438-1.125a1.64 1.64 0 0 1 1.668-1.668h1.996c3.051 0 5.555-2.503 5.555-5.554C21.965 6.012 17.461 2 12 2z" /></> },
  { id: "layers", label: "Layers", paths: <><path d="m12.83 2.18a2 2 0 0 0-1.66 0L2.6 6.08a1 1 0 0 0 0 1.83l8.58 3.91a2 2 0 0 0 1.66 0l8.58-3.9a1 1 0 0 0 0-1.83Z" /><path d="m22 17.65-9.17 4.16a2 2 0 0 1-1.66 0L2 17.65" /><path d="m22 12.65-9.17 4.16a2 2 0 0 1-1.66 0L2 12.65" /></> },
  { id: "database", label: "Data", paths: <><ellipse cx="12" cy="5" rx="9" ry="3" /><path d="M3 5V19A9 3 0 0 0 21 19V5" /><path d="M3 12A9 3 0 0 0 21 12" /></> },
  { id: "server", label: "Server", paths: <><rect width="20" height="8" x="2" y="2" rx="2" ry="2" /><rect width="20" height="8" x="2" y="14" rx="2" ry="2" /><line x1="6" x2="6.01" y1="6" y2="6" /><line x1="6" x2="6.01" y1="18" y2="18" /></> },
  { id: "rocket", label: "Launch", paths: <><path d="M4.5 16.5c-1.5 1.26-2 5-2 5s3.74-.5 5-2c.71-.84.7-2.13-.09-2.91a2.18 2.18 0 0 0-2.91-.09z" /><path d="m12 15-3-3a22 22 0 0 1 2-3.95A12.88 12.88 0 0 1 22 2c0 2.72-.78 7.5-6 11a22.35 22.35 0 0 1-4 2z" /><path d="M9 12H4s.55-3.03 2-4c1.62-1.08 5 0 5 0" /><path d="M12 15v5s3.03-.55 4-2c1.08-1.62 0-5 0-5" /></> },
  { id: "wrench", label: "Tools", paths: <><path d="M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z" /></> },
  { id: "book", label: "Docs / Notes", paths: <><path d="M4 19.5v-15A2.5 2.5 0 0 1 6.5 2H20v20H6.5a2.5 2.5 0 0 1 0-5H20" /></> },
  { id: "camera", label: "Media", paths: <><path d="M14.5 4h-5L7 7H4a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2V9a2 2 0 0 0-2-2h-3l-2.5-3z" /><circle cx="12" cy="13" r="3" /></> },
  { id: "box", label: "Package", paths: <><path d="M21 8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16Z" /><path d="m3.3 7 8.7 5 8.7-5" /><path d="M12 22V12" /></> },
  { id: "zap", label: "Automation", paths: <><path d="M4 14a1 1 0 0 1-.78-1.63l9.9-10.2a.5.5 0 0 1 .86.46l-1.92 6.02A1 1 0 0 0 13 10h7a1 1 0 0 1 .78 1.63l-9.9 10.2a.5.5 0 0 1-.86-.46l1.92-6.02A1 1 0 0 0 11 14z" /></> },
];

const PRESET_MAP = new Map(PROJECT_ICON_PRESETS.map((p) => [p.id, p]));

export function PresetGlyph({ id, size = 12 }: { id: string; size?: number }) {
  const hit = PRESET_MAP.get(id) || PROJECT_ICON_PRESETS[0];
  return (
    <svg aria-hidden="true" width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round">
      {hit.paths}
    </svg>
  );
}

const GLYPH_PX = { xs: 10, base: 10, sm: 11, md: 13, lg: 16, xl: 20 } as const;

export function ProjectBadgeMark({ badge, size }: { badge: ProjectBadge; size?: "xs" | "sm" | "md" | "lg" | "xl" }) {
  const cls = "t3-badge" + (size ? " " + size : "");
  const icon = badge.icon || "";
  if (icon.startsWith("data:image/")) {
    return (
      <span class={cls + " img"} aria-hidden="true">
        <img src={icon} alt="" />
      </span>
    );
  }
  if (icon.startsWith("preset:")) {
    const px = GLYPH_PX[size || "base"];
    return (
      <span class={cls + " preset"} style={{ background: badge.bg }} aria-hidden="true">
        <PresetGlyph id={icon.slice(7)} size={px} />
      </span>
    );
  }
  return (
    <span class={cls} style={{ background: badge.bg }} aria-hidden="true">
      {badge.initials}
    </span>
  );
}

export function ProjectIcon({ game, icon, color, name, w = 1.3 }: { game?: boolean; icon?: string; color?: string; name?: string; w?: number }) {
  if (icon || color) {
    return <ProjectBadgeMark badge={projectBadge(name, icon, color)} />;
  }
  if (!game) return (
    <svg aria-hidden="true" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width={w} stroke-linejoin="round">
      <path d="M2 4.5A1.5 1.5 0 0 1 3.5 3h2.6l1.5 1.6h4.9A1.5 1.5 0 0 1 14 6.1v5.4a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 2 11.5z" />
    </svg>
  );
  /* the controller: its body with two handles, a cross on the left, two buttons on the right */
  return (
    <svg aria-hidden="true" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width={w} stroke-linejoin="round" stroke-linecap="round">
      <path d="M5 4h6a3 3 0 0 1 2.93 2.36l.83 3.86a1.6 1.6 0 0 1-2.76 1.38L10.2 9.8H5.8l-1.8 1.8a1.6 1.6 0 0 1-2.76-1.38l.83-3.86A3 3 0 0 1 5 4z" />
      <path d="M4.9 5.9v2.4M3.7 7.1h2.4" />
      <circle cx="10.5" cy="6.4" r="0.7" fill="currentColor" stroke="none" />
      <circle cx="11.9" cy="7.8" r="0.7" fill="currentColor" stroke="none" />
    </svg>
  );
}

/* Safely rasterize any dropped/selected image (including SVG) into a crisp square 128x128 PNG/WebP data URL under 128 KB. */
export async function imageFileToIconDataUrl(file: File): Promise<string> {
  if (!file || (!file.type.startsWith("image/") && !/\.(png|jpe?g|webp|gif|svg)$/i.test(file.name))) {
    throw new Error("Choose an image file (PNG, JPG, WebP, GIF, or SVG).");
  }
  if (file.size > 10 * 1024 * 1024) {
    throw new Error("Image is too large (max 10 MB).");
  }
  const url = URL.createObjectURL(file);
  try {
    const img = await new Promise<HTMLImageElement>((resolve, reject) => {
      const el = new Image();
      el.onload = () => resolve(el);
      el.onerror = () => reject(new Error("Could not read that image."));
      el.src = url;
    });
    const size = 128;
    const canvas = document.createElement("canvas");
    canvas.width = size;
    canvas.height = size;
    const ctx = canvas.getContext("2d");
    if (!ctx) throw new Error("Canvas is not available.");
    const sw = img.naturalWidth || size;
    const sh = img.naturalHeight || size;
    const scale = Math.max(size / sw, size / sh);
    const dw = sw * scale;
    const dh = sh * scale;
    ctx.drawImage(img, (size - dw) / 2, (size - dh) / 2, dw, dh);
    let data = canvas.toDataURL("image/png");
    if (data.length > 96_000) data = canvas.toDataURL("image/webp", 0.88);
    if (data.length > 125_000) data = canvas.toDataURL("image/jpeg", 0.84);
    if (!data.startsWith("data:image/")) throw new Error("Could not encode icon image.");
    return data;
  } finally {
    URL.revokeObjectURL(url);
  }
}
