import { layout } from "./layout";
import { command } from "./keys";
import { drawMath } from "./math";

export type Status = "new" | "assumed" | "learning" | "overview" | "shaky" | "solid" | "fading" | "faded";
/** The reply where a concept was started. */
export interface Start { session: string; message: string }
export interface Moment { time: number; text: string; session: string | null }
export interface Concept {
  id: string; name: string; requires: string[]; root: boolean; goal: boolean; sources: string; sheet: string | null;
  status: Status; chance: number | null; checked: number | null; history: Moment[];
}
export interface Topic {
  id: string; name: string; goal: string; concepts: Concept[]; last: number;
  misconceptions: { text: string; resolved: boolean; time: number }[]; review: string[]; questions: Moment[];
}

export const names: Record<Status, string> = {
  solid: "solid", fading: "fading", faded: "faded", shaky: "shaky",
  learning: "in progress", overview: "overview only", assumed: "assumed", new: "not studied",
};

/** How far a map is shrunk to fit. Then it scrolls instead, since its text has the interface's size. */
export const SMALLEST = 0.85;
/** The interface's text size, which the maps are measured in. */
const rem = () => parseFloat(getComputedStyle(document.documentElement).fontSize);

export function label(concept: Concept) {
  if (concept.goal && concept.status === "new") return "goal";
  const chance = concept.chance !== null && ["solid", "fading", "faded"].includes(concept.status);
  return names[concept.status] + (chance ? ` · ${Math.round(concept.chance! * 100)}%` : "");
}

/** What a map in a chat shows: all but what is only assumed. What led through that is linked directly. */
function tackled(all: Concept[]): Concept[] {
  const hidden = new Map(all.filter((c) => c.status === "assumed").map((c) => [c.id, c.requires]));
  if (hidden.size === all.length) return all;
  const through = (ids: string[], seen: Set<string>): string[] => ids.flatMap((id) => {
    if (seen.has(id)) return [];
    seen.add(id);
    return hidden.has(id) ? through(hidden.get(id)!, seen) : [id];
  });
  return all.filter((c) => !hidden.has(c.id)).map((c) => ({ ...c, requires: through(c.requires, new Set()) }));
}

interface Shown {
  selected?: string;
  /** The concept a lesson is on. */
  current?: string;
  /** Dims what wasn't studied yet. */
  progress?: boolean;
}

/** A topic's concepts and what they require, in a box that can be zoomed and scrolled. */
export class MapView {
  /** Null keeps the whole map in view. */
  private zoom: number | null = null;
  private current: HTMLElement | null = null;
  /** In rem. */
  private size = { width: 0, height: 0 };
  private watch = new ResizeObserver(() => { if (this.box.clientWidth) this.apply(); });

  /** `detailed`, for Knowledge, shows every concept, with its state in words and colour. */
  constructor(private box: HTMLElement, private choose: (concept: string) => void, private detailed = false) {
    box.classList.add("map");
    box.toggleAttribute("data-detailed", detailed);
    box.addEventListener("wheel", (event) => {
      // Pinching on a touchpad arrives as Ctrl.
      if (!event.ctrlKey && !command(event)) return;
      event.preventDefault();
      this.zoomBy(event.deltaY < 0 ? 1.1 : 1 / 1.1);
    }, { passive: false });
    box.addEventListener("click", (event) => { if (!(event.target as Element).closest(".node")) this.choose(""); });
    new ResizeObserver(() => { if (this.zoom === null && box.clientWidth) this.apply(); }).observe(box);
  }

  clear() {
    this.box.replaceChildren();
  }

