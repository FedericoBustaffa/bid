/** The map of the open lesson, over its messages. */

import { invoke } from "@tauri-apps/api/core";
import { fail, open, reveal } from "./conversation";
import { $, element, input } from "./dom";
import { label, MapView, type Start as ConceptStart } from "./map";
import { drawMath } from "./math";
import { chat } from "./state";
import type { LessonMap } from "./types";

let shownMap: LessonMap | null = null;
export let mapOpen = false;
let mapSelected = "";
/** The first click on a concept shows its links, the second goes to where it was started. */
const lessonMap = new MapView($("lesson-map-box"), (concept) => {
  if (!shownMap) return;
  const start = shownMap.starts[concept];
  if (concept && concept === mapSelected && start) return goTo(start);
  mapSelected = concept === mapSelected ? "" : concept;
  drawMapOf(shownMap);
});

function goTo({ session, message }: ConceptStart) {
  closeMap();
  if (session !== chat.id) return void open(session, message);
  reveal(message);
}

function drawMapOf(map: LessonMap) {
  const { concepts } = map.topic;
  lessonMap.draw(concepts, { selected: mapSelected, current: map.current ?? "", progress: true });
  const chosen = concepts.find((c) => c.id === mapSelected);
  const foot = $("lesson-map-foot");
  if (!chosen) return foot.replaceChildren(element("span", "", "Click a concept to see what it is linked to."));
  const name = element("strong", "");
  name.innerHTML = chosen.name; // rendered by the Rust side, like the messages
  drawMath(name);
  const start = map.starts[chosen.id];
  foot.replaceChildren(name, element("span", "", label(chosen)));
  if (!start) return;
  const go = element("button", "", start.session === chat.id ? "Go to where it started" : "Open the chat where it started");
  go.onclick = () => goTo(start);
  foot.append(go);
}

export function closeMap() {
  mapOpen = false;
  mapSelected = "";
  const button = $("lesson-map-open");
  button.textContent = "Map";
  button.setAttribute("aria-expanded", "false");
  const box = $("lesson-map");
  if (box.hidden) return;
  // It fades away first, unless it is opened again meanwhile.
  box.toggleAttribute("data-closing", true);
  setTimeout(() => {
    if (mapOpen) return;
    box.hidden = true;
    lessonMap.clear(); // so that it opens on the current concept again
  }, 180);
}

/** Shows, hides or refreshes the map of the open lesson. */
export async function drawLessonMap(show = mapOpen) {
  const shown = chat;
  const button = $("lesson-map-open");
  button.hidden = !shown.lesson || !shown.id;
  const map = show && !button.hidden
    ? await invoke<LessonMap | null>("lesson_map", { session: shown.id })
    : null;
  if (chat !== shown) return; // another chat was opened meanwhile
  if (!map) return closeMap();
  mapOpen = true;
  shownMap = map;
  $("lesson-map").removeAttribute("data-closing");
  $("lesson-map").hidden = false;
  button.textContent = "Close map";
  button.setAttribute("aria-expanded", "true");
  const { concepts, name } = map.topic;
  const steps = concepts.filter((c) => !c.root && !c.goal);
  const covered = steps.filter((c) => c.status !== "new" && c.status !== "learning").length;
  $("lesson-map-title").textContent = name;
  $("lesson-map-note").textContent = `${covered} of ${steps.length} covered`;
  drawMapOf(map);
}

$("lesson-map-open").onclick = () => {
  if (!mapOpen) return void drawLessonMap(true).catch(fail);
  closeMap();
  input.focus();
};
