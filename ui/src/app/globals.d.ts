/* Global bindings defined by the inline head theme script in ui/index.html before app.js runs. */
declare const THEMES: Record<string, any>;
declare const THEME_ORDER: string[];
declare let themeChoice: { id: string; mode: string };
declare function themeColors(id: string, appearance: string): any;
declare let INK_RGB: string;
declare function setTheme(next: { id: string; mode: string }): void;

interface Window {
  fridae?: any;
  fridaeReady?: () => void;
  __fridaeZoom?: boolean;
  __fridaeFrame?: boolean | string;
  __fridaeMax?: boolean;
  ipc?: { postMessage(msg: string): void };
  goScreen?: (fn: () => void) => void;
  setScale?: (v: number) => void;
  scale?: number;
}
