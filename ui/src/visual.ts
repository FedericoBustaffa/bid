/** Figures, animations and demos written by the tutor, in frames that can't reach the app or the network. */

import { $ } from "./dom";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { parse, type Node } from "acorn";
import { shade, size, textFont } from "./look";

export interface Visual { id: string; title: string; code: string }
interface Trial { errors: string[]; flaws: string[] }

/** Colors in light, dark and OLED dark, under the names the tutor knows. They match style.css, except the
 *  accent: the app's green would look the same as "good" in a figure. */
const colors = {
  bg: ["#faf9f6", "#141414", "#000000"],
  text: ["#262521", "#e6e6e6", "#e3e3e3"],
  muted: ["#65625a", "#8d8d8d", "#9aa09b"],
  line: ["#e0ddd3", "#434343", "#262a27"],
  accent: ["#2b5d80", "#60a5fa", "#8bbce0"],
  good: ["#2f7a45", "#22c55e", "#4ade80"],
  warn: ["#b2501a", "#f59e0b", "#fb923c"],
  bad: ["#a83229", "#ef4444", "#f0998e"],
  control: ["#2f6a4c", "#8d8d8d", "#7fc894"],
};
type Shade = ReturnType<typeof shade>;
const palette = (which: Shade) => Object.entries(colors).map(([name, all]) => [name, all[{ light: 0, dark: 1, oled: 2 }[which]]] as const);

/** Stops loops that never end, which would freeze the whole window. */
const GUARD = `{
  let started = performance.now(), count = 0;
  setInterval(() => { started = performance.now(); }, 200);
  window.__loop = () => {
    if ((++count & 255) === 0 && performance.now() - started > 1500) throw new Error("a loop ran for too long without letting the page draw");
  };
}`;

/** Runs in the frame of a visual on trial, and reports what is wrong with it. */
function inspect() {
  const errors = new Set<string>();
  const flaws = new Set<string>();
  const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));
  // The browser only says "Script error." for a sealed page, so its code notes the error itself.
  let last = "";
  const noted = window as unknown as { __fail: (e: unknown) => unknown; __try: (run: () => unknown) => unknown };
  noted.__fail = (e) => { last = String(e); return e; };
  noted.__try = (run) => { try { return run(); } catch (e) { throw noted.__fail(e); } };
  addEventListener("error", (e) => errors.add(/^Script error/.test(e.message) && last ? last : e.message));
  addEventListener("unhandledrejection", (e) => errors.add(String(e.reason)));
  document.addEventListener("securitypolicyviolation", (e) => errors.add(`it tried to load ${e.blockedURI || "something from outside"}, which isn't possible`));
  const fire = (node: Element) => { for (const type of ["input", "change"]) node.dispatchEvent(new Event(type, { bubbles: true })); };
  const look = () => {
    const width = document.documentElement.clientWidth;
    if (document.documentElement.scrollWidth > width + 2) flaws.add(`the content is wider than the panel, which is ${width} px wide`);
    const labels = [...document.querySelectorAll("svg text")].slice(0, 150)
      .map((node) => ({ text: node.textContent!.trim(), box: node.getBoundingClientRect(), frame: (node as SVGTextElement).ownerSVGElement!.getBoundingClientRect() }))
      .filter((l) => l.text && l.box.width && l.box.height);
    for (const { text, box, frame } of labels) {
      if (box.left < frame.left - 3 || box.right > frame.right + 3 || box.top < frame.top - 3 || box.bottom > frame.bottom + 3) flaws.add(`the label "${text}" is cut off at the edge of the SVG`);
    }
    labels.forEach((a, i) => labels.slice(i + 1).forEach((b) => {
      const across = Math.min(a.box.right, b.box.right) - Math.max(a.box.left, b.box.left);
      const down = Math.min(a.box.bottom, b.box.bottom) - Math.max(a.box.top, b.box.top);
      const smaller = Math.min(a.box.width * a.box.height, b.box.width * b.box.height);
      if (across > 0 && down > 0 && across * down > smaller * 0.3) flaws.add(`the labels "${a.text}" and "${b.text}" overlap`);
    }));
  };
  addEventListener("load", async () => {
    await wait(300);
    const shown = [...document.body.querySelectorAll("*")].some((n) => !/^(SCRIPT|STYLE)$/i.test(n.tagName) && n.getBoundingClientRect().height > 8);
    if (!shown) errors.add("nothing is visible on the page");
    look();
    for (const slider of [...document.querySelectorAll<HTMLInputElement>("input[type=range]")].slice(0, 8)) {
      const before = slider.value;
      for (const value of [slider.min || "0", slider.max || "100", before]) {
        slider.value = value;
        fire(slider);
        await wait(30);
      }
    }
    for (const choice of [...document.querySelectorAll("select")].slice(0, 4)) {
      for (let i = 0; i < Math.min(choice.options.length, 8); i++) {
        choice.selectedIndex = i;
        fire(choice);
        await wait(30);
      }
    }
    for (const button of [...document.querySelectorAll("button")].slice(0, 12)) {
      button.click();
      await wait(80);
    }
    await wait(400);
    look();
    parent.postMessage({ visual: "tried", errors: [...errors], flaws: [...flaws] }, "*");
  });
}

