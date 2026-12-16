// Use the same separator for the live preview and the finished draft.
export function dictationPrefix(draft: string) {
  return draft && !/\s$/.test(draft) ? draft + " " : draft;
}

const NOISE_TAGS = /\[[^\]]*\]|\([^)]*\)|\*[^*]*\*|[♪♫]+/g;

/** Drop non-speech noise tags ('[BLANK_AUDIO]', '(coughing)', '♪') and punctuation-only hallucinations. */
export function cleanTranscript(text: string): string {
  const cleaned = (text || "").replace(NOISE_TAGS, " ").replace(/\s+/g, " ").trim();
  return /[\p{L}\p{N}]/u.test(cleaned) ? cleaned : "";
}

const STOP_WORDS = new Set([
  "stop", "stop it", "stop now", "stop that", "stop stop", "cancel", "cancel that", "cancel it",
  "abort", "halt", "never mind", "nevermind", "freeze",
  "arrete", "arretez", "arrete-toi", "arrete toi", "arrete ca", "stoppe", "annule", "annuler",
  "para", "pare", "detente", "alto", "cancela", "basta", "parar",
  "stopp", "abbrechen", "aufhoren", "hor auf",
  "توقف", "وقف", "قف", "اوقف", "كفى", "الغاء", "الغ",
  "रुको", "बंद करो", "रुक जाओ",
  "停", "停止", "停下", "别动", "取消",
  "止めて", "やめて", "ストップ", "止まれ",
  "멈춰", "그만", "정지",
  "стоп", "остановись", "хватит", "отмена",
]);

