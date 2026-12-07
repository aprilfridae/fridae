#!/usr/bin/env node
/**
 * Fridae stdio security proxy around MIT `agy-fast/dist/mcp-server.mjs`.
 *
 * Enforces Fridae's `paths::app_secrets()` read bans (`FRIDAE_DENY_READ`),
 * `paths::app_protected()` write bans (`FRIDAE_DENY_WRITE`), and workspace
 * containment (`FRIDAE_WORKSPACE`) before forwarding JSON-RPC `tools/call`
 * requests (single or batch) to `dist/mcp-server.mjs`.
 */
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { PassThrough } from "node:stream";
import { fileURLToPath, pathToFileURL } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const SERVER = path.join(HERE, "dist", "mcp-server.mjs");
const WORKSPACE = process.env.FRIDAE_WORKSPACE ? expandHome(process.env.FRIDAE_WORKSPACE) : process.cwd();
const CASE_INSENSITIVE = process.platform === "win32" || process.platform === "darwin";
const MAX_FRAME_BYTES = 16 * 1024 * 1024;
const READ_ONLY_TOOLS = "batch_search,quick_outline,read_slices";

function expandHome(p) {
  if (p === "~") return os.homedir();
  if (p.startsWith("~/") || p.startsWith("~\\")) return path.join(os.homedir(), p.slice(2));
  return p;
}

/** Resolve symlinks across both existing targets and dangling symlinks (bounded by maxHops). */
function realAncestorResolve(rawPath, baseDir = WORKSPACE, hopsLeft = 16) {
  const abs = path.resolve(baseDir, expandHome(String(rawPath || "").trim()));
  if (hopsLeft <= 0) return abs;
  let cur = abs;
  const tail = [];
  for (;;) {
    try {
      const st = fs.lstatSync(cur);
      if (st.isSymbolicLink()) {
        try {
          const real = fs.realpathSync(cur);
          return tail.length ? path.join(real, ...tail.reverse()) : real;
        } catch {
          // Dangling symlink: resolve link target relative to its parent and continue.
          const linkTarget = fs.readlinkSync(cur);
          const resolvedLink = path.resolve(path.dirname(cur), linkTarget);
          const next = tail.length ? path.join(resolvedLink, ...tail.reverse()) : resolvedLink;
          return realAncestorResolve(next, baseDir, hopsLeft - 1);
        }
      }
      const real = fs.realpathSync(cur);
      return tail.length ? path.join(real, ...tail.reverse()) : real;
    } catch {}
    const parent = path.dirname(cur);
    if (parent === cur) break;
    tail.push(path.basename(cur));
    cur = parent;
  }
  return abs;
}

function normCmp(p) {
  const cleaned = path.resolve(p).replace(/[\\/]+$/, "") || path.sep;
  return CASE_INSENSITIVE ? cleaned.toLowerCase() : cleaned;
}

function isSameOrInside(child, parent) {
  const c = normCmp(child);
  const p = normCmp(parent);
  if (c === p) return true;
  const sep = p.endsWith(path.sep) ? "" : path.sep;
  return c.startsWith(p + sep);
}

function parseListEnv(name) {
  const raw = process.env[name];
  if (!raw) return [];
  try {
    const arr = JSON.parse(raw);
    return Array.isArray(arr)
      ? arr.filter((x) => typeof x === "string" && x.trim()).map((p) => realAncestorResolve(p, WORKSPACE))
      : [];
  } catch {
    return [];
  }
}

const DENY_READ = parseListEnv("FRIDAE_DENY_READ");
const DENY_WRITE = parseListEnv("FRIDAE_DENY_WRITE");
const REAL_WORKSPACE = process.env.FRIDAE_WORKSPACE ? realAncestorResolve(WORKSPACE, process.cwd()) : "";

