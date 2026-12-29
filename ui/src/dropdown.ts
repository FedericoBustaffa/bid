/** Drop-down lists drawn by the app: the system's don't look like the rest of it. */

/**
 * Stands in for a `<select>`, which stays in the page, hidden, to hold the choices and the
 * chosen one. The code around it goes on reading and writing `value`, and hears `change`.
 */
function dropdown(select: HTMLSelectElement) {
  const button = document.createElement("button");
  const menu = document.createElement("div");
  button.type = "button";
  button.id = `${select.id}-button`;
  button.className = "dropdown";
  button.title = select.title;
  button.setAttribute("aria-haspopup", "menu");
  menu.id = `${select.id}-menu`;
  menu.className = "menu";
  menu.popover = "auto";
  menu.setAttribute("role", "menu");
  button.popoverTargetElement = menu;
  select.after(button, menu);
  select.style.display = "none";
  const label = select.labels?.[0];
  if (label) label.htmlFor = button.id;

  const name = () => select.getAttribute("aria-label") ?? label?.textContent ?? "";
  const show = () => {
    const text = select.selectedOptions[0]?.text ?? "";
    button.textContent = text;
    button.setAttribute("aria-label", `${name()}: ${text}`);
    button.hidden = select.hidden;
  };
  // Choices and visibility change the select, but setting its value says nothing.
  new MutationObserver(show).observe(select, { childList: true, attributes: true });
  const native = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value")!;
  Object.defineProperty(select, "value", {
    get: () => native.get!.call(select),
    set: (value) => {
      native.set!.call(select, value);
      show();
    },
  });
  show();

  const items = () => [...menu.querySelectorAll("button")];
  const open = () => {
    menu.replaceChildren(...[...select.options].map((option) => {
      const item = document.createElement("button");
      item.type = "button";
      item.textContent = option.dataset.short ?? option.text;
      item.setAttribute("role", "menuitemradio");
      item.setAttribute("aria-checked", String(option.selected));
      item.onclick = () => {
        menu.hidePopover();
        button.focus();
        if (option.selected) return;
        select.value = option.value;
        select.dispatchEvent(new Event("change"));
      };
      return item;
    }));
    // Below the button, or above it where there is more room.
    const { left, top, bottom, width } = button.getBoundingClientRect();
    const up = top > innerHeight - bottom;
    Object.assign(menu.style, {
      left: `${left}px`,
      minWidth: `${width}px`,
      top: up ? "auto" : `${bottom + 4}px`,
      bottom: up ? `${innerHeight - top + 4}px` : "auto",
      maxHeight: `${Math.min(360, (up ? top : innerHeight - bottom) - 12)}px`,
    });
  };
  menu.addEventListener("beforetoggle", (event) => {
    if ((event as ToggleEvent).newState === "open") open();
  });
  menu.addEventListener("toggle", (event) => {
    if ((event as ToggleEvent).newState !== "open") return;
    const chosen = menu.querySelector<HTMLElement>('[aria-checked="true"]') ?? items()[0];
    chosen?.focus();
    chosen?.scrollIntoView({ block: "nearest" });
  });

  button.addEventListener("keydown", (event) => {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    menu.showPopover();
  });
  menu.addEventListener("keydown", (event) => {
    const all = items();
    const at = all.indexOf(document.activeElement as HTMLButtonElement);
    let to: number | undefined = { ArrowDown: (at + 1) % all.length, ArrowUp: (at - 1 + all.length) % all.length, Home: 0, End: all.length - 1 }[event.key];
    // A letter goes to the next choice that starts with it, as in the system's lists.
    if (event.key.length === 1 && event.key !== " " && !event.ctrlKey && !event.metaKey) {
      const after = [...all.keys()].map((i) => (at + 1 + i) % all.length);
      to = after.find((i) => all[i].textContent!.toLowerCase().startsWith(event.key.toLowerCase()));
    }
    if (to === undefined) return;
    event.preventDefault();
    all[to].focus();
    all[to].scrollIntoView({ block: "nearest" });
  });
}

export function startDropdowns() {
  for (const select of document.querySelectorAll("select")) dropdown(select);
}
