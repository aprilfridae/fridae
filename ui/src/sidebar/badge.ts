const BADGE_PALETTE = [
  "#D9463E", "#3B82F6", "#10B981", "#D97706",
  "#8B5CF6", "#E11D48", "#0D9488", "#6366F1",
];

export type ProjectBadge = { initials: string; bg: string };

export function projectBadge(name?: string | null): ProjectBadge {
  const clean = (name || "").trim();
  if (!clean) return { initials: "—", bg: "#52525B" };
  const words = clean.split(/[\s._\-/]+/).filter(Boolean);
  const raw = words.length >= 2
    ? (words[0][0] || "") + (words[1][0] || "")
    : clean.replace(/[^a-zA-Z0-9]/g, "").slice(0, 2) || clean.slice(0, 2);
  let h = 2166136261;
  for (const ch of clean.toLowerCase()) h = Math.imul(h ^ ch.charCodeAt(0), 16777619);
  return { initials: raw.toUpperCase() || "PR", bg: BADGE_PALETTE[Math.abs(h) % BADGE_PALETTE.length] };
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