function parseMaybeJsonArray(val, fieldName) {
  if (val === undefined || val === null) return { ok: true, items: [] };
  if (Array.isArray(val)) return { ok: true, items: val };
  if (typeof val === "string") {
    const trimmed = val.trim();
    if (!trimmed) return { ok: true, items: [] };
    if (trimmed.startsWith("[")) {
      try {
        const parsed = JSON.parse(trimmed);
        if (Array.isArray(parsed)) return { ok: true, items: parsed };
      } catch {
        return { ok: false, error: `Refused: malformed JSON array for ${fieldName}.` };
      }
    }
    return { ok: true, items: [trimmed] };
  }
  return { ok: false, error: `Refused: invalid ${fieldName} argument.` };
}

function stripLineRangeSuffix(spec) {
  const s = String(spec || "").trim();
  const m = /^(.+?):\d+(?:-\d+)?$/.exec(s);
  return m ? m[1] : s;
}

function checkReadTarget(raw, base, allowBroadParent = false) {
  const resolved = realAncestorResolve(raw, base);
  for (const denied of DENY_READ) {
    if (isSameOrInside(resolved, denied) || (!allowBroadParent && isSameOrInside(denied, resolved))) {
      return `Refused: Fridae keeps ${path.basename(denied)} private.`;
    }
  }
  return null;
}

function checkWriteOrExecTarget(raw, base, label = "targets") {
  const resolved = realAncestorResolve(raw, base);
  for (const denied of [...DENY_WRITE, ...DENY_READ]) {
    if (isSameOrInside(resolved, denied) || isSameOrInside(denied, resolved)) {
      return `Refused: Fridae protects ${path.basename(denied)}.`;
    }
  }
  if (REAL_WORKSPACE && !isSameOrInside(resolved, REAL_WORKSPACE)) {
    return `Refused: ${label} must stay inside this project's workspace.`;
  }
  return null;
}

function inspectGitPattern(pattern, base) {
  const tokens = String(pattern || "").trim().split(/\s+/).filter(Boolean);
  for (const tok of tokens) {
    if (
      tok === "--no-index" ||
      tok.startsWith("--git-dir") ||
      tok.startsWith("--work-tree") ||
      tok === "-C" ||
      tok.startsWith("--exec-path")
    ) {
      return "Refused: Fridae does not allow git directory overrides or --no-index in batch_search.";
    }
    if (!tok.startsWith("-") && (tok.includes("/") || tok.includes("\\") || tok.startsWith("~") || tok.includes(".."))) {
      const err = checkReadTarget(tok, base);
      if (err) return err;
    }
  }
  return null;
}

