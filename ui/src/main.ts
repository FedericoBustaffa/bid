import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { closeKnowledge, onOpenSession, onStudy, openKnowledge, refreshKnowledge } from "./knowledge";
import { exercisePanel, type Exercise } from "./exercise";
import { deviceFor, drawPairing, drawPapers, forgetChat, keptChat, notReady, startHandwriting, words, type Paper, type Usage } from "./handwriting";
import { startDropdowns } from "./dropdown";
import { startVoice, type VoiceKey } from "./voice";
import { listFonts, resizeChat, startLook } from "./look";
import { shortcutsToTell, startShortcuts } from "./shortcuts";
import { used, waysUsed } from "./ways";
import { welcome } from "./welcome";
import { label, MapView, SMALLEST, type Start as ConceptStart, type Topic } from "./map";
import { animateDialogs, closeTopDialog, fadeWords, fly, follower, patch } from "./motion";
import { drawMath } from "./math";
import { arrange, settle, startSettling } from "./settle";
import { closeVisual, showVisual, tryOut, visualShown, type Visual } from "./visual";

interface Summary { id: string; title: string; updated: number; kind: "chat" | "lesson" | "review" | "exam" }
type Place = "course" | "vault" | "other"
interface PageRef { file: string; page: number }
interface FolderState { folder: string; files: number; error: string | null }
interface Progress { reached: number; total: number; finished: boolean }
interface Recorded { html: string; entries: string[]; undone: boolean }
interface Plan { topic: Topic; current: string | null; proposed: boolean }
interface Hit extends Summary { message: string | null; around: string }
interface Shown { id: string; source: string; editable: boolean; role: "user" | "assistant"; html: string; provider: Provider | null; model: string | null; effort: string | null; usage: Usage | null; incomplete: string | null; lesson: string | null; note: string | null; files: string[]; exam: Progress | null; exercise: Exercise | null; visuals: Visual[]; records: Recorded[]; plan: Plan | null; pages: PageRef[]; roles: Roles | null; jobs: Job[] }
type Provider = "openrouter" | "google" | "openai" | "anthropic" | "chatgpt" | "antigravity" | "claudecode";
interface Choice { provider: Provider; model: string; effort?: string | null }
/** The models next to the tutor's. Without one, the tutor's does its work. */
interface Roles { helper?: Choice | null; vision?: Choice | null }
type Role = "tutor" | "helper" | "vision";
type Defaults = Choice & Roles;
type JobKind = "research" | "visual" | "exercise" | "look";
/** Something the helper did for a reply. */
interface Job { kind: JobKind; title: string; html: string; failed: boolean; provider: Provider; model: string; usage: Usage | null; sight: Usage | null; seconds: number; pages: PageRef[]; files: string[] }
/** What the helper is doing now. */
interface Work { job: JobKind; title: string; model: string; step: string; since: number }
interface Model { provider: Provider; id: string; name: string; price: [number, number] | null; efforts: string[]; default_effort: string | null; tools: boolean; vision: boolean; context: number | null }
interface KeyState { provider: Provider; name: string; saved: boolean; variable: string | null; error: string | null; account: string | null }
interface Start { sessions: Summary[]; choice: Defaults; keys: KeyState[]; repository: string | null }
interface SyncState { running: boolean; error: string | null; received: boolean }
type Update = { kind: "started"; session: string; messages: Shown[] } | { kind: "text"; html: string } | { kind: "try"; visual: Visual } | ({ kind: "working" } & Omit<Work, "since">) | { kind: "worked"; job: Job };
interface Outcome { messages: Shown[]; error: string | null }

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const scroller = $("scroll");
const list = $("messages");
const input = $<HTMLTextAreaElement>("input");
const sendButton = $<HTMLButtonElement>("send");
const modelsDialog = $<HTMLDialogElement>("models");
const settingsDialog = $<HTMLDialogElement>("settings");

/** What a chat shows: its messages, the reply arriving now, and its last error. */
interface Chat { id: string | null; messages: Shown[]; live: string | null; error: string | null; choice: Choice; roles: Roles; /** While the helper works for the arriving reply, and what it has done. */ work: Work | null; done: Job[]; /** In lessons, the topic's id or "". */ lesson: string | null; /** In reviews, the note's path. */ note: string | null; /** Course files linked to the session. */ files: string[]; exam: boolean; /** Handwritten pages not sent yet. */ papers: Paper[]; /** When each word of the arriving reply started to show. */ times?: number[]; /** The message being edited, and its new text. */ edit: { id: string; text: string } | null }

/** What new chats start with. */
let preferred: Defaults = { provider: "openrouter", model: "" };
const tutorOf = ({ provider, model, effort }: Defaults): Choice => ({ provider, model, effort });
const rolesOf = ({ helper, vision }: Roles): Roles => ({ helper: helper ?? null, vision: vision ?? null });
const blank = (lesson: string | null = null, note: string | null = null, exam = false): Chat => ({ id: null, messages: [], live: null, error: null, choice: tutorOf(preferred), roles: rolesOf(preferred), work: null, done: [], lesson, note, files: [], exam, papers: [], edit: null });
let chat = blank();
/** Chats with a reply on its way, which go on while another one is open. */
const busy = new Map<string, Chat>();
const providerNames: Record<Provider, string> = { openrouter: "OpenRouter", google: "Google", openai: "OpenAI", anthropic: "Anthropic", chatgpt: "ChatGPT", antigravity: "Antigravity", claudecode: "Claude Code CLI" };
const models = new Map<Provider, Model[]>();
/** The list open in the picker. */
let tab: Provider = "openrouter";

function element(tag: string, className: string, text = "") {
  const node = document.createElement(tag);
  node.className = className;
  node.textContent = text;
  return node;
}

function body(html: string, math = true) {
  const node = element("div", "body");
  node.innerHTML = html; // rendered by the Rust side, which escapes any HTML in the text
  if (math) drawMath(node);
  return node;
}

