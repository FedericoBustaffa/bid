/** Which models a chat uses, and the window to choose them. */

import { invoke } from "@tauri-apps/api/core";
import { $, element } from "./dom";
import { drawState } from "./messages";
import { chat, connected, currentModel, effortName, models, nameOf, needsTools, preferred, providerNames, setPreferred, tutorOf } from "./state";
import type { Choice, Defaults, Model, Provider, Role } from "./types";
import { drawUsage } from "./usage";

export const modelsDialog = $<HTMLDialogElement>("models");
/** The list open in the picker. */
export let tab: Provider = "openrouter";

export function drawChoice() {
  const { provider, model } = chat.choice;
  for (const role of ["helper", "vision"] as const) {
    const own = chat.roles[role];
    $(`${role}-model`).textContent = `${role === "helper" ? "Helper" : "Vision"}: ${own ? nameOf(own.model) : "same model"}`;
  }
  const known = currentModel();
  const name = known?.name ?? model;
  $("model").textContent = `${providerNames[provider]} · ${name}`;
  $("plan").hidden = provider !== "chatgpt";
  drawUsage();

  const select = $<HTMLSelectElement>("effort");
  select.hidden = !known?.efforts.length;
  if (!known) return;
  // Another model may not have the level picked before.
  if (chat.choice.effort && !known.efforts.includes(chat.choice.effort)) chat.choice = { ...chat.choice, effort: null };
  drawEfforts(select, known, chat.choice.effort);
}

function drawEfforts(select: HTMLSelectElement, known: Model, effort?: string | null) {
  const standard = known.default_effort ? `default (${effortName(known.default_effort)})` : "default";
  // The closed list says what the levels are for; the open one needs only their names.
  const level = (name: string, value: string) => {
    const option = new Option(`Thinking: ${name}`, value);
    option.dataset.short = name;
    return option;
  };
  select.replaceChildren(level(standard, ""), ...known.efforts.map((e) => level(effortName(e), e)));
  select.value = effort && known.efforts.includes(effort) ? effort : "";
}

/** The model being picked, and whether for new chats rather than for this one. */
let picking: { role: Role; standard: boolean } = { role: "tutor", standard: false };
const pickedNow = (): Choice | null => {
  const { role, standard } = picking;
  if (role === "tutor") return standard ? tutorOf(preferred) : chat.choice;
  return (standard ? preferred : chat.roles)[role] ?? null;
};

/** Applies to this chat only. */
export async function choose(role: Role, choice: Choice | null) {
  if (role !== "tutor") chat.roles = { ...chat.roles, [role]: choice };
  else if (choice) chat.choice = choice;
  chat.error = null;
  drawChoice();
  drawState();
  // The first model picked is also the standard one, until then set to something that can't be used.
  if (role === "tutor" && choice && !connected.has(preferred.provider)) await setStandard(role, choice);
}

/** What new chats start with, and this one if it is new. */
async function setStandard(role: Role, choice: Choice | null) {
  const next: Defaults = role === "tutor" ? { ...preferred, effort: null, ...choice! } : { ...preferred, [role]: choice };
  try {
    await invoke("set_choice", { choice: next });
    setPreferred(next);
    $("models-state").textContent = "Saved. New chats start with this.";
  } catch (e) {
    $("models-state").textContent = String(e);
  }
  if (!chat.id && chat.live === null) {
    if (role === "tutor") chat.choice = tutorOf(preferred);
    else chat.roles = { ...chat.roles, [role]: choice };
  }
  drawStandard();
  drawChoice();
}

export function drawStandard() {
  for (const role of ["tutor", "helper", "vision"] as const) {
    const own = role === "tutor" ? tutorOf(preferred) : preferred[role];
    $(`default-${role}`).textContent = own ? `${providerNames[own.provider]} · ${nameOf(own.model)}` : "Same as the tutor's";
    const known = own && models.get(own.provider)?.find((m) => m.id === own.model);
    const select = $<HTMLSelectElement>(`default-${role}-effort`);
    select.hidden = !known?.efforts.length;
    if (known) drawEfforts(select, known, own.effort);
  }
}

