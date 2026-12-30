/** Key combinations. The main modifier, "Mod", is Ctrl, or Command on a Mac. */

export const mac = navigator.platform.startsWith("Mac");

export const command = (event: KeyboardEvent | WheelEvent) => (mac ? event.metaKey && !event.ctrlKey : event.ctrlKey) && !event.altKey;

export const runKey = mac ? "⌘Enter" : "Ctrl+Enter";

/** What was pressed, such as "Mod Shift r". Null for a modifier alone, or a key that can't be told. */
export function pressed(event: KeyboardEvent): string | null {
  // AltGr writes characters, though Windows reports it as Ctrl and Alt.
  if (event.getModifierState("AltGraph") || (!mac && event.metaKey)) return null;
  let key = event.key === " " ? "Space" : event.key;
  if (["Control", "Shift", "Alt", "Meta", "CapsLock", "Dead", "Process", "Unidentified"].includes(key)) return null;
  // Option on a Mac, and other alphabets, give another character than the one on the key.
  const letter = /^Key([A-Z])$/.exec(event.code)?.[1];
  if (letter && key.length === 1 && (event.altKey || key > "\u024f")) key = letter;
  const writes = key.length === 1;
  const cased = writes && key.toLowerCase() !== key.toUpperCase();
  if (cased) key = key.toLowerCase();
  return [
    (mac ? event.metaKey : event.ctrlKey) && "Mod",
    mac && event.ctrlKey && "Ctrl",
    event.altKey && "Alt",
    // Signs already say it: "+" needs Shift on some keyboards and not on others.
    event.shiftKey && (cased || !writes) && "Shift",
    key,
  ].filter(Boolean).join(" ");
}

const names: Record<string, string> = {
  ArrowUp: "↑", ArrowDown: "↓", ArrowLeft: "←", ArrowRight: "→", PageUp: "Page Up", PageDown: "Page Down", "-": "−",
  ...(mac ? { Mod: "⌘", Ctrl: "⌃", Alt: "⌥", Shift: "⇧" } : { Mod: "Ctrl" }),
};

/** As this computer writes it. */
export const written = (keys: string) => keys.split(" ").map((k) => names[k] ?? (k.length === 1 ? k.toUpperCase() : k)).join(mac ? "" : "+");

const editing = ["a", "c", "v", "x", "y", "z", "Shift v", "Shift z", "Enter", "Backspace", "Delete", "ArrowLeft", "ArrowRight", "Shift ArrowLeft", "Shift ArrowRight", "Home", "End"].map((k) => `Mod ${k}`);

/** Why these keys can't be a shortcut, if they can't. */
export function unusable(keys: string): string | null {
  if (editing.includes(keys)) return `${written(keys)} is needed to write.`;
  if (/(^| )(Tab|Escape)$/.test(keys)) return "Tab and Esc can't be changed.";
  if (!/^(Mod|Ctrl|Alt) /.test(keys) && !/^(Shift )?F\d+$/.test(keys)) return `Use ${written("Mod")} or ${written("Alt")} with another key, or a function key.`;
  return null;
}
