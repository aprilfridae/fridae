// Render a promo recipe (rbxpromo/recipe.py, versions 1 and 2) to a 1080x1920 H.264/AAC MP4.
//
//   node render.mjs <recipe.json> <out.mp4|-> [--layout <layout.json>] [--still <sec> <out.jpg>]
//
// stdout carries only JSON lines: {"progress":0.42} while rendering, then {"ok":true,"duration":…} — or
// {"ok":false,"error":"…"} with a non-zero exit. Pass "-" as out.mp4 to render only the still.
//
// Clips are never copied. A private HTTP server on 127.0.0.1 (media-server.mjs: per-run token, Host check, CORS only
// for the bundle's own origin) serves exactly the files the recipe names, by index, so paths with spaces, accents or
// drive letters never travel in URLs; @remotion/media's <Video>/<Audio> decode them in the headless browser and read
// only the byte ranges they need.
import {createHash} from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';
import {freePort, serveFiles} from './media-server.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const out = (o) => process.stdout.write(JSON.stringify(o) + '\n');
// keep stdout for JSON: library logging goes to stderr
console.log = console.info = console.warn = (...a) => console.error(...a);

function fail(message) {
  out({ok: false, error: String(message)});
  process.exit(1);
}
process.on('uncaughtException', (e) => fail(e?.message ?? e));
process.on('unhandledRejection', (e) => fail(e?.message ?? e));

// ---------------------------------------------------------------- arguments

function parseArgs(argv) {
  const pos = [];
  const o = {layout: null, still: null};
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === '--layout') o.layout = argv[++i] && path.resolve(argv[i]);
    else if (a === '--preview') o.preview = true;
    else if (a === '--storyboard') o.storyboard = true;
    else if (a === '--still') {
      o.still = {sec: Number(argv[++i]), file: argv[++i]};
      if (!Number.isFinite(o.still.sec) || !o.still.file) fail('--still needs a time in seconds and an output .jpg path.');
      o.still.file = path.resolve(o.still.file);
    } else pos.push(a);
  }
  if (pos.length !== 2) fail('usage: node render.mjs <recipe.json> <out.mp4|-> [--layout <layout.json>] [--still <sec> <out.jpg>]');
  if (pos[1] === '-' && !o.still) fail('Nothing to render: out.mp4 is "-" and no --still was given.');
  return {recipePath: path.resolve(pos[0]), video: pos[1] === '-' ? null : path.resolve(pos[1]), ...o};
}

// ---------------------------------------------------------------- helpers

function hashDir(dirs) {
  const h = createHash('sha256');
  const walk = (d) => {
    for (const name of fs.readdirSync(d).sort()) {
      const p = path.join(d, name);
      const st = fs.statSync(p);
      if (st.isDirectory()) walk(p);
      else h.update(path.relative(ROOT, p) + '\0').update(fs.readFileSync(p)).update('\0');
    }
  };
  dirs.forEach(walk);
  return h.digest('hex').slice(0, 16);
}

/** plan.ts (TypeScript) built with the esbuild that ships with Remotion's bundler, cached by source hash. */
async function loadPlan(hash) {
  const file = path.join(os.tmpdir(), `fridae-promo-plan-${hash}.mjs`);
  if (!fs.existsSync(file)) {
    const esbuild = await import('esbuild');
    await esbuild.build({entryPoints: [path.join(ROOT, 'src', 'plan.ts')], bundle: true, platform: 'node', format: 'esm', outfile: `${file}.${process.pid}.tmp`, logLevel: 'silent'});
    fs.renameSync(`${file}.${process.pid}.tmp`, file);
  }
  return import(pathToFileURL(file).href);
}

async function getBundle(hash, onProgress, localOnly) {
  const dir = path.join(os.tmpdir(), `fridae-promo-bundle-${hash}`);
  if (fs.existsSync(path.join(dir, 'index.html'))) return dir;
  const {bundle} = await import('@remotion/bundler');
  const tmp = dir + '.' + process.pid;
  const serveUrl = await bundle({
    entryPoint: path.join(ROOT, 'src', 'index.ts'),
    publicDir: path.join(ROOT, 'public'),
    outDir: tmp,
    onProgress: (p) => onProgress(p / 100),
  });
  if (localOnly) {
    const html = path.join(serveUrl, 'index.html');
    const csp = "default-src 'self' blob: data: http://127.0.0.1:* http://localhost:*; script-src 'self' 'unsafe-inline' 'unsafe-eval' blob:; style-src 'self' 'unsafe-inline'; object-src 'none'";
    const src = fs.readFileSync(html, 'utf8');
    if (!src.includes('<head>')) throw new Error('Cannot restrict diagram bundle to local media.');
    fs.writeFileSync(html, src.replace('<head>', `<head><meta http-equiv="Content-Security-Policy" content="${csp}">`));
  }
  try {
    fs.renameSync(serveUrl, dir);
    return dir;
  } catch {
    return serveUrl; // another render finished the same bundle first
  }
}