  /** Returns the size it needs, in rem. */
  draw(all: Concept[], { selected = "", current = "", progress = false }: Shown) {
    const concepts = this.detailed ? all : tackled(all);
    const nodes = concepts.map((concept) => {
      const node = make("button", "node");
      node.dataset.status = concept.status;
      node.setAttribute("aria-pressed", String(concept.id === selected));
      node.append(html("span", concept.name, "name"));
      if (this.detailed) node.append(make("small", "", label(concept)));
      else node.title = label(concept);
      if (concept.id === current) node.setAttribute("aria-current", "step");
      node.onclick = () => this.choose(concept.id);
      return node;
    });
    // Each is as wide as its name needs, which only the page can tell.
    const scales = make("div", "map measuring");
    scales.append(...nodes);
    document.body.append(scales);
    const unit = rem();
    const widths = nodes.map((node) => Math.ceil((node.offsetWidth / unit) * 10 + 1) / 10);
    const height = Math.max(0, ...nodes.map((node) => node.getBoundingClientRect().height / unit));
    scales.remove();

    const placed = layout(concepts.map((c, i) => ({ id: c.id, requires: c.requires, width: widths[i] })), height);
    this.size = placed;
    const canvas = make("div", "canvas");
    canvas.style.width = `${placed.width}rem`;
    canvas.style.height = `${placed.height}rem`;
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.setAttribute("viewBox", `0 0 ${placed.width} ${placed.height}`);
    const later = new Set(concepts.filter((c) => progress && c.status === "new" && c.id !== current).map((c) => c.id));
    const near = new Set<string>();
    for (const edge of placed.edges) {
      const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
      path.setAttribute("d", edge.path);
      if (edge.from === selected || edge.to === selected) {
        path.setAttribute("data-near", "");
        near.add(edge.from).add(edge.to);
      } else if (later.has(edge.from) || later.has(edge.to)) path.setAttribute("data-later", "");
      svg.append(path);
    }
    // On top of the others where they cross.
    svg.append(...svg.querySelectorAll("[data-near]"));
    canvas.append(svg);
    this.current = null;
    concepts.forEach(({ id }, i) => {
      const { x, y } = placed.at.get(id)!;
      Object.assign(nodes[i].style, { left: `${x}rem`, top: `${y}rem`, width: `${widths[i]}rem`, height: `${height}rem` });
      nodes[i].toggleAttribute("data-near", near.has(id));
      nodes[i].toggleAttribute("data-later", later.has(id) && !near.has(id));
      if (id === current) this.current = nodes[i];
      canvas.append(nodes[i]);
    });
    const { scrollLeft, scrollTop } = this.box;
    const again = this.box.childElementCount > 0;
    // Scaled as a drawing, so that text keeps its lines; the frame gives it the scaled size.
    const frame = make("div", "frame");
    frame.append(canvas);
    this.box.replaceChildren(frame);
    this.apply();
    // The canvas changes its size with the interface's text.
    this.watch.disconnect();
    this.watch.observe(canvas);
    this.keep = again ? [scrollLeft, scrollTop] : null;
    if (this.keep) this.box.scrollTo(scrollLeft, scrollTop);
    return placed;
  }
  /** Where it was scrolled to before it was drawn again, for the first time its size is told. */
  private keep: [number, number] | null = null;

  fit() {
    this.zoom = null;
    this.apply();
  }

  zoomBy(factor: number) {
    const box = this.box;
    const before = Number((box.firstElementChild as HTMLElement | null)?.dataset.scale ?? 1);
    const middle = [(box.scrollLeft + box.clientWidth / 2) / before, (box.scrollTop + box.clientHeight / 2) / before];
    this.zoom = Math.min(2, Math.max(0.3, before * factor));
    this.apply();
    box.scrollTo(middle[0] * this.zoom - box.clientWidth / 2, middle[1] * this.zoom - box.clientHeight / 2);
  }

  private apply() {
    const box = this.box;
    const frame = box.firstElementChild as HTMLElement | null;
    if (!frame) return;
    const canvas = frame.firstElementChild as HTMLElement;
    const [width, height] = [this.size.width * rem(), this.size.height * rem()];
    const fit = Math.min(1, box.clientWidth / width, box.clientHeight / height);
    const scale = this.zoom ?? Math.max(SMALLEST, fit);
    canvas.style.transform = `scale(${scale})`;
    frame.dataset.scale = String(scale);
    frame.style.width = `${Math.floor(width * scale)}px`;
    frame.style.height = `${Math.floor(height * scale)}px`;
    if (this.keep) {
      box.scrollTo(...this.keep);
      this.keep = null;
      return;
    }
    if (this.zoom !== null) return;
    // What doesn't fit is scrolled to the current concept, or to the middle.
    const middle = this.current ? (this.current.offsetLeft + this.current.offsetWidth / 2) * scale : box.scrollWidth / 2;
    box.scrollLeft = middle - box.clientWidth / 2;
    box.scrollTop = this.current ? (this.current.offsetTop + this.current.offsetHeight / 2) * scale - box.clientHeight / 2 : 0;
  }
}

export function make(tag: string, className: string, text = "") {
  const node = document.createElement(tag);
  node.className = className;
  node.textContent = text;
  return node;
}

/** For text the Rust side has already rendered and escaped. */
export function html(tag: string, content: string, className = "") {
  const node = make(tag, className);
  node.innerHTML = content;
  drawMath(node);
  return node;
}
