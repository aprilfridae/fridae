/* A sign-in link for another browser, made on the server's own page. As with a link made on a paired desktop
   (remote/webLogin.ts), the secret is made here and only its digest is sent. A page over plain http has no SubtleCrypto,
   so the digest is worked out here too. */
import { post } from "../util";

const K = new Uint32Array(64), H0 = new Uint32Array(8);
/* the constants are the first bits of the primes' roots (FIPS 180-4) */
for (let n = 2, i = 0; i < 64; n++) {
  let prime = true;
  for (let d = 2; d * d <= n; d++) if (n % d === 0) { prime = false; break; }
  if (!prime) continue;
  const part = (x: number) => ((x - Math.floor(x)) * 2 ** 32) >>> 0;
  if (i < 8) H0[i] = part(Math.sqrt(n));
  K[i++] = part(Math.cbrt(n));
}
const turn = (x: number, n: number) => (x >>> n) | (x << (32 - n));

export function sha256(text: string): string {
  const bytes = new TextEncoder().encode(text), blocks = ((bytes.length + 8) >> 6) + 1, data = new DataView(new ArrayBuffer(blocks * 64));
  bytes.forEach((b, i) => data.setUint8(i, b));
  data.setUint8(bytes.length, 0x80);
  data.setUint32(blocks * 64 - 4, bytes.length * 8);
  const h = Uint32Array.from(H0), w = new Uint32Array(64);
  for (let at = 0; at < blocks * 64; at += 64) {
    for (let i = 0; i < 16; i++) w[i] = data.getUint32(at + i * 4);
    for (let i = 16; i < 64; i++) {
      const a = w[i - 15], b = w[i - 2];
      w[i] = w[i - 16] + (turn(a, 7) ^ turn(a, 18) ^ (a >>> 3)) + w[i - 7] + (turn(b, 17) ^ turn(b, 19) ^ (b >>> 10));
    }
    let [a, b, c, d, e, f, g, x] = h;
    for (let i = 0; i < 64; i++) {
      const t = (x + (turn(e, 6) ^ turn(e, 11) ^ turn(e, 25)) + ((e & f) ^ (~e & g)) + K[i] + w[i]) | 0;
      const u = ((turn(a, 2) ^ turn(a, 13) ^ turn(a, 22)) + ((a & b) ^ (a & c) ^ (b & c))) | 0;
      x = g; g = f; f = e; e = (d + t) | 0; d = c; c = b; b = a; a = (t + u) | 0;
    }
    [a, b, c, d, e, f, g, x].forEach((v, i) => { h[i] += v; });
  }
  return Array.from(h, (v) => v.toString(16).padStart(8, "0")).join("");
}

/** The link, to the address this page is at, and how many minutes it lasts. */
export async function makeLink(origin = location.origin): Promise<{ link: string; minutes: number } | { error: string }> {
  const secret = Array.from(crypto.getRandomValues(new Uint8Array(32)), (b) => b.toString(16).padStart(2, "0")).join("");
  const r = await post("/api/web-grant", { digest: sha256(secret) }).catch(() => null);
  return r?.ok ? { link: `${origin}/web-login#${secret}`, minutes: Number(r.minutes) || 5 } : { error: r?.error || "Could not reach the server." };
}
