/** What the keys do, and the page of the settings where they are changed. Kept on this device. */

import { mac, pressed, unusable, written } from "./keys";

interface Action { name: string; keys: string; /** Goes on while the keys are held. */ repeats?: boolean; /** Works with a dialog open too. */ always?: boolean }

const groups = {
  Start: {
    "new-lesson": { name: "Learn", keys: "Mod l" },
    "new-exam": { name: "Practice", keys: "Mod e" },
    "new-review": { name: "Review a note", keys: "Mod r" },
    "new-chat": { name: "New chat", keys: "Mod n" },
  },
  "Move around": {
    knowledge: { name: "Knowledge, or back to the chat", keys: "Mod k" },
    search: { name: "Search every chat", keys: "Mod f" },
    previous: { name: "Previous chat in the sidebar", keys: "Mod PageUp", repeats: true },
    next: { name: "Next chat in the sidebar", keys: "Mod PageDown", repeats: true },
    sidebar: { name: "Show or hide the sidebar", keys: "Mod b" },
    settings: { name: "Settings", keys: "Mod ,", always: true },
  },
  "In a chat": {
    write: { name: "Go to the message box", keys: "Mod i" },
    stop: { name: "Stop the reply", keys: "Mod ." },
    files: { name: "Link course files", keys: "Mod p" },
    map: { name: "Map of the lesson", keys: mac ? "Ctrl m" : "Mod m" }, // on a Mac, ⌘M hides the window
    handwriting: { name: "Handwriting", keys: "Mod Shift h" },
    dictate: { name: "Dictate, or finish dictating", keys: "Mod d" },
    manage: { name: "Rename, export or delete the chat", keys: "Mod Shift r" },
    tutor: { name: "Choose the tutor's model", keys: "Mod t" },
    helper: { name: "Choose the helper's model", keys: "" },
    vision: { name: "Choose the vision model", keys: "" },
  },
  Other: {
    larger: { name: "Larger chat text", keys: "Mod +", repeats: true, always: true },
    smaller: { name: "Smaller chat text", keys: "Mod -", repeats: true, always: true },
    standard: { name: "Standard chat text", keys: "Mod 0", always: true },
    sync: { name: "Sync now", keys: "Mod s" },
  },
} satisfies Record<string, Record<string, Action>>;

type Groups = typeof groups;
export type ActionId = { [G in keyof Groups]: keyof Groups[G] }[keyof Groups];

const actions = Object.assign({}, ...Object.values(groups)) as Record<ActionId, Action>;
const ids = Object.keys(actions) as ActionId[];
const KEY = "shortcuts";
const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

/** Only what was changed. Empty means no keys. */
let changed: Partial<Record<ActionId, string>> = {};
try {
  const saved = JSON.parse(localStorage.getItem(KEY) ?? "{}") ?? {};
  for (const id of ids) if (typeof saved[id] === "string") changed[id] = saved[id];
} catch { /* the standard ones */ }

const keysOf = (id: ActionId) => changed[id] ?? actions[id].keys;

/** The ones worth telling the student about, for the tutor. */
export const shortcutsToTell = () => (["new-lesson", "new-exam", "new-review", "knowledge", "settings", "files", "map", "handwriting", "dictate"] as const)
  .filter((id) => keysOf(id))
  .map((id): [string, string] => [actions[id].name, written(keysOf(id))]);

function find(keys: string) {
  const found = ids.find((id) => keysOf(id) === keys);
  // "+" shares its key with "=" on many keyboards, where it would also need Shift.
  return found ?? (keys === "Mod =" && keysOf("larger") === "Mod +" ? "larger" : undefined);
}

function set(id: ActionId, keys: string) {
  if (keys === actions[id].keys) delete changed[id];
  else changed[id] = keys;
}

function save() {
  localStorage.setItem(KEY, JSON.stringify(changed));
  name();
  draw();
}

