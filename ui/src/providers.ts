/** Keys and sign-ins, in Settings. */

import { invoke } from "@tauri-apps/api/core";
import { fail } from "./conversation";
import { $, element } from "./dom";
import { drawChoice, loadModels } from "./models";
import { connect, models } from "./state";
import type { KeyState } from "./types";
import type { VoiceKey } from "./voice";

export function drawKeys(keys: KeyState[]) {
  $("keys").replaceChildren(...keys.map(keyForm));
}

function keyForm(state: KeyState): HTMLElement {
  connect(state);
  if (state.provider === "chatgpt") return planForm(state);
  if (state.provider === "antigravity" || state.provider === "claudecode") return programForm(state, state.provider);
  return apiKeyForm(state, `key-${state.provider}`, async (key) => {
    const next = await invoke<KeyState>("set_key", { provider: state.provider, key });
    models.delete(state.provider); // the list depends on the key
    return keyForm(next);
  });
}
export function voiceForm(state: VoiceKey): HTMLElement {
  return apiKeyForm({ name: "Deepgram", ...state }, "key-deepgram", async (key) => voiceForm(await invoke<VoiceKey>("set_voice_key", { key })));
}
/** `replace` saves a key, or forgets it if empty, and gives the form that replaces this one. */
function apiKeyForm(state: Pick<KeyState, "name" | "saved" | "variable" | "error">, id: string, replace: (key: string) => Promise<HTMLElement>): HTMLElement {
  const form = element("form", "key") as HTMLFormElement;
  const label = element("label", "", `${state.name} API key`) as HTMLLabelElement;
  const field = document.createElement("input");
  field.type = state.saved ? "text" : "password";
  field.value = state.saved ? "*".repeat(32) : "";
  field.readOnly = state.saved;
  field.autocomplete = "off";
  field.id = label.htmlFor = id;
  const save = element("button", "primary", "Save") as HTMLButtonElement;
  const remove = element("button", "", "Remove") as HTMLButtonElement;
  remove.type = "button";
  remove.hidden = !state.saved;
  save.hidden = state.saved;
  const row = element("div", "field");
  row.append(field, remove, save);
  const note = element("p", "hint", state.error ?? (
    state.saved ? "A key is saved. To change it, remove it first."
    : state.variable ? `Using ${state.variable} from your environment.`
    : "No key yet."));
  const store = async (key: string) => {
    try {
      form.replaceWith(await replace(key));
    } catch (e) {
      note.textContent = String(e);
    }
  };
  remove.onclick = () => store("");
  form.onsubmit = (event) => {
    event.preventDefault();
    if (!state.saved && field.value.trim()) store(field.value.trim());
  };
  form.append(label, row, note);
  return form;
}

/** Signing in with a ChatGPT plan, in the place where the others take a key. */
function planForm(state: KeyState, problem = ""): HTMLElement {
  connect(state);
  const box = element("div", "key signing");
  const row = element("div", "field");
  const note = element("p", "hint", problem || state.error || (
    state.saved ? `Signed in${state.account ? ` as ${state.account}` : ""}.`
    : "Use your ChatGPT plan instead of an API key."));
  const redraw = (next: KeyState, problem = "") => {
    models.delete("chatgpt"); // each account has its own
    box.replaceWith(planForm(next, problem));
    drawChoice();
  };
  const signIn = async (other: boolean) => {
    const cancel = element("button", "", "Cancel") as HTMLButtonElement;
    cancel.onclick = () => invoke("cancel_sign_in").catch(fail);
    row.replaceChildren(cancel);
    note.textContent = "Finish signing in in your browser…";
    try {
      const next = await invoke<KeyState>("sign_in", { other });
      redraw(next);
      loadModels("chatgpt").catch(fail);
      if (!localStorage.getItem("welcomed")) $<HTMLDialogElement>("welcome").showModal();
    } catch (e) {
      redraw(state, String(e));
    }
  };
  const button = (label: string, action: () => void, className = "") => {
    const node = element("button", className, label) as HTMLButtonElement;
    node.onclick = action;
    row.append(node);
  };
  if (state.saved) {
    button("Sign out", async () => {
      try {
        redraw(await invoke<KeyState>("sign_out"));
      } catch (e) {
        redraw({ ...state, saved: false }, String(e));
      }
    });
  } else {
    button("Continue with ChatGPT", () => signIn(false), "primary");
    if (state.account !== null) button("Use another account", () => signIn(true));
  }
  box.append(element("strong", "", "ChatGPT plan"), row, note);
  return box;
}

const programs = {
  antigravity: { command: "set_antigravity", program: "agy", label: "Antigravity (your Google AI plan)", about: "Uses the agy program on this computer." },
  claudecode: { command: "set_claude_code", program: "claude", label: "Use Claude Code CLI", about: "Runs Claude Code: the claude program on this computer." },
};

/** A switch and the program's path, each saved as it is changed: the sign-in is the program's own business. */
function programForm(state: KeyState, provider: keyof typeof programs): HTMLElement {
  const { command, program, label: title, about } = programs[provider];
  const form = element("form", "key") as HTMLFormElement;
  const toggle = document.createElement("input");
  toggle.type = "checkbox";
  toggle.setAttribute("role", "switch");
  const label = element("label", "switch") as HTMLLabelElement;
  label.append(title, toggle);
  const path = document.createElement("input");
  path.placeholder = `Path of the ${program} program`;
  path.spellcheck = false;
  path.setAttribute("aria-label", `Path of the ${program} program`);
  const row = element("div", "field");
  row.append(path);
  const note = element("p", "hint");
  // In place, since a new switch would jump to its position instead of sliding there.
  const draw = (state: KeyState) => {
    connect(state);
    toggle.checked = state.saved;
    path.value = state.account ?? "";
    note.textContent = state.error
      ?? (state.saved ? `On. It uses the sign-in of the ${program} program.` : `${about} Run it once in a terminal to sign in.`);
  };
  // One at a time: clicking the switch right after typing a path saves twice.
  let saving = Promise.resolve();
  let asked = 0;
  const store = () => {
    const turn = ++asked;
    const wanted = { enabled: toggle.checked, path: path.value };
    saving = saving.then(async () => {
      try {
        const next = await invoke<KeyState>(command, wanted);
        models.delete(provider);
        if (turn !== asked) return; // a later change is about to be saved
        if (path.value !== wanted.path) next.account = path.value; // being typed again
        draw(next);
        if (next.saved && !next.error) loadModels(provider).catch(fail);
        else drawChoice();
      } catch (e) {
        note.textContent = String(e);
      }
    });
  };
  toggle.onchange = store;
  path.onchange = store; // on Enter, or on leaving the field
  form.onsubmit = (event) => event.preventDefault();
  draw(state);
  form.append(label, row, note);
  return form;
}
