/* Project monogram badges & compact T3 Code relative timestamps for the sidebar. */

export const BADGE_PALETTE = [
  "#D9463E", /* coral red */
  "#3B82F6", /* cobalt blue */
  "#10B981", /* emerald */
  "#D97706", /* amber */
  "#8B5CF6", /* violet */
  "#E11D48", /* crimson rose */
  "#0D9488", /* deep teal */
  "#6366F1", /* indigo */
];

export type ProjectBadge = { initials: string; bg: string; icon?: string };

const HEX_COLOR = /^#[0-9a-fA-F]{6}$/;

export function projectBadge(name?: string | null, icon?: string | null, color?: string | null): ProjectBadge {
  const customColor = (color || "").trim();
  const customIcon = (icon || "").trim() || undefined;
  const clean = (name || "").trim();
  if (!clean) return { initials: "—", bg: HEX_COLOR.test(customColor) ? customColor : "#52525B", icon: customIcon };
  const words = clean.split(/[\s._\-/]+/).filter(Boolean);
  let initials = "";
  if (words.length >= 2) {
    initials = (words[0][0] || "") + (words[1][0] || "");
  } else {
    const alnum = clean.replace(/[^a-zA-Z0-9]/g, "");
    initials = (alnum.slice(0, 2) || clean.slice(0, 2));
  }
  initials = initials.toUpperCase() || "PR";

  let bg: string;
  if (HEX_COLOR.test(customColor)) {
    bg = customColor;
  } else {
    let h = 2166136261;
    const low = clean.toLowerCase();
    for (let i = 0; i < low.length; i++) {
      h ^= low.charCodeAt(i);
      h = Math.imul(h, 16777619);
    }
    bg = BADGE_PALETTE[Math.abs(h) % BADGE_PALETTE.length];
  }
  return { initials, bg, icon: customIcon };
}

export function shortAgo(tsSec: number): string {
  if (!tsSec || tsSec <= 0) return "";
  const diff = Math.max(0, Math.floor(Date.now() / 1000 - tsSec));
  if (diff < 60) return "now";
  if (diff < 3600) return `${Math.floor(diff / 60)}m`;
  if (diff < 86400) return `${Math.floor(diff / 3600)}h`;
  if (diff < 86400 * 7) return `${Math.floor(diff / 86400)}d`;
  return new Date(tsSec * 1000).toLocaleDateString(undefined, { month: "short", day: "numeric" });
}