/** The messages of each chat as they were drawn, to use again those that are still the same. */
const drawn = new WeakMap<Chat, Map<string, { as: string; node: HTMLElement }>>();

function draw() {
  const before = drawn.get(chat);
  const now = new Map<string, { as: string; node: HTMLElement }>();
  drawn.set(chat, now);
  arrange(list, chat.messages.map((m, i) => {
    const idle = chat.live === null;
    const last = i === chat.messages.length - 1;
    const editing = chat.edit?.id === m.id && idle;
    // All that the message is drawn from.
    const as = JSON.stringify([m, idle && (last || m.role === "user")]);
    const same = before?.get(m.id);
    if (!editing && same?.as === as) {
      now.set(m.id, same);
      same.node.removeAttribute("data-found");
      return same.node;
    }
    const node = element("article", m.role);
    node.dataset.id = m.id;
    if (editing) {
      node.append(editor(chat.edit!, i));
      return node;
    }
    now.set(m.id, { as, node });
    node.append(body(m.html));
    for (const code of node.querySelectorAll("pre")) copyable(code);
    if (m.plan) node.append(planView(m.plan, last && idle));
    if (m.visuals.length) node.append(visualList(m.visuals));
    if (m.jobs.length) node.append(jobList(m.jobs));
    if (m.pages.length) node.append(pageList(m.pages));
    if (m.records.length) node.append(recordList(m.records));
    if (m.role === "assistant") {
      const foot = element("footer", "", [m.model, m.effort && `thinking ${effortName(m.effort)}`, m.incomplete && `Incomplete: ${m.incomplete}`].filter(Boolean).join(" · "));
      if (last && idle) foot.append(retryButton("Reply again"));
      foot.append(copyButton(m.source));
      node.append(foot);
    } else {
      const foot = element("footer", "");
      if (m.editable && idle) {
        const edit = element("button", "quiet", "Edit");
        edit.onclick = () => {
          startEditing({ id: m.id, text: m.source });
          const field = list.querySelector<HTMLTextAreaElement>(".editor textarea")!;
          field.focus({ preventScroll: true });
          field.closest("article")!.scrollIntoView({ block: "nearest" });
        };
        foot.append(edit);
      }
      foot.append(copyButton(m.source));
      node.append(foot);
    }
    return node;
  }));
  markVisual();
  if (!chat.messages.length && chat.live === null && !chat.id) {
    list.append(chat.exam ? welcome("exam") : chat.note !== null ? welcome("review", noteName(chat.note)) : welcome(chat.lesson !== null ? "lesson" : "chat"));
  }
  input.placeholder = !needsTools(chat) ? "Ask something" : "Answer or ask something";
  if (chat.live !== null) {
    const node = element("article", "assistant");
    node.id = "live";
    list.append(node);
    drawLive();
  } else if (chat.messages.at(-1)?.role === "user") {
    list.append(retryButton("Try again"));
  }
  const exercise = chat.messages.at(-1)?.exercise;
  if (exercise && chat.id) list.append(exercisePanel(exercise, chat.id, chat.live !== null, (code) => send(input.value.trim(), code)));
  const progress = chat.messages.at(-1)?.exam;
  $("progress").textContent = !progress?.total ? "" : progress.finished ? "Exam finished" : `Topic ${progress.reached} of ${progress.total}`;
  drawChoice();
  drawState();
  drawLinked();
  drawPapers(chat);
  drawPairing(chat);
  drawLessonMap().catch(fail);
  settle();
}

/** A plan as a graph. Choosing a concept shows what it depends on and what needs it. */
function planView({ topic, current, proposed }: Plan, last: boolean) {
  const box = element("div", "graph");
  const view = new MapView(box, (concept) => {
    if (!concept && !selected) return;
    selected = selected === concept ? "" : concept;
    view.draw(topic.concepts, { selected, current: current ?? "", progress: !proposed });
  });
  let selected = "";
  const size = view.draw(topic.concepts, { current: current ?? "", progress: !proposed });
  const unit = parseFloat(getComputedStyle(document.documentElement).fontSize);
  const scale = Math.min(1, Math.max(SMALLEST, (list.clientWidth - 72) / (size.width * unit)));
  box.style.height = `${scale * size.height + 1}rem`; // with a scroll bar
  const all = element("section", "plan");
  all.setAttribute("aria-label", proposed ? "Proposed plan" : "Map of the topic");
  const goal = element("p", "hint");
  goal.innerHTML = topic.goal; // rendered by the Rust side, like the messages
  drawMath(goal);
  all.append(element("strong", "", `${proposed ? "Proposed plan" : "Where you are"}: ${topic.name}`), goal, box);
  if (proposed && last) {
    const row = element("div", "row");
    const agree = element("button", "primary", "Start with this plan");
    agree.onclick = () => {
      const draft = input.value;
      send("I agree with this plan, let's start.");
      setInput(draft);
    };
    row.append(element("span", "hint", "Or write what you would change."), agree);
    all.append(row);
  }
  return all;
}

/** Starts, or stops with null, where the chat is now. */
function startEditing(edit: Chat["edit"]) {
  const top = scroller.scrollTop;
  chat.edit = edit;
  draw();
  list.querySelector(".editor textarea")?.dispatchEvent(new Event("input"));
  scroller.scrollTop = top;
}

