/** The open chat, the models and what new chats start with, shared by the whole window. */

import type { Chat, Choice, Defaults, KeyState, Model, Provider, Roles, Shown } from "./types";

/** What new chats start with. */
export let preferred: Defaults = { provider: "openrouter", model: "" };
export const tutorOf = ({ provider, model, effort }: Defaults): Choice => ({ provider, model, effort });
export const rolesOf = ({ helper, vision }: Roles): Roles => ({ helper: helper ?? null, vision: vision ?? null });
export const blank = (lesson: string | null = null, note: string | null = null, exam = false): Chat => ({ id: null, messages: [], live: null, error: null, choice: tutorOf(preferred), roles: rolesOf(preferred), work: null, done: [], lesson, note, files: [], exam, papers: [], edit: null });
export let chat = blank();
/** Chats with a reply on its way, which go on while another one is open. */
export const busy = new Map<string, Chat>();
export const providerNames: Record<Provider, string> = { openrouter: "OpenRouter", google: "Google", openai: "OpenAI", anthropic: "Anthropic", chatgpt: "ChatGPT", antigravity: "Antigravity", claudecode: "Claude Code CLI" };
export const models = new Map<Provider, Model[]>();
/** To read course files, and in lessons to record what was learned. */
export const needsTools = (c: Chat) => c.lesson !== null || c.note !== null || c.exam;
export const noteName = (path: string) => path.split("/").at(-1)!.replace(/\.(md|pdf)$/i, "");
const modelOf = ({ choice }: Chat) => models.get(choice.provider)?.find((m) => m.id === choice.model);
export const currentModel = () => modelOf(chat);

/** A chat goes on with whatever wrote its last reply. */
export function lastUsed(messages: Shown[]): Choice | null {
  const last = messages.findLast((m) => m.provider && m.model);
  return last ? { provider: last.provider!, model: last.model!, effort: last.effort } : null;
}

/** And with the helpers it had then. */
export function lastRoles(messages: Shown[]): Roles | null {
  const last = messages.findLast((m) => m.roles)?.roles;
  return last ? rolesOf(last) : null;
}

/** A model's name, where its list has been loaded. */
export const nameOf = (model: string) => [...models.values()].flat().find((m) => m.id === model)?.name ?? model;

export const count = (n: number) => n.toLocaleString("en", { notation: n < 10_000 ? "standard" : "compact", maximumFractionDigits: 1 });

export const money = (cost: number) => `$${cost.toFixed(cost && cost < 0.01 ? 4 : 2)}`;

export const planName = (provider: Provider | null) =>
  provider === "chatgpt" ? "ChatGPT plan" : provider === "antigravity" ? "Antigravity plan" : provider === "claudecode" ? "billed through Claude Code" : "";

export const effortName = (effort: string) => ({ none: "off", xhigh: "very high" })[effort] ?? effort;

/** Providers that can be used now. */
export const connected = new Set<Provider>();
export const connect = (state: KeyState) => { if (state.saved || state.variable) connected.add(state.provider); else connected.delete(state.provider); };

export const setChat = (next: Chat) => { chat = next; };
export const setPreferred = (next: Defaults) => { preferred = next; };
