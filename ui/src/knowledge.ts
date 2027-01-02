import { $, element } from "./dom";
import { invoke } from "@tauri-apps/api/core";
import { html, label, MapView, names, type Concept, type Status, type Start, type Topic, type Moment } from "./map";

const view = $("knowledge");
const order = $<HTMLSelectElement>("order");
order.value = localStorage.getItem("topic-order") ?? "used-down";
let topics: Topic[] = [];
/** Empty while the topics are shown as tiles. */
let topicId = "";
let selected = "";
let latestRequest = 0;
const map = new MapView($("map"), (id) => {
  selected = id === selected ? "" : id;
  draw();
}, true);

export async function openKnowledge() {
  [topicId, selected] = ["", ""];
  map.fit();
  view.hidden = false;
  $("chat").hidden = true;
  await load();
}

export function closeKnowledge() {
  view.hidden = true;
  $("chat").hidden = false;
}

let study = (_topic: string, _name: string) => {};
let openSession = (_id: string, _message?: string) => {};
/** What to do when the student wants a lesson on a topic. */
export const onStudy = (action: typeof study) => { study = action; };
/** What to do when the student wants to see where evidence comes from. */
export const onOpenSession = (action: typeof openSession) => { openSession = action; };

export async function refreshKnowledge() {
  if (!view.hidden) await load();
}

const date = (time: number) => new Date(time).toLocaleDateString("en-GB", { day: "numeric", month: "short", year: "numeric" });

