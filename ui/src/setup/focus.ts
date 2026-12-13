import { useLayoutEffect } from "preact/hooks";

// Keep keyboard navigation inside the current sheet. Native pickers and nested
// dialogs can still handle their own keys and restore the opener afterwards.
export function useSheetFocus(ref: { current: HTMLElement | null }, active: boolean) {
  useLayoutEffect(() => {
    const root = ref.current;
    if (!active || !root) return;
    const back = document.activeElement as HTMLElement | null;
    const focus = () => {
      if (!root.contains(document.activeElement)) root.focus({ preventScroll: true });
    };
    focus();
    const trap = (e: KeyboardEvent) => {
      if (e.key !== "Tab" || e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey || !root.getClientRects().length) return;
      if (document.querySelector(".pal[aria-modal=true], #light.on")) return;
      const items = [...root.querySelectorAll<HTMLElement>("button, input, textarea, select, summary, a[href], [tabindex]")]
        .filter(el => el.tabIndex >= 0 && !el.matches(":disabled") && !el.closest("[inert]") && el.getClientRects().length);
      const first = items[0] || root, last = items[items.length - 1] || root;
      const current = document.activeElement;
      if (current === root || !root.contains(current) || current === (e.shiftKey ? first : last)) {
        e.preventDefault();
        (e.shiftKey ? last : first).focus();
      }
    };
    window.addEventListener("keydown", trap, true);
    return () => {
      window.removeEventListener("keydown", trap, true);
      if (back?.isConnected && !back.closest("[inert]") && (document.activeElement === document.body || root.contains(document.activeElement))) back.focus({ preventScroll: true });
    };
  }, [active]);
}
