/** What moves: a reply's words fading in as they arrive, and a message on its way into the chat. */

const still = () => matchMedia("(prefers-reduced-motion: reduce)").matches;

/** How long a word takes to fade in, and the most that the last may wait for its turn. */
const FADE = 450;
const QUEUE = 500;

/**
 * Fades in the words of a reply that is still arriving, each in a span of its own, so that
 * `patch` can keep those already shown. `times` keeps when each word started.
 */
export function fadeWords(root: HTMLElement, times: number[]) {
  if (still()) return;
  const now = performance.now();
  // A formula fades as one; its insides can't be cut into words.
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT, (node) => {
    if (node instanceof Element) return node.matches(".math") ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_SKIP;
    return node.parentElement?.closest(".math") || !node.textContent?.trim() ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT;
  });
  const pieces: Node[] = [];
  while (walker.nextNode()) pieces.push(walker.currentNode);
  const words = pieces.map((piece) => (piece instanceof Element ? [piece] : piece.textContent!.match(/\s*\S+\s*/g)!));
  // What just arrived takes its turns, quicker when there is much of it.
  const total = words.reduce((sum, some) => sum + some.length, 0);
  // Less than before: the text was replaced, and what comes next is new.
  times.length = Math.min(times.length, total);
  const step = Math.min(35, QUEUE / Math.max(1, total - times.length));
  let index = 0;
  const start = () => {
    if (index >= times.length) times.push(Math.min(now + QUEUE, Math.max(now, (times.at(-1) ?? 0) + step)));
    return times[index++];
  };
  const fade = (node: HTMLElement, at: number) => {
    node.classList.add("arriving");
    node.style.animationDelay = `${at - now}ms`;
    node.onanimationend = () => {
      node.classList.remove("arriving");
      node.style.animationDelay = "";
    };
    return node;
  };
  pieces.forEach((piece, i) => {
    if (piece instanceof HTMLElement) {
      const at = start();
      if (now - at < FADE) fade(piece, at);
      return;
    }
    const parts = (words[i] as RegExpMatchArray).map((word) => {
      const at = start();
      const span = document.createElement("span");
      span.className = "word";
      span.textContent = word;
      return now - at < FADE ? fade(span, at) : span;
    });
    (piece as Text).replaceWith(...parts);
  });
}

/** The same element, whatever it contains. How a word fades doesn't count. */
function alike(a: Node, b: Node) {
  if (!(a instanceof HTMLElement && b instanceof HTMLElement)) return a.nodeName === b.nodeName && !(a instanceof Element);
  if (a.matches(".word")) return b.matches(".word");
  if (a.matches(".math")) return b.matches(".math") && a.dataset.tex === b.dataset.tex && a.dataset.display === b.dataset.display;
  return a.cloneNode(false).isEqualNode(b.cloneNode(false));
}

/**
 * Makes `shown` the same as `next`, touching only what differs. Drawing a whole reply anew
 * many times a second makes the text already there flicker.
 */
export function patch(shown: Node, next: Node) {
  const [old, all] = [[...shown.childNodes], [...next.childNodes]];
  all.forEach((node, i) => {
    const there = old[i];
    if (!there) shown.appendChild(node);
    else if (!alike(there, node)) shown.replaceChild(node, there);
    else if (there instanceof HTMLElement && there.matches(".math")) return;
    else if (there instanceof HTMLElement && !there.matches(".word")) patch(there, node);
    else if (there.textContent !== node.textContent) there.textContent = node.textContent;
  });
  for (const extra of old.slice(all.length)) shown.removeChild(extra);
}

/** Keeps the end in sight by gliding there. Scrolling by hand stops it. */
export function follower(scroller: HTMLElement) {
  let frame = 0;
  const stop = () => {
    cancelAnimationFrame(frame);
    frame = 0;
  };
  for (const event of ["wheel", "touchstart", "pointerdown"]) scroller.addEventListener(event, stop, { passive: true });
  const glide = () => {
    const left = scroller.scrollHeight - scroller.clientHeight - scroller.scrollTop;
    if (left < 1) return void (frame = 0);
    scroller.scrollTop += still() ? left : Math.max(1, left * 0.18);
    frame = requestAnimationFrame(glide);
  };
  return {
    /** Gliding already, so still following even while behind. */
    get on() {
      return frame !== 0;
    },
    go() {
      if (!frame) frame = requestAnimationFrame(glide);
    },
  };
}

/** Carries a message from where it was written to its place in the chat. */
export function fly(message: HTMLElement, from: DOMRect) {
  if (still()) return;
  const to = message.getBoundingClientRect();
  // A copy above everything: the message itself would be cut off outside the messages.
  const copy = message.cloneNode(true) as HTMLElement;
  copy.querySelector("footer")?.remove();
  Object.assign(copy.style, { position: "fixed", left: `${to.left}px`, top: `${to.top}px`, width: `${to.width}px`, maxWidth: "none", margin: "0", zIndex: "5", pointerEvents: "none", font: getComputedStyle(message).font });
  document.body.append(copy);
  message.style.visibility = "hidden";
  const done = () => {
    copy.remove();
    message.style.visibility = "";
  };
  copy
    .animate([{ transform: `translate(${from.left - to.left}px, ${from.top - to.top}px)`, opacity: 0.5 }, { transform: "none", opacity: 1 }], { duration: 480, easing: "cubic-bezier(.2, .8, .2, 1)" })
    .finished.then(done, done);
}

/** How long a dialog takes to leave, as in the style sheet, unless its `data-leaving` says otherwise. */
const LEAVING = 160;

/** The open dialogs, the last one on top. */
const opened: HTMLDialogElement[] = [];

/** Closes the dialog on top. False when there is none. */
export function closeTopDialog() {
  const open = opened.filter((d) => d.open);
  open.findLast((d) => d.dataset.closing === undefined)?.close();
  return open.length > 0;
}

/**
 * Lets every dialog be seen leaving: closing marks it, and it closes once it has faded.
 * Opening is animated by the style sheet alone.
 */
export function animateDialogs() {
  for (const dialog of document.querySelectorAll("dialog")) {
    const close = dialog.close.bind(dialog);
    const showModal = dialog.showModal.bind(dialog);
    let leaving = 0;
    const stay = () => {
      clearTimeout(leaving);
      leaving = 0;
      delete dialog.dataset.closing;
    };
    dialog.close = (value) => {
      if (still()) return close(value);
      if (!dialog.open || leaving) return;
      dialog.dataset.closing = "";
      leaving = window.setTimeout(() => {
        stay();
        close(value);
      }, Number(dialog.dataset.leaving ?? LEAVING));
    };
    // Opened again while leaving: it stays.
    dialog.showModal = () => {
      stay();
      showModal();
      if (opened.includes(dialog)) opened.splice(opened.indexOf(dialog), 1);
      opened.push(dialog);
    };
    // Escape closes without asking `close`.
    dialog.addEventListener("cancel", (event) => {
      event.preventDefault();
      dialog.close();
    });
  }
}
