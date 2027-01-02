/** Theme, fonts and sizes, kept on this device: others may have other fonts and another screen. */

import { $ } from "./dom";
import { setMathFont } from "./math";
import "./fonts.css";
import { invoke } from "@tauri-apps/api/core";

type Theme = "dark" | "oled" | "light" | "system";
/** The interface and the chat have a font and a size each, so reading larger doesn't zoom the app. */
interface Look { theme: Theme; uiFont: string; uiSize: number; chatFont: string; chatSize: number; mono: string }
const KEY = "look";
const standard: Look = { theme: "oled", uiFont: "", uiSize: 14, chatFont: "", chatSize: 16, mono: "" };
const sizes = { uiSize: [12, 20], chatSize: [12, 28] } as const;
/** Used for code until another is chosen, and if it is installed. */
const CODE = "JetBrainsMono Nerd Font";
/** The text fonts that come with the app, each with the one for its formulas. */
const included: Record<string, string> = { Luciole: "Luciole Math", "Fira Sans": "Fira Math", "Noto Sans": "Noto Sans Math", "Libertinus Serif": "Libertinus Math" };

const within = (which: keyof typeof sizes, size: number) => Math.min(sizes[which][1], Math.max(sizes[which][0], Math.round(size) || standard[which]));

function read(): Look {
  try {
    const saved = JSON.parse(localStorage.getItem(KEY) ?? "{}");
    // Before, one font and one size were for everything.
    const all = { ...standard, ...(saved.font !== undefined && { uiFont: saved.font, chatFont: saved.font }), ...(saved.size && { chatSize: saved.size }), ...saved };
    return {
      theme: ["dark", "oled", "light", "system"].includes(all.theme) ? all.theme : standard.theme,
      uiFont: String(all.uiFont),
      uiSize: within("uiSize", Number(all.uiSize)),
      chatFont: String(all.chatFont),
      chatSize: within("chatSize", Number(all.chatSize)),
      mono: String(all.mono),
    };
  } catch {
    return { ...standard };
  }
}

const look = read();
const quoted = (name: string, otherwise: string) => (name ? JSON.stringify(name) : otherwise);
export const size = () => look.chatSize;
export const textFont = () => quoted(look.chatFont, "system-ui");
/** The colors in use: following the system, the dark ones are not those of OLED. */
export const shade = (): "light" | "dark" | "oled" =>
  look.theme !== "system" ? look.theme : matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";

let redraw = () => {};
let drawn = "";

/** Tells what has its colors written in, such as a visual's frame, that they changed. */
function announceTheme() {
  if (drawn === shade()) return;
  drawn = shade();
  document.dispatchEvent(new Event("themechange"));
}

function apply() {
  const root = document.documentElement;
  root.dataset.theme = look.theme;
  // Everything measured in rem follows the interface's size; the chat has its own.
  root.style.fontSize = `${look.uiSize}px`;
  root.style.setProperty("--ui-font", quoted(look.uiFont, "system-ui"));
  root.style.setProperty("--chat-font", textFont());
  root.style.setProperty("--chat-size", `${look.chatSize}px`);
  root.style.setProperty("--mono", quoted(look.mono, `"${CODE}", ui-monospace`));
  for (const [id, value] of [["look-ui-size", look.uiSize], ["look-chat-size", look.chatSize]] as const) {
    $<HTMLInputElement>(id).value = String(value);
    $<HTMLInputElement>(`${id}-number`).value = String(value);
  }
  $<HTMLSelectElement>("look-theme").value = look.theme;
  for (const button of document.querySelectorAll<HTMLElement>("[data-theme-choice]")) button.setAttribute("aria-pressed", String(button.dataset.themeChoice === (look.theme === "oled" ? "dark" : look.theme)));
  announceTheme();
  setMathFont(included[look.chatFont] ?? "");
  redraw();
}

function change(next: Partial<Look>) {
  Object.assign(look, next);
  localStorage.setItem(KEY, JSON.stringify(look));
  apply();
}

/** Makes the chat's text larger or smaller, or as it was at first. */
export const resizeChat = (by: number | null) => change({ chatSize: by === null ? standard.chatSize : within("chatSize", look.chatSize + by) });

function fill(id: string, names: string[], chosen: string, standard = "System default") {
  const select = $<HTMLSelectElement>(id);
  // A font that was removed stays in the list, so that it isn't changed by itself.
  const all = chosen && !names.includes(chosen) ? [chosen, ...names] : names;
  select.replaceChildren(new Option(standard, ""), ...all.map((name) => new Option(name, name)));
  select.value = chosen;
}

function fillAll(text: string[], code: string[]) {
  const all = [...Object.keys(included), ...text.filter((name) => !(name in included))];
  fill("look-ui-font", all, look.uiFont);
  fill("look-chat-font", all, look.chatFont);
  fill("look-mono", code.filter((name) => name !== CODE), look.mono, !text.length || text.includes(CODE) ? CODE : undefined);
}

let listed = false;
/** Called when Settings opens, since finding the fonts takes a moment. */
export async function listFonts() {
  if (listed) return;
  const { text, code } = await invoke<{ text: string[]; code: string[] }>("fonts");
  listed = true;
  fillAll(text, code);
}

/** `changed` is called whenever the text may take another room. */
export function startLook(changed: () => void) {
  redraw = changed;
  fillAll([], []);
  apply();
  const value = (id: string) => $<HTMLInputElement | HTMLSelectElement>(id).value;
  $("look-theme").onchange = () => change({ theme: value("look-theme") as Theme });
  for (const button of document.querySelectorAll<HTMLElement>("[data-theme-choice]")) button.onclick = () => change({ theme: button.dataset.themeChoice as Theme });
  // Following the system, the colors change without a choice being made here.
  matchMedia("(prefers-color-scheme: dark)").addEventListener("change", announceTheme);
  $("look-ui-font").onchange = () => change({ uiFont: value("look-ui-font") });
  $("look-chat-font").onchange = () => change({ chatFont: value("look-chat-font") });
  $("look-mono").onchange = () => change({ mono: value("look-mono") });
  // The interface's size moves the slider itself, so it applies on release: applying it
  // while dragging would make the whole window flicker.
  $("look-ui-size").oninput = () => ($<HTMLInputElement>("look-ui-size-number").value = value("look-ui-size"));
  $("look-ui-size").onchange = () => change({ uiSize: within("uiSize", Number(value("look-ui-size"))) });
  $("look-chat-size").oninput = () => change({ chatSize: within("chatSize", Number(value("look-chat-size"))) });
  // Written by hand.
  $("look-ui-size-number").onchange = () => change({ uiSize: within("uiSize", Number(value("look-ui-size-number"))) });
  $("look-chat-size-number").onchange = () => change({ chatSize: within("chatSize", Number(value("look-chat-size-number"))) });
  $("look-reset").onclick = () => {
    change(standard);
    for (const id of ["look-ui-font", "look-chat-font", "look-mono"]) $<HTMLSelectElement>(id).value = "";
  };
}
