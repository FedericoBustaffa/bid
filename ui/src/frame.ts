/** The window's own title bar. */

import { getCurrentWindow } from "@tauri-apps/api/window";

/** The window has no frame of its own, so its buttons are drawn here. */
const frame = getCurrentWindow();
document.querySelector<HTMLElement>("#win-min")!.onclick = () => void frame.minimize();
document.querySelector<HTMLElement>("#win-max")!.onclick = () => void frame.toggleMaximize();
document.querySelector<HTMLElement>("#win-close")!.onclick = () => void frame.close();
const showMaximized = async () => document.body.classList.toggle("maximized", await frame.isMaximized());
void frame.onResized(showMaximized);
void showMaximized();
