/** The message box. */

import { invoke } from "@tauri-apps/api/core";
import { fail, send } from "./conversation";
import { $, input } from "./dom";
import { notReady } from "./handwriting";
import { chat } from "./state";

export const sendButton = $<HTMLButtonElement>("send");
export function setInput(text: string) {
  input.value = text;
  fitInput();
}
/** One line, as the style sheet says, until the text needs more. Empty, the hint would be measured instead. */
function fitInput() {
  measure.value = input.value;
  const more = input.value && measure.scrollHeight > measure.clientHeight + 1;
  const height = more ? `${measure.scrollHeight + measure.offsetHeight - measure.clientHeight}px` : ""; // with its border
  if (input.style.height !== height) input.style.height = height;
}
/** A hidden copy to measure: resizing the box itself at each key would lay out the whole chat again. */
const measure = document.createElement("textarea");
measure.id = "measure";
measure.rows = 1;
measure.tabIndex = -1;
measure.ariaHidden = "true";
document.body.append(measure);
// Another width breaks the lines elsewhere.
let inputWidth = 0;
new ResizeObserver(() => {
  if (input.clientWidth === inputWidth) return;
  inputWidth = input.clientWidth;
  measure.style.width = `${input.offsetWidth}px`;
  fitInput();
}).observe(input);

$("composer").onsubmit = (event) => {
  event.preventDefault();
  if (chat.live !== null) {
    if (chat.id) invoke("stop", { session: chat.id }).catch(fail);
  } else if (input.value.trim() || chat.papers.length) {
    const problem = notReady(chat);
    if (problem) return fail(problem);
    send(input.value.trim(), null, chat.papers);
  }
};
input.oninput = fitInput;
input.onkeydown = (event) => {
  if (event.key !== "Enter" || event.shiftKey || event.isComposing) return;
  event.preventDefault();
  if (chat.live === null) $<HTMLFormElement>("composer").requestSubmit();
};