/** Takes the place of a message while it is edited. */
function editor(edit: { id: string; text: string }, at: number) {
  const form = element("form", "editor") as HTMLFormElement;
  const field = document.createElement("textarea");
  field.setAttribute("aria-label", "Edited message");
  field.value = edit.text;
  const fit = () => {
    field.style.height = "auto";
    field.style.height = `${field.scrollHeight + 2}px`;
  };
  field.oninput = () => {
    edit.text = field.value;
    fit();
  };
  const stop = () => {
    startEditing(null);
    input.focus();
  };
  field.onkeydown = (event) => {
    if (event.isComposing) return;
    if (event.key === "Escape") stop();
    else if (event.key === "Enter" && !event.shiftKey) form.requestSubmit();
    else return;
    event.preventDefault();
    event.stopPropagation();
  };
  form.onsubmit = (event) => {
    event.preventDefault();
    if (field.value.trim()) send(field.value.trim(), null, [], edit.id);
  };
  const after = chat.messages.length - at - 1;
  const note = after < 2 ? "The tutor replies again." : `The ${after} messages after it are replaced.${chat.lesson === null ? "" : " What they recorded in Knowledge stays."}`;
  const cancel = element("button", "", "Cancel") as HTMLButtonElement;
  cancel.type = "button";
  cancel.onclick = stop;
  const row = element("div", "row");
  row.append(element("span", "hint", note), cancel, element("button", "primary", "Send"));
  form.append(field, row);
  requestAnimationFrame(fit);
  return form;
}

function copyButton(text: string) {
  const button = element("button", "quiet", "Copy");
  button.onclick = async () => {
    try {
      await navigator.clipboard.writeText(text);
      button.textContent = "Copied";
    } catch {
      button.textContent = "Not copied";
    }
    setTimeout(() => { button.textContent = "Copy"; }, 1500);
  };
  return button;
}

/** Puts a copy button on a block of code, where it doesn't scroll away with it. */
function copyable(code: HTMLElement) {
  const box = element("div", "code");
  code.replaceWith(box);
  box.append(code, copyButton(code.textContent!.replace(/\n$/, "")));
}

function drawLive() {
  const node = document.getElementById("live");
  if (!node || chat.live === null) return;
  const follow = following.on || nearBottom();
  const reply = chat.live ? body(chat.live, false) : element("p", "waiting", chat.work ? "Waiting for the helper…" : "Thinking…");
  if (chat.live) fadeWords(reply, (chat.times ??= []));
  const shown = node.lastElementChild;
  // In place, unless the helper has done something more or the first words are here.
  if (chat.live && shown?.matches(".body") && node.dataset.jobs === String(chat.done.length)) patch(shown, reply);
  else node.replaceChildren(...(chat.done.length ? [jobList(chat.done)] : []), reply);
  node.dataset.jobs = String(chat.done.length);
  drawMath(node); // only what has just arrived
  if (follow) following.go();
}

const doing: Record<JobKind, string> = { research: "searching your files", visual: "making a visual", exercise: "writing an exercise", look: "looking at pages" };
const did: Record<JobKind, string> = { research: "Searched your files", visual: "Made a visual", exercise: "Wrote an exercise", look: "Looked at pages" };
const didNot: Record<JobKind, string> = { research: "Couldn't search your files", visual: "Couldn't make a visual", exercise: "Couldn't write an exercise", look: "Couldn't look at pages" };

/** Above the message box, so that it is in view wherever the chat is scrolled to, until the job is done. */
function drawWork() {
  const { work } = chat;
  $("working").hidden = !work;
  if (!work) return;
  const seconds = Math.floor((Date.now() - work.since) / 1000);
  $("working-who").textContent = `${work.job === "look" ? "Vision" : "Helper"} is ${doing[work.job]}: ${work.title}`;
  $("working-step").textContent = `${work.step}…`;
  $("working-time").textContent = `${seconds} s · ${nameOf(work.model)}`;
}
setInterval(() => { if (chat.work) drawWork(); }, 1000);

/** What the helper did, one line each. A search opens to show its report and sources. */
function jobList(jobs: Job[]) {
  const all = element("div", "jobs");
  all.append(...jobs.map((job) => {
    const cost = [job.usage, job.sight].reduce((s, u) => s + (u?.cost ?? 0), 0);
    const about = [`${job.seconds} s`, nameOf(job.model), cost ? money(cost) : ""].filter(Boolean).join(" · ");
    const line = [element("span", "", `${(job.failed ? didNot : did)[job.kind]}: ${job.title}`), element("small", "", about)];
    if (!job.html) {
      const row = element("p", "job");
      row.append(...line);
      return row;
    }
    const box = element("details", "job");
    box.toggleAttribute("data-failed", job.failed);
    const summary = element("summary", "");
    summary.append(...line);
    box.append(summary, body(job.html));
    if (job.pages.length) box.append(pageList(job.pages));
    if (job.files.length) box.append(element("p", "hint", `Opened ${job.files.join(", ")}`));
    return box;
  }));
  return all;
}

function drawState() {
  drawWork();
  const running = chat.live !== null;
  sendButton.toggleAttribute("data-stop", running);
  sendButton.ariaLabel = running ? "Stop" : "Send";
  sendButton.title = running ? "Stop the reply" : "Send (Enter). Shift+Enter starts a new line";
  sendButton.disabled = running && !chat.id; // a new chat can be stopped once it has been saved, a moment later
  $("error").textContent = chat.error ?? "";
  $("error").hidden = !chat.error;
  for (const item of $("sessions").querySelectorAll("li")) {
    item.toggleAttribute("data-open", item.dataset.id === chat.id);
    item.toggleAttribute("data-busy", busy.has(item.dataset.id!));
  }
}

/** A button for each visual of a reply. */
function visualList(visuals: Visual[]) {
  const line = element("div", "visuals");
  for (const visual of visuals) {
    const button = element("button", "", visual.title || "Visual");
    button.title = "Show in the panel";
    button.dataset.visual = visual.id;
    button.setAttribute("aria-pressed", String(visual.id === visualShown()));
    button.onclick = () => openVisual(visual);
    line.append(button);
  }
  return line;
}

function openVisual(visual: Visual) {
  showVisual(visual);
  markVisual();
}

