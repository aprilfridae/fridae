import { test } from "node:test";
import assert from "node:assert/strict";

test("the choice kept from last time holds as soon as the page opens", async () => {
  const media = { mediaText: "(prefers-reduced-motion: reduce)" };
  localStorage.getItem = (key: string) => (key === "motion" ? "off" : null);
  Object.assign(document, { styleSheets: [{ cssRules: [{ media, cssRules: [] }] }] });
  const { still } = await import("../src/motion");
  assert.equal(still(), true);
  assert.equal(media.mediaText, "(min-width: 0px)", "in the stylesheets too");
});