export async function pick(role: Role, standard: boolean) {
  picking = { role, standard };
  const name = { tutor: "Tutor's model", helper: "Helper's model", vision: "Vision model" }[role];
  $("models-title").textContent = `${name} ${standard ? "for new chats" : "in this chat"}`;
  $<HTMLInputElement>("model-search").value = "";
  modelsDialog.showModal();
  await showTab((pickedNow() ?? chat.choice).provider);
}

function drawModels() {
  const words = $<HTMLInputElement>("model-search").value.toLowerCase().split(/\s+/);
  const list = (models.get(tab) ?? []).filter((m) => picking.role === "vision" ? m.vision : m.tools || (picking.role === "tutor" && !picking.standard && !needsTools(chat)));
  const now = pickedNow();
  const use = (choice: Choice | null) => {
    modelsDialog.close();
    if (picking.standard) setStandard(picking.role, choice);
    else choose(picking.role, choice);
  };
  const found = list.filter((m) => words.every((w) => `${m.name} ${m.id}`.toLowerCase().includes(w)));
  const items = found.map((m) => {
    const item = document.createElement("li");
    const button = element("button", "", m.name);
    button.append(element("small", "", m.price ? m.price.map((p) => +p.toFixed(3)).join(" / ") : ""));
    button.toggleAttribute("data-open", m.id === now?.model && m.provider === now.provider);
    button.onclick = () => {
      // The thinking level stays where the model has it.
      const known = [now, preferred[picking.role as "helper"]].find((c) => c?.effort && (picking.role === "tutor" || (c.model === m.id && c.provider === m.provider)));
      use({ provider: m.provider, model: m.id, effort: known?.effort && m.efforts.includes(known.effort) ? known.effort : null });
    };
    item.append(button);
    return item;
  });
  if (picking.role !== "tutor" && !words.some(Boolean)) {
    const item = document.createElement("li");
    const button = element("button", "", "Same as the tutor's");
    button.toggleAttribute("data-open", !now);
    button.onclick = () => use(null);
    item.append(button);
    items.unshift(item);
  }
  $("model-list").replaceChildren(...(items.length ? items : [element("li", "hint", "No model found")]));
}

export async function loadModels(provider: Provider) {
  if (!models.has(provider)) models.set(provider, await invoke<Model[]>("models", { provider }));
  drawChoice();
  drawStandard();
}

async function showTab(provider: Provider) {
  tab = provider;
  $("providers").replaceChildren(...(Object.keys(providerNames) as Provider[]).map((p) => {
    const button = element("button", "", providerNames[p]);
    button.setAttribute("role", "tab");
    button.setAttribute("aria-selected", String(p === tab));
    button.onclick = () => showTab(p);
    return button;
  }));
  $("model-note").textContent = provider === "antigravity"
    ? "These count against your Antigravity quota. Google may use these chats to improve its products: see Antigravity's terms."
    : provider === "claudecode"
    ? "These run Claude Code, and are billed to whatever it is signed in with: a plan's limits, or an API key."
    : provider === "chatgpt"
    ? "These count against your ChatGPT plan's usage limits."
    : provider === "google"
    ? "Google does not report prices."
    : "Prices are dollars per million tokens, input / output."
      + (provider === "openrouter" ? "" : ` ${providerNames[provider]} does not report them: these, and the cost of a chat, use its list of December 2026.`);
  $("model-list").replaceChildren(element("li", "hint", "Loading…"));
  $("model-search").focus();
  try {
    await loadModels(provider);
    if (tab === provider) drawModels();
  } catch (e) {
    if (tab === provider) $("model-list").replaceChildren(element("li", "hint", String(e)));
  }
}

$("effort").onchange = () => choose("tutor", { ...chat.choice, effort: $<HTMLSelectElement>("effort").value || null });
$("model").onclick = () => pick("tutor", false);
$("helper-model").onclick = () => pick("helper", false);
$("vision-model").onclick = () => pick("vision", false);
for (const role of ["tutor", "helper", "vision"] as const) {
  $(`default-${role}`).onclick = () => pick(role, true);
  $(`default-${role}-effort`).onchange = () => {
    const own = role === "tutor" ? tutorOf(preferred) : preferred[role];
    if (own) setStandard(role, { ...own, effort: $<HTMLSelectElement>(`default-${role}-effort`).value || null });
  };
}
$("model-search").oninput = drawModels;
