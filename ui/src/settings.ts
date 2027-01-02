/** The Settings window: its tabs and the folders. */

import { invoke } from "@tauri-apps/api/core";
import { fail } from "./conversation";
import { $, element } from "./dom";
import { listFonts } from "./look";
import { drawStandard } from "./models";
import { count } from "./state";
import type { FolderState, Place } from "./types";

export const settingsDialog = $<HTMLDialogElement>("settings");

const places: Record<Place, string> = { course: "PDF", vault: "note", other: "file" };
/** One list per use. A click on a folder shows what can be done with it. */
function drawFolders(place: Place, folders: FolderState[]) {
  $(`${place}-state`).textContent = "";
  $(`${place}-list`).replaceChildren(...folders.map(({ folder, files, error }) => {
    const item = element("li", "");
    const open = element("button", "folder") as HTMLButtonElement;
    open.append(element("span", "", folder), element("small", error ? "bad" : "", error ?? `${count(files)} ${places[place]}${files === 1 ? "" : "s"}`));
    open.title = folder;
    const actions = element("div", "field");
    const button = (label: string, action: () => void, className = "") => {
      const node = element("button", className, label) as HTMLButtonElement;
      node.onclick = action;
      actions.append(node);
    };
    button("Change…", () => changeFolders(place, "choose_folder", { instead: folder }));
    button("Remove", () => changeFolders(place, "remove_folder", { folder }));
    const show = (on: boolean) => { actions.hidden = !on; open.setAttribute("aria-expanded", String(on)); };
    open.onclick = () => {
      const on = Boolean(actions.hidden);
      for (const other of document.querySelectorAll<HTMLElement>(".folder[aria-expanded=true]")) if (other !== open) other.click();
      show(on);
    };
    show(false);
    item.append(open, actions);
    return item;
  }));
}
async function changeFolders(place: Place, command: "choose_folder" | "remove_folder", what: { instead?: string; folder?: string }) {
  // The system's window doesn't stop clicks here, and one at a time is enough.
  const buttons = document.querySelectorAll<HTMLButtonElement>(".folders button");
  buttons.forEach((b) => (b.disabled = true));
  $(`${place}-state`).textContent = "";
  try {
    const folders = await invoke<FolderState[] | null>(command, { place, ...what });
    if (folders) drawFolders(place, folders);
  } catch (e) {
    $(`${place}-state`).textContent = String(e);
  } finally {
    buttons.forEach((b) => (b.disabled = false));
  }
}
for (const place of Object.keys(places) as Place[]) $(`${place}-add`).onclick = () => changeFolders(place, "choose_folder", {});
const settingsTabs = [...document.querySelectorAll<HTMLElement>("#settings-tabs button")];
export function showSettingsTab(shown: HTMLElement) {
  for (const tab of settingsTabs) {
    tab.setAttribute("aria-selected", String(tab === shown));
    tab.tabIndex = tab === shown ? 0 : -1;
    $(tab.getAttribute("aria-controls")!).hidden = tab !== shown;
  }
}
showSettingsTab(settingsTabs[0]);
for (const [i, tab] of settingsTabs.entries()) {
  tab.onclick = () => showSettingsTab(tab);
  tab.onkeydown = (event) => {
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (!step) return;
    event.preventDefault();
    const next = settingsTabs[(i + step + settingsTabs.length) % settingsTabs.length];
    showSettingsTab(next);
    next.focus();
  };
}

export function openSettings() {
  settingsDialog.showModal();
  settingsDialog.focus();
  listFonts().catch(fail);
  $("models-state").textContent = "";
  drawStandard();
  for (const place of Object.keys(places) as Place[]) {
    invoke<FolderState[]>("folders", { place }).then((all) => drawFolders(place, all), (e) => { $(`${place}-state`).textContent = String(e); });
  }
}
$("settings-open").onclick = openSettings;
$("settings-close").onclick = () => settingsDialog.close();