async function load() {
  const request = ++latestRequest;
  try {
    const result = await invoke<{ topics: Topic[]; first: number | null }>("knowledge", { at: Date.now() });
    if (request !== latestRequest) return; // a newer answer is on its way
    topics = result.topics;
    $("empty").hidden = result.first !== null;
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

/** When a topic began: its oldest trace. */
function began(topic: Topic) {
  const times = [...topic.concepts.flatMap((c) => c.history), ...topic.questions].map((m) => m.time).concat(topic.misconceptions.map((m) => m.time));
  return times.length ? Math.min(...times) : topic.last;
}

const counted = (topic: Topic, status: Status) => topic.concepts.filter((c) => !c.goal && c.status === status).length;

function sorted() {
  const [by, way] = order.value.split("-");
  const key = (t: Topic) => (by === "name" ? t.name.toLowerCase() : by === "made" ? began(t) : t.last);
  const up = (a: Topic, b: Topic) => (key(a) < key(b) ? -1 : key(a) > key(b) ? 1 : 0);
  return topics.toSorted((a, b) => (way === "up" ? up(a, b) : up(b, a)));
}

function draw() {
  const empty = $("empty").hidden === false;
  const topic = topics.find((t) => t.id === topicId);
  const tiles = !topic && !empty;
  $("tiles").hidden = !tiles;
  $("study").hidden = !topic;
  $("back").hidden = $("topic-name").hidden = !topic;
  order.hidden = !tiles;
  $("zoom").hidden = !topic;
  $("counts").textContent = "";
  $("topic-name").textContent = topic?.name ?? "";
  if (!topic) {
    map.clear();
    $("detail").replaceChildren();
    if (tiles) {
      $("counts").textContent = `${topics.length} ${topics.length === 1 ? "topic" : "topics"}`;
      drawTiles();
    }
    return;
  }
  $("counts").textContent = (Object.keys(names) as Status[]).filter((s) => counted(topic, s)).map((s) => `${counted(topic, s)} ${names[s]}`).join(" · ");
  map.draw(topic.concepts, { selected });
  drawDetail(topic);
}

/** The topics as a collage: a square each, with what is known about it at a glance. */
function drawTiles() {
  $("tiles").replaceChildren(...sorted().map((topic) => {
    const tile = element("button", "tile");
    const total = topic.concepts.filter((c) => !c.goal).length;
    const bar = element("span", "bar");
    bar.append(...(Object.keys(names) as Status[]).filter((s) => counted(topic, s)).map((s) => {
      const part = element("span", "");
      part.dataset.status = s;
      part.style.flexGrow = String(counted(topic, s));
      return part;
    }));
    const done = counted(topic, "solid");
    tile.append(
      element("strong", "", topic.name),
      element("span", "goal", topic.goal),
      bar,
      element("small", "", `${total} ${total === 1 ? "concept" : "concepts"}${total ? ` · ${done} solid` : ""}`),
      element("small", "", `Started ${date(began(topic))} · used ${date(topic.last)}`),
    );
    tile.onclick = () => {
      [topicId, selected] = [topic.id, ""];
      map.fit();
      draw();
    };
    return tile;
  }));
}

function drawDetail(topic: Topic) {
  const concept = topic.concepts.find((c) => c.id === selected);
  $("detail").replaceChildren(...(concept ? conceptDetail(topic, concept) : topicDetail(topic)));
}

function conceptDetail(topic: Topic, concept: Concept): HTMLElement[] {
  const status = element("p", "status", label(concept));
  status.dataset.status = concept.status;
  const out = [html("h2", concept.name), status];
  if (concept.checked) out.push(element("p", "hint", `Last checked ${date(concept.checked)}`));
  const actions = element("div", "actions");
  out.push(actions);
  if (concept.sheet) {
    const button = element("button", "", "Read the theory sheet");
    button.onclick = () => openSheet(topic.id, concept.sheet!);
    actions.append(button);
  }
  const start = element("button", "", "See in chat");
  start.title = "Go to the reply where it started";
  start.hidden = true;
  actions.append(start);
  invoke<Record<string, Start>>("concept_starts", { topic: topic.id }).then((starts) => {
    const at = starts[concept.id];
    if (!at) return;
    start.onclick = () => openSession(at.session, at.message);
    start.hidden = false;
  }, showError);
  if (concept.sources) out.push(element("h3", "", "Where"), html("p", concept.sources));
  // Some may belong to other topics, which this map doesn't show.
  const requires = topics.flatMap((t) => t.concepts.filter((c) => concept.requires.includes(c.id)).map((c) => ({ t, c })));
  if (requires.length) {
    const list = listOf(requires.map(({ c }) => `${c.name} (${label(c)})`));
    requires.forEach(({ t }, i) => { if (t !== topic) list.children[i].append(`, from ${t.name}`); });
    out.push(element("h3", "", "Requires"), list);
  }
  out.push(element("h3", "", "Evidence"));
  if (!concept.history.length) out.push(element("p", "hint", "Nothing recorded."));
  out.push(...moments(concept.history));
  if (!concept.goal) {
    const row = element("div", "row");
    row.append(correction("I know this", concept, "known"), correction("I'm shaky on this", concept, "shaky"));
    out.push(element("h3", "", "Not right?"), row);
  }
  return out;
}

function topicDetail(topic: Topic): HTMLElement[] {
  const out = [element("h2", "", topic.name)];
  if (topic.goal) out.push(html("p", topic.goal));
  if (topic.last) out.push(element("p", "hint", `Last studied ${date(topic.last)}`));
  const button = element("button", "primary", "Continue in a lesson");
  button.onclick = () => study(topic.id, topic.name);
  out.push(button);
  const open = topic.misconceptions.filter((m) => !m.resolved);
  if (open.length) out.push(element("h3", "", "Open misconceptions"), listOf(open.map((m) => m.text)));
  if (topic.review.length) out.push(element("h3", "", "To review"), listOf(topic.review));
  const resolved = topic.misconceptions.filter((m) => m.resolved);
  if (resolved.length) out.push(folded(`Resolved misconceptions (${resolved.length})`, [listOf(resolved.map((m) => m.text))]));
  if (topic.questions.length) out.push(folded(`Past questions (${topic.questions.length})`, moments(topic.questions)));
  return out;
}

function correction(text: string, concept: Concept, level: "known" | "shaky") {
  const button = element("button", "", text);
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
  const node = element("div", "moment");
  node.append(element("time", "", date(m.time)), html("div", m.text));
  if (m.session) {
    const button = element("button", "", "Open the lesson");
    button.onclick = () => openSession(m.session!);
    node.append(button);
  }
  return node;
});

function folded(title: string, content: HTMLElement[]) {
  const node = element("details", "");
  node.append(element("summary", "", title), ...content);
  return node;
}

function listOf(items: string[]) {
  const list = element("ul", "");
  list.append(...items.map((item) => html("li", item)));
  return list;
}

$("zoom-in").onclick = () => map.zoomBy(1.25);
$("zoom-out").onclick = () => map.zoomBy(0.8);
$("zoom-fit").onclick = () => map.fit();

order.onchange = () => {
  localStorage.setItem("topic-order", order.value);
  draw();
};
$("back").onclick = () => {
  [topicId, selected] = ["", ""];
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
