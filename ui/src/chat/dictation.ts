// Use the same separator for the live preview and the finished draft.
export function dictationPrefix(draft: string) {
  return draft && !/\s$/.test(draft) ? draft + " " : draft;
}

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
  text = "";

  private rate: number;
  private decode: (parts: Float32Array[]) => Promise<string>;
  private update: (text: string) => void;
  private failed?: () => void;

  constructor(rate: number, decode: (parts: Float32Array[]) => Promise<string>,
              update: (text: string) => void, failed?: () => void) {
    this.rate = rate;
    this.decode = decode;
    this.update = update;
    this.failed = failed;
  }

  push(input: Float32Array) {
    if (this.stopped) return;
    let power = 0;
    for (const x of input) power += x * x;
    const quiet = power < input.length * .004 ** 2;
    const p = this.tail;
    // Retain a little pre-roll so that a soft first consonant survives.
    if (!p.samples && quiet) {
      this.lead.push(input.slice());
      if (this.lead.length * input.length > .22 * this.rate) this.lead.shift();
      return;
    }
    if (!p.samples) {
      p.parts = this.lead;
      p.samples = p.parts.reduce((n, a) => n + a.length, 0);
      this.lead = [];
      this.queue.push(p);
    }
    p.parts.push(input.slice());
    p.samples += input.length;
    p.quiet = quiet ? p.quiet + input.length : 0;
    if (p.quiet >= .55 * this.rate || p.samples >= 12 * this.rate) this.tail = phrase();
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
    this.running = this.decode(p.parts.slice()).then(result => {
      if (this.canceled || !result.trim()) return;
      this.text = [this.prefix, result.trim()].filter(Boolean).join(" ");
      this.update(this.text);
    }).catch(e => {
      if (this.canceled) return;
      this.error = e;
      this.stopped = true;
      this.failed?.();
    }).finally(() => {
      this.running = null;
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
    this.tail = phrase();
  }
}
