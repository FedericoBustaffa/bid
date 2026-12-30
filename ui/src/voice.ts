/** Dictation: the message box becomes a recording, and then the words that were said. */

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

interface Hearing { level: number; seconds: number; ended: string | null }
export interface VoiceKey { saved: boolean; variable: string | null; error: string | null }

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
/** Enough for the widest window. The oldest are cut off in a narrow one. */
const bars = 110;

let state: "off" | "opening" | "on" | "reading" | "failed" = "off";

function become(next: typeof state, words = "") {
  state = next;
  $("composer").toggleAttribute("data-voice", state !== "off");
  $("voice-bar").hidden = state === "off";
  $("voice-bar").dataset.state = state;
  $("voice-words").textContent = words;
  const done = $<HTMLButtonElement>("voice-done");
  done.disabled = state === "opening" || state === "reading";
  done.textContent = state === "failed" ? "Try again" : "Done";
}

/** What is said goes to `put`. Without a key, `ask` is where it can be given. */
export async function startVoice({ put, ask, fail }: { put: (text: string) => void; ask: () => void; fail: (e: unknown) => void }) {
  const wave = $("voice-wave");
  wave.append(...Array.from({ length: bars }, () => document.createElement("i")));
  const level = (bar: Element, value: number) => { (bar as HTMLElement).style.transform = `scaleY(${Math.max(0.06, value)})`; };

  async function record() {
    if (state !== "off") return;
    try {
      const key = await invoke<VoiceKey>("voice_key");
      if (!key.saved && !key.variable && !key.error) return ask();
      for (const bar of wave.children) level(bar, 0);
      $("voice-time").textContent = "0:00";
      become("opening");
      await invoke("start_recording");
      // Cancelled while the microphone was opening.
      if ((state as string) === "off") return void invoke("cancel_recording");
      become("on");
    } catch (e) {
      become("off");
      fail(e);
    }
  }
  async function finish() {
    if (state !== "on" && state !== "failed") return;
    become("reading", "Writing it down…");
    try {
      const text = await invoke<string>("finish_recording");
      if ((state as string) !== "reading") return; // cancelled meanwhile
      become("off");
      put(text);
    } catch (e) {
      if ((state as string) === "reading") become("failed", String(e));
    }
  }
  function cancel() {
    if (state === "off") return;
    invoke("cancel_recording").catch(fail);
    become("off");
    $("input").focus();
  }

  $("voice").onclick = record;
  $("voice-done").onclick = finish;
  $("voice-cancel").onclick = cancel;
  // Before the others hear them: the message box isn't there to type in.
  document.addEventListener("keydown", (event) => {
    if (state === "off" || document.querySelector("dialog[open]")) return;
    if (event.key !== "Enter" && event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    if (event.key === "Escape") cancel();
    else finish();
  }, true);

  await listen<Hearing>("voice", ({ payload }) => {
    if (state !== "on") return;
    const first = wave.firstElementChild!;
    level(first, payload.level);
    wave.append(first); // the oldest becomes the newest
    const seconds = Math.floor(payload.seconds);
    $("voice-time").textContent = `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
    if (payload.ended) {
      fail(payload.ended);
      finish(); // what was said until then
    }
  });
}
