import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { closeKnowledge, onOpenSession, onStudy, openKnowledge, refreshKnowledge } from "./knowledge";
import { MapView, type Topic } from "./map";
import { drawMath } from "./math";

interface Summary { id: string; title: string; updated: number; kind: "chat" | "lesson" | "review" }
interface Note { path: string; name: string }
type Place = "course" | "vault"
interface PageRef { file: string; page: number }
interface FolderState { folder: string; files: number; error: string | null }
interface Recorded { html: string; entries: string[]; undone: boolean }
interface Shown { role: "user" | "assistant"; html: string; provider: Provider | null; model: string | null; effort: string | null; cost: number | null; tokens: number | null; incomplete: string | null; lesson: string | null; note: string | null; records: Recorded[]; pages: PageRef[] }
type Provider = "openrouter" | "google";
interface Choice { provider: Provider; model: string; effort?: string | null }
interface Model { provider: Provider; id: string; name: string; price: [number, number] | null; efforts: string[]; default_effort: string | null; tools: boolean; vision: boolean }
interface KeyState { provider: Provider; name: string; saved: boolean; variable: string | null; error: string | null }
interface Start { sessions: Summary[]; choice: Choice; keys: KeyState[]; repository: string | null }
interface SyncState { running: boolean; error: string | null; received: boolean }
type Update = { kind: "started"; session: string; messages: Shown[] } | { kind: "text"; html: string };
interface Outcome { messages: Shown[]; error: string | null }

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const scroller = $("scroll");
const list = $("messages");
const input = $<HTMLTextAreaElement>("input");
const sendButton = $<HTMLButtonElement>("send");
const modelsDialog = $<HTMLDialogElement>("models");
const settingsDialog = $<HTMLDialogElement>("settings");

/** What a chat shows: its messages, the reply arriving now, and its last error. */
interface Chat { id: string | null; messages: Shown[]; live: string | null; error: string | null; choice: Choice; /** In lessons, the topic's id or "". */ lesson: string | null; /** In reviews, the note's path. */ note: string | null }

/** What new chats start with: the last model picked. */
let preferred: Choice = { provider: "openrouter", model: "" };
const blank = (lesson: string | null = null, note: string | null = null): Chat => ({ id: null, messages: [], live: null, error: null, choice: preferred, lesson, note });
let chat = blank();
/** Chats with a reply on its way, which go on while another one is open. */
const busy = new Map<string, Chat>();
const providerNames: Record<Provider, string> = { openrouter: "OpenRouter", google: "Google" };
const models = new Map<Provider, Model[]>();
/** The list open in the picker. */
let tab: Provider = "openrouter";

function element(tag: string, className: string, text = "") {
  const node = document.createElement(tag);
  node.className = className;
  node.textContent = text;
  return node;
}

function body(html: string) {
  const node = element("div", "body");
  node.innerHTML = html; // rendered by the Rust side, which escapes any HTML in the text
  drawMath(node);
  return node;
}

function draw() {
  list.replaceChildren(
    ...chat.messages.map((m, i) => {
      const node = element("article", m.role);
      node.append(body(m.html));
      if (m.pages.length) node.append(pageList(m.pages));
      if (m.records.length) node.append(recordList(m.records));
      if (m.role === "assistant") {
        const last = i === chat.messages.length - 1;
        const foot = element("footer", "", [m.model, m.effort && `thinking ${effortName(m.effort)}`, m.incomplete && `Incomplete: ${m.incomplete}`].filter(Boolean).join(" · "));
        if (last && chat.live === null) foot.append(retryButton("Reply again"));
        node.append(foot);
      }
      return node;
    }),
  );
  if (chat.lesson !== null && !chat.messages.length) {
    list.append(element("p", "welcome", "Say what you want to learn and why, and paste any course material you want to follow. What you show you know is recorded, and you can undo it."));
  }
  if (chat.note !== null && !chat.messages.length) {
    list.append(element("p", "welcome", `The tutor will read ${noteName(chat.note)} and point out errors, gaps and unclear passages, with hints rather than corrections. It reads the note again at each message, so you can edit it in Obsidian and ask again.`));
  }
  input.placeholder = chat.lesson === null && chat.note === null ? "Ask something" : "Answer or ask something";
  if (chat.live !== null) {
    const node = element("article", "assistant");
    node.id = "live";
    list.append(node);
    drawLive();
  } else if (chat.messages.at(-1)?.role === "user") {
    list.append(retryButton("Try again"));
  }
  const cost = chat.messages.reduce((sum, m) => sum + (m.cost ?? 0), 0);
  const tokens = chat.messages.reduce((sum, m) => sum + (m.tokens ?? 0), 0);
  $("cost").textContent = [
    cost && `$${cost.toFixed(cost < 0.01 ? 4 : 2)}`,
    tokens && `${tokens.toLocaleString("en")} tokens`,
  ].filter(Boolean).join(" + ");
  drawChoice();
  drawState();
  drawLessonMap().catch(fail);
}

