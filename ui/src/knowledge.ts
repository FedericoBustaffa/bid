import { invoke } from "@tauri-apps/api/core";
import { html, label, make, MapView, names, type Concept, type Status, type Topic, type Moment } from "./map";


const DAY = 86_400_000;
/** How far ahead the timeline goes, to show what fades without review. */
const AHEAD = 180;

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const view = $("knowledge");
const when = $<HTMLInputElement>("when");
let topics: Topic[] = [];
let topicId = "";
let selected = "";
let latestRequest = 0;
const map = new MapView($("map"), (id) => {
  selected = id === selected ? "" : id;
  draw();
});

/** Opens on a concept, if given. */
export async function openKnowledge(topic = "", concept = "") {
  if (topic) [topicId, selected] = [topic, concept];
  map.fit();
  view.hidden = false;
  $("chat").hidden = true;
  when.value = "0";
  await load();
}

export function closeKnowledge() {
  view.hidden = true;
  $("chat").hidden = false;
}

let study = (_topic: string, _name: string) => {};
let openSession = (_id: string) => {};
/** What to do when the student wants a lesson on a topic. */
export const onStudy = (action: typeof study) => { study = action; };
/** What to do when the student wants to see where evidence comes from. */
export const onOpenSession = (action: typeof openSession) => { openSession = action; };

export async function refreshKnowledge() {
  if (!view.hidden) await load();
}

/** The slider counts days from today. */
const moment = () => Date.now() + Number(when.value) * DAY;
const date = (time: number) => new Date(time).toLocaleDateString("en-GB", { day: "numeric", month: "short", year: "numeric" });

async function load() {
  const request = ++latestRequest;
  try {
    const result = await invoke<{ topics: Topic[]; first: number | null }>("knowledge", { at: moment() });
    if (request !== latestRequest) return; // the slider moved on
    topics = result.topics;
    const empty = result.first === null;
    $("empty").hidden = !empty;
    $("study").hidden = $("timeline").hidden = $("topic").hidden = $("zoom").hidden = empty;
    if (result.first !== null) {
      when.min = String(Math.floor((result.first - Date.now()) / DAY));
      when.max = String(AHEAD);
    }
    showError(null);
    draw();
  } catch (e) {
    showError(e);
  }
}

function showError(e: unknown) {
  $("knowledge-error").hidden = e === null;
  $("knowledge-error").textContent = e === null ? "" : String(e);
}

function draw() {
  const days = Number(when.value);
  $("when-label").textContent = date(moment()) + (days === 0 ? " (today)" : days > 0 ? " (without review)" : "");
  const topic = topics.find((t) => t.id === topicId) ?? topics[0];
  // On a date before this topic began, keep it chosen for when the slider returns.
  if (!topicId && topic) topicId = topic.id;
  $("topic").replaceChildren(...topics.map((t) => new Option(t.name, t.id, false, t === topic)));
  $("counts").textContent = "";
  if (!topic) {
    map.clear();
    $("detail").replaceChildren();
    return;
  }
  const count = (s: Status) => topic.concepts.filter((c) => !c.goal && c.status === s).length;
  $("counts").textContent = (Object.keys(names) as Status[]).filter(count).map((s) => `${count(s)} ${names[s]}`).join(" · ");
  map.draw(topic.concepts, { selected });
  drawDetail(topic);
}

function drawDetail(topic: Topic) {
  const concept = topic.concepts.find((c) => c.id === selected);
  $("detail").replaceChildren(...(concept ? conceptDetail(topic, concept) : topicDetail(topic)));
}