function normStop(text: string): string {
  return cleanTranscript(text)
    .replace(/’/g, "'")
    .toLowerCase()
    .normalize("NFD")
    .replace(/\p{Mn}+/gu, "")
    .replace(/[^\p{L}\p{N}'-]+/gu, " ")
    .replace(/\s+/g, " ")
    .replace(/^[' -]+|[' -]+$/g, "")
    .replace(/^(?:(?:hey|ok|okay|please|fridae|s'il te plait|por favor|bitte)\s+)+/i, "")
    .replace(/(?:\s+(?:hey|ok|okay|please|fridae|s'il te plait|por favor|bitte))+$/i, "")
    .trim();
}

/** True only when the whole utterance is a stop/cancel command ("stop the timer" stays false). */
export function isStopCommand(text: string): boolean {
  const s = normStop(text);
  if (!s) return false;
  if (STOP_WORDS.has(s)) return true;
  const parts = s.split(" ");
  return (parts.length === 2 || parts.length === 3) && parts.every((w) => w === parts[0]) && STOP_WORDS.has(parts[0]);
}

const POLITE_EXIT_PHRASES = new Set([
  "stop computer use", "exit computer use", "end computer use", "quit computer use",
  "close computer use", "turn off computer use", "disable computer use", "cancel computer use",
  "leave computer use", "stop using my computer", "stop controlling my computer",
  "stop controlling the computer", "stop controlling my screen", "stop driving",
  "stop driving my computer", "stop skydive", "exit skydive", "disable skydive",
  "turn off skydive", "done with computer use", "we're done with computer use",
  "we are done with computer use", "i'm done with computer use", "im done with computer use",
  "stop screen control", "end screen control", "give me my computer back", "give me back control",
  "we're done", "we are done", "i'm done", "im done", "all done", "you can stop",
  "stop listening", "exit interactive", "end session", "stop session",
]);

/** True when the utterance politely asks to exit Interactive Computer Use mode. */
export function isPoliteExitCommand(text: string): boolean {
  const s = normStop(text)
    .replace(/^(?:(?:can you|could you|would you|go ahead and)\s+)+/i, "")
    .replace(/(?:\s+(?:thanks|thank you|now|for me|bro|bruh))+$/i, "")
    .trim();
  return !!s && POLITE_EXIT_PHRASES.has(s);
}

function chunkDbfs(input: Float32Array): number {
  if (!input.length) return -120;
  let power = 0;
  for (let i = 0; i < input.length; i++) power += input[i] * input[i];
  const rms = Math.sqrt(power / input.length);
  return rms <= 1e-6 ? -120 : 20 * Math.log10(rms);
}

export type DictationOptions = {
  adaptiveVad?: boolean;
  cleanTags?: boolean;
  marginDb?: number;
  minDb?: number;
  startMs?: number;
  hangoverMs?: number;
  /** Called once each finalized utterance finishes decoding (continuous voice loop). */
  onPhraseFinal?: (phrase: string) => void;
  /** Reset accumulated prefix/text after each finalized utterance so continuous sessions never grow unboundedly. */
  resetPerPhrase?: boolean;
};

/** Parakeet decodes complete utterances. Refresh just the current phrase while
 * speaking, then freeze it at a pause. Only one decode can run at a time. */
type Phrase = { parts: Float32Array[]; samples: number; quiet: number; submitted: number };
const phrase = (): Phrase => ({ parts: [], samples: 0, quiet: 0, submitted: 0 });

export class Dictation {
  private tail = phrase();
  private queue: Phrase[] = [];
  private prefix = "";
  private running: Promise<void> | null = null;
  private error: Error | null = null;
  private stopped = false;
  private canceled = false;
  private lead: Float32Array[] = [];
  private noiseDb = -60;
  private voicedSamples = 0;
  private readonly adaptiveVad: boolean;
  private readonly cleanTags: boolean;
  private readonly marginDb: number;
  private readonly minDb: number;
  private readonly startMs: number;
  private readonly hangoverMs: number;
  private readonly onPhraseFinal?: (phrase: string) => void;
  private readonly resetPerPhrase: boolean;
  text = "";

  constructor(private rate: number, private decode: (parts: Float32Array[]) => Promise<string>,
              private update: (text: string) => void, private failed?: () => void, opts: DictationOptions = {}) {
    this.adaptiveVad = opts.adaptiveVad !== false;
    this.cleanTags = opts.cleanTags !== false;
    this.marginDb = opts.marginDb ?? 12;
    this.minDb = opts.minDb ?? -45;
    this.startMs = opts.startMs ?? 90;
    this.hangoverMs = opts.hangoverMs ?? 500;
    this.onPhraseFinal = opts.onPhraseFinal;
    this.resetPerPhrase = opts.resetPerPhrase ?? Boolean(opts.onPhraseFinal);
  }

  /** Current adaptive ambient floor in dBFS (useful for diagnostics/UI). */
  get noiseFloorDb() { return this.noiseDb; }

  push(input: Float32Array) {
    if (this.stopped) return;
    const db = chunkDbfs(input);
    const p = this.tail;
    let voiced: boolean;
    if (this.adaptiveVad) {
      voiced = db > Math.max(this.minDb, this.noiseDb + this.marginDb);
      if (!voiced && !p.samples) {
        this.noiseDb = 0.95 * this.noiseDb + 0.05 * Math.max(-90, db);
      }
    } else {
      let power = 0;
      for (const x of input) power += x * x;
      voiced = power >= input.length * 0.004 ** 2;
    }

    // Retain pre-roll (~220 ms) and require startMs onset before opening a phrase.
    if (!p.samples) {
      this.lead.push(input.slice());
      while (this.lead.length * input.length > 0.22 * this.rate) this.lead.shift();
      this.voicedSamples = voiced ? this.voicedSamples + input.length : 0;
      const needed = this.adaptiveVad ? (this.startMs / 1000) * this.rate : 1;
      if (!voiced || this.voicedSamples < needed) return;
      p.parts = this.lead;
      p.samples = p.parts.reduce((n, a) => n + a.length, 0);
      this.lead = [];
      this.voicedSamples = 0;
      this.queue.push(p);
      this.pump();
      return;
    }

    p.parts.push(input.slice());
    p.samples += input.length;
    p.quiet = voiced ? 0 : p.quiet + input.length;
    if (p.quiet >= (this.hangoverMs / 1000) * this.rate || p.samples >= 12 * this.rate) this.tail = phrase();
    this.pump();
  }

  private pump() {
    if (this.running || this.canceled || this.error) return;
    const p = this.queue[0];
    if (!p) return;
    const closed = this.stopped || p !== this.tail;
    if (!closed && p.samples - p.submitted < this.rate * .75) return;
    if (p.samples === p.submitted || p.samples < .15 * this.rate) {
      this.prefix = this.text;
      this.queue.shift();
      this.pump();
      return;
    }
    p.submitted = p.samples;
    const isFinalDecode = closed;
    this.running = this.decode(p.parts.slice()).then(result => {
      const cleaned = this.cleanTags ? cleanTranscript(result) : result.trim();
      if (this.canceled || !cleaned) return;
      this.text = [this.prefix, cleaned].filter(Boolean).join(" ");
      this.update(this.text);
      if (isFinalDecode && this.onPhraseFinal) {
        const finalPhrase = this.text.trim();
        if (this.resetPerPhrase) {
          this.prefix = "";
          this.text = "";
        }
        if (finalPhrase) this.onPhraseFinal(finalPhrase);
      }
    }).catch(e => {
      if (this.canceled) return;
      this.error = e;
      this.stopped = true;
      this.failed?.();
    }).finally(() => {
      this.running = null;
      if (isFinalDecode && this.queue[0] === p) {
        if (!this.resetPerPhrase) this.prefix = this.text;
        this.queue.shift();
      }
      this.pump();
    });
  }

  async finish() {
    this.stopped = true;
    this.pump();
    while (this.running) await this.running;
    if (this.error) throw this.error;
    return this.text;
  }

  cancel() {
    this.canceled = this.stopped = true;
    this.lead = [];
    this.queue = [];
    this.voicedSamples = 0;
    this.tail = phrase();
  }
}
