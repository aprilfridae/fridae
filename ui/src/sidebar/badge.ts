import { dayMonth } from "../util";

export const BADGE_PALETTE = [
  "#D9463E", "#3B82F6", "#10B981", "#D97706",
  "#8B5CF6", "#E11D48", "#0D9488", "#6366F1",
];

export type ProjectBadge = { initials: string; bg: string; icon?: string };

const HEX_COLOR = /^#[0-9a-fA-F]{6}$/;

const made = new Map<string, ProjectBadge>();
/** The same object for the same project each time, so a row given one is drawn again only when the badge changed. */
export function projectBadge(name?: string | null, icon?: string | null, color?: string | null): ProjectBadge {
  const key = [name, icon, color].join("\n"), badge = made.get(key) || makeBadge(name, icon, color);
  made.set(key, badge);
  return badge;
}

function makeBadge(name?: string | null, icon?: string | null, color?: string | null): ProjectBadge {
  const customColor = (color || "").trim();
  const customIcon = (icon || "").trim() || undefined;
  const clean = (name || "").trim();
  if (!clean) return { initials: "—", bg: HEX_COLOR.test(customColor) ? customColor : "#52525B", icon: customIcon };
  const words = clean.split(/[\s._\-/]+/).filter(Boolean);
  const raw = words.length >= 2
    ? (words[0][0] || "") + (words[1][0] || "")
    : clean.replace(/[^a-zA-Z0-9]/g, "").slice(0, 2) || clean.slice(0, 2);
  let bg: string;
  if (HEX_COLOR.test(customColor)) {
    bg = customColor;
  } else {
    let h = 2166136261;
    for (const ch of clean.toLowerCase()) h = Math.imul(h ^ ch.charCodeAt(0), 16777619);
    bg = BADGE_PALETTE[Math.abs(h) % BADGE_PALETTE.length];
  }
  return { initials: raw.toUpperCase() || "PR", bg, icon: customIcon };
}

export function shortAgo(tsSec: number): string {
  if (!tsSec || tsSec <= 0) return "";
  const diff = Math.max(0, Math.floor(Date.now() / 1000 - tsSec));
  if (diff < 60) return "now";
  if (diff < 3600) return `${Math.floor(diff / 60)}m`;
  if (diff < 86400) return `${Math.floor(diff / 3600)}h`;
  if (diff < 86400 * 7) return `${Math.floor(diff / 86400)}d`;
  return dayMonth(new Date(tsSec * 1000));
}
