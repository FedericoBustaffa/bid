/** Fonts and size, kept on this device: others may have other fonts and another screen. */

import { invoke } from "@tauri-apps/api/core";
import { command } from "./keys";

interface Look { font: string; mono: string; size: number }
const KEY = "look";
const standard: Look = { font: "", mono: "", size: 16 };
const [LEAST, MOST] = [12, 26];
/** Used for code until another is chosen, and if it is installed. */
const CODE = "JetBrainsMono Nerd Font";

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

function read(): Look {
  try {
    const saved = { ...standard, ...JSON.parse(localStorage.getItem(KEY) ?? "{}") };
    return { font: String(saved.font), mono: String(saved.mono), size: within(Number(saved.size) || standard.size) };
  } catch {
    return { ...standard };
  }
}

const within = (size: number) => Math.min(MOST, Math.max(LEAST, Math.round(size)));
const look = read();
const quoted = (name: string, otherwise: string) => (name ? JSON.stringify(name) : otherwise);
export const size = () => look.size;
export const textFont = () => quoted(look.font, "system-ui");

let redraw = () => {};

function apply() {
  const { style } = document.documentElement;
  style.setProperty("--font", textFont());
  style.setProperty("--mono", quoted(look.mono, `"${CODE}", ui-monospace`));
  style.fontSize = `${look.size}px`;
  $<HTMLInputElement>("look-size").value = String(look.size);
  $("look-size-label").textContent = `${look.size} px`;
  redraw();
}

function change(next: Partial<Look>) {
  Object.assign(look, next);
  localStorage.setItem(KEY, JSON.stringify(look));
  apply();
}

function fill(id: string, names: string[], chosen: string, standard = "System default") {
  const select = $<HTMLSelectElement>(id);
  // A font that was removed stays in the list, so that it isn't changed by itself.
  const all = chosen && !names.includes(chosen) ? [chosen, ...names] : names;
  select.replaceChildren(new Option(standard, ""), ...all.map((name) => new Option(name, name)));
  select.value = chosen;
}

let listed = false;
/** Called when Settings opens, since finding the fonts takes a moment. */
export async function listFonts() {
  if (listed) return;
  const { text, code } = await invoke<{ text: string[]; code: string[] }>("fonts");
  listed = true;
  fill("look-font", text, look.font);
  fill("look-mono", code.filter((name) => name !== CODE), look.mono, text.includes(CODE) ? CODE : undefined);
}

/** `changed` is called whenever the text may take another room. */
export function startLook(changed: () => void) {
  redraw = changed;
  fill("look-font", [], look.font);
  fill("look-mono", [], look.mono, CODE);
  apply();
  $("look-font").onchange = () => change({ font: $<HTMLSelectElement>("look-font").value });
  $("look-mono").onchange = () => change({ mono: $<HTMLSelectElement>("look-mono").value });
  $("look-size").oninput = () => change({ size: within(Number($<HTMLInputElement>("look-size").value)) });
  $("look-reset").onclick = () => {
    change(standard);
    $<HTMLSelectElement>("look-font").value = $<HTMLSelectElement>("look-mono").value = "";
  };
  addEventListener("keydown", (event) => {
    if (!command(event)) return;
    const to = { "+": look.size + 1, "=": look.size + 1, "-": look.size - 1, "0": standard.size }[event.key];
    if (to === undefined) return;
    event.preventDefault();
    change({ size: within(to) });
  });
}