async function probeMedia(file) {
  const {Input, ALL_FORMATS, FilePathSource} = await import('mediabunny');
  const input = new Input({source: new FilePathSource(file), formats: ALL_FORMATS});
  try {
    const v = await input.getPrimaryVideoTrack();
    const a = await input.getPrimaryAudioTrack();
    const duration = await input.computeDuration();
    return {width: v ? v.displayWidth : 0, height: v ? v.displayHeight : 0, hasVideo: !!v, hasAudio: !!a, duration};
  } catch (e) {
    throw new Error(`Could not read ${file}: ${e?.message ?? e}. Is it a video or audio file?`);
  } finally {
    input.dispose();
  }
}

function loadWords(caps, resolve) {
  if (!caps || caps.source === 'none' || caps.words == null) return null;
  let data = caps.words;
  if (typeof data === 'string') {
    const p = resolve(data);
    try {
      data = JSON.parse(fs.readFileSync(p, 'utf8'));
    } catch (e) {
      throw new Error(`Could not read the captions words file ${data}: ${e.message}`);
    }
  }
  if (data && !Array.isArray(data) && Array.isArray(data.words)) data = data.words;
  if (!Array.isArray(data)) throw new Error('captions words must be a list of {text, start, end} (seconds).');
  return data
    .filter((w) => w && typeof w.text === 'string' && Number.isFinite(Number(w.start)) && Number.isFinite(Number(w.end)))
    .map((w) => ({text: w.text, start: Number(w.start), end: Number(w.end)}));
}

// ---------------------------------------------------------------- main

