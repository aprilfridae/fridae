// The vendored Mermaid renderer (ui/vendor/pele/pele.js, aliased as "pele" by ui/build.py): only what the app uses.
declare module "pele" {
  export interface RenderOptions {
    fontFamily?: string; fontFamilyMono?: string; fontSize?: number; idPrefix?: string; maxWidth?: number;
    links?: boolean; images?: boolean; padding?: number; autoDirection?: boolean; directionBreakpoint?: number;
  }
  export interface RenderResult { svg: string; width: number; height: number; type: string; mermaidType: string }
  export class PeleError extends Error {
    code: "unsupported-diagram" | "syntax" | "semantic" | "limit";
    line: number; column: number; snippet: string;
  }
  export function render(source: string, options?: RenderOptions): RenderResult;
  export function detectType(text: string): string | null;
}
