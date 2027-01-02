/** Draws the chat: its messages, and the reply as it arrives. */

import { invoke } from "@tauri-apps/api/core";
import { sendButton, setInput } from "./composer";
import { fail, send } from "./conversation";
import { $, body, element, input, list, scroller } from "./dom";
import { exercisePanel } from "./exercise";
import { drawLinked } from "./finder";
import { drawPairing, drawPapers } from "./handwriting";
import { drawWork, jobList, pageList } from "./jobs";
import { drawLessonMap } from "./lessonmap";
import { MapView, SMALLEST } from "./map";
import { drawMath } from "./math";
import { drawChoice } from "./models";
import { fadeWords, follower, patch } from "./motion";
import { arrange, settle } from "./settle";
import { busy, chat, effortName, needsTools, noteName } from "./state";
import type { Chat, Plan, Recorded } from "./types";
import { showVisual, type Visual, visualShown } from "./visual";
import { welcome } from "./welcome";

/** The messages of each chat as they were drawn, to use again those that are still the same. */
const drawn = new WeakMap<Chat, Map<string, { as: string; node: HTMLElement }>>();

export function draw() {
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

export function drawLive() {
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

export function drawState() {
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

export function openVisual(visual: Visual) {
  showVisual(visual);
  markVisual();
}

function markVisual() {
  for (const button of list.querySelectorAll<HTMLElement>("[data-visual]")) button.setAttribute("aria-pressed", String(button.dataset.visual === visualShown()));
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

export const nearBottom = () => scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 80;
export const toBottom = () => { scroller.scrollTop = scroller.scrollHeight; };
const following = follower(scroller);