async function main() {
  const args = parseArgs(process.argv.slice(2)); // every path is absolute from here on
  // Remotion finds its headless browser from the working directory (nearest package.json -> node_modules/.remotion);
  // run from the project so it uses the engine's copy instead of downloading one into wherever we were started.
  process.chdir(ROOT);
  let recipe;
  try {
    recipe = JSON.parse(fs.readFileSync(args.recipePath, 'utf8'));
  } catch (e) {
    fail(`Could not read recipe ${args.recipePath}: ${e.message}`);
  }
  if (!recipe || typeof recipe !== 'object' || !Array.isArray(recipe.scenes) || !recipe.scenes.length) fail("The recipe needs a non-empty 'scenes' list.");
  if (recipe.fps !== 30 && recipe.fps !== 60) fail("'fps' must be 30 or 60.");
  const diagram = recipe.version === 2;
  if ((args.preview || args.storyboard) && !diagram) fail('Only original diagrams support preview and storyboard.');
  if (diagram && (recipe.scenes.length !== 1 || !recipe.scenes[0]?.diagram || recipe.audio?.music || recipe.scenes[0].clip))
    fail('Original explainers require a single local diagram and no external media.');
  const base = path.dirname(args.recipePath);
  const resolve = (p) => (path.isAbsolute(p) || path.win32.isAbsolute(p) ? path.resolve(p) : path.resolve(base, p));

  // every file the recipe names must exist; collect them for the media server
  const files = [];
  const need = (p, what) => {
    if (typeof p !== 'string' || !p) fail(`${what} must be a file path.`);
    const abs = resolve(p);
    if (!fs.existsSync(abs) || !fs.statSync(abs).isFile()) fail(`${what} file not found: ${p}`);
    if (!files.includes(abs)) files.push(abs);
  };
  recipe.scenes.forEach((s, i) => s && 'clip' in s && need(s.clip, `scene ${i}: clip`));
  for (const key of ['music', 'voice']) if (recipe.audio?.[key] != null) need(recipe.audio[key], `audio ${key}`);
  const words = loadWords(recipe.captions, resolve);

  const hash = (diagram ? 'local-' : '') + hashDir([path.join(ROOT, 'src'), path.join(ROOT, 'public'), path.join(ROOT, 'scripts')]);
  const plan = await loadPlan(hash);
  // Remotion's bundle server gets a port chosen here, so the media server can allow exactly its origin
  const port = await freePort();
  const {server, url} = await serveFiles(files, {allowOrigins: [`http://localhost:${port}`, `http://127.0.0.1:${port}`]});
  try {
    const media = {};
    for (const [i, f] of files.entries()) media[f] = {...(await probeMedia(f)), url: url(i)};
    recipe.scenes.forEach((s, i) => {
      if (s && 'clip' in s) {
        const m = media[resolve(s.clip)];
        if (Number(s.out) > m.duration + 0.05)
          fail(`scene ${i}: 'out' is ${s.out} s but ${s.clip} is only ${m.duration.toFixed(2)} s long.`);
      }
    });
    let built;
    try {
      built = plan.buildPlan(recipe, media, resolve, words);
    } catch (e) {
      fail(e.message);
    }
    const {props, layout, duration} = built;
    if (args.layout) {
      fs.mkdirSync(path.dirname(args.layout), {recursive: true});
      fs.writeFileSync(args.layout, JSON.stringify(layout, null, 1));
    }

    let last = -1;
    const progress = (v) => {
      const p = Math.min(1, Math.max(0, Math.round(v * 100) / 100));
      if (p > last) {
        last = p;
        out({progress: p});
      }
    };
    progress(0);
    const serveUrl = await getBundle(hash, (p) => progress(p * 0.1), diagram);
    const measurements = new Map();
    const options = {};
    if (diagram) {
      // Pin the browser installed by Setup. Never download anything as a side effect of a render.
      const browsers = path.join(ROOT, 'node_modules', '.remotion', 'chrome-headless-shell');
      const exe = process.platform === 'win32' ? 'chrome-headless-shell.exe' : 'chrome-headless-shell';
      const local = fs.readdirSync(browsers, {recursive: true}).find((f) => path.basename(f) === exe);
      if (!local) throw new Error('Install the local Shorts browser in Setup.');
      options.browserExecutable = path.join(browsers, local);
      options.scale = args.preview ? 1 / 3 : 1;
      options.onBrowserLog = ({text}) => {
        const rows = plan.parseDiagramBounds(text);
        for (const row of rows ?? []) measurements.set(row.from + '/' + row.id, row);
      };
    }
    const {selectComposition, renderMedia, renderStill} = await import('@remotion/renderer');
    const composition = await selectComposition({browserExecutable: options.browserExecutable, serveUrl, id: 'Promo', inputProps: props, logLevel: 'error', port});
    if (args.video) {
      fs.mkdirSync(path.dirname(args.video), {recursive: true});
      await renderMedia({
        ...options,
        ...(diagram ? {concurrency: 1, offthreadVideoCacheSizeInBytes: 64 * 1024 * 1024} : {}),
        serveUrl,
        composition,
        inputProps: props,
        codec: 'h264',
        audioCodec: 'aac',
        crf: 18,
        pixelFormat: 'yuv420p',
        enforceAudioTrack: true, // silent recipes still get an AAC track
        outputLocation: args.video,
        overwrite: true,
        logLevel: 'error',
        port,
        onProgress: ({progress: p}) => progress(0.1 + p * (args.still ? 0.85 : 0.9)),
      });
    }
    if (args.still) {
      const file = args.still.file;
      fs.mkdirSync(path.dirname(file), {recursive: true});
      const frame = Math.min(composition.durationInFrames - 1, Math.max(0, Math.round(args.still.sec * props.fps)));
      const still = {...options, serveUrl, composition, inputProps: props, imageFormat: 'jpeg', jpegQuality: 90, overwrite: true, logLevel: 'error', port};
      if (args.storyboard) {
        const {openBrowser} = await import('@remotion/renderer');
        const browser = await openBrowser('chrome', {browserExecutable: options.browserExecutable, logLevel: 'error'});
        try {
          const beats = recipe.scenes[0].diagram.beats;
          for (const [i, b] of beats.entries()) {
            await renderStill({...still, puppeteerInstance: browser, frame: b.cueFrame, output: path.join(path.dirname(file), 'beat-' + i + '.jpg')});
            progress(.1 + .85 * (i + 1) / beats.length);
          }
          fs.copyFileSync(path.join(path.dirname(file), 'beat-0.jpg'), file);
        } finally {
          await browser.close({silent: true});
        }
      } else {
        await renderStill({...still, frame, output: file});
      }
    }
    if (diagram && args.layout) {
      if (!measurements.size) throw new Error('No diagram measurements received. Check the SVG stage and fonts.');
      layout.push(...measurements.values());
      layout.sort((a,b) => a.from - b.from);
      fs.writeFileSync(args.layout, JSON.stringify(layout));
    }
    progress(1);
    out({ok: true, duration: Math.round(duration * 1000) / 1000, video: args.video, still: args.still ? args.still.file : null, layout: args.layout});
  } finally {
    server.close();
  }
}

main().then(
  () => process.exit(0),
  (e) => fail(e?.message ?? e),
);
