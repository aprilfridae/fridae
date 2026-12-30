import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

/** Spaces do not change a rule, and the built page drops them. */
const tight = (css: string) => css.replace(/\s+/g, "");

test("Stats activity bars can shrink inside the card once the numbers are hidden", () => {
  for (const file of ["ui/src/usage/usage.css", "ui/app.css"]) {
    const css = tight(readFileSync(file, "utf8"));
    assert.equal(css.includes("minmax(64px,auto)"), false, `${file} still keeps a 64px name column`);
    assert.equal(css.includes("minmax(30px,1fr)"), false, `${file} still keeps a 30px bar column`);
    assert.match(css, /\.ur-rowsli>\*>span:not\(\.ur-bar\)\{[^}]*overflow:hidden[^}]*text-overflow:ellipsis/, `${file} does not ellipsize a long activity name`);
    assert.match(css, /@containerur-side\(max-width:230px\)\{[^}]*grid-template-columns:10pxminmax\(0,/, `${file} no longer hides the numbers in a narrow legend`);
  }
});
