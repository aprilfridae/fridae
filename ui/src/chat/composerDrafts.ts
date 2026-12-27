/* What is typed in the message box belongs to the conversation it was typed for: every chat, every project's new chat
   and every server-qualified agent chat has a draft of its own (its text, caret and unfinished uploads).
   The regular panel and Agents are separate Preact roots and only the visible one owns the box. A draft whose
   conversation is not in front is kept here, off the DOM. */
export type Draft<T> = { value: string; start: number; end: number; pending: T[] };
export type KeptText = { v: string; s: number; e: number };
const empty = <T>(): Draft<T> => ({ value: "", start: 0, end: 0, pending: [] });
const filled = (d: Draft<any> | undefined): d is Draft<any> => !!d && (!!d.value.trim() || d.pending.length > 0);

export class ComposerDrafts<T> {
  private saved = new Map<string, Draft<T>>();
  /** the message set aside while a side question is typed in the same box, by chat */
  private aside = new Map<string, string>();
  private changed: () => void;
  current: Draft<T> = empty<T>();
  key = "";
  box: HTMLTextAreaElement | null = null;

  constructor(changed: () => void = () => {}) { this.changed = changed; }

  private read() {
    const b = this.box, d = this.current;
    if (!b) return;
    d.value = b.value; d.start = b.selectionStart; d.end = b.selectionEnd;
  }
  private store() {
    this.read();
    if (filled(this.current)) this.saved.set(this.key, this.current);
    else this.saved.delete(this.key);
  }
  private load(key: string) {
    const d = this.saved.get(key) || empty<T>(), b = this.box!;
    this.saved.delete(key);
    this.current = d; this.key = key;
    b.value = d.value;
    b.setSelectionRange(d.start, d.end);
  }
  private detach() {
    if (!this.box) return;
    this.store();
    this.current = empty<T>(); this.key = ""; this.box = null;
  }

  /** The box is on screen for conversation `key`. Answers how to let go of it. */
  mount(key: string, box: HTMLTextAreaElement) {
    this.detach();
    this.box = box;
    this.load(key);
    this.changed();
    return () => { if (this.box === box) { this.detach(); this.changed(); } };
  }

  /** Another conversation came to the front of the same box. */
  open(key: string) {
    if (!this.box || key === this.key) return false;
    this.store(); this.load(key); this.changed();
    return true;
  }

  /** What was typed for `from` goes on as `to` (a new chat got its id). A draft already waiting there is left alone. */
  move(from: string, to: string) {
    if (from === to) return;
    if (this.box && this.key === from) this.store();
    const d = this.saved.get(from);
    if (!filled(d)) return;
    if (this.box && this.key === to) {
      this.read();
      if (filled(this.current)) return;
      this.saved.delete(from); this.saved.set(to, d); this.load(to);
    } else {
      if (filled(this.saved.get(to))) return;
      this.saved.delete(from); this.saved.set(to, d);
      if (this.box && this.key === from) { this.current = empty<T>(); this.box.value = ""; }
    }
    this.changed();
  }

  /** Conversation `key`'s draft was sent, wherever the user is by now. */
  clear(key: string) {
    if (this.box && this.key === key) { this.box.value = ""; this.current.pending = []; }
    else this.saved.delete(key);
    this.changed();
  }

  /** An attachment belongs to the draft it was added to, wherever the user is by the time its upload ends. */
  /** Whether files wait to be sent with any of them. */
  files() { return this.current.pending.length > 0 || [...this.saved.values()].some((d) => d.pending.length > 0); }
  private ownerOf(a: T) { return this.current.pending.includes(a) ? this.current : [...this.saved.values()].find((d) => d.pending.includes(a)); }
  has(a: T) { return !!this.ownerOf(a); }
  take(a: T) {
    const d = this.ownerOf(a);
    if (!d) return;
    d.pending = d.pending.filter((b) => b !== a);
    for (const [k, x] of this.saved) if (x === d && !filled(d)) this.saved.delete(k);
    this.changed();
  }

  /** Puts words and files back for a conversation. Words that were typed there since stay: answers whether these went in. */
  putBack(key: string, value: string, files: T[] = [], over = false): boolean {
    const here = !!this.box && this.key === key;
    if (here) this.read();
    const d = here ? this.current : this.saved.get(key) || empty<T>(), free = over || !d.value.trim();
    if (free) { d.value = value; d.start = d.end = value.length; if (here) this.box!.value = value; }
    d.pending = files.concat(d.pending);
    if (!here) { if (filled(d)) this.saved.set(key, d); else this.saved.delete(key); }
    this.changed();
    return free;
  }
  setAside(key: string, text: string) { if (text) this.aside.set(key, text); else this.aside.delete(key); this.changed(); }

  /** The same, for a draft that was sent in another window, unless it was changed here since. */
  clearIf(key: string, text: string) {
    const here = this.box && this.key === key;
    if (here) this.read();
    const d = here ? this.current : this.saved.get(key);
    if (d && d.value === text && !d.pending.length) this.clear(key);
  }

  /** The conversations that are not in front and have something unsent. */
  waiting(): string[] { return [...new Set([...this.saved].filter(([, d]) => filled(d)).map(([k]) => k).concat([...this.aside.keys()].filter((k) => k !== this.key)))]; }

  /** Every draft's text, the one in the box included. */
  texts(): Record<string, KeptText> {
    this.read();
    const out: Record<string, KeptText> = {}, put = (k: string, d: Draft<T>) => { if (d.value.trim()) out[k] = { v: d.value, s: d.start, e: d.end }; };
    for (const [k, d] of this.saved) put(k, d);
    if (this.box) put(this.key, this.current);
    // a side question is not kept over a restart; the message it was typed over is
    for (const [k, v] of this.aside) out[k] = { v, s: v.length, e: v.length };
    return out;
  }

  /** Drafts from the last time the app was open. */
  restore(kept: Record<string, KeptText>) {
    for (const k in kept) {
      const x = kept[k];
      if (x && typeof x.v === "string" && x.v.trim() && !this.saved.has(k)) this.saved.set(k, { value: x.v, start: x.s || 0, end: x.e || 0, pending: [] });
    }
  }
}