/** Tells the keys where the pointer rests on what they do. */
function name() {
  for (const node of document.querySelectorAll<HTMLElement>("[data-keys]")) {
    node.dataset.title ??= node.title || node.textContent!;
    const keys = keysOf(node.dataset.keys as ActionId);
    node.title = node.dataset.title + (keys ? ` (${written(keys)})` : "");
  }
}

/** Changes what a button says it does when the pointer rests on it. */
export function describe(node: HTMLElement, title: string) {
  if (node.dataset.title === title) return;
  node.dataset.title = title;
  name();
}

let waiting: ActionId | null = null;
let said = "";

function wait(id: ActionId | null, note = "") {
  waiting = id;
  said = note;
  draw();
}

/** Gives the keys to an action, taking them from the one that had them. */
function give(id: ActionId, keys: string) {
  const other = keys ? ids.find((o) => o !== id && keysOf(o) === keys) : undefined;
  set(id, keys);
  if (other) {
    set(other, "");
    said = `${written(keys)} was for “${actions[other].name}”, which has no keys now.`;
  } else said = "";
  waiting = null;
  save();
}

function button(text: string, label: string, click: () => void, kind = "") {
  const node = document.createElement("button");
  node.type = "button";
  node.className = kind;
  node.textContent = text;
  node.setAttribute("aria-label", label);
  node.onclick = click;
  return node;
}

function draw() {
  const out: HTMLElement[] = [];
  for (const [title, some] of Object.entries(groups)) {
    const heading = document.createElement("h3");
    heading.textContent = title;
    const list = document.createElement("ul");
    for (const id of Object.keys(some) as ActionId[]) {
      const { name, keys } = actions[id];
      const now = keysOf(id);
      const item = document.createElement("li");
      const what = document.createElement("span");
      what.textContent = name;
      item.append(what);
      if (now !== keys) item.append(button("Reset", `Reset the keys of: ${name}`, () => give(id, keys), "quiet"));
      const shown = waiting === id ? "Press the keys…" : now ? written(now) : "None";
      const change = button(shown, `${name}: ${shown}`, () => wait(waiting === id ? null : id), "keys");
      change.toggleAttribute("data-waiting", waiting === id);
      change.toggleAttribute("data-none", !now);
      item.append(change);
      list.append(item);
    }
    out.push(heading, list);
  }
  $("shortcut-list").replaceChildren(...out);
  $("shortcut-note").textContent = said;
  $<HTMLButtonElement>("shortcut-reset").disabled = !Object.keys(changed).length;
}

/** `run` has what each action does, and `escape` closes what is on top. */
export function startShortcuts(run: Record<ActionId, () => void>, escape: () => boolean) {
  name();
  draw();
  $("shortcut-reset").onclick = () => {
    changed = {};
    waiting = null;
    said = "";
    save();
  };
  $("settings").addEventListener("close", () => wait(null));
  // Anywhere else gives up, and what was clicked still works.
  document.addEventListener("click", (event) => {
    if (waiting && !(event.target as Element).closest("#shortcut-list")) wait(null);
  }, true);
  // Before anything else hears them: the keys are being chosen.
  addEventListener("keydown", (event) => {
    if (!waiting) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    if (event.repeat) return;
    if (event.key === "Escape") return wait(null);
    const keys = pressed(event);
    if (!keys) return;
    if (keys === "Backspace" || keys === "Delete") {
      set(waiting, "");
      waiting = null;
      said = "";
      return save();
    }
    const problem = unusable(keys);
    if (problem) wait(waiting, problem);
    else give(waiting, keys);
  }, true);
  document.addEventListener("keydown", (event) => {
    // The code editor and the search boxes come first.
    if (event.defaultPrevented || event.isComposing) return;
    const keys = pressed(event);
    if (!keys) return;
    if (keys === "Escape") {
      if (!event.repeat && escape()) event.preventDefault();
      return;
    }
    const id = find(keys);
    if (!id) return;
    event.preventDefault(); // even if it does nothing now: the system may have its own use for it
    if (event.repeat && !actions[id].repeats) return;
    if (actions[id].always || !document.querySelector("dialog[open]")) run[id]();
  });
}
