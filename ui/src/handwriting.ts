/** Pages written on a paired tablet or photographed with a phone: they arrive in one chat, are read, checked and sent. */

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { drawMath } from "./math";

export interface Usage { prompt_tokens: number; completion_tokens: number; context: number; limit: number; cost: number | null }
interface Network { name: string; address: string }
type News = { kind: "connected" } | { kind: "page"; id: string; pictures: string[]; note: string } | { kind: "ended"; reason: string };

export interface Paper {
  id: string;
  /** One, or several from top to bottom if the page is long. */
  pictures: string[];
  /** What was written under the photo on the phone. */
  note: string;
  text: string;
  usage: Usage | null;
  reading: boolean;
  error: string | null;
  /** Built once, so that redrawing the chat doesn't disturb the typing. */
  node: HTMLElement;
  update: () => void;
  /** Takes in what the student corrected. */
  type: (text: string) => void;
}
interface Desk { id: string | null; papers: Paper[] }

/** What the chat window provides. */
interface Window<C extends Desk> {
  current: () => C;
  show: (chat: C) => void;
  title: (chat: C) => string;
  /** A page has been read, so an earlier complaint about it no longer holds. */
  settled: (chat: C) => void;
  /** The model that reads the pages of a chat, or why it can't. */
  reader: (chat: C) => { choice: object } | { problem: string };
}
let host: Window<Desk>;

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const dialog = $<HTMLDialogElement>("pair");
const large = $<HTMLDialogElement>("reading");
/** The page open in large. */
let reviewed: { chat: Desk; paper: Paper } | null = null;

/** The chat that a code is shown for, or that a device sends its pages to. */
let paired: Desk | null = null;
/** A device has really opened the link. Until then the chat isn't shown as paired. */
let connected = false;
const kept = new Set<Desk>();

/** A chat that is paired or has pages waiting, which would be lost if it were loaded again. */
export function keptChat(id: string) {
  for (const chat of kept) if (chat !== paired && !chat.papers.length) kept.delete(chat);
  return [...kept].find((chat) => chat.id === id);
}

/** Its pages go with it, and so does the pairing. */
export function forgetChat(id: string) {
  if (paired?.id === id) {
    invoke("unpair");
    end();
  }
  for (const chat of kept) if (chat.id === id) kept.delete(chat);
}

function element(tag: string, className: string, text = "") {
  const node = document.createElement(tag);
  node.className = className;
  node.textContent = text;
  return node;
}

function button(text: string, action: () => void) {
  const node = element("button", "", text) as HTMLButtonElement;
  node.type = "button";
  node.onclick = action;
  return node;
}

/** Why the pages of a chat can't be sent yet, if they can't. */
export function notReady(chat: Desk) {
  if (chat.papers.some((p) => p.reading)) return "A handwritten page is still being read.";
  if (chat.papers.some((p) => !p.text.trim() && !p.note.trim())) return "A handwritten page has no text. Read it again, type it yourself, or remove it.";
  return null;
}

export function drawPapers(chat: Desk) {
  const box = $("papers");
  const nodes = chat.papers.map((p) => p.node);
  if (nodes.length === box.children.length && nodes.every((n, i) => n === box.children[i])) return;
  box.replaceChildren(...nodes);
}

/** Where a connected device sends its pages, seen from a chat. */
export const deviceFor = (chat: Desk) => (!connected ? "none" : paired === chat ? "here" : "elsewhere");

export function drawPairing(chat: Desk) {
  const open = $("pair-open");
  const here = connected && paired === chat;
  const waiting = connected && paired !== chat && paired!.papers.length > 0;
  open.textContent = waiting ? "Page waiting" : here ? "Paired" : "Handwriting";
  open.toggleAttribute("data-on", waiting || here);
}

/** Opens a page in large, with its text and how it looks side by side. */
function review(chat: Desk, paper: Paper) {
  reviewed = { chat, paper };
  const picture = $("reading-picture");
  picture.replaceChildren(...sheets(paper.pictures));
  picture.toggleAttribute("data-large", false);
  picture.scrollTop = 0;
  if (!large.open) {
    large.showModal();
    // It grows out of the card, which is what was pressed.
    const card = paper.node.getBoundingClientRect();
    const part = (at: number, start: number, size: number) => `${((at - start) / size) * 100}%`;
    large.style.setProperty("--from", `${part(card.left + card.width / 2, large.offsetLeft, large.offsetWidth)} ${part(card.top + card.height / 2, large.offsetTop, large.offsetHeight)}`);
  }
  paper.update();
  $("reading-text").focus();
}