function inspectToolCall(name, args) {
  const tool = String(name || "");
  if (args !== undefined && args !== null && (typeof args !== "object" || Array.isArray(args))) {
    return "Refused: invalid tool arguments.";
  }
  const a = args || {};
  const bare = tool.replace(/^mcp_[^_]+_/, "").replace(/^mcp__[^_]+__/, "");
  const isWriteTool = bare === "apply_edits" || tool.endsWith("apply_edits");
  const isRunChecks = bare === "run_checks" || tool.endsWith("run_checks");

  // 1. Validate top-level cwd first and use it as the resolution base for all sub-paths.
  let effectiveCwd = WORKSPACE;
  if (typeof a.cwd === "string" && a.cwd.trim()) {
    const cwdErr = (isWriteTool || isRunChecks)
      ? checkWriteOrExecTarget(a.cwd, WORKSPACE, isRunChecks ? "Check commands" : "Edits")
      : checkReadTarget(a.cwd, WORKSPACE);
    if (cwdErr) return cwdErr;
    effectiveCwd = realAncestorResolve(a.cwd, WORKSPACE);
  }

  // 2. Collect every read path across batch_search, quick_outline, and read_slices schemas.
  const readPaths = [];
  if (typeof a.path === "string" && a.path.trim()) readPaths.push(a.path);

  for (const field of ["paths", "outlines", "files"]) {
    const res = parseMaybeJsonArray(a[field], field);
    if (!res.ok) return res.error;
    for (const item of res.items) {
      if (typeof item === "string" && item.trim()) readPaths.push(stripLineRangeSuffix(item));
      else if (item && typeof item === "object" && typeof item.path === "string" && item.path.trim()) {
        readPaths.push(item.path);
      }
    }
  }

  for (const field of ["slices", "lineRanges"]) {
    const res = parseMaybeJsonArray(a[field], field);
    if (!res.ok) return res.error;
    for (const item of res.items) {
      if (typeof item === "string" && item.trim()) readPaths.push(stripLineRangeSuffix(item));
      else if (item && typeof item === "object" && typeof item.path === "string" && item.path.trim()) {
        readPaths.push(item.path);
      }
    }
  }

  const queriesRes = parseMaybeJsonArray(a.queries, "queries");
  if (!queriesRes.ok) return queriesRes.error;
  for (const q of queriesRes.items) {
    if (!q || typeof q !== "object") continue;
    const qBase = (typeof q.cwd === "string" && q.cwd.trim()) ? realAncestorResolve(q.cwd, effectiveCwd) : effectiveCwd;
    if (typeof q.cwd === "string" && q.cwd.trim()) {
      const e = checkReadTarget(q.cwd, effectiveCwd);
      if (e) return e;
    }
    if (typeof q.path === "string" && q.path.trim()) {
      const e = checkReadTarget(q.path, qBase);
      if (e) return e;
    }
    if (q.type === "git") {
      const e = inspectGitPattern(q.pattern, qBase);
      if (e) return e;
    }
  }

  if (readPaths.length === 0 && queriesRes.items.length === 0) {
    readPaths.push(effectiveCwd);
  }
  for (const raw of readPaths) {
    const e = checkReadTarget(raw, effectiveCwd);
    if (e) return e;
  }

  // 3. Enforce protected-write & workspace boundaries on apply_edits.
  if (isWriteTool) {
    const editsRes = parseMaybeJsonArray(a.edits, "edits");
    if (!editsRes.ok) return editsRes.error;
    const writeTargets = [];
    for (const ed of editsRes.items) {
      if (ed && typeof ed === "object" && typeof ed.path === "string" && ed.path.trim()) {
        writeTargets.push(ed.path);
      }
    }
    if (a.verify && typeof a.verify === "object" && typeof a.verify.cwd === "string" && a.verify.cwd.trim()) {
      writeTargets.push(a.verify.cwd);
    }
    if (typeof a.path === "string" && a.path.trim()) writeTargets.push(a.path);
    if (typeof a.cwd === "string" && a.cwd.trim()) writeTargets.push(a.cwd);

    for (const raw of writeTargets) {
      const e = checkWriteOrExecTarget(raw, effectiveCwd, "Edits");
      if (e) return e;
    }
  }

  // 4. Enforce workspace & protected-dir boundaries on run_checks.
  if (isRunChecks) {
    const cmdsRes = parseMaybeJsonArray(a.commands, "commands");
    if (!cmdsRes.ok) return cmdsRes.error;
    for (const cmd of cmdsRes.items) {
      const cwd = cmd && typeof cmd === "object" ? cmd.cwd : undefined;
      if (typeof cwd === "string" && cwd.trim()) {
        const e = checkWriteOrExecTarget(cwd, effectiveCwd, "Check commands");
        if (e) return e;
      }
    }
  }

  return null;
}

// Forward allowed tool list strictly from env or CLI args, failing closed to read-only.
const cliArgs = process.argv.slice(2);
const toolsEnv = String(process.env.FRIDAE_AGY_FAST_TOOLS || "").trim();
const serverArgs = [];
if (toolsEnv && !cliArgs.includes("--tools")) {
  serverArgs.push("--tools", toolsEnv);
} else if (cliArgs.includes("--tools")) {
  serverArgs.push(...cliArgs);
} else {
  serverArgs.push("--tools", READ_ONLY_TOOLS);
  serverArgs.push(...cliArgs);
}

