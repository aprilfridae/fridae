/* The services a short can be posted to: their marks, shared by Stats, the Shorts panel and Settings › Connections. */
const PATHS: Record<string, string> = {
  youtube: "M8 3.2c-2.4 0-4.4.1-5.3.35A1.9 1.9 0 0 0 1.35 4.9C1.1 5.8 1 6.9 1 8s.1 2.2.35 3.1c.17.66.69 1.18 1.35 1.35.9.25 2.9.35 5.3.35s4.4-.1 5.3-.35a1.9 1.9 0 0 0 1.35-1.35C14.9 10.2 15 9.1 15 8s-.1-2.2-.35-3.1a1.9 1.9 0 0 0-1.35-1.35C12.4 3.3 10.4 3.2 8 3.2zM6.6 5.9l3.7 2.1-3.7 2.1z",
  instagram: "M5 1.5h6A3.5 3.5 0 0 1 14.5 5v6a3.5 3.5 0 0 1-3.5 3.5H5A3.5 3.5 0 0 1 1.5 11V5A3.5 3.5 0 0 1 5 1.5zM5 3a2 2 0 0 0-2 2v6a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2V5a2 2 0 0 0-2-2zM8 4.9a3.1 3.1 0 1 0 0 6.2 3.1 3.1 0 0 0 0-6.2zM8 6.4a1.6 1.6 0 1 1 0 3.2 1.6 1.6 0 0 1 0-3.2zM11.7 3.5a.8.8 0 1 0 0 1.6.8.8 0 0 0 0-1.6z",
  tiktok: "M10.9 1.5c.2 1.6 1.2 2.8 2.9 3v2.2c-1 .1-2-.2-2.9-.8v4.3c0 2.5-1.9 4.3-4.2 4.3s-4.1-1.8-4.1-4.2c0-2.6 2.2-4.5 4.8-4.1v2.3a1.9 1.9 0 0 0-.9-.1c-1 .1-1.7.9-1.7 1.9 0 1.1.9 1.9 1.9 1.9 1.1 0 1.9-.9 1.9-2V1.5z",
};
export function PlatformIcon({ id, size = 15 }: { id: string; size?: number }) {
  const d = PATHS[id];
  if (!d) return <svg width={size} height={size} viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><circle cx="8" cy="8" r="5" /></svg>;
  return <svg width={size} height={size} viewBox="0 0 16 16" fill="currentColor" fill-rule="evenodd" aria-hidden="true"><path d={d} /></svg>;
}
