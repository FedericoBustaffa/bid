import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { drawMath } from "./math";

interface Summary { id: string; title: string; updated: number }
interface Shown { role: "user" | "assistant"; html: string; model: string | null; cost: number | null; incomplete: string | null }
interface Model { id: string; name: string; input_price: number; output_price: number }
interface Start { sessions: Summary[]; model: string; hasKey: boolean; keyError: string | null; repository: string | null }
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
interface Chat { id: string | null; messages: Shown[]; live: string | null; error: string | null }

const blank = (): Chat => ({ id: null, messages: [], live: null, error: null });
let chat = blank();
/** Chats with a reply on its way, which go on while another one is open. */
const busy = new Map<string, Chat>();
let model = "";
let models: Model[] = [];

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
      if (m.role === "assistant") {
        const last = i === chat.messages.length - 1;
        const foot = element("footer", "", [m.model, m.incomplete && `Incomplete: ${m.incomplete}`].filter(Boolean).join(" · "));
        if (last && chat.live === null) foot.append(retryButton("Reply again"));
        node.append(foot);
      }
      return node;
    }),
  );
  if (chat.live !== null) {
    const node = element("article", "assistant");
    node.id = "live";
    list.append(node);
    drawLive();
  } else if (chat.messages.at(-1)?.role === "user") {
    list.append(retryButton("Try again"));
  }
  const cost = chat.messages.reduce((sum, m) => sum + (m.cost ?? 0), 0);
  $("cost").textContent = cost ? `$${cost.toFixed(cost < 0.01 ? 4 : 2)}` : "";
  drawState();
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
  for (const item of $("sessions").children) {
    item.toggleAttribute("data-open", (item as HTMLElement).dataset.id === chat.id);
  }
}

function retryButton(text: string) {
  const button = element("button", "retry", text) as HTMLButtonElement;
  button.onclick = () => send(null);
  return button;
}

const nearBottom = () => scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 80;
const toBottom = () => { scroller.scrollTop = scroller.scrollHeight; };

function drawSessions(sessions: Summary[]) {
  $("sessions").replaceChildren(
    ...sessions.map((s) => {
      const item = document.createElement("li");
      item.dataset.id = s.id;
      const button = element("button", "", s.title);
      button.title = s.title;
      button.onclick = () => open(s.id);
      item.append(button);
      return item;
    }),
  );
  drawState();
}

async function refreshSessions() {
  drawSessions(await invoke<Summary[]>("sessions"));
}

async function open(id: string) {
  const running = busy.get(id);
  if (running) {
    chat = running;
  } else {
    const opened = { ...blank(), id };
    chat = opened;
    try {
      opened.messages = await invoke<Shown[]>("open_session", { session: id });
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
    outcome = await invoke<Outcome>("send", { session: target.id, message, updates });
  } catch (e) {
    target.error = String(e);
  }
  target.live = null;
  if (target.id) busy.delete(target.id);
  if (outcome) {
    target.messages = outcome.messages;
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

function setModel(id: string) {
  model = id;
  $("model").textContent = models.find((m) => m.id === id)?.name ?? id;
}

function drawModels() {
  const words = $<HTMLInputElement>("model-search").value.toLowerCase().split(/\s+/);
  const found = models.filter((m) => words.every((w) => `${m.name} ${m.id}`.toLowerCase().includes(w)));
  const items = found.map((m) => {
    const item = document.createElement("li");
    const button = element("button", "", m.name);
    button.append(element("small", "", `${+m.input_price.toFixed(3)} / ${+m.output_price.toFixed(3)}`));
    button.toggleAttribute("data-open", m.id === model);
    button.onclick = async () => {
      modelsDialog.close();
      try {
        await invoke("set_model", { model: m.id });
        setModel(m.id);
      } catch (e) {
        fail(e);
      }
    };
    item.append(button);
    return item;
  });
  $("model-list").replaceChildren(...(items.length ? items : [element("li", "hint", "No model found")]));
}

async function loadModels() {
  models = await invoke<Model[]>("models");
  setModel(model);
}

function keyState(saved: boolean) {
  $("key-state").textContent = saved ? "A key is saved." : "No key saved yet.";
  $("key-remove").hidden = !saved;
}

async function saveKey(key: string) {
  try {
    keyState(await invoke<boolean>("set_key", { key }));
    $<HTMLInputElement>("key").value = "";
    return true;
  } catch (e) {
    $("key-state").textContent = String(e);
    return false;
  }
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
  setModel(await invoke<string>("current_model"));
  await refreshSessions();
  const open = chat;
  if (!open.id || open.live !== null) return;
  const messages = await invoke<Shown[]>("open_session", { session: open.id });
  if (chat !== open || open.live !== null || JSON.stringify(messages) === JSON.stringify(open.messages)) return;
  const [follow, top] = [nearBottom(), scroller.scrollTop];
  open.messages = messages;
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

$("new").onclick = () => { chat = blank(); draw(); input.focus(); };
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
$("model").onclick = async () => {
  $<HTMLInputElement>("model-search").value = "";
  modelsDialog.showModal();
  try {
    if (!models.length) {
      $("model-list").replaceChildren(element("li", "hint", "Loading…"));
      await loadModels();
    }
    drawModels();
  } catch (e) {
    $("model-list").replaceChildren(element("li", "hint", String(e)));
  }
};
$("model-search").oninput = drawModels;
$("settings-open").onclick = () => settingsDialog.showModal();
$("settings-close").onclick = () => settingsDialog.close();
$("key-remove").onclick = () => saveKey("");
$("key-form").onsubmit = async (event) => {
  event.preventDefault();
  const key = $<HTMLInputElement>("key").value.trim();
  if (key && (await saveKey(key))) settingsDialog.close();
};
for (const dialog of [modelsDialog, settingsDialog]) {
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
  setModel(state.model);
  drawSessions(state.sessions);
  keyState(state.hasKey);
  repoState(state.repository);
  syncNow();
  if (state.keyError) $("key-state").textContent = state.keyError;
  if (!state.hasKey) settingsDialog.showModal();
  else input.focus();
  loadModels().catch(() => {}); // only for the display name; the picker reports errors
} catch (e) {
  fail(e);
}
