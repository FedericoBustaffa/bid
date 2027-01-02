/** Puts the window together: what its buttons and shortcuts do, and how it starts. */

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { setInput } from "./composer";
import { begin, fail, open } from "./conversation";
import { $, input, list, scroller } from "./dom";
import { startDropdowns } from "./dropdown";
import { finder, openFinder } from "./finder";
import { startHandwriting } from "./handwriting";
import { closeKnowledge, onOpenSession, onStudy, openKnowledge } from "./knowledge";
import { mapOpen } from "./lessonmap";
import { resizeChat, startLook } from "./look";
import { draw, drawState, toBottom } from "./messages";
import { drawChoice, loadModels, modelsDialog } from "./models";
import { animateDialogs, closeTopDialog } from "./motion";
import { drawKeys, voiceForm } from "./providers";
import { drawSessions, manageDialog, openNeighbour, searchBox, showSidebar, sidebarShown } from "./sessions";
import { openSettings, settingsDialog, showSettingsTab } from "./settings";
import { settle, startSettling } from "./settle";
import { startShortcuts } from "./shortcuts";
import { chat, models, preferred, rolesOf, setChat, setPreferred, tutorOf } from "./state";
import { drawSync, repoState, showReceived, syncNow } from "./sync";
import type { Chat, Start, SyncState } from "./types";
import { closeVisual, visualShown } from "./visual";
import { startVoice, type VoiceKey } from "./voice";
import { used } from "./ways";

$("knowledge-open").onclick = () => openKnowledge();
$("new-review").onclick = () => openFinder({
  place: "vault",
  about: "Search notes",
  hint: "Only the note you choose is read and sent to the chat's provider. It is never changed.",
  pick: (path) => begin(null, "Review this note.", path),
});
$("new-lesson").onclick = () => begin("");
$("new-exam").onclick = () => begin(null, "", null, true);
onStudy((topic, name) => begin(topic, `Let's continue with ${name}.`));
onOpenSession((id, message) => open(id, message));
// Tab moves nothing anywhere. The code editor handles it first, to indent.
document.addEventListener("keydown", (event) => {
  if (event.key === "Tab") event.preventDefault();
});
/** Does what clicking a button would, if it can be clicked now. */
function press(id: string) {
  const button = $<HTMLButtonElement>(id);
  if (!button.hidden && !button.disabled) button.click();
}
/** For what belongs to the chat, which Knowledge may be covering. */
const inChat = (run: () => void) => () => { if (!$("chat").hidden) run(); };

function backToChat() {
  closeKnowledge();
  input.focus();
}

/** Closes what is on top, one thing at a time. */
function escape() {
  const menu = document.querySelector<HTMLElement>(".menu:popover-open");
  if (menu) menu.hidePopover();
  else if (closeTopDialog()) return true;
  else if (!$("knowledge").hidden) $("back").hidden ? backToChat() : press("back");
  else if (mapOpen) press("lesson-map-open");
  else if (visualShown()) press("visual-close");
  else return false;
  return true;
}
$("welcome-close").onclick = () => $<HTMLDialogElement>("welcome").close();
$<HTMLDialogElement>("welcome").onclose = () => localStorage.setItem("welcomed", "yes");
$("page-close").onclick = () => $<HTMLDialogElement>("page").close();
for (const dialog of [modelsDialog, settingsDialog, manageDialog, $<HTMLDialogElement>("page"), finder]) {
  dialog.onclick = (event) => { if (event.target === dialog) dialog.close(); };
}
document.addEventListener("click", (event) => {
  const link = (event.target as Element).closest("a");
  if (!link) return;
  event.preventDefault();
  const url = link.getAttribute("href");
  if (url) invoke("open_link", { url }).catch(fail);
});

