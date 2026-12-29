/** Shortcuts use Ctrl, or Command on a Mac. */

const mac = navigator.platform.startsWith("Mac");

export const command = (event: KeyboardEvent | WheelEvent) => (mac ? event.metaKey && !event.ctrlKey : event.ctrlKey) && !event.altKey;

/** Names the keys as this computer does. Ctrl+M stays: on a Mac, ⌘M hides the window. */
export function nameKeys() {
  if (!mac) return;
  const named = (text: string) => text.replace(/Ctrl(\+(?!M\b)| (?=[+−0]))/g, "⌘");
  for (const node of document.querySelectorAll<HTMLElement>("[title*=Ctrl]")) node.title = named(node.title);
  for (const node of document.querySelectorAll(".hint")) if (!node.children.length) node.textContent = named(node.textContent!);
}

export const runKey = mac ? "⌘Enter" : "Ctrl+Enter";
