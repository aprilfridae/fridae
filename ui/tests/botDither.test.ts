import assert from "node:assert/strict";
import test from "node:test";
import { dotAt, dotsAcross } from "../src/ui/botDither";

test("a face is lit from the upper left, plain where the eyes are, and dark at the lower right", () => {
  for (const size of [22, 32, 76]) {
    const n = dotsAcross(size), share = (want: number, x0: number, y0: number) => { let k = 0, all = 0; for (let y = 0; y < n / 4; y++) for (let x = 0; x < n / 4; x++) { all++; if (dotAt(Math.floor(x0 * n) + x, Math.floor(y0 * n) + y, n) === want) k++; } return k / all; };
    assert.ok(share(1, 0.2, 0.15) > 0.4, `light at ${size}`);
    assert.ok(share(-1, 0.65, 0.65) > 0.3, `dark at ${size}`);
    assert.ok(share(-1, 0.2, 0.15) === 0 && share(1, 0.65, 0.65) === 0);
  }
  assert.equal(dotsAcross(32), 32); assert.equal(dotsAcross(76), 38);
});
