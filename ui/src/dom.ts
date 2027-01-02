/** The page's elements, and how new ones are made. */

import { drawMath } from "./math";

export const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
export const scroller = $("scroll");
export const list = $("messages");
export const input = $<HTMLTextAreaElement>("input");
export function element(tag: string, className: string, text = "") {
  const node = document.createElement(tag);
  node.className = className;
  node.textContent = text;
  return node;
}

export function body(html: string, math = true) {
  const node = element("div", "body");
  node.innerHTML = html; // rendered by the Rust side, which escapes any HTML in the text
  if (math) drawMath(node);
  return node;
}
