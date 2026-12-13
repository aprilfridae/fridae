/* The regular panel and Agents are separate Preact roots. Only the visible one
   owns the composer. Keep drafts off the DOM while their panel is switched out,
   including unfinished uploads. The ordinary Chat panel keeps its existing
   shared draft, while each server-qualified agent chat has its own. */
type Draft<T> = { value: string; start: number; end: number; pending: T[] };
const empty = <T>(): Draft<T> => ({ value: "", start: 0, end: 0, pending: [] });

export class ComposerDrafts<T> {
  private saved = new Map<string, Draft<T>>();
  private main = empty<T>();
  current = this.main;
  key = "";
  box: HTMLTextAreaElement | null = null;

  private detach() {
    const b = this.box;
    if (!b) return;
    const d = this.current;
    d.value = b.value;
    d.start = b.selectionStart;
    d.end = b.selectionEnd;
    if (this.key && (d.value || d.pending.length)) this.saved.set(this.key, d);
    this.current = this.main;
    this.key = "";
    this.box = null;
  }

  mount(key: string, box: HTMLTextAreaElement) {
    this.detach();
    const d = key ? this.saved.get(key) || empty<T>() : this.main;
    this.saved.delete(key);
    this.current = d;
    this.key = key;
    this.box = box;
    box.value = d.value;
    box.setSelectionRange(d.start, d.end);
    return () => { if (this.box === box) this.detach(); };
  }
}
