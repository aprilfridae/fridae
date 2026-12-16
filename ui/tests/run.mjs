// Run all UI tests (bundles .test.ts via esbuild with Preact/DOM shims, then executes node --test).
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const uiDir = path.dirname(here);
const rootDir = path.dirname(uiDir);
const esbuild = process.env.ESBUILD || "esbuild";

const banner = [
  'globalThis.location={search:"",hash:"",pathname:"/",href:"http://localhost/"};',
  "globalThis.window=globalThis;globalThis.addEventListener=()=>{};globalThis.removeEventListener=()=>{};",
  "globalThis.matchMedia=()=>({matches:false,addEventListener:()=>{}});",
  "globalThis.localStorage={getItem:()=>null,setItem:()=>{},removeItem:()=>{}};",
  "globalThis.sessionStorage=globalThis.localStorage;",
  'globalThis.document={head:{appendChild(){}},body:{classList:{contains:()=>false}},documentElement:{classList:{toggle:()=>{},add:()=>{},remove:()=>{}},dataset:{},style:{setProperty:()=>{}}},hidden:false,createElement:()=>({style:{},classList:{add:()=>{}},setAttribute:()=>{}}),querySelector:()=>null,querySelectorAll:()=>[],getElementById:()=>null,addEventListener:()=>{}};',
].join("");

const files = fs.readdirSync(here).sort();
const tsTests = files.filter((f) => f.endsWith(".test.ts")).map((f) => path.join(here, f));
const mjsTests = files.filter((f) => f.endsWith(".test.mjs")).map((f) => path.join(here, f));
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "fridae-ui-tests-"));

try {
  const targets = [];
  for (const file of tsTests) {
    const out = path.join(tmp, path.basename(file, ".ts") + ".mjs");
    const r = spawnSync(
      esbuild,
      [
        file,
        "--bundle",
        "--platform=node",
        "--format=esm",
        "--log-level=warning",
        `--outfile=${out}`,
        `--alias:preact=${path.join(uiDir, "vendor/preact")}`,
        `--alias:preact/hooks=${path.join(uiDir, "vendor/preact/hooks")}`,
        `--alias:preact/jsx-runtime=${path.join(uiDir, "vendor/preact/jsx-runtime")}`,
        `--banner:js=${banner}`,
      ],
      { cwd: rootDir, encoding: "utf8" },
    );
    if (r.status !== 0) {
      if (r.stdout) process.stdout.write(r.stdout);
      if (r.stderr) process.stderr.write(r.stderr);
      process.exit(r.status ?? 1);
    }
    targets.push(out);
  }
  targets.push(...mjsTests);
  const run = spawnSync(process.execPath, ["--test", ...targets], { cwd: rootDir, stdio: "inherit" });
  process.exit(run.status ?? 1);
} finally {
  fs.rmSync(tmp, { recursive: true, force: true });
}
