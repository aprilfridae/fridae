// The secret stays on the desktop. Only the digest crosses the paired connection.
export async function createLogin(random: Crypto, register: (digest: string) => Promise<any>): Promise<string> {
  const hex = (bytes: Uint8Array) => Array.from(bytes, b => b.toString(16).padStart(2, "0")).join("");
  const secret = hex(random.getRandomValues(new Uint8Array(32)));
  const digest = await random.subtle.digest("SHA-256", new TextEncoder().encode(secret));
  const result = await register(hex(new Uint8Array(digest)));
  if (!result?.ok || typeof result.origin !== "string") throw Error("Unavailable");
  const url = new URL(result.origin);
  const privateIp = /^(10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.)\d+(\.\d+)*$|^\[f[cd][0-9a-f]{2}:/.test(url.hostname);
  if (url.origin !== result.origin || /^(localhost\.?|127\..*|\[::1\])$/.test(url.hostname) ||
      !(url.protocol === "https:" || (url.protocol === "http:" && privateIp))) throw Error("Invalid server address");
  return url.origin + "/web-login#" + secret;
}
