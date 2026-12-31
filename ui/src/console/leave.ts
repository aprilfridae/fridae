/* From the server's page to the app beside it, at a chat or a page of its settings. The app asks for it once, as it starts. */
type Ask = { chat?: string; settings?: string };
const KEY = "fridae_open_at";

export function toChat(ask?: Ask) {
  try { if (ask) sessionStorage.setItem(KEY, JSON.stringify(ask)); else sessionStorage.removeItem(KEY); } catch {}
  location.assign("/chat");
}
export function askedAt(): Ask | null {
  try {
    const ask = JSON.parse(sessionStorage.getItem(KEY) || "null");
    sessionStorage.removeItem(KEY);
    return ask && typeof ask === "object" ? ask : null;
  } catch { return null; }
}
