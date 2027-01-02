import katex from "katex";
import "katex/dist/katex.min.css";
import temml from "temml";

const cache = new Map<string, string>();
/** The font for formulas, or none for KaTeX's own. KaTeX can't use others, but the browser can. */
let font = "";

/** Draws the formulas inside an element that aren't drawn yet. Cached, since the same ones come back. */
export function drawMath(root: HTMLElement) {
  for (const span of root.querySelectorAll<HTMLElement>(".math:not([data-drawn])")) {
    const tex = span.dataset.tex ?? "";
    const displayMode = span.dataset.display !== undefined;
    const key = `${Boolean(font)}${displayMode}${tex}`;
    let html = cache.get(key);
    if (html === undefined) {
      html = (font && native(tex, displayMode)) || katex.renderToString(tex, { displayMode, throwOnError: false, strict: "ignore" });
      if (cache.size > 2000) cache.clear();
      cache.set(key, html);
    }
    span.innerHTML = html;
    span.dataset.drawn = "";
  }
}

/** A formula as MathML, which the browser draws with any math font, or nothing if it can't be written so. */
function native(tex: string, displayMode: boolean) {
  try {
    return temml.renderToString(tex, { displayMode, throwOnError: true });
  } catch {
    return "";
  }
}

/** Changes the font of the formulas, also of those on the page. */
export function setMathFont(name: string) {
  document.documentElement.style.setProperty("--math-font", name ? JSON.stringify(name) : "math");
  const again = Boolean(name) !== Boolean(font);
  font = name;
  if (!again) return;
  for (const span of document.querySelectorAll<HTMLElement>(".math[data-drawn]")) delete span.dataset.drawn;
  drawMath(document.body);
}
