/** Syncing with the person's repository, and updates of the app. */

import { invoke } from "@tauri-apps/api/core";
import { fail } from "./conversation";
import { $, scroller } from "./dom";
import { refreshKnowledge } from "./knowledge";
import { draw, nearBottom, toBottom } from "./messages";
import { drawChoice, drawStandard } from "./models";
import { forget, refreshSessions } from "./sessions";
import { chat, lastRoles, lastUsed, preferred, rolesOf, setPreferred, tutorOf } from "./state";
import type { Defaults, Shown, SyncState } from "./types";

let lastSync = 0;

export function repoState(repository: string | null) {
  $<HTMLInputElement>("repo").value = repository ?? "";
  $<HTMLInputElement>("repo").readOnly = repository !== null;
  $("repo-state").textContent = repository ? "Connected." : "";
  $("repo-save").hidden = repository !== null;
  $("repo-remove").hidden = $("sync").hidden = repository === null;
}

export function drawSync(state: SyncState) {
  $("sync").textContent = state.running ? "Syncing…" : (state.error ?? "Synced");
  $("sync").toggleAttribute("data-error", state.error !== null);
}

async function setRepository(address: string) {
  const buttons = [$<HTMLButtonElement>("repo-save"), $<HTMLButtonElement>("repo-remove")];
  buttons.forEach((b) => (b.disabled = true));
  $("repo-state").textContent = address ? "Connecting…" : "";
  try {
    repoState(await invoke<string | null>("set_repository", { address }));
    drawSync({ running: false, error: null, received: false });
    await showReceived();
  } catch (e) {
    $("repo-state").textContent = String(e);
  }
  buttons.forEach((b) => (b.disabled = false));
}

/** Shows what another device sent, without disturbing a reply on its way. */
export async function showReceived() {
  setPreferred(await invoke<Defaults>("current_choice"));
  if (!chat.id && chat.live === null) [chat.choice, chat.roles] = [tutorOf(preferred), rolesOf(preferred)];
  drawStandard();
  drawChoice();
  await refreshSessions();
  await refreshKnowledge();
  if (chat.id && chat.live === null && !document.querySelector(`#sessions li[data-id="${chat.id}"]`)) {
    forget(chat.id); // deleted on another device
    return fail("This chat was deleted on another device.");
  }
  const open = chat;
  if (!open.id || open.live !== null) return;
  const messages = await invoke<Shown[]>("open_session", { session: open.id });
  if (chat !== open || open.live !== null || JSON.stringify(messages) === JSON.stringify(open.messages)) return;
  const [follow, top] = [nearBottom(), scroller.scrollTop];
  open.messages = messages;
  open.choice = lastUsed(messages) ?? open.choice;
  open.roles = lastRoles(messages) ?? open.roles;
  draw();
  if (follow) toBottom();
  else scroller.scrollTop = top;
}

export function syncNow() {
  lastSync = Date.now();
  invoke("sync_now").catch(fail);
}

$("sync").onclick = syncNow;

/** Offers a newer version, if one was published. Without a connection there is nothing to say. */
async function offerUpdate() {
  const version = await invoke<string | null>("check_update").catch(() => null);
  if (!version) return;
  const button = $<HTMLButtonElement>("update");
  button.textContent = `Update to ${version}`;
  button.hidden = false;
  button.onclick = async () => {
    button.disabled = true;
    button.textContent = "Downloading…";
    await invoke("install_update").catch(fail);
    button.disabled = false;
    button.textContent = `Update to ${version}`;
  };
}
void offerUpdate();
$("repo-remove").onclick = () => setRepository("");
$("repo-form").onsubmit = (event) => {
  event.preventDefault();
  const address = $<HTMLInputElement>("repo").value.trim();
  if (address) setRepository(address);
};
// Coming back to the window is when work from another device matters.
window.addEventListener("focus", () => { if (Date.now() - lastSync > 60_000) syncNow(); });
