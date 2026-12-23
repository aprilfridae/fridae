/* Whether the page is on a phone, and the size of the part of the screen the keyboard leaves free.
   A phone gets screens of its own (this folder). A narrow window of the desktop app keeps the desktop layout. */
import { cell } from "../store";
import { listen } from "../util";
import { framed } from "../ui/WindowBar";

export const phone = cell(false);
export const onPhone = () => phone.get();

/* On its side a phone is wider than 640, so there the screen's short side decides. The keyboard doesn't change that side. */
const wanted = () => !framed() && (document.body.offsetWidth <= 640
  || (matchMedia("(pointer: coarse)").matches && Math.min(screen.width, screen.height) <= 500));

export function watchPhone(changed: (on: boolean) => void) {
  const root = document.documentElement;
  const measure = () => {
    const on = wanted();
    if (on === phone.get()) return;
    root.classList.toggle("phone", on);
    phone.set(on);
    changed(on);
  };
  /* iOS lays the keyboard over the page and scrolls the page up under it. The page takes the size of what is left
     and moves back down, so the message box sits on the keyboard and the header stays in view. */
  const view = window.visualViewport;
  let tall = 0, wide = 0;
  const room = () => {
    if (!view || view.scale > 1.01) return;
    if (view.width !== wide) { wide = view.width; tall = 0; }
    tall = Math.max(tall, view.height);
    root.style.setProperty("--ph-h", Math.round(view.height) + "px");
    root.style.setProperty("--ph-y", Math.round(view.offsetTop) + "px");
    root.classList.toggle("ph-keys", tall - view.height > 120);
  };
  measure(); room();
  new ResizeObserver(measure).observe(document.body);
  listen(view, "resize scroll", room);
}
