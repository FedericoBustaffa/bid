/** The window that searches for files, and the course files linked to a chat. */

import { invoke } from "@tauri-apps/api/core";
import { $, element, input } from "./dom";
import { chat, needsTools, noteName } from "./state";
import type { Place } from "./types";

export const finder = $<HTMLDialogElement>("finder");
export interface Search {
  place: Place;
  about: string;
  hint: string;
  pick: (path: string) => void;
  /** Set when several can be picked. */
  picked?: (path: string) => boolean;
}
export let search: Search;
/** Slower answers to earlier letters must not replace newer ones. */
export let asked = 0;

async function drawFound() {
  const now = ++asked;
  const shown = search;
  const message = (text: string) => $("finder-list").replaceChildren(element("li", "hint", text));
  try {
    const found = await invoke<string[] | null>("find_files", { place: shown.place, query: $<HTMLInputElement>("finder-search").value });
    if (now !== asked) return;
    if (!found) return message(`Choose your ${shown.place === "vault" ? "notes" : "course"} folders in Settings first.`);
    if (!found.length) return message("Nothing found");
    $("finder-list").replaceChildren(...found.map((path) => {
      const item = document.createElement("li");
      const button = element("button", "", noteName(path));
      button.append(element("small", "", path.split("/").slice(0, -1).join("/")));
      if (shown.picked) button.setAttribute("aria-pressed", String(shown.picked(path)));
      button.onclick = () => {
        shown.pick(path);
        if (shown.picked) button.setAttribute("aria-pressed", String(shown.picked(path)));
        else finder.close();
      };
      item.append(button);
      return item;
    }));
    move(0);
  } catch (e) {
    if (now === asked) message(String(e));
  }
}

/** Moves the choice that Enter takes. */
function move(by: number) {
  const all = [...$("finder-list").querySelectorAll("button")];
  const at = all.findIndex((b) => b.hasAttribute("data-current"));
  const next = Math.max(0, Math.min(all.length - 1, at + by));
  all.forEach((b, i) => b.toggleAttribute("data-current", i === next));
  all[next]?.scrollIntoView({ block: "nearest" });
}

export function openFinder(what: Search) {
  search = what;
  const field = $<HTMLInputElement>("finder-search");
  field.value = "";
  field.placeholder = field.ariaLabel = what.about;
  $("finder-note").textContent = what.hint;
  $("finder-foot").hidden = !what.picked;
  $("finder-list").replaceChildren(element("li", "hint", "Loading…"));
  finder.showModal();
  field.focus();
  drawFound();
}

$("finder-search").oninput = drawFound;
$("finder-search").onkeydown = (event) => {
  if (event.isComposing) return;
  const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
  if (step) move(step);
  else if (event.key === "Enter") $("finder-list").querySelector<HTMLButtonElement>("[data-current]")?.click();
  else return;
  event.preventDefault();
};
$("finder-done").onclick = () => finder.close();
finder.onclose = () => input.focus();

function linkFiles() {
  const target = chat;
  openFinder({
    place: "course",
    about: "Search course files",
    hint: "The tutor works from the files you pick. Arrows and Enter pick, Esc closes.",
    picked: (path) => target.files.includes(path),
    pick: (path) => {
      target.files = target.files.includes(path) ? target.files.filter((f) => f !== path) : [...target.files, path];
      if (chat === target) drawLinked();
    },
  });
}
$("link-files").onclick = linkFiles;

export function drawLinked() {
  const target = chat;
  $("link-files").hidden = !needsTools(target);
  $("linked").replaceChildren(...target.files.map((path) => {
    const item = element("li", "", noteName(path));
    item.title = path;
    const remove = element("button", "", "×");
    remove.ariaLabel = `Unlink ${noteName(path)}`;
    remove.onclick = () => {
      target.files = target.files.filter((f) => f !== path);
      drawLinked();
    };
    item.append(remove);
    return item;
  }));
}
