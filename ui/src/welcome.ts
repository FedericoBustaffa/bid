/** What an empty chat shows: which kind of session it is, and what can be done in it. */

type Session = "chat" | "lesson" | "exam" | "review";
interface Welcome { title: string; about: string; icon: string; points: [string, string][]; foot: string }

const welcomes: Record<Session, Welcome> = {
  chat: {
    title: "Chat",
    about: "Ask anything, with no plan to follow.",
    icon: '<path d="M4 5h16v11H10l-5 4v-4H4z" />',
    points: [
      ["Ask a question", "and get a direct answer."],
      ["Get a coding exercise", "with an editor and tests that run here."],
      ["Play with a visual", "such as a figure, an animation or a dashboard with controls."],
      ["Search your files", "in the folders chosen in Settings."],
    ],
    foot: "Nothing is recorded in Knowledge.",
  },
  lesson: {
    title: "Learn",
    about: "A lesson that builds up a topic step by step, until you can reason with it.",
    icon: '<path d="M12 7c-2-1.7-5-2-8-2v13c3 0 6 .3 8 2 2-1.7 5-2 8-2V5c-3 0-6 .3-8 2zM12 7v13" />',
    points: [
      ["Say what and why", "you want to learn, and if an overview is enough."],
      ["Link course files", "with the page icon, or let the tutor look for them."],
      ["Agree on a plan", "drawn as a graph. You can ask for changes."],
      ["Learn in small pieces", "with questions, exercises and visuals. Map shows where you are."],
    ],
    foot: "What you show you know is recorded in Knowledge, and you can undo it.",
  },
  exam: {
    title: "Practice",
    about: "An exam on what you have studied, without teaching.",
    icon: '<path d="M7 4h10v16H7zM10 9l1.2 1.2L14 7.5M10 15h4" />',
    points: [
      ["Say what to be examined on", "and link the course files if you want. It has 3 topics unless you ask otherwise."],
      ["Standard exam:", "hints when you are stuck, explanations only at the end."],
      ["Mock exam:", "no hints, as in a real one."],
      ["Coding exam:", "solved by writing code that has to pass tests."],
    ],
    foot: "Your answers are recorded in Knowledge.",
  },
  review: {
    title: "Review",
    about: "Remarks on a note of yours, to help you improve it yourself.",
    icon: '<path d="M4 20l1-4L16 5l3 3L8 19zM13.5 7.5l3 3" />',
    points: [
      ["Errors first,", "then gaps and unclear reasoning, then grammar."],
      ["Hints, not corrections,", "unless you ask for the answer."],
      ["Edit it as you go", "in Obsidian: the tutor reads it again at each message."],
      ["Ask to be tested", "on what the note says."],
    ],
    foot: "The note is only read, never changed.",
  },
};

/** `subject` is what the session is on, such as a note's name. */
export function welcome(kind: Session, subject = ""): HTMLElement {
  const { title, about, icon, points, foot } = welcomes[kind];
  const make = (tag: string, text = "", className = "") => Object.assign(document.createElement(tag), { textContent: text, className });
  const box = make("section", "", "welcome");
  box.dataset.kind = kind;
  const badge = make("span", "", "badge");
  badge.innerHTML = `<svg viewBox="0 0 24 24" aria-hidden="true">${icon}</svg>`;
  const words = make("div");
  words.append(make("h1", title));
  if (subject) words.append(make("strong", subject));
  words.append(make("p", about));
  const banner = make("header");
  banner.append(badge, words);
  const list = make("ul");
  list.append(...points.map(([what, how]) => {
    const item = make("li");
    item.append(make("strong", what), ` ${how}`);
    return item;
  }));
  box.append(banner, list, make("p", foot, "foot"));
  return box;
}
