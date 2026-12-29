import { indentWithTab } from "@codemirror/commands";
import { python } from "@codemirror/lang-python";
import { HighlightStyle, indentUnit, syntaxHighlighting } from "@codemirror/language";
import { EditorState } from "@codemirror/state";
import { keymap } from "@codemirror/view";
import { tags } from "@lezer/highlight";
import { invoke } from "@tauri-apps/api/core";
import { basicSetup, EditorView } from "codemirror";
import { runKey } from "./keys";

export interface Exercise { id: string; title: string; starter: string; examples: { call: string; expected: string }[]; hidden: number }
interface Checked { call: string; expected: string; got: string; printed: string; passed: boolean }
interface Report { error: string | null; printed: string; results: Checked[] }

const colors = HighlightStyle.define([
  { tag: [tags.keyword, tags.operatorKeyword, tags.modifier], color: "var(--overview)" },
  { tag: [tags.string, tags.special(tags.string)], color: "var(--solid)" },
  { tag: [tags.number, tags.bool, tags.null], color: "var(--shaky)" },
  { tag: [tags.function(tags.variableName), tags.definition(tags.variableName)], color: "var(--learning)" },
  { tag: tags.comment, color: "var(--muted)" },
]);
const look = EditorView.theme({
  "&.cm-focused": { outline: "2px solid var(--accent)" },
  ".cm-content": { caretColor: "var(--text)" },
  ".cm-cursor": { borderLeftColor: "var(--text)" },
  ".cm-gutters": { background: "var(--side)", color: "var(--muted)", border: "0" },
  ".cm-activeLine, .cm-activeLineGutter": { background: "color-mix(in srgb, var(--hover) 50%, transparent)" },
  "&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground": { background: "color-mix(in srgb, var(--accent) 30%, transparent)" },
  ".cm-tooltip": { background: "var(--bg)", border: "1px solid var(--line)" },
  ".cm-tooltip-autocomplete ul li[aria-selected]": { background: "var(--accent)", color: "var(--on-accent)" },
});

/** What was typed stays on this device until it is sent, even if the app closes. */
const draftKey = (id: string) => `draft-${id}`;

/** The panel of the last exercise. The messages are redrawn often, the editor must not be. */
let open: { id: string; node: HTMLElement; submit: HTMLButtonElement; send: (code: string) => void } | null = null;

function element(tag: string, className: string, text = "") {
  const node = document.createElement(tag);
  node.className = className;
  node.textContent = text;
  return node;
}

export function exercisePanel(exercise: Exercise, session: string, busy: boolean, send: (code: string) => void) {
  if (open?.id !== exercise.id) open = build(exercise, session);
  open.send = send;
  open.submit.disabled = busy;
  return open.node;
}

function build(exercise: Exercise, session: string) {
  const node = element("section", "exercise");
  node.append(element("h3", "", exercise.title));
  const examples = element("ul", "examples");
  for (const { call, expected } of exercise.examples) {
    const item = element("li", "");
    item.append(element("code", "", `${call} → ${expected}`));
    examples.append(item);
  }
  node.append(examples);

  const run = element("button", "", "Run") as HTMLButtonElement;
  run.title = `Try the examples (${runKey})`;
  const submit = element("button", "primary", "Submit") as HTMLButtonElement;
  submit.title = `Run all the tests, ${exercise.hidden} of them hidden, and send the code to the tutor`;
  const results = element("div", "results");
  results.setAttribute("aria-live", "polite");

  const tryIt = async () => {
    if (run.disabled) return;
    run.disabled = true;
    results.replaceChildren(element("p", "waiting", "Running…"));
    try {
      results.replaceChildren(...report(await invoke<Report>("run_code", { session, code: view.state.doc.toString() })));
    } catch (e) {
      results.replaceChildren(element("p", "", String(e)));
    }
    run.disabled = false;
  };
  const view = new EditorView({
    parent: node,
    state: EditorState.create({
      doc: localStorage.getItem(draftKey(exercise.id)) ?? exercise.starter,
      extensions: [
        keymap.of([{ key: "Mod-Enter", run: () => { tryIt(); return true; } }, indentWithTab]),
        basicSetup,
        python(),
        indentUnit.of("    "),
        syntaxHighlighting(colors),
        look,
        EditorView.contentAttributes.of({ "aria-label": "Your code" }),
        EditorView.updateListener.of((u) => { if (u.docChanged) localStorage.setItem(draftKey(exercise.id), u.state.doc.toString()); }),
      ],
    }),
  });
  const made = { id: exercise.id, node, submit, send: (_: string) => {} };
  run.onclick = tryIt;
  submit.onclick = () => {
    results.replaceChildren();
    made.send(view.state.doc.toString());
  };
  const row = element("div", "row");
  row.append(element("span", "hint remove", `${exercise.hidden} hidden tests`), run, submit);
  node.append(row, results);
  return made;
}

function report({ error, printed, results }: Report) {
  const print = (text: string) => (text ? [element("pre", "hint", text)] : []);
  if (error) return [...print(printed), element("pre", "", error)];
  const all = element("ul", "");
  for (const r of results) {
    const item = element("li", "");
    item.dataset.passed = String(r.passed);
    item.append(element("strong", "", r.passed ? "Passed " : "Failed "), element("code", "", r.call));
    if (!r.passed) item.append(element("pre", "", `expected ${r.expected}\ngot ${r.got}`));
    item.append(...print(r.printed));
    all.append(item);
  }
  return [...print(printed), all];
}
