/* The 3D views' code (ui/graph3d.js: Three.js and ui/src/graph3d), fetched the first time a 3D view opens and kept
   from then on. It is a file of its own so the rest of the screens (app.js, which the Remote page loads too) stay
   small. A load that failed is tried again the next time. */
import type * as G3 from "../graph3d/index";

export type Mod = typeof G3;
let loading: Promise<Mod> | null = null;
export let g3: Mod | null = null;

export function load3d(): Promise<Mod> {
  if (!loading) {
    /* the address is worked out here, so the bundler leaves this import for the window to make */
    const src = new URL("graph3d.js", import.meta.url).href;
    loading = (import(src) as Promise<Mod>).then((m) => (g3 = m), (e) => { loading = null; throw e; });
  }
  return loading;
}
