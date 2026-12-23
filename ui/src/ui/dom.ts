/* Elements built outside Preact, for the dialogs that lie over the page and what a reply's text is given. */
import { copyText } from "../util";

export function make<K extends keyof HTMLElementTagNameMap>(tag: K, cls = "", text = ""): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (text) node.textContent = text;
  return node;
}

/** A small button at the end of a dialog's bar. */
export function barButton(bar: HTMLElement, name: string, run: () => void) {
  const button = make("button", "pill sm", name);
  button.type = "button";
  button.onclick = run;
  bar.append(button);
  return button;
}

/** A bar button that copies what `text` gives and says so for a moment. */
export function copyButton(bar: HTMLElement, text: () => string) {
  const button = barButton(bar, "Copy", async () => {
    button.textContent = (await copyText(text())) ? "Copied" : "Copy failed";
    setTimeout(() => { button.textContent = "Copy"; }, 1300);
  });
  return button;
}
