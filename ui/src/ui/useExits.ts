import { useRef, useState } from "preact/hooks";

// Keep removed cards in their old slots until the slot's exit animation ends.
// A poll which brings the same key back cancels removal.
export function useExits<T>(items: T[], key: (item: T) => string, arrive?: (item: T) => boolean) {
  const previous = useRef<{ item: T; enter: boolean }[]>([]);
  const [, redraw] = useState(0);
  const live = new Set(items.map(key));
  const shown = items.map((item) => {
    const old = previous.current.find((p) => key(p.item) === key(item));
    return { item, enter: old?.enter ?? !!arrive?.(item) };
  });
  if (!matchMedia("(prefers-reduced-motion: reduce)").matches) {
    previous.current.forEach((p, i) => {
      if (!live.has(key(p.item))) shown.splice(i, 0, p);
    });
  }
  previous.current = shown;
  return shown.map(({ item, enter }) => {
    const id = key(item);
    const onExit = live.has(id) ? undefined : (e: AnimationEvent) => {
      if (e.target !== e.currentTarget) return;
      previous.current = previous.current.filter((p) => key(p.item) !== id);
      redraw((n) => n + 1);
    };
    return { item, enter, onExit };
  });
}