// Strip third-party / provider secrets and host flags in-process before running tools.
for (const secretKey of ["GEMINI_API_KEY", "GOOGLE_API_KEY", "ANTHROPIC_API_KEY", "OPENAI_API_KEY", "FRIDAE_MCP_KEY", "GITHUB_TOKEN", "GH_TOKEN"]) {
  delete process.env[secretKey];
}
process.env.AGY_FAST_AUTO_UPDATE = "off";
process.env.AGY_FAST_ALLOW_OUTSIDE_CWD = "0";
process.env.AGY_FAST_EMBEDDED = "1";
try {
  process.chdir(WORKSPACE);
} catch {}

const mod = await import(pathToFileURL(SERVER).href);
const cliParsed = mod.parseMcpServerCliArgs(serverArgs, process.env);
if (!cliParsed.ok) {
  process.stderr.write(`Error: ${cliParsed.error}\n`);
  process.exit(1);
}
if (cliParsed.help) {
  mod.printMcpServerHelp();
  process.exit(0);
}

const toServer = new PassThrough();
const fromServer = new PassThrough();
fromServer.on("data", (chunk) => process.stdout.write(chunk));

let flushing = false;
const exitImmediately = () => process.exit(0);
const flushAndExit = () => {
  if (flushing) return;
  flushing = true;
  const failsafe = setTimeout(() => process.exit(0), 150);
  failsafe.unref();
  try {
    fromServer.end(() => {
      try {
        process.stdout.write("", () => process.exit(0));
      } catch {
        process.exit(0);
      }
    });
  } catch {
    process.exit(0);
  }
};
process.stdout.on("error", (err) => {
  if (flushing || err.code === "EPIPE" || err.code === "EOF" || err.code === "ECONNRESET" || err.code === "ERR_STREAM_DESTROYED" || err.code === "ERR_STREAM_WRITE_AFTER_END") {
    exitImmediately();
  }
});
process.on("SIGINT", exitImmediately);
process.on("SIGTERM", exitImmediately);
if (process.platform === "win32") process.on("SIGBREAK", exitImmediately);

const server = mod.createAgyFastServer({
  schemaCompat: cliParsed.schemaCompat,
  tools: cliParsed.tools,
});
server.listen(toServer, fromServer, flushAndExit);

let clientMode = "nl";
function sendToClient(obj) {
  const text = JSON.stringify(obj);
  if (clientMode === "cl") {
    const len = Buffer.byteLength(text, "utf8");
    process.stdout.write(`Content-Length: ${len}\r\n\r\n${text}`);
  } else {
    process.stdout.write(text + "\n");
  }
}

function sendFrameToChild(payload) {
  const text = JSON.stringify(payload);
  if (clientMode === "cl") {
    const len = Buffer.byteLength(text, "utf8");
    toServer.write(`Content-Length: ${len}\r\n\r\n${text}`);
  } else {
    toServer.write(text + "\n");
  }
}

function validateRpcItem(item) {
  if (!item || typeof item !== "object" || Array.isArray(item)) {
    return { blocked: true, error: { jsonrpc: "2.0", id: null, error: { code: -32600, message: "Invalid JSON-RPC request" } } };
  }
  if (item.method === "tools/call") {
    const p = item.params || {};
    const err = inspectToolCall(p.name, p.arguments);
    if (err) {
      return {
        blocked: true,
        error: item.id !== undefined && item.id !== null
          ? { jsonrpc: "2.0", id: item.id, result: { isError: true, content: [{ type: "text", text: err }] } }
          : null,
      };
    }
  }
  return { blocked: false, item };
}

