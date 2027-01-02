/** Keeps long chats light: replies already drawn stay on the page, and those out of view cost nothing. */

let list: HTMLElement;
let scroller: HTMLElement;
let waiting = 0;
let again = false;

/** Puts nodes in an element in order, leaving alone those already in their place. */
export function arrange(box: HTMLElement, nodes: HTMLElement[]) {
  const wanted = new Set<Node>(nodes);
  for (const node of [...box.childNodes]) if (!wanted.has(node)) node.remove();
  nodes.forEach((node, i) => { if (box.childNodes[i] !== node) box.insertBefore(node, box.childNodes[i] ?? null); });
}

/**
 * Lets the browser skip the replies out of view, once each has been measured: with a guessed
 * height, the chat would jump while scrolling. `all` measures again those already skipped.
 */
export function settle(all = false) {
  again ||= all;
  clearTimeout(waiting);
  waiting = window.setTimeout(async () => {
    await document.fonts.ready; // formulas change size when their fonts arrive
    if (!list.clientWidth) return; // Knowledge covers the chat: `startSettling` hears when it is back
    const replies = [...list.querySelectorAll<HTMLElement>(":scope > article.assistant:not(#live)")];
    // What is at the top of the view stays there.
    const edge = scroller.getBoundingClientRect().top;
    const top = again ? [...list.children].find((n) => n.getBoundingClientRect().bottom > edge) : undefined;
    const was = top?.getBoundingClientRect().top;
    if (again) for (const reply of replies) reply.classList.remove("settled");
    again = false;
    const fresh = replies.filter((reply) => !reply.matches(".settled"));
    const heights = fresh.map((reply) => reply.getBoundingClientRect().height);
    fresh.forEach((reply, i) => {
      // `auto`: then the height it had when last seen, for example with its details open.
      reply.style.containIntrinsicBlockSize = `auto ${heights[i]}px`;
      reply.classList.add("settled");
    });
    if (top) scroller.scrollTop += top.getBoundingClientRect().top - was!;
  }, 150);
}

export function startSettling(messages: HTMLElement, around: HTMLElement) {
  [list, scroller] = [messages, around];
  let width = 0;
  new ResizeObserver(() => {
    if (!list.clientWidth || list.clientWidth === width) return;
    width = list.clientWidth;
    settle(true);
  }).observe(list);
}