function startReview() {
  const [text, output] = [$<HTMLTextAreaElement>("reading-text"), $("reading-output")];
  text.oninput = () => reviewed?.paper.type(text.value);
  text.onkeydown = (event) => {
    if (event.key !== "Enter" || !(event.ctrlKey || event.metaKey)) return;
    event.preventDefault();
    large.close();
  };
  // The output goes along with the text, but can be scrolled by itself.
  text.onscroll = () => {
    const part = text.scrollTop / Math.max(1, text.scrollHeight - text.clientHeight);
    output.scrollTop = part * (output.scrollHeight - output.clientHeight);
  };
  const picture = $("reading-picture");
  picture.onclick = () => picture.toggleAttribute("data-large");
  $("reading-again").onclick = () => { if (reviewed) read(reviewed.chat, reviewed.paper); };
  $("reading-close").onclick = () => large.close();
  large.addEventListener("close", () => { reviewed = null; });
}

/** What a page adds to the message. */
export const words = (page: Paper) => [page.note.trim(), page.text.trim()].filter(Boolean).join("\n\n");

/** The pictures of a page, to put under each other. */
const sheets = (pictures: string[]) => pictures.map((picture, i) => {
  const image = document.createElement("img");
  image.src = picture;
  image.alt = `Your handwritten page${pictures.length > 1 ? `, part ${i + 1} of ${pictures.length}` : ""}`;
  return image;
});

function paper(chat: Desk, id: string, pictures: string[], note: string): Paper {
  const node = element("section", "paper");
  const image = element("div", "sheets");
  image.append(...sheets(pictures));
  image.title = "Click to enlarge";
  image.onclick = () => image.toggleAttribute("data-large");
  const field = document.createElement("textarea");
  field.spellcheck = false;
  field.setAttribute("aria-label", "What was read. Correct it before sending");
  const shown = element("div", "body");
  const state = element("p", "hint");
  const again = button("Read again", () => read(chat, made));
  const side = element("div", "paper-text");
  const row = element("div", "row");
  const enlarge = button("Edit", () => review(chat, made));
  enlarge.className = "primary";
  enlarge.title = "Open it in large, with the LaTeX and the output side by side";
  row.append(state, enlarge, again, button("Remove", () => {
    chat.papers = chat.papers.filter((p) => p !== made);
    drawPapers(host.current());
    drawPairing(host.current());
  }));
  if (note) {
    const line = document.createElement("input");
    line.value = note;
    line.setAttribute("aria-label", "Your message with this page");
    line.oninput = () => { made.note = line.value; };
    side.append(line);
  }
  side.append(shown, field, row);
  node.append(image, side);

  let turn = 0;
  const preview = async () => {
    const mine = ++turn;
    const html = await invoke<string>("preview", { message: made.text });
    if (mine !== turn) return;
    shown.innerHTML = html; // rendered by the Rust side, which escapes any HTML in the text
    drawMath(shown);
    if (reviewed?.paper === made) $("reading-output").replaceChildren(...shown.cloneNode(true).childNodes);
  };
  const made: Paper = {
    id, pictures, note, text: "", usage: null, reading: false, error: null, node,
    update() {
      if (field.value !== made.text) field.value = made.text;
      field.disabled = again.disabled = made.reading;
      state.textContent = made.reading ? "Reading…" : made.error ?? "Fix what was misread, but leave your own mistakes: the tutor needs to see them.";
      state.toggleAttribute("data-error", !!made.error);
      if (reviewed?.paper === made) {
        const text = $<HTMLTextAreaElement>("reading-text");
        if (text.value !== made.text) text.value = made.text;
        text.disabled = $<HTMLButtonElement>("reading-again").disabled = made.reading;
        $("reading-state").textContent = state.textContent;
        $("reading-state").toggleAttribute("data-error", !!made.error);
      }
      preview();
    },
    type(text) {
      made.text = text;
      if (field.value !== text) field.value = text;
      clearTimeout(wait);
      wait = window.setTimeout(preview, 150);
    },
  };
  let wait = 0;
  field.oninput = () => made.type(field.value);
  return made;
}

async function read(chat: Desk, paper: Paper) {
  const reader = host.reader(chat);
  paper.error = "problem" in reader ? reader.problem : null;
  paper.reading = !paper.error;
  paper.update();
  if ("problem" in reader) return;
  try {
    const { text, usage } = await invoke<{ text: string; usage: Usage | null }>("read_handwriting", { choice: reader.choice, pictures: paper.pictures });
    paper.text = text;
    // Reading again is paid again.
    if (usage) paper.usage = !paper.usage ? usage : {
      prompt_tokens: paper.usage.prompt_tokens + usage.prompt_tokens,
      completion_tokens: paper.usage.completion_tokens + usage.completion_tokens,
      context: 0, // reading a page isn't part of the chat's context
      limit: 0,
      cost: usage.cost === null ? paper.usage.cost : (paper.usage.cost ?? 0) + usage.cost,
    };
  } catch (e) {
    paper.error = `It could not be read: ${e}`;
  }
  paper.reading = false;
  paper.update();
  host.settled(chat);
}

