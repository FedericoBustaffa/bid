import { layout } from "./layout";
import { command } from "./keys";
import { drawMath } from "./math";

export type Status = "new" | "assumed" | "learning" | "overview" | "shaky" | "solid" | "fading" | "faded";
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

/** Below this, names can't be read, so the map scrolls instead. */
const SMALLEST = 0.5;

export function label(concept: Concept) {
  if (concept.goal && concept.status === "new") return "goal";
  const chance = concept.chance !== null && ["solid", "fading", "faded"].includes(concept.status);
  return names[concept.status] + (chance ? ` · ${Math.round(concept.chance! * 100)}%` : "");
}

/** A topic's concepts and what they require, in a box that can be zoomed and scrolled. */
export class MapView {
  /** Null keeps the whole map in view. */
  private zoom: number | null = null;
  private current: HTMLElement | null = null;

  constructor(private box: HTMLElement, private choose: (concept: string) => void) {
    box.classList.add("map");
    box.addEventListener("wheel", (event) => {
      // Pinching on a touchpad arrives as Ctrl.
      if (!event.ctrlKey && !command(event)) return;
      event.preventDefault();
      this.zoomBy(event.deltaY < 0 ? 1.1 : 1 / 1.1);
    }, { passive: false });
    new ResizeObserver(() => { if (this.zoom === null && box.clientWidth) this.apply(); }).observe(box);
  }

  clear() {
    this.box.replaceChildren();
  }

  /** `current` is the concept a lesson is on. */
  /** Returns the size it needs. */
  draw(concepts: Concept[], { selected = "", current = "" }: { selected?: string; current?: string }) {
    const placed = layout(concepts);
    const canvas = make("div", "canvas");
    canvas.style.width = `${placed.width}px`;
    canvas.style.height = `${placed.height}px`;
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.setAttribute("width", String(placed.width));
    svg.setAttribute("height", String(placed.height));
    const near = selected || current;
    for (const edge of placed.edges) {
      const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
      path.setAttribute("d", edge.path);
      if (edge.from === near || edge.to === near) path.setAttribute("data-near", "");
      svg.append(path);
    }
    canvas.append(svg);
    this.current = null;
    for (const concept of concepts) {
      const node = make("button", "node");
      const { x, y } = placed.at.get(concept.id)!;
      node.style.left = `${x}px`;
      node.style.top = `${y}px`;
      node.dataset.status = concept.status;
      node.setAttribute("aria-pressed", String(concept.id === selected));
      node.append(html("span", concept.name, "name"), make("small", "", label(concept)));
      if (concept.id === current) {
        node.setAttribute("aria-current", "step");
        this.current = node;
      }
      node.onclick = () => this.choose(concept.id);
      canvas.append(node);
    }
    const { scrollLeft, scrollTop } = this.box;
    // Scaled as a drawing, so that text keeps its lines; the frame gives it the scaled size.
    const frame = make("div", "frame");
    frame.append(canvas);
    this.box.replaceChildren(frame);
    this.apply();
    if (this.zoom !== null) this.box.scrollTo(scrollLeft, scrollTop);
    return placed;
  }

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
    const [width, height] = [parseFloat(canvas.style.width), parseFloat(canvas.style.height)];
    const fit = Math.min(1, box.clientWidth / width, box.clientHeight / height);
    const scale = this.zoom ?? Math.max(SMALLEST, fit);
    canvas.style.transform = `scale(${scale})`;
    frame.dataset.scale = String(scale);
    frame.style.width = `${Math.floor(width * scale)}px`;
    frame.style.height = `${Math.floor(height * scale)}px`;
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