function markVisual() {
  for (const button of list.querySelectorAll<HTMLElement>("[data-visual]")) button.setAttribute("aria-pressed", String(button.dataset.visual === visualShown()));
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

interface LessonMap { topic: Topic; current: string | null; starts: Record<string, ConceptStart> }
let shownMap: LessonMap | null = null;
let mapOpen = false;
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

function closeMap() {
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
async function drawLessonMap(show = mapOpen) {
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
const following = follower(scroller);

function drawSessions(sessions: Summary[]) {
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

const manageDialog = $<HTMLDialogElement>("manage");
const DELETE = "Delete…";
let managed: Summary | null = null;

function manage(s: Summary) {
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
function forget(id: string) {
  forgetChat(id);
  if (chat.id !== id) return;
  closeVisual();
  chat = blank();
  draw();
}

async function refreshSessions() {
  drawSessions(await invoke<Summary[]>("sessions"));
  await searchChats();
}

const searchBox = $<HTMLInputElement>("search");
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
function showSidebar(show: boolean) {
  document.querySelector("nav")!.toggleAttribute("data-closed", !show);
  for (const button of document.querySelectorAll(".nav-toggle")) button.setAttribute("aria-expanded", String(show));
  localStorage.setItem("sidebar", show ? "" : "hidden");
}
const sidebarShown = () => !document.querySelector("nav")!.hasAttribute("data-closed");
for (const button of document.querySelectorAll<HTMLElement>(".nav-toggle")) button.onclick = () => showSidebar(!sidebarShown());
showSidebar(localStorage.getItem("sidebar") !== "hidden");
// Only from now on: at startup the sidebar is simply there or not.
requestAnimationFrame(() => requestAnimationFrame(() => document.body.classList.add("moving")));

/** The window has no frame of its own, so its buttons are drawn here. */
const frame = getCurrentWindow();
document.querySelector<HTMLElement>("#win-min")!.onclick = () => void frame.minimize();
document.querySelector<HTMLElement>("#win-max")!.onclick = () => void frame.toggleMaximize();
document.querySelector<HTMLElement>("#win-close")!.onclick = () => void frame.close();
const showMaximized = async () => document.body.classList.toggle("maximized", await frame.isMaximized());
void frame.onResized(showMaximized);
void showMaximized();

/** Opens a chat at its end, or at a message. */
async function open(id: string, message: string | null = null) {
  closeKnowledge();
  if (id !== chat.id) closeVisual();
  // The paired chat keeps its pages while another one is open.
  const running = busy.get(id) ?? (keptChat(id) as Chat | undefined);
  if (running) {
    chat = running;
  } else {
    const opened = { ...blank(), id };
    chat = opened;
    try {
      opened.messages = await invoke<Shown[]>("open_session", { session: id });
      opened.choice = lastUsed(opened.messages) ?? opened.choice;
      opened.roles = lastRoles(opened.messages) ?? opened.roles;
      opened.lesson = opened.messages.at(-1)?.lesson ?? null;
      opened.note = opened.messages.at(-1)?.note ?? null;
      opened.exam = !!opened.messages.at(-1)?.exam;
      opened.files = opened.messages.at(-1)?.files ?? [];
    } catch (e) {
      opened.error = String(e);
    }
    if (chat !== opened) return; // another chat was opened meanwhile
  }
  draw();
  toBottom();
  input.focus();
  if (message) reveal(message);
}

/** Scrolls to a message and marks it. */
function reveal(message: string) {
  const found = list.querySelector(`article[data-id="${message}"]`);
  if (!found) return;
  list.querySelector("[data-found]")?.removeAttribute("data-found");
  found.toggleAttribute("data-found", true); // first, since it comes with a margin
  found.scrollIntoView({ block: "start" });
}

async function send(message: string | null, code: string | null = null, papers: Paper[] = [], edit: string | null = null) {
  const target = chat;
  if (target.live !== null) return;
  if (needsTools(target) && currentModel()?.tools === false) {
    return fail(`${currentModel()!.name} can't use the tools that lessons, exams and reviews need. Choose another model.`);
  }
  target.live = "";
  target.times = [];
  target.work = null;
  target.done = [];
  target.error = null;
  // Where the message leaves from, measured before the box empties.
  const from = edit ? null : input.getBoundingClientRect();
  const typed = message;
  if (message !== null) {
    if (!edit) setInput("");
    message = [message, ...papers.map(words)].filter(Boolean).join("\n\n");
  }
  drawState();

  let started = false;
  const updates = new Channel<Update>();
  updates.onmessage = (update) => {
    if (target.live === null) return; // finished already
    if (update.kind === "try") {
      const { visual } = update;
      tryOut(visual).then((trial) => invoke("visual_tried", { visual: visual.id, trial })).catch(fail);
      return;
    }
    if (update.kind === "working" || update.kind === "worked") {
      if (update.kind === "worked") {
        target.work = null;
        target.done.push(update.job);
      } else {
        const { job, title, model, step } = update;
        target.work = { job, title, model, step, since: target.work?.since ?? Date.now() };
      }
      if (chat === target) {
        drawWork();
        if (update.kind === "worked" || !target.live) drawLive();
      }
      return;
    }
    if (update.kind === "started") {
      started = true;
      target.edit = null;
      target.papers = target.papers.filter((p) => !papers.includes(p));
      // The tablet's pages are drawings, the phone's are photos.
      for (const p of papers) used(p.pictures[0].startsWith("data:image/png") ? "pen" : "photo");
      target.id = update.session;
      target.messages = update.messages;
      busy.set(update.session, target);
      if (chat === target) {
        draw();
        toBottom();
        const sent = [...list.querySelectorAll<HTMLElement>("article.user")].at(-1);
        if (from && sent && message !== null) fly(sent, from);
      }
      refreshSessions().catch(fail);
    } else {
      target.live = update.html;
      if (chat === target) drawLive();
    }
  };
  let outcome: Outcome | null = null;
  try {
    outcome = await invoke<Outcome>("send", {
      session: target.id,
      choice: target.choice,
      roles: target.roles,
      ask: { message, edit, code, lesson: target.lesson, note: target.note, exam: target.exam, files: target.files, vision: currentModel()?.vision ?? false, tools: currentModel()?.tools ?? false, pictures: papers.flatMap((p) => p.pictures), usage: total(papers), ways: { ...waysUsed(), device: deviceFor(target), keys: shortcutsToTell() } },
      updates,
    });
  } catch (e) {
    target.error = String(e);
  }
  target.live = null;
  target.work = null;
  if (target.id) busy.delete(target.id);
  if (outcome) {
    target.messages = outcome.messages;
    if (target.lesson !== null) target.lesson = outcome.messages.at(-1)?.lesson ?? target.lesson;
    target.error = outcome.error;
  }
  if (chat === target) {
    const follow = nearBottom();
    // Nothing was saved, so give the text back.
    if (!outcome && !started && typed !== null && !edit && !input.value) setInput(typed);
    draw();
    // Only a new one opens by itself: when a chat is opened again, its buttons do.
    const visual = outcome?.messages.at(-1)?.visuals.at(-1);
    if (visual) openVisual(visual);
    if (follow) toBottom();
  }
  refreshSessions().catch(fail);
}

/** What reading the pages used, counted with the message. */
function total(papers: Paper[]): Usage | null {
  const all = papers.map((p) => p.usage).filter((u) => u !== null);
  if (!all.length) return null;
  const sum = (of: (u: Usage) => number) => all.reduce((s, u) => s + of(u), 0);
  return { prompt_tokens: sum((u) => u.prompt_tokens), completion_tokens: sum((u) => u.completion_tokens), context: 0, limit: 0, cost: all.every((u) => u.cost === null) ? null : sum((u) => u.cost ?? 0) };
}

function fail(e: unknown) {
  chat.error = String(e);
  drawState();
}

function setInput(text: string) {
  input.value = text;
  fitInput();
}
/** One line, as the style sheet says, until the text needs more. Empty, the hint would be measured instead. */
function fitInput() {
  measure.value = input.value;
  const more = input.value && measure.scrollHeight > measure.clientHeight + 1;
  const height = more ? `${measure.scrollHeight + measure.offsetHeight - measure.clientHeight}px` : ""; // with its border
  if (input.style.height !== height) input.style.height = height;
}
/** A hidden copy to measure: resizing the box itself at each key would lay out the whole chat again. */
const measure = document.createElement("textarea");
measure.id = "measure";
measure.rows = 1;
measure.tabIndex = -1;
measure.ariaHidden = "true";
document.body.append(measure);
// Another width breaks the lines elsewhere.
let inputWidth = 0;
new ResizeObserver(() => {
  if (input.clientWidth === inputWidth) return;
  inputWidth = input.clientWidth;
  measure.style.width = `${input.offsetWidth}px`;
  fitInput();
}).observe(input);


/** To read course files, and in lessons to record what was learned. */
const needsTools = (c: Chat) => c.lesson !== null || c.note !== null || c.exam;
const noteName = (path: string) => path.split("/").at(-1)!.replace(/\.(md|pdf)$/i, "");
const modelOf = ({ choice }: Chat) => models.get(choice.provider)?.find((m) => m.id === choice.model);
const currentModel = () => modelOf(chat);

/** A chat goes on with whatever wrote its last reply. */
function lastUsed(messages: Shown[]): Choice | null {
  const last = messages.findLast((m) => m.provider && m.model);
  return last ? { provider: last.provider!, model: last.model!, effort: last.effort } : null;
}

/** And with the helpers it had then. */
function lastRoles(messages: Shown[]): Roles | null {
  const last = messages.findLast((m) => m.roles)?.roles;
  return last ? rolesOf(last) : null;
}

/** A model's name, where its list has been loaded. */
const nameOf = (model: string) => [...models.values()].flat().find((m) => m.id === model)?.name ?? model;

function drawChoice() {
  const { provider, model } = chat.choice;
  for (const role of ["helper", "vision"] as const) {
    const own = chat.roles[role];
    $(`${role}-model`).textContent = `${role === "helper" ? "Helper" : "Vision"}: ${own ? nameOf(own.model) : "same model"}`;
  }
  const known = currentModel();
  const name = known?.name ?? model;
  $("model").textContent = `${providerNames[provider]} · ${name}`;
  $("plan").hidden = provider !== "chatgpt";
  drawUsage();

  const select = $<HTMLSelectElement>("effort");
  select.hidden = !known?.efforts.length;
  if (!known) return;
  // Another model may not have the level picked before.
  if (chat.choice.effort && !known.efforts.includes(chat.choice.effort)) chat.choice = { ...chat.choice, effort: null };
  drawEfforts(select, known, chat.choice.effort);
}

function drawEfforts(select: HTMLSelectElement, known: Model, effort?: string | null) {
  const standard = known.default_effort ? `default (${effortName(known.default_effort)})` : "default";
  // The closed list says what the levels are for; the open one needs only their names.
  const level = (name: string, value: string) => {
    const option = new Option(`Thinking: ${name}`, value);
    option.dataset.short = name;
    return option;
  };
  select.replaceChildren(level(standard, ""), ...known.efforts.map((e) => level(effortName(e), e)));
  select.value = effort && known.efforts.includes(effort) ? effort : "";
}

const count = (n: number) => n.toLocaleString("en", { notation: n < 10_000 ? "standard" : "compact", maximumFractionDigits: 1 });

/** The bar at the bottom: what this chat used and cost, and how full the model's context is. */
function drawUsage() {
  const spent: { role: Role; provider: Provider | null; usage: Usage }[] = [];
  const spend = (role: Role, provider: Provider | null, usage: Usage | null) => { if (usage) spent.push({ role, provider, usage }); };
  chat.messages.forEach((m, i) => {
    if (m.role === "user") {
      // What reading its handwriting used.
      const reply = chat.messages[i + 1];
      return spend("vision", reply?.roles?.vision?.provider ?? reply?.provider ?? null, m.usage);
    }
    spend("tutor", m.provider, m.usage);
    for (const job of m.jobs) {
      spend(job.kind === "look" ? "vision" : "helper", job.provider, job.usage);
      spend("vision", m.roles?.vision?.provider ?? m.provider, job.sight);
    }
  });
  const used = spent.map((s) => s.usage);
  const sum = (of: (u: Usage) => number) => used.reduce((s, u) => s + of(u), 0);
  $("tokens").textContent = `${count(sum((u) => u.prompt_tokens))} in · ${count(sum((u) => u.completion_tokens))} out`;

  // Replies saved before this was recorded don't say.
  const last = chat.messages.findLast((m) => m.role === "assistant" && m.usage);
  const context = last?.usage?.context || 0;
  // Some say how large it is with each reply, rather than in their list of models.
  const limit = currentModel()?.context || (last?.model === chat.choice.model ? last?.usage?.limit : 0) || 0;
  const share = limit ? context / limit : 0;
  const full = share && share < 0.01 ? "<1%" : `${Math.round(share * 100)}%`;
  $("context").textContent = !chat.messages.length ? (limit ? `0 / ${count(limit)}` : "—")
    : !context ? "—" : limit ? `${count(context)} / ${count(limit)} (${full})` : count(context);
  const ring = $("context-ring");
  ring.hidden = !limit;
  ring.style.setProperty("--share", `${Math.min(share, 1) * 100}%`);
  ring.toggleAttribute("data-full", share > 0.8);

  // What a plan paid for has no price of its own.
  const byPlan = (s: { provider: Provider | null; usage: Usage }) => !!planName(s.provider) && s.usage.cost === null;
  const paid = spent.filter((s) => !byPlan(s)).map((s) => s.usage);
  const covered = spent.find(byPlan)?.provider;
  const plan = planName(covered ?? (used.length ? null : chat.choice.provider));
  const priced = paid.filter((u) => u.cost !== null);
  // Some providers report no prices: say so rather than show too little as the total.
  const cost = priced.reduce((s, u) => s + u.cost!, 0);
  const rest = priced.length === paid.length ? money(cost) : priced.length ? `${money(cost)} + unpriced` : "not reported";
  $("cost").textContent = !plan ? rest : paid.length ? `${rest} + ${plan}` : plan;

  const each = (["tutor", "helper", "vision"] as const).flatMap((role) => {
    const own = spent.filter((s) => s.role === role);
    if (!own.length) return [];
    const total = own.reduce((s, { usage }) => s + usage.prompt_tokens + usage.completion_tokens, 0);
    const price = own.some((s) => s.usage.cost !== null) ? money(own.reduce((s, { usage }) => s + (usage.cost ?? 0), 0)) : planName(own[0].provider) || "price not reported";
    return [`${role === "tutor" ? "Tutor" : role === "helper" ? "Helper" : "Vision"}: ${count(total)} tokens, ${price}`];
  });
  $("cost").parentElement!.title = ["Cost of this chat", ...each].join("\n");
}

const money = (cost: number) => `$${cost.toFixed(cost && cost < 0.01 ? 4 : 2)}`;

const planName = (provider: Provider | null) =>
  provider === "chatgpt" ? "ChatGPT plan" : provider === "antigravity" ? "Antigravity plan" : provider === "claudecode" ? "billed through Claude Code" : "";

const effortName = (effort: string) => ({ none: "off", xhigh: "very high" })[effort] ?? effort;

/** The model being picked, and whether for new chats rather than for this one. */
let picking: { role: Role; standard: boolean } = { role: "tutor", standard: false };
/** Providers that can be used now. */
const connected = new Set<Provider>();
const connect = (state: KeyState) => { if (state.saved || state.variable) connected.add(state.provider); else connected.delete(state.provider); };

const pickedNow = (): Choice | null => {
  const { role, standard } = picking;
  if (role === "tutor") return standard ? tutorOf(preferred) : chat.choice;
  return (standard ? preferred : chat.roles)[role] ?? null;
};

/** Applies to this chat only. */
async function choose(role: Role, choice: Choice | null) {
  if (role !== "tutor") chat.roles = { ...chat.roles, [role]: choice };
  else if (choice) chat.choice = choice;
  chat.error = null;
  drawChoice();
  drawState();
  // The first model picked is also the standard one, until then set to something that can't be used.
  if (role === "tutor" && choice && !connected.has(preferred.provider)) await setStandard(role, choice);
}

/** What new chats start with, and this one if it is new. */
async function setStandard(role: Role, choice: Choice | null) {
  const next: Defaults = role === "tutor" ? { ...preferred, effort: null, ...choice! } : { ...preferred, [role]: choice };
  try {
    await invoke("set_choice", { choice: next });
    preferred = next;
    $("models-state").textContent = "Saved. New chats start with this.";
  } catch (e) {
    $("models-state").textContent = String(e);
  }
  if (!chat.id && chat.live === null) {
    if (role === "tutor") chat.choice = tutorOf(preferred);
    else chat.roles = { ...chat.roles, [role]: choice };
  }
  drawStandard();
  drawChoice();
}

function drawStandard() {
  for (const role of ["tutor", "helper", "vision"] as const) {
    const own = role === "tutor" ? tutorOf(preferred) : preferred[role];
    $(`default-${role}`).textContent = own ? `${providerNames[own.provider]} · ${nameOf(own.model)}` : "Same as the tutor's";
    const known = own && models.get(own.provider)?.find((m) => m.id === own.model);
    const select = $<HTMLSelectElement>(`default-${role}-effort`);
    select.hidden = !known?.efforts.length;
    if (known) drawEfforts(select, known, own.effort);
  }
}

async function pick(role: Role, standard: boolean) {
  picking = { role, standard };
  const name = { tutor: "Tutor's model", helper: "Helper's model", vision: "Vision model" }[role];
  $("models-title").textContent = `${name} ${standard ? "for new chats" : "in this chat"}`;
  $<HTMLInputElement>("model-search").value = "";
  modelsDialog.showModal();
  await showTab((pickedNow() ?? chat.choice).provider);
}

function drawModels() {
  const words = $<HTMLInputElement>("model-search").value.toLowerCase().split(/\s+/);
  const list = (models.get(tab) ?? []).filter((m) => picking.role === "vision" ? m.vision : m.tools || (picking.role === "tutor" && !picking.standard && !needsTools(chat)));
  const now = pickedNow();
  const use = (choice: Choice | null) => {
    modelsDialog.close();
    if (picking.standard) setStandard(picking.role, choice);
    else choose(picking.role, choice);
  };
  const found = list.filter((m) => words.every((w) => `${m.name} ${m.id}`.toLowerCase().includes(w)));
  const items = found.map((m) => {
    const item = document.createElement("li");
    const button = element("button", "", m.name);
    button.append(element("small", "", m.price ? m.price.map((p) => +p.toFixed(3)).join(" / ") : ""));
    button.toggleAttribute("data-open", m.id === now?.model && m.provider === now.provider);
    button.onclick = () => {
      // The thinking level stays where the model has it.
      const known = [now, preferred[picking.role as "helper"]].find((c) => c?.effort && (picking.role === "tutor" || (c.model === m.id && c.provider === m.provider)));
      use({ provider: m.provider, model: m.id, effort: known?.effort && m.efforts.includes(known.effort) ? known.effort : null });
    };
    item.append(button);
    return item;
  });
  if (picking.role !== "tutor" && !words.some(Boolean)) {
    const item = document.createElement("li");
    const button = element("button", "", "Same as the tutor's");
    button.toggleAttribute("data-open", !now);
    button.onclick = () => use(null);
    item.append(button);
    items.unshift(item);
  }
  $("model-list").replaceChildren(...(items.length ? items : [element("li", "hint", "No model found")]));
}

async function loadModels(provider: Provider) {
  if (!models.has(provider)) models.set(provider, await invoke<Model[]>("models", { provider }));
  drawChoice();
  drawStandard();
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
  $("model-note").textContent = provider === "antigravity"
    ? "These count against your Antigravity quota. Google may use these chats to improve its products: see Antigravity's terms."
    : provider === "claudecode"
    ? "These run Claude Code, and are billed to whatever it is signed in with: a plan's limits, or an API key."
    : provider === "chatgpt"
    ? "These count against your ChatGPT plan's usage limits."
    : provider === "google"
    ? "Google does not report prices."
    : "Prices are dollars per million tokens, input / output."
      + (provider === "openrouter" ? "" : ` ${providerNames[provider]} does not report them: these, and the cost of a chat, use its list of December 2026.`);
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
  connect(state);
  if (state.provider === "chatgpt") return planForm(state);
  if (state.provider === "antigravity" || state.provider === "claudecode") return programForm(state, state.provider);
  return apiKeyForm(state, `key-${state.provider}`, async (key) => {
    const next = await invoke<KeyState>("set_key", { provider: state.provider, key });
    models.delete(state.provider); // the list depends on the key
    return keyForm(next);
  });
}
function voiceForm(state: VoiceKey): HTMLElement {
  return apiKeyForm({ name: "Deepgram", ...state }, "key-deepgram", async (key) => voiceForm(await invoke<VoiceKey>("set_voice_key", { key })));
}
/** `replace` saves a key, or forgets it if empty, and gives the form that replaces this one. */
function apiKeyForm(state: Pick<KeyState, "name" | "saved" | "variable" | "error">, id: string, replace: (key: string) => Promise<HTMLElement>): HTMLElement {
  const form = element("form", "key") as HTMLFormElement;
  const label = element("label", "", `${state.name} API key`) as HTMLLabelElement;
  const field = document.createElement("input");
  field.type = state.saved ? "text" : "password";
  field.value = state.saved ? "*".repeat(32) : "";
  field.readOnly = state.saved;
  field.autocomplete = "off";
  field.id = label.htmlFor = id;
  const save = element("button", "primary", "Save") as HTMLButtonElement;
  const remove = element("button", "", "Remove") as HTMLButtonElement;
  remove.type = "button";
  remove.hidden = !state.saved;
  save.hidden = state.saved;
  const row = element("div", "field");
  row.append(field, remove, save);
  const note = element("p", "hint", state.error ?? (
    state.saved ? "A key is saved. To change it, remove it first."
    : state.variable ? `Using ${state.variable} from your environment.`
    : "No key yet."));
  const store = async (key: string) => {
    try {
      form.replaceWith(await replace(key));
    } catch (e) {
      note.textContent = String(e);
    }
  };
  remove.onclick = () => store("");
  form.onsubmit = (event) => {
    event.preventDefault();
    if (!state.saved && field.value.trim()) store(field.value.trim());
  };
  form.append(label, row, note);
  return form;
}

/** Signing in with a ChatGPT plan, in the place where the others take a key. */
function planForm(state: KeyState, problem = ""): HTMLElement {
  connect(state);
  const box = element("div", "key signing");
  const row = element("div", "field");
  const note = element("p", "hint", problem || state.error || (
    state.saved ? `Signed in${state.account ? ` as ${state.account}` : ""}.`
    : "Use your ChatGPT plan instead of an API key."));
  const redraw = (next: KeyState, problem = "") => {
    models.delete("chatgpt"); // each account has its own
    box.replaceWith(planForm(next, problem));
    drawChoice();
  };
  const signIn = async (other: boolean) => {
    const cancel = element("button", "", "Cancel") as HTMLButtonElement;
    cancel.onclick = () => invoke("cancel_sign_in").catch(fail);
    row.replaceChildren(cancel);
    note.textContent = "Finish signing in in your browser…";
    try {
      const next = await invoke<KeyState>("sign_in", { other });
      redraw(next);
      loadModels("chatgpt").catch(fail);
      if (!localStorage.getItem("welcomed")) $<HTMLDialogElement>("welcome").showModal();
    } catch (e) {
      redraw(state, String(e));
    }
  };
  const button = (label: string, action: () => void, className = "") => {
    const node = element("button", className, label) as HTMLButtonElement;
    node.onclick = action;
    row.append(node);
  };
  if (state.saved) {
    button("Sign out", async () => {
      try {
        redraw(await invoke<KeyState>("sign_out"));
      } catch (e) {
        redraw({ ...state, saved: false }, String(e));
      }
    });
  } else {
    button("Continue with ChatGPT", () => signIn(false), "primary");
    if (state.account !== null) button("Use another account", () => signIn(true));
  }
  box.append(element("strong", "", "ChatGPT plan"), row, note);
  return box;
}

const programs = {
  antigravity: { command: "set_antigravity", program: "agy", label: "Antigravity (your Google AI plan)", about: "Uses the agy program on this computer." },
  claudecode: { command: "set_claude_code", program: "claude", label: "Use Claude Code CLI", about: "Runs Claude Code: the claude program on this computer." },
};

/** A switch and the program's path, each saved as it is changed: the sign-in is the program's own business. */
function programForm(state: KeyState, provider: keyof typeof programs): HTMLElement {
  const { command, program, label: title, about } = programs[provider];
  const form = element("form", "key") as HTMLFormElement;
  const toggle = document.createElement("input");
  toggle.type = "checkbox";
  toggle.setAttribute("role", "switch");
  const label = element("label", "switch") as HTMLLabelElement;
  label.append(title, toggle);
  const path = document.createElement("input");
  path.placeholder = `Path of the ${program} program`;
  path.spellcheck = false;
  path.setAttribute("aria-label", `Path of the ${program} program`);
  const row = element("div", "field");
  row.append(path);
  const note = element("p", "hint");
  // In place, since a new switch would jump to its position instead of sliding there.
  const draw = (state: KeyState) => {
    connect(state);
    toggle.checked = state.saved;
    path.value = state.account ?? "";
    note.textContent = state.error
      ?? (state.saved ? `On. It uses the sign-in of the ${program} program.` : `${about} Run it once in a terminal to sign in.`);
  };
  // One at a time: clicking the switch right after typing a path saves twice.
  let saving = Promise.resolve();
  let asked = 0;
  const store = () => {
    const turn = ++asked;
    const wanted = { enabled: toggle.checked, path: path.value };
    saving = saving.then(async () => {
      try {
        const next = await invoke<KeyState>(command, wanted);
        models.delete(provider);
        if (turn !== asked) return; // a later change is about to be saved
        if (path.value !== wanted.path) next.account = path.value; // being typed again
        draw(next);
        if (next.saved && !next.error) loadModels(provider).catch(fail);
        else drawChoice();
      } catch (e) {
        note.textContent = String(e);
      }
    });
  };
  toggle.onchange = store;
  path.onchange = store; // on Enter, or on leaving the field
  form.onsubmit = (event) => event.preventDefault();
  draw(state);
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
  preferred = await invoke<Defaults>("current_choice");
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

function syncNow() {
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

$("knowledge-open").onclick = () => openKnowledge();
function begin(lesson: string | null, text = "", note: string | null = null, exam = false) {
  closeKnowledge();
  closeVisual();
  closeMap();
  chat = blank(lesson, note, exam);
  draw();
  if (text) setInput(text);
  input.focus();
}
$("new").onclick = () => begin(null);

const finder = $<HTMLDialogElement>("finder");
interface Search {
  place: Place;
  about: string;
  hint: string;
  pick: (path: string) => void;
  /** Set when several can be picked. */
  picked?: (path: string) => boolean;
}
let search: Search;
/** Slower answers to earlier letters must not replace newer ones. */
let asked = 0;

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

function openFinder(what: Search) {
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

function drawLinked() {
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
$("composer").onsubmit = (event) => {
  event.preventDefault();
  if (chat.live !== null) {
    if (chat.id) invoke("stop", { session: chat.id }).catch(fail);
  } else if (input.value.trim() || chat.papers.length) {
    const problem = notReady(chat);
    if (problem) return fail(problem);
    send(input.value.trim(), null, chat.papers);
  }
};
input.oninput = fitInput;
input.onkeydown = (event) => {
  if (event.key !== "Enter" || event.shiftKey || event.isComposing) return;
  event.preventDefault();
  if (chat.live === null) $<HTMLFormElement>("composer").requestSubmit();
};
$("effort").onchange = () => choose("tutor", { ...chat.choice, effort: $<HTMLSelectElement>("effort").value || null });
$("model").onclick = () => pick("tutor", false);
$("helper-model").onclick = () => pick("helper", false);
$("vision-model").onclick = () => pick("vision", false);
for (const role of ["tutor", "helper", "vision"] as const) {
  $(`default-${role}`).onclick = () => pick(role, true);
  $(`default-${role}-effort`).onchange = () => {
    const own = role === "tutor" ? tutorOf(preferred) : preferred[role];
    if (own) setStandard(role, { ...own, effort: $<HTMLSelectElement>(`default-${role}-effort`).value || null });
  };
}
$("model-search").oninput = drawModels;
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
function showSettingsTab(shown: HTMLElement) {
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

function openSettings() {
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
// Tab moves nothing anywhere. The code editor handles it first, to indent.
document.addEventListener("keydown", (event) => {
  if (event.key === "Tab") event.preventDefault();
});
$("settings-close").onclick = () => settingsDialog.close();
$("lesson-map-open").onclick = () => {
  if (!mapOpen) return void drawLessonMap(true).catch(fail);
  closeMap();
  input.focus();
};
/** Does what clicking a button would, if it can be clicked now. */
function press(id: string) {
  const button = $<HTMLButtonElement>(id);
  if (!button.hidden && !button.disabled) button.click();
}
/** For what belongs to the chat, which Knowledge may be covering. */
const inChat = (run: () => void) => () => { if (!$("chat").hidden) run(); };

function openNeighbour(by: number) {
  const all = [...$("sessions").querySelectorAll<HTMLElement>("li[data-id]")].filter((item) => item.offsetParent);
  const at = all.findIndex((item) => item.dataset.id === chat.id);
  const next = all[at < 0 ? (by > 0 ? 0 : all.length - 1) : at + by];
  next?.scrollIntoView({ block: "nearest" });
  next?.querySelector<HTMLElement>(".open")!.click();
}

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
      chat = other;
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
  preferred = state.choice;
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
