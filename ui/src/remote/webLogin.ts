export class LoginError extends Error {}
const setup = "Set FRIDAE_WEB_LOGIN_ORIGIN on the server to its allowed HTTPS or trusted LAN address.";

// The secret stays on the desktop. Only the digest crosses the paired connection.
export async function createLogin(random: Crypto, register: (digest: string) => Promise<any>): Promise<string> {
  const hex = (bytes: Uint8Array) => Array.from(bytes, b => b.toString(16).padStart(2, "0")).join("");
  const secret = hex(random.getRandomValues(new Uint8Array(32)));
  const digest = await random.subtle.digest("SHA-256", new TextEncoder().encode(secret));
  const result = await register(hex(new Uint8Array(digest)));
  if (!result?.ok) {
    const why = String(result?.error || "");
    if (why.includes("FRIDAE_WEB_LOGIN_ORIGIN")) throw new LoginError(setup);
    if (why.includes("outstanding")) throw new LoginError("Wait for an existing link to expire.");
    if (why.includes("Too many")) throw new LoginError("Too many requests. Try again in a minute.");
    if (why.includes("offline")) throw new LoginError("The server is offline.");
    if (why.includes("unavailable")) throw new LoginError("Enable the web UI on the server.");
    throw new LoginError("Could not request a login link. Check pairing and server version.");
  }
  if (typeof result.origin !== "string") throw new LoginError(setup);
  let url: URL;
  try { url = new URL(result.origin); } catch { throw new LoginError(setup); }
  const privateIp = /^(10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.)\d+(\.\d+)*$|^\[f[cd][0-9a-f]{2}:/.test(url.hostname);
  if (url.origin !== result.origin || /^(localhost\.?|127\..*|\[::1\])$/.test(url.hostname) ||
      !(url.protocol === "https:" || (url.protocol === "http:" && privateIp))) throw new LoginError(setup);
  return url.origin + "/web-login#" + secret;
}