const FAILED = "}catch(e){throw __fail(e)}";

/** Puts a check in every loop of a script and, on trial, notes the errors that happen anywhere in it. */
function guard(code: string, module: boolean, trial: boolean) {
  const inserts: { at: number; text: string; closes: boolean }[] = [];
  const around = (node: Node, before: string, after: string) => {
    inserts.push({ at: node.start, text: before, closes: false }, { at: node.end, text: after, closes: true });
  };
  type Any = Node & { body?: Node | Node[]; expression?: boolean; async?: boolean; directive?: string; declarations?: { init?: Node }[] };
  const visit = (node: unknown) => {
    if (Array.isArray(node)) return node.forEach(visit);
    if (!node || typeof node !== "object" || typeof (node as Node).type !== "string") return;
    const { type, body, expression, async: later } = node as Any;
    if (body && !Array.isArray(body)) {
      if (/^(For|While|DoWhile|ForIn|ForOf)Statement$/.test(type)) around(body, "{__loop();", "}");
      else if (trial && /Function/.test(type)) {
        if (!expression) inserts.push({ at: body.start + 1, text: "try{", closes: false }, { at: body.end - 1, text: FAILED, closes: true });
        else if (!later) around(body, "__try(()=>(", "))");
      }
    }
    Object.values(node).forEach(visit);
  };
  const program = parse(code, { ecmaVersion: "latest", sourceType: module ? "module" : "script" });
  if (trial && !module) {
    for (const node of program.body as Any[]) {
      if (node.type === "VariableDeclaration") for (const { init } of node.declarations!) { if (init) around(init, "__try(()=>(", "))"); }
      else if (/Statement$/.test(node.type) && !node.directive) around(node, "try{", FAILED);
    }
  }
  visit(program);
  // Nested pieces that meet at one place: what closes comes first, the inner ones before the outer.
  // Outer ones were always found first.
  const depth = new Map(inserts.map((insert, i) => [insert, i]));
  inserts.sort((a, b) => a.at - b.at || Number(b.closes) - Number(a.closes) || (a.closes ? depth.get(b)! - depth.get(a)! : depth.get(a)! - depth.get(b)!));
  let out = "";
  let from = 0;
  for (const { at, text } of inserts) {
    out += code.slice(from, at) + text;
    from = at;
  }
  return out + code.slice(from);
}

/** The colors of a visual, apart from its other styles so that they can be swapped while it runs. */
function themeStyle() {
  const which = shade();
  return `:root { color-scheme: ${which === "light" ? "light" : "dark"}; ${palette(which).map(([name, value]) => `--${name}: ${value};`).join(" ")} accent-color: var(--control); }`;
}

/** Runs in the frame of a visual, and takes the new colors when the theme changes. */
const FOLLOW = `addEventListener("message", (e) => {
  if (e.source !== parent || typeof e.data?.theme !== "string") return;
  document.getElementById("__theme").textContent = e.data.theme;
  dispatchEvent(new Event("themechange"));
});`;

/** The whole page for a visual. Throws when a script isn't valid. */
function page(code: string, trial: boolean) {
  const inside = new DOMParser().parseFromString(code, "text/html"); // runs nothing
  for (const script of inside.querySelectorAll("script")) {
    if (script.hasAttribute("src") || script.hasAttribute("href")) throw new Error("scripts from outside can't be loaded: write everything inline");
    const kind = script.getAttribute("type") ?? "";
    if (/^$|javascript|module/.test(kind)) script.textContent = guard(script.textContent ?? "", kind === "module", trial);
  }
  for (const node of trial ? inside.querySelectorAll("*") : []) {
    for (const { name, value } of [...node.attributes]) if (/^on/.test(name)) node.setAttribute(name, `try{${value}\n${FAILED}`);
  }
  const style = `* { box-sizing: border-box; }
    body { margin: 12px; background: var(--bg); color: var(--text); font: ${Math.round(size() * 15 / 16)}px/1.5 ${textFont()}, system-ui, sans-serif; }
    svg { display: block; max-width: 100%; height: auto; margin: 0 auto; } svg text { font-family: inherit; }
    canvas { display: block; max-width: 100%; margin: 0 auto; }
    button, select, input { font: inherit; color: inherit; }
    button, select { background: transparent; border: 1px solid var(--line); border-radius: 6px; padding: 3px 12px; cursor: pointer; }
    input[type=range] { vertical-align: middle; }`;
  const inspector = trial ? `(${inspect})();` : "";
  return `<!doctype html><html><head><meta charset="utf-8"><style id="__theme">${themeStyle()}</style><style>${style}</style><script>${GUARD}${FOLLOW}${inspector}</script>${inside.head.innerHTML}</head><body>${inside.body.innerHTML}</body></html>`;
}

