/** What the Rust side sends, and what the window keeps of a chat. */

import type { Exercise } from "./exercise";
import type { Paper, Usage } from "./handwriting";
import type { Start as ConceptStart, Topic } from "./map";
import type { Visual } from "./visual";

export interface Summary { id: string; title: string; updated: number; kind: "chat" | "lesson" | "review" | "exam" }
export type Place = "course" | "vault" | "other"
export interface PageRef { file: string; page: number }
export interface FolderState { folder: string; files: number; error: string | null }
interface Progress { reached: number; total: number; finished: boolean }
export interface Recorded { html: string; entries: string[]; undone: boolean }
export interface Plan { topic: Topic; current: string | null; proposed: boolean }
export interface Hit extends Summary { message: string | null; around: string }
export interface Shown { id: string; source: string; editable: boolean; role: "user" | "assistant"; html: string; provider: Provider | null; model: string | null; effort: string | null; usage: Usage | null; incomplete: string | null; lesson: string | null; note: string | null; files: string[]; exam: Progress | null; exercise: Exercise | null; visuals: Visual[]; records: Recorded[]; plan: Plan | null; pages: PageRef[]; roles: Roles | null; jobs: Job[] }
export type Provider = "openrouter" | "google" | "openai" | "anthropic" | "chatgpt" | "antigravity" | "claudecode";
export interface Choice { provider: Provider; model: string; effort?: string | null }
/** The models next to the tutor's. Without one, the tutor's does its work. */
export interface Roles { helper?: Choice | null; vision?: Choice | null }
export type Role = "tutor" | "helper" | "vision";
export type Defaults = Choice & Roles;
export type JobKind = "research" | "visual" | "exercise" | "look";
/** Something the helper did for a reply. */
export interface Job { kind: JobKind; title: string; html: string; failed: boolean; provider: Provider; model: string; usage: Usage | null; sight: Usage | null; seconds: number; pages: PageRef[]; files: string[] }
/** What the helper is doing now. */
interface Work { job: JobKind; title: string; model: string; step: string; since: number }
export interface Model { provider: Provider; id: string; name: string; price: [number, number] | null; efforts: string[]; default_effort: string | null; tools: boolean; vision: boolean; context: number | null }
export interface KeyState { provider: Provider; name: string; saved: boolean; variable: string | null; error: string | null; account: string | null }
export interface Start { sessions: Summary[]; choice: Defaults; keys: KeyState[]; repository: string | null }
export interface SyncState { running: boolean; error: string | null; received: boolean }
export type Update = { kind: "started"; session: string; messages: Shown[] } | { kind: "text"; html: string } | { kind: "try"; visual: Visual } | ({ kind: "working" } & Omit<Work, "since">) | { kind: "worked"; job: Job };
export interface Outcome { messages: Shown[]; error: string | null }

/** What a chat shows: its messages, the reply arriving now, and its last error. */
export interface Chat { id: string | null; messages: Shown[]; live: string | null; error: string | null; choice: Choice; roles: Roles; /** While the helper works for the arriving reply, and what it has done. */ work: Work | null; done: Job[]; /** In lessons, the topic's id or "". */ lesson: string | null; /** In reviews, the note's path. */ note: string | null; /** Course files linked to the session. */ files: string[]; exam: boolean; /** Handwritten pages not sent yet. */ papers: Paper[]; /** When each word of the arriving reply started to show. */ times?: number[]; /** The message being edited, and its new text. */ edit: { id: string; text: string } | null }

export interface LessonMap { topic: Topic; current: string | null; starts: Record<string, ConceptStart> }
