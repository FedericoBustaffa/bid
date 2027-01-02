/** Opens chats, starts new ones, and sends messages. */

import { Channel, invoke } from "@tauri-apps/api/core";
import { setInput } from "./composer";
import { $, input, list } from "./dom";
import { deviceFor, keptChat, type Paper, type Usage, words } from "./handwriting";
import { drawWork } from "./jobs";
import { closeKnowledge } from "./knowledge";
import { closeMap } from "./lessonmap";
import { draw, drawLive, drawState, nearBottom, openVisual, toBottom } from "./messages";
import { fly } from "./motion";
import { refreshSessions } from "./sessions";
import { shortcutsToTell } from "./shortcuts";
import { blank, busy, chat, currentModel, lastRoles, lastUsed, needsTools, setChat } from "./state";
import type { Chat, Outcome, Shown, Update } from "./types";
import { closeVisual, tryOut } from "./visual";
import { used, waysUsed } from "./ways";

/** Opens a chat at its end, or at a message. */
export async function open(id: string, message: string | null = null) {
  closeKnowledge();
  if (id !== chat.id) closeVisual();
  // The paired chat keeps its pages while another one is open.
  const running = busy.get(id) ?? (keptChat(id) as Chat | undefined);
  if (running) {
    setChat(running);
  } else {
    const opened = { ...blank(), id };
    setChat(opened);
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
export function reveal(message: string) {
  const found = list.querySelector(`article[data-id="${message}"]`);
  if (!found) return;
  list.querySelector("[data-found]")?.removeAttribute("data-found");
  found.toggleAttribute("data-found", true); // first, since it comes with a margin
  found.scrollIntoView({ block: "start" });
}

export async function send(message: string | null, code: string | null = null, papers: Paper[] = [], edit: string | null = null) {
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
export function total(papers: Paper[]): Usage | null {
  const all = papers.map((p) => p.usage).filter((u) => u !== null);
  if (!all.length) return null;
  const sum = (of: (u: Usage) => number) => all.reduce((s, u) => s + of(u), 0);
  return { prompt_tokens: sum((u) => u.prompt_tokens), completion_tokens: sum((u) => u.completion_tokens), context: 0, limit: 0, cost: all.every((u) => u.cost === null) ? null : sum((u) => u.cost ?? 0) };
}

export function fail(e: unknown) {
  chat.error = String(e);
  drawState();
}

export function begin(lesson: string | null, text = "", note: string | null = null, exam = false) {
  closeKnowledge();
  closeVisual();
  closeMap();
  setChat(blank(lesson, note, exam));
  draw();
  if (text) setInput(text);
  input.focus();
}
$("new").onclick = () => begin(null);