function conceptDetail(topic: Topic, concept: Concept): HTMLElement[] {
  const status = make("p", "status", label(concept));
  status.dataset.status = concept.status;
  const out = [html("h2", concept.name), status];
  if (concept.checked) out.push(make("p", "hint", `Last checked ${date(concept.checked)}`));
  if (concept.sheet) {
    const button = make("button", "", "Read the theory sheet");
    button.onclick = () => openSheet(topic.id, concept.sheet!);
    out.push(button);
  }
  if (concept.sources) out.push(make("h3", "", "Where"), html("p", concept.sources));
  // Some may belong to other topics, which this map doesn't show.
  const requires = topics.flatMap((t) => t.concepts.filter((c) => concept.requires.includes(c.id)).map((c) => ({ t, c })));
  if (requires.length) {
    const list = listOf(requires.map(({ c }) => `${c.name} (${label(c)})`));
    requires.forEach(({ t }, i) => { if (t !== topic) list.children[i].append(`, from ${t.name}`); });
    out.push(make("h3", "", "Requires"), list);
  }
  out.push(make("h3", "", "Evidence"));
  if (!concept.history.length) out.push(make("p", "hint", "Nothing recorded."));
  out.push(...moments(concept.history));
  // Corrections are about now, not about the date on the slider.
  if (Number(when.value) === 0 && !concept.goal) {
    const row = make("div", "row");
    row.append(correction("I know this", concept, "known"), correction("I'm shaky on this", concept, "shaky"));
    out.push(make("h3", "", "Not right?"), row);
  }
  return out;
}

function topicDetail(topic: Topic): HTMLElement[] {
  const out = [make("h2", "", topic.name)];
  if (topic.goal) out.push(html("p", topic.goal));
  if (topic.last) out.push(make("p", "hint", `Last studied ${date(topic.last)}`));
  const button = make("button", "primary", "Continue in a lesson");
  button.onclick = () => study(topic.id, topic.name);
  out.push(button);
  const open = topic.misconceptions.filter((m) => !m.resolved);
  if (open.length) out.push(make("h3", "", "Open misconceptions"), listOf(open.map((m) => m.text)));
  if (topic.review.length) out.push(make("h3", "", "To review"), listOf(topic.review));
  const resolved = topic.misconceptions.filter((m) => m.resolved);
  if (resolved.length) out.push(folded(`Resolved misconceptions (${resolved.length})`, [listOf(resolved.map((m) => m.text))]));
  if (topic.questions.length) out.push(folded(`Past questions (${topic.questions.length})`, moments(topic.questions)));
  return out;
}

function correction(text: string, concept: Concept, level: "known" | "shaky") {
  const button = make("button", "", text);
  button.onclick = async () => {
    try {
      await invoke("correct", { concept: concept.id, level });
      await load();
    } catch (e) {
      showError(e);
    }
  };
  return button;
}

async function openSheet(topic: string, name: string) {
  try {
    const body = html("div", await invoke<string>("sheet", { topic, name }), "body");
    $("sheet-body").replaceChildren(body);
    $<HTMLDialogElement>("sheet").showModal();
    $("sheet").scrollTop = 0;
  } catch (e) {
    showError(e);
  }
}

const moments = (all: Moment[]) => all.toReversed().map((m) => {
  const node = make("div", "moment");
  node.append(make("time", "", date(m.time)), html("div", m.text));
  if (m.session) {
    const button = make("button", "", "Open the lesson");
    button.onclick = () => openSession(m.session!);
    node.append(button);
  }
  return node;
});

function folded(title: string, content: HTMLElement[]) {
  const node = make("details", "");
  node.append(make("summary", "", title), ...content);
  return node;
}

function listOf(items: string[]) {
  const list = make("ul", "");
  list.append(...items.map((item) => html("li", item)));
  return list;
}

$("zoom-in").onclick = () => map.zoomBy(1.25);
$("zoom-out").onclick = () => map.zoomBy(0.8);
$("zoom-fit").onclick = () => map.fit();

when.oninput = load;
$("today").onclick = () => { when.value = "0"; load(); };
$("topic").onchange = () => {
  topicId = $<HTMLSelectElement>("topic").value;
  selected = "";
  map.fit();
  draw();
};
$("sheet-close").onclick = () => $<HTMLDialogElement>("sheet").close();
$("import").onsubmit = async (event) => {
  event.preventDefault();
  try {
    const { warnings } = await invoke<{ added: number; warnings: string[] }>("import_learning", { folder: $<HTMLInputElement>("import-folder").value });
    await load();
    if (warnings.length) showError(`Imported, except: ${warnings.join("; ")}`);
  } catch (e) {
    showError(e);
  }
};
