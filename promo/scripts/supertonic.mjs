// Supertonic 3, int8. Native sherpa-onnx on CPU. No text leaves this process.
// Install with node scripts/supertonic.mjs --install, then use --serve (JSONL).
import {createHash} from 'node:crypto';
import {createWriteStream, readFileSync, existsSync, mkdirSync, mkdtempSync, renameSync, rmSync, statSync} from 'node:fs';
import {spawnSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';
import {dirname, join, resolve} from 'node:path';
import {createInterface} from 'node:readline';
import {pipeline} from 'node:stream/promises';
import {Transform} from 'node:stream';

const {pack, bytes: archiveSize, sha256: digest, sizes} =
  JSON.parse(readFileSync(new URL('./supertonic-pack.json', import.meta.url), 'utf8'));
const progress = (step, fraction) => console.log(JSON.stringify({step, fraction}));
const base = process.env.FRIDAE_VOICE_DIR || fileURLToPath(new URL('../../voices', import.meta.url));
const root = join(base, pack);
const files = {
  durationPredictor: 'duration_predictor.int8.onnx', textEncoder: 'text_encoder.int8.onnx',
  vectorEstimator: 'vector_estimator.int8.onnx', vocoder: 'vocoder.int8.onnx',
  ttsJson: 'tts.json', unicodeIndexer: 'unicode_indexer.bin', voiceStyle: 'voice.bin',
};
export const present = dir => Object.values(files).every(name => {
  const info = statSync(join(dir, name), {throwIfNoEntry:false});
  return info?.isFile() && info.size === sizes[name];
});

async function install() {
  if (present(root)) return;
  mkdirSync(base, {recursive:true});
  const temp = mkdtempSync(join(base, '.voice-'));
  try {
    const archive = join(temp, 'pack.tar.bz2');
    const url = 'https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/' + pack + '.tar.bz2';
    const response = await fetch(url, {signal:AbortSignal.timeout(300000)});
    if (!response.ok) throw Error('Voice download failed (' + response.status + ')');
    const hash = createHash('sha256');
    let bytes = 0, next = 0;
    progress('download', 0);
    await pipeline(response.body, new Transform({transform(chunk, enc, cb) {
      bytes += chunk.length;
      if (bytes > archiveSize) return cb(Error('Unexpected voice download size'));
      if (bytes >= next) {
        progress('download', bytes / archiveSize);
        next = bytes + 2**21;
      }
      hash.update(chunk);
      cb(null, chunk);
    }}), createWriteStream(archive));
    if (hash.digest('hex') !== digest) throw Error('Voice download checksum failed');
    progress('download', 1);
    progress('unpack', 0);
    const tar = spawnSync('tar', ['-xjf', archive, '-C', temp], {timeout:120000,windowsHide:true});
    if (tar.status !== 0 || !present(join(temp, pack))) throw Error('Could not unpack Supertonic. Check tar and disk space.');
    if (present(root)) return;
    if (existsSync(root)) renameSync(root, join(temp, 'incomplete'));
    try {
      renameSync(join(temp, pack), root);
    } catch (error) {
      if (!existsSync(root) && existsSync(join(temp, 'incomplete'))) renameSync(join(temp, 'incomplete'), root);
      throw error;
    }
    progress('unpack', 1);
  } finally {
    rmSync(temp, {recursive:true,force:true});
  }
}

export function splitSpeech(text) {
  if (typeof text !== 'string' || !/[\p{L}\p{N}]/u.test(text) || Array.from(text).length > 4000)
    throw Error('Use 1–4000 characters of speech.');
  const chunks = [];
  for (let s of text.replace(/\s+/g,' ').split(/(<p:(?:200|500|900)>)/)) {
    s = s.trim();
    if (/^<p:\d+>$/.test(s)) {
      chunks.push(Number(s.slice(3,-1)));
      continue;
    }
    while (s.length > 220) {
      const at = Math.max(...['. ', '? ', '! ', ', '].map(x=>s.lastIndexOf(x,218)));
      const cut = at >= 70 ? at + 1 : s.lastIndexOf(' ',220);
      if (cut < 1) throw Error('Break up very long words before speaking.');
      chunks.push(s.slice(0,cut));
      s = s.slice(cut).trim();
    }
    if (s) chunks.push(s);
  }
  if (!chunks.some(c => typeof c === 'string' && /[\p{L}\p{N}]/u.test(c))) throw Error('Enter words to speak.');
  if (chunks.length > 96) throw Error('Too many pauses in this passage.');
  return chunks;
}

let engine;
async function speak({text, voice='supertonic-0', out}) {
  if (!/^supertonic-[0-9]$/.test(voice)) throw Error('Unknown Supertonic speaker.');
  const chunks = splitSpeech(text);
  if (!present(root)) throw Error('Supertonic 3 needs installation.');
  const start = performance.now();
  const {default: sherpa} = await import('sherpa-onnx-node');
  const supertonic = Object.fromEntries(Object.entries(files).map(([k,v])=>[k,join(root,v)]));
  engine ??= new sherpa.OfflineTts({model:{supertonic,numThreads:2,provider:'cpu'},maxNumSentences:1});
  const rate = engine.sampleRate;
  const generationConfig = {sid:Number(voice.at(-1)),speed:1,numSteps:8,extra:{lang:'en'}};
  let length = 0;
  const parts = [];
  for (const chunk of chunks) {
    const samples = typeof chunk === 'number'
      ? new Float32Array(Math.round(rate*chunk/1000))
      : engine.generate({text:chunk,generationConfig}).samples;
    if (typeof chunk === 'string' && (!samples.length || !samples.some(v=>Math.abs(v)>0.001) || !samples.every(Number.isFinite)))
      throw Error('Supertonic returned empty or invalid audio.');
    length += samples.length;
    if (length > rate * 300) throw Error('Split this passage into shorter sections.');
    parts.push(samples);
  }
  const samples = new Float32Array(length);
  let offset = 0;
  for (const part of parts) { samples.set(part,offset); offset += part.length; }
  const temp = mkdtempSync(join(dirname(out), '.tts-'));
  try {
    const wav = join(temp, 'take.wav');
    if (!sherpa.writeWave(wav, {samples,sampleRate:rate}) || statSync(wav).size < 44 + length * 2)
      throw Error('Could not write voice audio.');
    renameSync(wav, out);
  } finally {
    rmSync(temp, {recursive:true,force:true});
  }
  return {ok:true,file:out,voice,backend:'supertonic-3-onnx',duration:length/rate,sample_rate:rate,took:(performance.now()-start)/1000};
}

async function main() {
  const [mode,out,voice] = process.argv.slice(2);
  if (mode==='--install') { await install(); return; }
  if (mode==='--serve') {
    for await (const line of createInterface({input:process.stdin,crlfDelay:Infinity})) {
      try { console.log(JSON.stringify(await speak(JSON.parse(line)))); }
      catch(e) { console.log(JSON.stringify({ok:false,error:e.message})); }
    }
  } else {
    if (!mode || !out) throw Error('Expected a text file and output WAV path.');
    console.log(JSON.stringify(await speak({text:readFileSync(mode,'utf8'),out,voice})));
  }
}
if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch(e=>{ console.error(e.message); process.exitCode=1; });
}
