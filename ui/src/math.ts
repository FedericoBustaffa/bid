import katex from "katex";
import "katex/dist/katex.min.css";

const cache = new Map<string, string>();

/** Draws the formulas inside an element that aren't drawn yet. Cached, since the same ones come back. */
export function drawMath(root: HTMLElement) {
  for (const span of root.querySelectorAll<HTMLElement>(".math:not([data-drawn])")) {
    const tex = span.dataset.tex ?? "";
    const displayMode = span.dataset.display !== undefined;
    const key = `${displayMode}${tex}`;
    let html = cache.get(key);
    if (html === undefined) {
      html = katex.renderToString(tex, { displayMode, throwOnError: false, strict: "ignore" });
      if (cache.size > 2000) cache.clear();
      cache.set(key, html);
    }
    span.innerHTML = html;
    span.dataset.drawn = "";
  }
}