function drawLive() {
  const node = document.getElementById("live");
  if (!node || chat.live === null) return;
  const follow = nearBottom();
  node.replaceChildren(chat.live ? body(chat.live) : element("p", "waiting", "Thinking…"));
  if (follow) toBottom();
}

function drawState() {
  const running = chat.live !== null;
  sendButton.textContent = running ? "Stop" : "Send";
  $("error").textContent = chat.error ?? "";
  $("error").hidden = !chat.error;
  for (const item of $("sessions").querySelectorAll("li")) item.toggleAttribute("data-open", item.dataset.id === chat.id);
}

/** The course pages a reply is based on, one button per page. */
function pageList(pages: PageRef[]) {
  const line = element("div", "pages");
  for (const file of new Set(pages.map((p) => p.file))) {
    const name = element("span", "", file.split("/").at(-1));
    name.title = file;
    line.append(name);
    for (const page of pages.filter((p) => p.file === file).sort((a, b) => a.page - b.page)) {
      const button = element("button", "", `p. ${page.page}`);
      button.onclick = () => showPage(page);
      line.append(button);
    }
  }
  if (pages.length <= 12) return line;
  const folded = element("details", "folded");
  folded.append(element("summary", "", `Read ${pages.length} course pages`), line);
  return folded;
}

async function showPage(page: PageRef) {
  $("page-title").textContent = `${page.file}, p. ${page.page}`;
  $("page-body").replaceChildren(element("p", "waiting", "Opening…"));
  $<HTMLDialogElement>("page").showModal();
  try {
    const picture = document.createElement("img");
    picture.src = await invoke<string>("page_picture", { page });
    picture.alt = $("page-title").textContent!;
    $("page-body").replaceChildren(picture);
  } catch (e) {
    $("page-body").replaceChildren(element("p", "", String(e)));
  }
}

const lessonMap = new MapView($("lesson-map-box"), (concept) => {
  if (chat.lesson) openKnowledge(chat.lesson, concept);
});

/** Shows, hides or refreshes the map of the open lesson. */
async function drawLessonMap(show = !$("lesson-map").hidden) {
  const shown = chat;
  const button = $("lesson-map-open");
  button.hidden = !shown.lesson || !shown.id;
  const map = show && !button.hidden
    ? await invoke<{ topic: Topic; current: string | null } | null>("lesson_map", { session: shown.id })
    : null;
  if (chat !== shown) return; // another chat was opened meanwhile
  $("lesson-map").hidden = !map;
  button.setAttribute("aria-expanded", String(!!map));
  if (!map) return;
  const { concepts, name } = map.topic;
  const steps = concepts.filter((c) => !c.root && !c.goal);
  const covered = steps.filter((c) => c.status !== "new" && c.status !== "learning").length;
  $("lesson-map-title").textContent = name;
  $("lesson-map-note").textContent = `${covered} of ${steps.length} covered`;
  lessonMap.draw(concepts, { current: map.current ?? "" });
}

