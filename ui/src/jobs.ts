/** What the helper does for a reply, and the course pages it is based on. */

import { invoke } from "@tauri-apps/api/core";
import { $, body, element } from "./dom";
import { chat, money, nameOf } from "./state";
import type { Job, JobKind, PageRef } from "./types";

const doing: Record<JobKind, string> = { research: "searching your files", visual: "making a visual", exercise: "writing an exercise", look: "looking at pages" };
const did: Record<JobKind, string> = { research: "Searched your files", visual: "Made a visual", exercise: "Wrote an exercise", look: "Looked at pages" };
const didNot: Record<JobKind, string> = { research: "Couldn't search your files", visual: "Couldn't make a visual", exercise: "Couldn't write an exercise", look: "Couldn't look at pages" };

/** Above the message box, so that it is in view wherever the chat is scrolled to, until the job is done. */
export function drawWork() {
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
export function jobList(jobs: Job[]) {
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

/** The course pages a reply is based on, one button per page. */
export function pageList(pages: PageRef[]) {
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