startShortcuts({
  "new-lesson": () => press("new-lesson"),
  "new-exam": () => press("new-exam"),
  "new-review": () => press("new-review"),
  "new-chat": () => press("new"),
  knowledge: () => ($("knowledge").hidden ? press("knowledge-open") : backToChat()),
  search: () => {
    if (sidebarShown()) return searchBox.select();
    showSidebar(true);
    // It can't take the focus until it has started to slide in.
    requestAnimationFrame(() => requestAnimationFrame(() => searchBox.select()));
  },
  previous: () => openNeighbour(-1),
  next: () => openNeighbour(1),
  sidebar: () => showSidebar(!sidebarShown()),
  settings: () => {
    if (settingsDialog.open) settingsDialog.close();
    else if (!document.querySelector("dialog[open]")) openSettings();
  },
  write: backToChat,
  stop: inChat(() => { if (chat.live !== null && chat.id) invoke("stop", { session: chat.id }).catch(fail); }),
  files: inChat(() => press("link-files")),
  map: inChat(() => press("lesson-map-open")),
  handwriting: inChat(() => press("pair-open")),
  dictate: inChat(() => press($("voice-bar").hidden ? "voice" : "voice-done")),
  manage: inChat(() => $("sessions").querySelector<HTMLElement>(`li[data-id="${chat.id}"] .more`)?.click()),
  tutor: inChat(() => press("model")),
  helper: inChat(() => press("helper-model")),
  vision: inChat(() => press("vision-model")),
  larger: () => resizeChat(1),
  smaller: () => resizeChat(-1),
  standard: () => resizeChat(null),
  sync: () => press("sync"),
}, escape);
startDropdowns();
animateDialogs();
startSettling(list, scroller);
startLook(() => { setInput(input.value); settle(true); });
try {
  invoke<VoiceKey>("voice_key").then((state) => $("voice-key").replaceChildren(voiceForm(state)), fail);
  await startVoice({
    put(text) {
      if (text.trim()) used("dictation");
      // Where the cursor was, apart from what is around it.
      const [before, after] = [input.value.slice(0, input.selectionStart), input.value.slice(input.selectionEnd)];
      const start = before + (before && !/\s$/.test(before) ? " " : "") + text;
      setInput(start + (after && !/^\s/.test(after) ? " " : "") + after);
      input.focus();
      input.setSelectionRange(start.length, start.length);
    },
    ask() {
      openSettings();
      $("tab-providers").click();
      const field = document.getElementById("key-deepgram");
      field?.scrollIntoView({ block: "center" });
      field?.focus();
    },
    fail,
  });
  await startHandwriting<Chat>({
    current: () => chat,
    show(other) {
      closeKnowledge();
      closeVisual();
      setChat(other);
      draw();
      toBottom();
    },
    title: (other) => document.querySelector(`#sessions li[data-id="${other.id}"] .open`)?.textContent ?? "a new chat",
    settled(other) {
      if (!other.error?.startsWith("A handwritten page")) return;
      other.error = null;
      drawState();
    },
    reader(other) {
      const reader = other.roles.vision ?? other.choice;
      const model = models.get(reader.provider)?.find((m) => m.id === reader.model);
      if (model && !model.vision) return { problem: `${model.name} can't look at pictures. Choose a vision model and read it again, or type the text.` };
      // Reading needs little thinking.
      return { choice: model?.efforts.includes("low") ? { ...reader, effort: "low" } : reader };
    },
  });
  await listen<SyncState>("sync", ({ payload }) => {
    drawSync(payload);
    if (payload.received) showReceived().catch(fail);
  });
  const state = await invoke<Start>("start");
  setPreferred(state.choice);
  [chat.choice, chat.roles] = [tutorOf(preferred), rolesOf(preferred)];
  drawChoice();
  drawSessions(state.sessions);
  drawKeys(state.keys);
  repoState(state.repository);
  syncNow();
  if (!state.keys.some((k) => k.saved || k.variable)) {
    showSettingsTab($("tab-providers"));
    openSettings();
  }
  else input.focus();
  // Only for the display names; the picker reports errors.
  for (const key of state.keys) if (key.saved || key.variable) loadModels(key.provider).catch(() => {});
} catch (e) {
  fail(e);
}
