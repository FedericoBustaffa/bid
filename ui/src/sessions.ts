/** The sidebar: the chats, the search among them, and what can be done with one. */

import { invoke } from "@tauri-apps/api/core";
import { fail, open } from "./conversation";
import { $, element, input } from "./dom";
import { forgetChat } from "./handwriting";
import { draw, drawState } from "./messages";
import { blank, chat, setChat } from "./state";
import type { Hit, Summary } from "./types";
import { closeVisual } from "./visual";

export function drawSessions(sessions: Summary[]) {
  for (const [kind, id] of [["lesson", "lessons"], ["exam", "exams"], ["review", "reviews"], ["chat", "chats"]]) {
    const some = sessions.filter((s) => s.kind === kind);
    // A title over a single list would say nothing, if it's the chats.
    $(`${id}-title`).hidden = !some.length || (kind === "chat" && some.length === sessions.length);
    $(id).replaceChildren(...some.map(sessionItem));
  }
  drawState();
}

function sessionItem(s: Summary) {
  const item = document.createElement("li");
  item.dataset.id = s.id;
  const button = element("button", "open", s.title);
  button.title = s.title;
  button.onclick = () => open(s.id);
  const more = element("button", "more", "⋯");
  more.title = "Rename, export or delete";
  more.setAttribute("aria-label", `Rename, export or delete ${s.title}`);
  more.onclick = () => manage(s);
  item.oncontextmenu = (event) => { event.preventDefault(); manage(s); };
  item.append(button, more);
  return item;
}

export const manageDialog = $<HTMLDialogElement>("manage");
const DELETE = "Delete…";
let managed: Summary | null = null;

export function manage(s: Summary) {
  managed = s;
  $<HTMLInputElement>("manage-name").value = s.title;
  $("manage-note").textContent = "";
  $("manage-delete").textContent = DELETE;
  manageDialog.showModal();
  $<HTMLInputElement>("manage-name").select();
}

$<HTMLFormElement>("manage-form").onsubmit = async (event) => {
  event.preventDefault();
  try {
    await invoke("rename_session", { session: managed!.id, title: $<HTMLInputElement>("manage-name").value });
    manageDialog.close();
    await refreshSessions();
  } catch (e) {
    $("manage-note").textContent = String(e);
  }
};

$("manage-delete").onclick = async () => {
  const { id } = managed!;
  if ($("manage-delete").textContent === DELETE) {
    $("manage-delete").textContent = "Delete for good";
    $("manage-note").textContent = "The chat disappears from all your devices and can't be brought back in the app. What you learned in it stays in Knowledge. If you sync, old copies remain in the repository's git history.";
    return;
  }
  try {
    await invoke("delete_session", { session: id });
    forget(id);
    manageDialog.close();
    await refreshSessions();
  } catch (e) {
    $("manage-note").textContent = String(e);
  }
};
$("manage-export").onclick = async () => {
  try {
    $("manage-note").textContent = `Saved as ${await invoke<string>("export_session", { session: managed!.id })}`;
  } catch (e) {
    $("manage-note").textContent = String(e);
  }
};
$("manage-close").onclick = () => manageDialog.close();

/** Clears what the window still has of a deleted chat. */
export function forget(id: string) {
  forgetChat(id);
  if (chat.id !== id) return;
  closeVisual();
  setChat(blank());
  draw();
}

export async function refreshSessions() {
  drawSessions(await invoke<Summary[]>("sessions"));
  await searchChats();
}

export const searchBox = $<HTMLInputElement>("search");
let searches = 0;

/** Lists the chats with the words in the search box, in place of all of them. */
async function searchChats() {
  const query = searchBox.value.trim();
  const turn = ++searches;
  const hits = query ? await invoke<Hit[]>("search_sessions", { query }) : [];
  if (turn !== searches) return; // something else was typed meanwhile
  $("kinds").hidden = !!query;
  $("found").hidden = !query;
  const words = new RegExp(`(${query.split(/\s+/).map((w) => w.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join("|")})`, "giu");
  $("found").replaceChildren(...hits.map((hit) => {
    const item = sessionItem(hit);
    const button = item.querySelector<HTMLElement>(".open")!;
    button.onclick = () => open(hit.id, hit.message);
    if (hit.around) {
      const around = element("small", "");
      // Splitting by a group keeps what matched, at the odd places.
      around.append(...hit.around.split(words).map((part, i) => (i % 2 ? element("mark", "", part) : part)));
      button.append(around);
    }
    return item;
  }));
  if (query && !hits.length) $("found").append(element("li", "hint", "Nothing found"));
  drawState();
}

let typing = 0;
searchBox.oninput = () => {
  clearTimeout(typing);
  typing = window.setTimeout(() => searchChats().catch(fail), searchBox.value ? 150 : 0);
};
searchBox.onkeydown = async (event) => {
  if (event.isComposing || !["Enter", "Escape"].includes(event.key)) return;
  event.preventDefault();
  clearTimeout(typing);
  if (event.key === "Escape") searchBox.value = "";
  await searchChats().catch(fail);
  if (event.key === "Enter") $("found").querySelector<HTMLButtonElement>(".open")?.click();
  else input.focus();
};

/** Hidden or not is remembered on this device. */
export function showSidebar(show: boolean) {
  document.querySelector("nav")!.toggleAttribute("data-closed", !show);
  for (const button of document.querySelectorAll(".nav-toggle")) button.setAttribute("aria-expanded", String(show));
  localStorage.setItem("sidebar", show ? "" : "hidden");
}
export const sidebarShown = () => !document.querySelector("nav")!.hasAttribute("data-closed");
for (const button of document.querySelectorAll<HTMLElement>(".nav-toggle")) button.onclick = () => showSidebar(!sidebarShown());
showSidebar(localStorage.getItem("sidebar") !== "hidden");
// Only from now on: at startup the sidebar is simply there or not.
requestAnimationFrame(() => requestAnimationFrame(() => document.body.classList.add("moving")));

export function openNeighbour(by: number) {
  const all = [...$("sessions").querySelectorAll<HTMLElement>("li[data-id]")].filter((item) => item.offsetParent);
  const at = all.findIndex((item) => item.dataset.id === chat.id);
  const next = all[at < 0 ? (by > 0 ? 0 : all.length - 1) : at + by];
  next?.scrollIntoView({ block: "nearest" });
  next?.querySelector<HTMLElement>(".open")!.click();
}