function receive(id: string, pictures: string[], note: string) {
  if (!paired) return;
  const chat = paired;
  const made = paper(chat, id, pictures, note);
  // The same page again, corrected on the tablet, takes the place of the first one.
  const old = chat.papers.findIndex((p) => p.id === id);
  if (old >= 0) {
    made.usage = chat.papers[old].usage;
    if (reviewed?.paper === chat.papers[old]) review(chat, made);
    chat.papers[old] = made;
  } else {
    chat.papers.push(made);
  }
  read(chat, made);
  drawPapers(host.current());
  drawPairing(host.current());
  made.node.scrollIntoView({ block: "nearest" });
  dialog.close();
}

function drawDialog(problem = "") {
  const here = paired === host.current();
  const state = $("pair-state");
  state.textContent = problem || (!paired ? "" : !here ? `Your device is paired with “${host.title(paired)}”.` : connected ? "Connected. What you send from there appears in this chat. Another device can use the same code." : "Waiting for a tablet, to write, or a phone, to photograph paper. It must be on the same network as this computer.");
  state.toggleAttribute("data-error", !!problem);
  if (paired && !here && !problem) {
    const other = paired;
    state.append(" ", button("Open that chat", () => { dialog.close(); host.show(other); }), " ", button("Use it here", () => {
      paired = host.current();
      kept.add(paired);
      drawPairing(paired);
      drawDialog();
    }));
  }
  $("pair-code").hidden = $("pair-ways").hidden = !paired || !here;
  $("pair-stop").hidden = !connected;
  $("pair-close").textContent = paired && !connected ? "Cancel" : "Close";
}

async function connect(network: Network) {
  connected = false;
  const { link, code } = await invoke<{ link: string; code: string }>("pair", { network });
  $("pair-code").innerHTML = code; // drawn by the Rust side
  $("pair-link").textContent = link;
  paired = host.current();
  kept.add(paired);
}

async function openDialog() {
  drawDialog();
  dialog.showModal();
  if (paired) return void invoke("seek_devices", { on: true });
  try {
    const all = await invoke<Network[]>("networks");
    if (!all.length) throw "This computer isn't on a private network. Connect it to the same Wi-Fi as the tablet, or to a hotspot. Public addresses aren't used, because others could reach them.";
    const choose = $<HTMLSelectElement>("pair-network");
    $("pair-network-line").hidden = all.length < 2;
    choose.replaceChildren(...all.map((n, i) => new Option(`${n.name} (${n.address})`, String(i))));
    const start = async () => {
      let problem = "";
      try {
        await connect(all[+choose.value]);
      } catch (e) {
        paired = null; // the old pairing has ended too
        problem = String(e);
      }
      // Closed before the code was ready.
      if (!dialog.open) return codeGone();
      drawDialog(problem);
      drawPairing(host.current());
    };
    choose.onchange = start;
    await start();
  } catch (e) {
    drawDialog(String(e));
  }
}

/** The code is gone: no new devices, and without any there is nothing to keep listening for. */
function codeGone() {
  if (!paired) return;
  if (connected) return void invoke("seek_devices", { on: false });
  invoke("unpair");
  end();
}

function end(reason = "") {
  paired = null;
  connected = false;
  drawPairing(host.current());
  if (dialog.open) drawDialog(reason);
}

export async function startHandwriting<C extends Desk>(window: Window<C>) {
  host = window as unknown as Window<Desk>;
  startReview();
  $("pair-open").onclick = openDialog;
  $("pair-close").onclick = () => dialog.close();
  $("pair-stop").onclick = async () => {
    await invoke("unpair");
    end();
    dialog.close();
  };
  dialog.addEventListener("close", () => {
    dialog.removeAttribute("data-joined");
    codeGone();
  });
  dialog.onclick = (event) => { if (event.target === dialog) dialog.close(); };
  await listen<News>("companion", ({ payload }) => {
    if (payload.kind === "page") return receive(payload.id, payload.pictures, payload.note);
    if (payload.kind === "ended") return end(payload.reason);
    if (!paired) return; // given up meanwhile
    connected = true;
    drawPairing(host.current());
    if (!dialog.open) return;
    // Shown for a moment, then out of the way.
    dialog.toggleAttribute("data-joined", true);
    drawDialog();
    setTimeout(() => {
      if (dialog.hasAttribute("data-joined")) dialog.close();
    }, 1600);
  });
}