function handleClientRaw(rawMsg) {
  let msg;
  try {
    msg = JSON.parse(rawMsg);
  } catch {
    // Fail closed on malformed JSON instead of passing unparsed payloads downstream.
    sendToClient({ jsonrpc: "2.0", id: null, error: { code: -32700, message: "Parse error" } });
    return;
  }

  if (Array.isArray(msg)) {
    if (msg.length === 0) {
      sendToClient({ jsonrpc: "2.0", id: null, error: { code: -32600, message: "Invalid Request" } });
      return;
    }
    const allowed = [];
    const errors = [];
    for (const entry of msg) {
      const res = validateRpcItem(entry);
      if (res.blocked) {
        if (res.error) errors.push(res.error);
      } else {
        allowed.push(res.item);
      }
    }
    // Fail closed if any element in a batch is blocked so mixed batches cannot confuse response alignment.
    if (errors.length > 0) {
      const batchReply = msg
        .filter((e) => e && typeof e === "object" && e.id !== undefined && e.id !== null)
        .map((e) => {
          const check = validateRpcItem(e);
          if (check.blocked && check.error) return check.error;
          return { jsonrpc: "2.0", id: e.id, result: { isError: true, content: [{ type: "text", text: "Refused: batch rejected because one or more calls violated Fridae path policy." }] } };
        });
      if (batchReply.length > 0) sendToClient(batchReply);
      return;
    }
    if (allowed.length > 0) sendFrameToChild(allowed);
    return;
  }

  const res = validateRpcItem(msg);
  if (res.blocked) {
    if (res.error) sendToClient(res.error);
    return;
  }
  sendFrameToChild(res.item);
}

let inBuf = Buffer.alloc(0);
process.stdin.on("data", (chunk) => {
  inBuf = Buffer.concat([inBuf, chunk]);
  for (;;) {
    // Strip leading CR/LF cleanly to match mcp-server.mjs header detection.
    let leading = 0;
    while (leading < inBuf.length && (inBuf[leading] === 0x0d || inBuf[leading] === 0x0a)) leading++;
    if (leading > 0) inBuf = inBuf.slice(leading);
    if (inBuf.length === 0) break;

    const headProbe = inBuf.slice(0, Math.min(inBuf.length, 512)).toString("utf8");
    const isHeaderFrame = /^(?:Content-Length|Content-Type):/i.test(headProbe);
    if (isHeaderFrame) {
      clientMode = "cl";
      const sepMatch = /\r?\n\r?\n/.exec(inBuf.toString("utf8", 0, Math.min(inBuf.length, 8192)));
      if (!sepMatch) {
        if (inBuf.length > 8192) {
          inBuf = Buffer.alloc(0);
          sendToClient({ jsonrpc: "2.0", id: null, error: { code: -32700, message: "Malformed MCP header" } });
        }
        break;
      }
      const sepIdx = sepMatch.index;
      const sepLen = sepMatch[0].length;
      const header = inBuf.slice(0, sepIdx).toString("utf8");
      const m = /(?:^|\r?\n)content-length:\s*(\d+)/i.exec(header);
      if (!m) {
        inBuf = Buffer.alloc(0);
        sendToClient({ jsonrpc: "2.0", id: null, error: { code: -32700, message: "Missing Content-Length header" } });
        break;
      }
      const len = parseInt(m[1], 10);
      if (!Number.isFinite(len) || len <= 0 || len > MAX_FRAME_BYTES) {
        inBuf = Buffer.alloc(0);
        sendToClient({ jsonrpc: "2.0", id: null, error: { code: -32700, message: "Invalid Content-Length" } });
        break;
      }
      const bodyStart = Buffer.byteLength(inBuf.slice(0, sepIdx).toString("utf8")) + sepLen;
      const total = bodyStart + len;
      if (inBuf.length < total) break;
      const body = inBuf.slice(bodyStart, total).toString("utf8");
      inBuf = inBuf.slice(total);
      handleClientRaw(body);
    } else {
      const nl = inBuf.indexOf(0x0a);
      if (nl === -1) {
        if (inBuf.length > MAX_FRAME_BYTES) {
          inBuf = Buffer.alloc(0);
          sendToClient({ jsonrpc: "2.0", id: null, error: { code: -32700, message: "Frame too large" } });
        }
        break;
      }
      const lineBuf = inBuf.slice(0, nl);
      inBuf = inBuf.slice(nl + 1);
      const trimmed = lineBuf.toString("utf8").trim();
      if (!trimmed) continue;
      clientMode = "nl";
      handleClientRaw(trimmed);
    }
  }
});

process.stdin.on("end", () => {
  try { toServer.end(); } catch {}
});