function recordList(records: Recorded[]) {
  const all = element("ul", "records");
  for (const record of records) {
    const item = element("li", "");
    const label = element("span", "");
    label.innerHTML = record.html; // rendered by the Rust side, like the messages
    drawMath(label);
    item.append(label);
    item.toggleAttribute("data-undone", record.undone);
    if (!record.undone) {
      const button = element("button", "", "Undo") as HTMLButtonElement;
      button.onclick = async () => {
        try {
          await invoke("undo", { entries: record.entries });
          record.undone = true;
          all.replaceWith(recordList(records));
          drawLessonMap().catch(fail);
        } catch (e) {
          fail(e);
        }
      };
      item.append(button);
    }
    all.append(item);
  }
  return all;
}

function retryButton(text: string) {
  const button = element("button", "retry", text) as HTMLButtonElement;
  button.onclick = () => send(null);
  return button;
}

const nearBottom = () => scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 80;
const toBottom = () => { scroller.scrollTop = scroller.scrollHeight; };

function drawSessions(sessions: Summary[]) {
  for (const [kind, id] of [["lesson", "lessons"], ["review", "reviews"], ["chat", "chats"]]) {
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
  const button = element("button", "", s.title);
  button.title = s.title;
  button.onclick = () => open(s.id);
  item.append(button);
  return item;
}

async function refreshSessions() {
  drawSessions(await invoke<Summary[]>("sessions"));
}

async function open(id: string) {
  closeKnowledge();
  const running = busy.get(id);
  if (running) {
    chat = running;
  } else {
    const opened = { ...blank(), id };
    chat = opened;
    try {
      opened.messages = await invoke<Shown[]>("open_session", { session: id });
      opened.choice = lastUsed(opened.messages) ?? opened.choice;
      opened.lesson = opened.messages.at(-1)?.lesson ?? null;
      opened.note = opened.messages.at(-1)?.note ?? null;
    } catch (e) {
      opened.error = String(e);
    }
    if (chat !== opened) return; // another chat was opened meanwhile
  }
  draw();
  toBottom();
  input.focus();
}

async function send(message: string | null) {
  const target = chat;
  if (target.live !== null) return;
  if (needsTools(target) && currentModel()?.tools === false) {
    return fail(`${currentModel()!.name} can't use the tools that lessons and reviews need. Choose another model.`);
  }
  target.live = "";
  target.error = null;
  if (message !== null) setInput("");
  drawState();

  let started = false;
  const updates = new Channel<Update>();
  updates.onmessage = (update) => {
    if (target.live === null) return; // finished already
    if (update.kind === "started") {
      started = true;
      target.id = update.session;
      target.messages = update.messages;
      busy.set(update.session, target);
      if (chat === target) { draw(); toBottom(); }
      refreshSessions().catch(fail);
    } else {
      target.live = update.html;
      if (chat === target) drawLive();
    }
  };
  let outcome: Outcome | null = null;
  try {
    outcome = await invoke<Outcome>("send", { session: target.id, message, choice: target.choice, lesson: target.lesson, note: target.note, vision: currentModel()?.vision ?? false, updates });
  } catch (e) {
    target.error = String(e);
  }
  target.live = null;
  if (target.id) busy.delete(target.id);
  if (outcome) {
    target.messages = outcome.messages;
    if (target.lesson !== null) target.lesson = outcome.messages.at(-1)?.lesson ?? target.lesson;
    target.error = outcome.error;
  }
  if (chat === target) {
    const follow = nearBottom();
    // Nothing was saved, so give the text back.
    if (!outcome && !started && message !== null && !input.value) setInput(message);
    draw();
    if (follow) toBottom();
  }
  refreshSessions().catch(fail);
}

function fail(e: unknown) {
  chat.error = String(e);
  drawState();
}

function setInput(text: string) {
  input.value = text;
  input.style.height = "auto";
  input.style.height = `${input.scrollHeight}px`;
}

const isChosen = (m: Model) => m.id === chat.choice.model && m.provider === chat.choice.provider;

/** To read course files, and in lessons to record what was learned. */
const needsTools = (c: Chat) => c.lesson !== null || c.note !== null;
const noteName = (path: string) => path.split("/").at(-1)!.replace(/\.md$/, "");
const currentModel = () => models.get(chat.choice.provider)?.find(isChosen);

/** A chat goes on with whatever wrote its last reply. */
function lastUsed(messages: Shown[]): Choice | null {
  const last = messages.findLast((m) => m.provider && m.model);
  return last ? { provider: last.provider!, model: last.model!, effort: last.effort } : null;
}

function drawChoice() {
  const { provider, model } = chat.choice;
  const known = currentModel();
  const name = known?.name ?? model;
  $("model").textContent = `${providerNames[provider]} · ${name}`;

  const select = $<HTMLSelectElement>("effort");
  select.hidden = !known?.efforts.length;
  if (!known) return;
  // Another model may not have the level picked before.
  if (chat.choice.effort && !known.efforts.includes(chat.choice.effort)) chat.choice = { ...chat.choice, effort: null };
  const standard = known.default_effort ? `default (${effortName(known.default_effort)})` : "default";
  select.replaceChildren(
    new Option(`Thinking: ${standard}`, ""),
    ...known.efforts.map((e) => new Option(`Thinking: ${effortName(e)}`, e)),
  );
  select.value = chat.choice.effort ?? "";
}

const effortName = (effort: string) => ({ none: "off", xhigh: "very high" })[effort] ?? effort;

/** Applies to this chat and to new ones. */
async function choose(choice: Choice) {
  chat.choice = choice;
  chat.error = null;
  drawChoice();
  drawState();
  preferred = chat.choice;
  try {
    await invoke("set_choice", { choice: preferred });
  } catch (e) {
    fail(e);
  }
}

function drawModels() {
  const words = $<HTMLInputElement>("model-search").value.toLowerCase().split(/\s+/);
  const list = (models.get(tab) ?? []).filter((m) => m.tools || !needsTools(chat));
  const found = list.filter((m) => words.every((w) => `${m.name} ${m.id}`.toLowerCase().includes(w)));
  const items = found.map((m) => {
    const item = document.createElement("li");
    const button = element("button", "", m.name);
    button.append(element("small", "", m.price ? m.price.map((p) => +p.toFixed(3)).join(" / ") : ""));
    button.toggleAttribute("data-open", isChosen(m));
    button.onclick = () => {
      modelsDialog.close();
      choose({ provider: m.provider, model: m.id, effort: chat.choice.effort });
    };
    item.append(button);
    return item;
  });
  $("model-list").replaceChildren(...(items.length ? items : [element("li", "hint", "No model found")]));
}

async function loadModels(provider: Provider) {
  if (!models.has(provider)) models.set(provider, await invoke<Model[]>("models", { provider }));
  drawChoice();
}

async function showTab(provider: Provider) {
  tab = provider;
  $("providers").replaceChildren(...(Object.keys(providerNames) as Provider[]).map((p) => {
    const button = element("button", "", providerNames[p]);
    button.setAttribute("role", "tab");
    button.setAttribute("aria-selected", String(p === tab));
    button.onclick = () => showTab(p);
    return button;
  }));
  $("model-note").textContent = provider === "google"
    ? "Google does not report prices."
    : "Prices are dollars per million tokens, input / output.";
  $("model-list").replaceChildren(element("li", "hint", "Loading…"));
  $("model-search").focus();
  try {
    await loadModels(provider);
    if (tab === provider) drawModels();
  } catch (e) {
    if (tab === provider) $("model-list").replaceChildren(element("li", "hint", String(e)));
  }
}

function drawKeys(keys: KeyState[]) {
  $("keys").replaceChildren(...keys.map(keyForm));
}

function keyForm(state: KeyState): HTMLElement {
  const form = element("form", "key") as HTMLFormElement;
  const label = element("label", "", `${state.name} API key`) as HTMLLabelElement;
  const field = document.createElement("input");
  field.type = "password";
  field.autocomplete = "off";
  field.id = label.htmlFor = `key-${state.provider}`;
  const save = element("button", "primary", "Save") as HTMLButtonElement;
  const remove = element("button", "", "Remove") as HTMLButtonElement;
  remove.type = "button";
  remove.hidden = !state.saved;
  const row = element("div", "field");
  row.append(field, remove, save);
  const note = element("p", "hint", state.error ?? (
    state.saved ? "A key is saved."
    : state.variable ? `Using ${state.variable} from your environment.`
    : "No key yet."));
  const store = async (key: string) => {
    try {
      form.replaceWith(keyForm(await invoke<KeyState>("set_key", { provider: state.provider, key })));
      models.delete(state.provider); // the list depends on the key
    } catch (e) {
      note.textContent = String(e);
    }
  };
  remove.onclick = () => store("");
  form.onsubmit = (event) => {
    event.preventDefault();
    if (field.value.trim()) store(field.value.trim());
  };
  form.append(label, row, note);
  return form;
}

let lastSync = 0;

function repoState(repository: string | null) {
  $<HTMLInputElement>("repo").value = repository ?? "";
  $<HTMLInputElement>("repo").readOnly = repository !== null;
  $("repo-state").textContent = repository ? "Connected." : "";
  $("repo-save").hidden = repository !== null;
  $("repo-remove").hidden = $("sync").hidden = repository === null;
}

function drawSync(state: SyncState) {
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
async function showReceived() {
  preferred = await invoke<Choice>("current_choice");
  if (!chat.id && chat.live === null) chat.choice = preferred;
  drawChoice();
  await refreshSessions();
  await refreshKnowledge();
  const open = chat;
  if (!open.id || open.live !== null) return;
  const messages = await invoke<Shown[]>("open_session", { session: open.id });
  if (chat !== open || open.live !== null || JSON.stringify(messages) === JSON.stringify(open.messages)) return;
  const [follow, top] = [nearBottom(), scroller.scrollTop];
  open.messages = messages;
  open.choice = lastUsed(messages) ?? open.choice;
  draw();
  if (follow) toBottom();
  else scroller.scrollTop = top;
}

function syncNow() {
  lastSync = Date.now();
  invoke("sync_now").catch(fail);
}

$("sync").onclick = syncNow;
$("repo-remove").onclick = () => setRepository("");
$("repo-form").onsubmit = (event) => {
  event.preventDefault();
  const address = $<HTMLInputElement>("repo").value.trim();
  if (address) setRepository(address);
};
// Coming back to the window is when work from another device matters.
window.addEventListener("focus", () => { if (Date.now() - lastSync > 60_000) syncNow(); });

$("knowledge-open").onclick = () => openKnowledge();
function begin(lesson: string | null, text = "", note: string | null = null) {
  closeKnowledge();
  $("lesson-map").hidden = true;
  chat = blank(lesson, note);
  draw();
  if (text) setInput(text);
  input.focus();
}
$("new").onclick = () => begin(null);

let notes: Note[] = [];
function drawNotes() {
  const words = $<HTMLInputElement>("note-search").value.toLowerCase().split(/\s+/);
  const found = notes.filter((n) => words.every((w) => n.path.toLowerCase().includes(w))).slice(0, 200);
  const items = found.map((n) => {
    const item = document.createElement("li");
    const button = element("button", "", n.name);
    button.append(element("small", "", n.path.split("/").slice(0, -1).join("/")));
    button.onclick = () => {
      $<HTMLDialogElement>("notes").close();
      begin(null, "Review this note.", n.path);
    };
    item.append(button);
    return item;
  });
  $("note-list").replaceChildren(...(items.length ? items : [element("li", "hint", "No note found")]));
}
$("note-search").oninput = drawNotes;
$("new-review").onclick = async () => {
  $<HTMLInputElement>("note-search").value = "";
  $("note-list").replaceChildren(element("li", "hint", "Loading…"));
  $<HTMLDialogElement>("notes").showModal();
  try {
    const found = await invoke<Note[] | null>("list_notes");
    if (found) {
      notes = found;
      drawNotes();
    } else {
      $("note-list").replaceChildren(element("li", "hint", "Choose your notes folder in Settings first."));
    }
  } catch (e) {
    $("note-list").replaceChildren(element("li", "hint", String(e)));
  }
};
$("new-lesson").onclick = () => begin("");
onStudy((topic, name) => begin(topic, `Let's continue with ${name}.`));
onOpenSession(open);
$("composer").onsubmit = (event) => {
  event.preventDefault();
  if (chat.live !== null) {
    if (chat.id) invoke("stop", { session: chat.id }).catch(fail);
  } else if (input.value.trim()) {
    send(input.value.trim());
  }
};
input.oninput = () => setInput(input.value);
input.onkeydown = (event) => {
  if (event.key !== "Enter" || event.shiftKey || event.isComposing) return;
  event.preventDefault();
  if (chat.live === null) $<HTMLFormElement>("composer").requestSubmit();
};
$("effort").onchange = () => choose({ ...chat.choice, effort: $<HTMLSelectElement>("effort").value || null });
$("model").onclick = () => {
  $<HTMLInputElement>("model-search").value = "";
  modelsDialog.showModal();
  showTab(chat.choice.provider);
};
$("model-search").oninput = drawModels;
const places: Record<Place, string> = { course: "PDF", vault: "note" };
function folderState(place: Place, { folder, files, error }: FolderState) {
  $<HTMLInputElement>(place).value = folder;
  const what = places[place] + (files === 1 ? "" : "s");
  $(`${place}-state`).textContent = error ?? (folder ? `${files} ${what} found.` : "No folder chosen.");
}
for (const place of Object.keys(places) as Place[]) {
  $(`${place}-form`).onsubmit = async (event) => {
    event.preventDefault();
    try {
      folderState(place, await invoke<FolderState>("set_folder", { place, folder: $<HTMLInputElement>(place).value }));
    } catch (e) {
      $(`${place}-state`).textContent = String(e);
    }
  };
}
$("settings-open").onclick = () => {
  settingsDialog.showModal();
  for (const place of Object.keys(places) as Place[]) {
    invoke<FolderState>("folder_state", { place }).then((s) => folderState(place, s), (e) => { $(`${place}-state`).textContent = String(e); });
  }
};
$("settings-close").onclick = () => settingsDialog.close();
$("lesson-map-open").onclick = () => drawLessonMap($("lesson-map").hidden === true).catch(fail);
$("lesson-map-close").onclick = () => { drawLessonMap(false).catch(fail); input.focus(); };
document.addEventListener("keydown", (event) => {
  if ($("chat").hidden || document.querySelector("dialog[open]")) return;
  if (event.key === "Escape" && !$("lesson-map").hidden) drawLessonMap(false).catch(fail);
  if (event.key.toLowerCase() === "m" && event.ctrlKey && !event.altKey && !event.shiftKey) {
    event.preventDefault();
    drawLessonMap($("lesson-map").hidden === true).catch(fail);
  }
});
$("page-close").onclick = () => $<HTMLDialogElement>("page").close();
for (const dialog of [modelsDialog, settingsDialog, $<HTMLDialogElement>("page"), $<HTMLDialogElement>("notes")]) {
  dialog.onclick = (event) => { if (event.target === dialog) dialog.close(); };
}
document.addEventListener("click", (event) => {
  const link = (event.target as Element).closest("a");
  if (!link) return;
  event.preventDefault();
  const url = link.getAttribute("href");
  if (url) invoke("open_link", { url }).catch(fail);
});

try {
  await listen<SyncState>("sync", ({ payload }) => {
    drawSync(payload);
    if (payload.received) showReceived().catch(fail);
  });
  const state = await invoke<Start>("start");
  preferred = chat.choice = state.choice;
  drawChoice();
  drawSessions(state.sessions);
  drawKeys(state.keys);
  repoState(state.repository);
  syncNow();
  if (!state.keys.some((k) => k.saved || k.variable)) settingsDialog.showModal();
  else input.focus();
  // Only for the display names; the picker reports errors.
  for (const key of state.keys) if (key.saved || key.variable) loadModels(key.provider).catch(() => {});
} catch (e) {
  fail(e);
}