/** A frame that runs a visual as soon as it is on the page. */
function frame(html: string, title: string) {
  const node = document.createElement("iframe");
  node.setAttribute("sandbox", "allow-scripts");
  node.title = title;
  node.src = convertFileSrc("", "visual");
  const ready = (event: MessageEvent) => {
    if (event.source !== node.contentWindow || event.data?.visual !== "ready") return;
    removeEventListener("message", ready);
    node.contentWindow!.postMessage(html, "*");
  };
  addEventListener("message", ready);
  return node;
}

/** Tries a visual out behind the app, so that the tutor can fix it before anyone sees it. */
export async function tryOut(visual: Visual): Promise<Trial> {
  let html: string;
  try {
    html = page(visual.code, true);
  } catch (e) {
    return { errors: [String(e)], flaws: [] };
  }
  const node = frame(html, "");
  node.className = "trial";
  node.inert = true;
  return new Promise((resolve) => {
    const finish = (trial: Trial) => {
      clearTimeout(timer);
      removeEventListener("message", hear);
      node.remove();
      resolve(trial);
    };
    const hear = (event: MessageEvent) => {
      if (event.source !== node.contentWindow || event.data?.visual !== "tried") return;
      finish({ errors: event.data.errors.map(String), flaws: event.data.flaws.map(String) });
    };
    const timer = setTimeout(() => finish({ errors: ["it didn't finish loading within 8 seconds"], flaws: [] }), 8000);
    addEventListener("message", hear);
    document.body.append(node);
  });
}

let shown: Visual | null = null;

export const visualShown = () => shown?.id ?? null;

export function showVisual(visual: Visual) {
  shown = visual;
  $("visual-title").textContent = visual.title;
  $("visual-note").textContent = "";
  try {
    $("visual-box").replaceChildren(frame(page(visual.code, false), visual.title));
  } catch (e) {
    $("visual-box").textContent = String(e);
  }
  $("visual").hidden = false;
}

export function closeVisual() {
  shown = null;
  $("visual").hidden = true;
  $("visual-box").replaceChildren(); // stops it
  $("stage").removeAttribute("data-wide");
}

/** A still figure as a file of its own: in light colors on white, since notes don't have the app's. */
function asSvg(code: string) {
  const svg = new DOMParser().parseFromString(code, "text/html").querySelector("svg")!;
  const values = new Map<string, string>(palette("light"));
  svg.setAttribute("xmlns", "http://www.w3.org/2000/svg");
  svg.setAttribute("font-family", "system-ui, sans-serif");
  const box = svg.getAttribute("viewBox")?.split(/[\s,]+/).map(Number);
  if (box?.length === 4) {
    const back = document.createElementNS("http://www.w3.org/2000/svg", "rect");
    for (const [i, name] of ["x", "y", "width", "height"].entries()) back.setAttribute(name, String(box[i]));
    back.setAttribute("fill", "#ffffff");
    svg.prepend(back);
  }
  return new XMLSerializer().serializeToString(svg)
    .replace(/var\(--([\w-]+)[^)]*\)/g, (all, name) => values.get(name) ?? all)
    .replace(/currentColor/gi, values.get("text")!);
}

// The visual on screen goes on as it was, in the new colors. A canvas is only pixels: unless its
// code draws it again by itself, the visual has to start over.
document.addEventListener("themechange", () => {
  if (!shown) return;
  if (/<canvas|createElement\(\s*["'`]canvas/i.test(shown.code) && !shown.code.includes("themechange")) return showVisual(shown);
  $("visual-box").querySelector("iframe")?.contentWindow?.postMessage({ theme: themeStyle() }, "*");
});
$("visual-close").onclick = closeVisual;
$("visual-restart").onclick = () => { if (shown) showVisual(shown); };
$("visual-wide").onclick = () => $("stage").toggleAttribute("data-wide");
$("visual-save").onclick = async () => {
  if (!shown) return;
  try {
    const still = /^<svg[\s\S]*<\/svg>$/i.test(shown.code) && !/<script|<animate/i.test(shown.code);
    const [content, kind] = still ? [asSvg(shown.code), "svg"] : [page(shown.code, false), "html"];
    $("visual-note").textContent = `Saved as ${await invoke<string>("save_visual", { title: shown.title, content, kind })}`;
  } catch (e) {
    $("visual-note").textContent = String(e);
  }
};
