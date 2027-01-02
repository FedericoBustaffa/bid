# Break It Down: design

Written 2026-12-29. **Agreed** means we
settled it in discussion. **Proposed** means it was suggested and not yet
confirmed.

## 1. Goal (agreed)

A minimal, study-oriented AI tutor: not a general or coding agent. It teaches,
reviews notes, examines, and remembers what you know.

## 2. Principles

- **The vault holds notes only** (agreed). Everything the app learns about you
  lives in the app's own data.
- **Every claim about you points to evidence** (proposed), and you can correct
  it.
- **Guarantees live in code, not in prompts** (proposed). For example, notes are
  read-only unless you ask for a change.

## 3. Modes

| Mode        | What it does                                                        |
| ----------- | ------------------------------------------------------------------- |
| Chat        | Free questions, visuals and coding exercises, recording nothing     |
| Teach       | Probe, plan, teach in small pieces, check before going on           |
| Practice    | Oral, written and coding exams, no explanations until the debrief   |
| Note review | Conceptual errors, then gaps, then grammar; images only when asked  |

Each concept is taught in three stages (agreed): a question or two towards the rough idea, if it
can be discovered, then a precise explanation, then a wrap-up question that probes it. A student
who struggles gets more explanation and the missing tools, not more questions, and a wrap-up that
shows a gap keeps the lesson on that concept.

Teaching and practice sessions are listed apart from ordinary chats.

The behaviour rules start from the existing `AGENTS.md`, `teach` and `practice`
files in the wiki (proposed), including one question per message.

In a lesson the tutor writes to the learner memory through tools (built): open a
topic, save a plan, record an answer, set a level, record a misconception, save a
theory sheet. The app checks each one: a concept is known only after a correct
wrap-up, which puts the pieces together, a topic's goal only after a closing review
and once every concept holds, and a plan can't have unknown or circular dependencies.
Each reply shows what it recorded, with an undo. Models without tool support can't be
used in lessons.

## 4. Learner memory

### 4.1 What it holds (agreed)

- **Knowledge map:** one graph of concepts and their dependencies across all
  topics, with a view of how a topic evolves over time.
- **Profile:** topics tackled, current level, goals, recurring mistakes and the
  explanations that work for you.

### 4.2 Aging (agreed)

Covering a concept once does not mean you still have it.

- Each concept has a strength that decays with time.
- Recalls raise it, depending on success, spacing and hints needed.
- Before a new topic, the app walks its prerequisites and asks about the faded
  ones.
- Using a concept correctly inside a new exercise counts as a recall.

Built with the FSRS-5 formula and its default weights. They were fitted on
flashcards, so for whole concepts they are starting values to tune with real use.

### 4.3 Storage (built)

The history files in `events/` are replayed in memory when needed, with no database
for now: 20,000 answers replay in about 25 ms in a debug build. The files stay the source
of truth, so SQLite can be added later, for example to search notes and PDFs.

The tutor gets a summary in its instructions: concepts by status, and open
misconceptions. It goes to whichever provider the chat uses.

A concept can require one from another topic, so new topics build on old ones.
Imported concepts that appear in several topics are still separate, and the map
shows one topic at a time.

## 5. Synchronization

### 5.1 What is shared (agreed)

Full sync, so that a session can be resumed on another device.

| Data                         | Synced | Where it lives               |
| ---------------------------- | ------ | ---------------------------- |
| Shared configuration         | yes    | private GitHub repo          |
| Learning state               | yes    | private GitHub repo          |
| Chats and sessions           | yes    | private GitHub repo          |
| API keys and login tokens    | no     | each device's system keyring |
| Device settings (e.g. paths) | no     | each device                  |

### 5.2 How (proposed)

A separate repo, rather than a branch of another one:

```
bid-data/
├── config/                                   shared settings and tutor rules
├── events/<device>/YYYY-MM.jsonl             append-only learning history
└── sessions/<session-id>/<device>.jsonl      append-only messages
```

- These files are the source of truth. Everything else is worked out from them.
- Changes to concepts, dependencies, goals and your corrections are events too.
- Each device writes only its own files, so git has no conflicting edits.
- Each message names the one it follows. If a session is continued on two
  devices before they sync, it forks into two branches and nothing is lost.
- Pull at startup, push in the background after each reply, keep working when
  offline. A device can only resume what the other one managed to push.
- Only `config/`, `events/` and `sessions/` are ever committed.

### 5.3 Limits

- **Attachments.** Images and PDFs would make the repo grow quickly. Proposed:
  sync the text, the transcription of handwriting and the path of each course
  file, not the files themselves.
- **Deleting** (built). Each device replaces its own part of the chat with a mark, so a
  deleted chat can't come back or conflict. What was learned in it stays. A deleted chat
  stays in git history unless the history is rewritten.
- **Editing a message** (built). The new text starts a branch next to the old one, which
  stays on disk but isn't shown or searched. Editing the last message takes back what its reply
  recorded, like Reply again; editing an older one keeps what was learned since. Exam
  answers and sent code can't be edited.
- **No encryption** (agreed). GitHub can read the private repo, and that is
  accepted.

## 6. Features

- **Math:** parsed as math and rendered with KaTeX. No visible dollar signs.
- **Fonts to read better** (built): Luciole, Fira Sans, Noto Sans and Libertinus Serif come with the app. With one of them in the
  chat, formulas use its math font. KaTeX can't use other fonts, so Temml writes these
  as MathML and the browser draws them. What Temml can't write is drawn by KaTeX.
- **Visuals** (built): in any session the tutor can have a figure, an animation or an
  interactive demo made, as SVG or HTML, shown in a panel next to the chat. No generated video.
  The app first tries it out unseen, moves its sliders and presses its buttons, and sends
  errors, cut off or overlapping labels back to the helper that wrote it. That finds broken visuals, not
  wrong ones. Its code runs in a sealed frame: it can't reach the app, files or the network,
  and loops that never end are stopped. The code is saved with the session, and synced. Save
  writes a still figure as SVG, anything else as HTML, in the downloads folder.
- **Code** (built): in lessons, exams and open chats the tutor can give an exercise, and a small Python
  editor opens below its reply. The app runs the tutor's solution to get the expected
  results, then counts the tests the student's code passes, some of them hidden. All code,
  the tutor's too, runs isolated: no personal files, no network, limited time and memory.
  Linux does it with bubblewrap, Windows with bubblewrap inside WSL, macOS with its own
  sandbox. Where that is missing nothing runs, and the app says what to install.
- **Three models** (built): the tutor's talks, teaches and judges. A helper searches files, and
  makes visuals and coding exercises. A vision model reads handwriting, figures and scans.
  Settings has the ones new chats start with, and each chat can change its own. Where one isn't
  chosen, the tutor's model does its work.
  - The tutor writes a brief, and the helper works in a context of its own. Only a short report
    comes back, so what it reads never fills the chat. The tutor gives it the formulas and
    numbers, since a cheaper model gets those wrong more often, and can redo a job itself.
  - Exam exercises stay with the tutor's model, since they decide a result.
  - While it works, a line above the message box says on what, for how long and with which model.
    Then the reply keeps what was done, with its report, sources and cost. In exams it doesn't
    say what the job is about.
  - Files: it reads the course folders, the vaults and other folders added in Settings, on each
    device. Never anything else, hidden files or links, and it can't write. No web search yet.
- **Reusing the prompt** (built): what changes with each message, such as the learner memory and
  the lesson's state, goes after the chat, so that providers charge less for all that came
  before. Claude has to be asked to do so, also through OpenRouter.
- **Knowing the app** (built): the tutor's rules describe what the app offers (`core/src/app.md`),
  and each message says what is set up here, whether a tablet is connected, the current shortcuts,
  and how often the pen, photos and dictation were used on this computer. So it can suggest the way of
  answering that suits the task and the student. A new feature has to be added to that file.
- **Course material** (built): in lessons, exams and note reviews the tutor uses the PDFs of the folders
  chosen on each device, or works from the files linked to the session with a fuzzy finder. It reads their text, and looks at pages as pictures for figures
  and formulas. The app only reads, and only inside those folders. With several, a file's path starts with
  its folder's name; paths kept from when there was one still open. Each reply shows the
  pages it read, and a click opens them. The text is taken once and cached on the device.
- **Exams** (built): 3 concepts by default, chosen from the weak and never examined ones
  first. The app allows one open question at a time, refuses repeated questions, counts a
  right result without sound reasoning as wrong, and accepts code only when its tests pass.
  The tutor's solutions are saved with the session, and synced, but not shown in the app.
  What was recorded appears at the end.
- **Note review** (built): you pick one note from the vaults, whose folders are chosen on
  each device. The tutor gets that note, again at each message so your edits are seen,
  and the app has no way to change it. Its text isn't saved in the session, but the
  tutor's replies may quote it. Reviews don't write in the learner memory.
- **Plan** (built): in a new lesson the tutor proposes a plan, drawn as a dependency graph in
  its reply. Nothing is recorded until you agree, and the app refuses to save a new topic
  that wasn't shown first. A lesson on a known topic starts with that topic's graph.
- **Lesson map** (built): an overlay on the blurred chat, with the current concept highlighted and
  those still to come dimmed. Maps in a chat leave out what a plan only assumes; the one in Knowledge has everything. A click on a concept shows its links, and a second one goes to the reply
  where it was started. It doesn't lead to Knowledge, while Knowledge leads to the chats.
- **Handwriting** (built): **Handwriting**, the pen next to the message box, shows a QR code.
  The tablet or phone that scans it can send pages to that chat.
  - Devices (agreed): an Android tablet with its pen, an Android phone.
  - Reading: a page is transcribed by the chat's vision model, mistakes included. The chat shows
    a spinner, then only the text as it will look. Edit opens the page in large, with the picture,
    the LaTeX and its output, to fix what was misread. The tutor gets the text and,
    with that message only, the picture. Only the text is saved and synced.
  - Network (agreed): only devices on the same private network, never through the internet.
    The app listens on one address, port 8443, only while the code is shown or paired, with a new secret link each
    time, always encrypted. Pairing ends by hand, after an hour without use, when the
    network changes, or with the app. Public addresses are refused. Where the Wi-Fi keeps
    devices apart, as universities often do, a hotspot replaces it.
  - Page: only the pen writes, one finger moves the page, two zoom, with empty space around
    it when zoomed in. It is as wide as an A4 sheet and has no end: it goes on downwards, with
    always a screen of empty page under the writing. A tap of the pen is a dot. Touches are ignored while the pen is near. The page stays on the tablet until the next
    one. In the tablet's browser a plain canvas adds about 3 ms; faster canvases and
    predicted ink felt the same (`prototypes/ink`).
  - Board: light or dark, where the ink turns white, with a thin grey grid that can be hidden. Its
    squares are 1 cm if the page is as wide as an A4 sheet. What is sent is always dark on white and without
    the grid, which is easier to read.
  - Long pages: models shrink a tall picture until it can't be read. So what is longer than an A4
    sheet is cut into pictures of at most one, in the widest space between two lines, or with some
    overlap if there is none. They are sent, read and checked together, as one page. The most is 10.
  - Eraser: a white circle, whose size can be chosen, takes away each stroke it touches. Undo
    brings it back, and Redo repeats it.
  - Phone: the same link opens the camera inside the page. It fills the screen, like a camera
    app. The photo can be cropped, and have a few words with it, which are shown next to it on the computer. The photo goes from there to the
    computer, without its place and time, and is never a file on the phone. If the browser
    can't show the camera, the phone's camera app is used, which may keep a copy.
  - Android app (built, `android/`): it scans the same code, which
    also carries the certificate's fingerprint, and shows the same page without the browser's
    warning. The browser stays as the other way in.
  - Firewalls: they often drop connections to the computer, so for the app it is the computer
    that connects. While the code is shown it tries port 8444 on the 254 addresses next to its
    own, and the page's requests travel, encrypted as before, over the connections it opened.
    The browser can't wait for a connection, so with it port 8443 must be open.
  - Paired: only once a device has opened the link. Closing the code before that ends it.
- **Dictation** (built): the microphone is recorded by the Rust side, since web views don't offer it on
  every system, and Deepgram's `nova-3` writes it down with the student's own key. Nothing is
  recorded until the button is pressed, the sound is never saved to disk, and each request opts out
  of training. The text goes in the message box, to be checked.
- **Antigravity** (built): a Google AI plan through the person's own `agy`, over the Agent Client
  Protocol, with the tutor's tools served to it by MCP. Anything else it asks to do is refused.
- **Claude Code** (built): the person's own `claude`, installed and signed in by them, run unchanged
  through `claude -p` with JSON lines in and out. The tutor's tools are served to it as to `agy`.
  - Tools: `--tools ""` removes the built-in ones, `--strict-mcp-config` other MCP servers, and
    `dontAsk` refuses what isn't named. If it still starts with any other tool, the reply is stopped.
  - Settings: the person's own are loaded, since how they sign in may be there, but not their hooks,
    skills, `CLAUDE.md` or memory. `--bare` would ignore a plan's sign-in, and `--safe-mode` turns
    off the tutor's tools too.
  - Models: it can't list them, so the app offers its names for the newest of each family.
  - Cost: shown only when it says that an API key is used. With a plan its figure isn't what is paid.
  - Terms: the app doesn't include or install it, offers no Claude sign-in, and says in plain words
    that it runs Claude Code, with no logos. See its [legal page](https://code.claude.com/docs/en/legal-and-compliance).
- **ChatGPT plan** (built): OpenAI's sign-in for open-source and local apps, as a provider of its
  own next to the API key. Requests go to the Responses API with the plan's token.
- **Providers:** API keys of OpenRouter, Google, OpenAI and Anthropic (built). OpenAI is used
  through its Responses API without storing chats there, Anthropic through its Messages API. The
  last two don't report prices, so the app has their price lists of December 2026. Each chat keeps
  the provider, model and thinking level of its last reply and can switch at any time; new chats
  start with the models chosen in Settings. Subscriptions where allowed;
  third-party apps can't offer a Claude sign-in of their own, so a Claude plan works only through
  Claude Code.

## 7. Technology (proposed)

- Rust for the core: providers, memory, sync, code execution.
- A desktop app built with Tauri (agreed), with a small web frontend inside.
- Long chats stay light (built): a message is drawn once and kept, replies out of view are measured
  and then skipped by the browser, and an arriving reply changes only where it differs. Nothing
  done at each key or each update may lay out the whole chat.
- The companion as a web page first; native only if a prototype lags.

## 8. Build order (proposed)

1. Chat with correct math, through OpenRouter. (built 2026-12-29)
2. Full sync, learner memory and map, with a one-time import of `Learning/`. (built
   2026-12-29)
3. Teach mode and note review. (built 2026-12-29)
4. Practice mode with the code editor and tests. (built 2026-12-29)
5. Visual panel. (built 2026-12-29)
6. Handwriting companion: tablet and phone pages (built 2026-12-29), Android app (built).

The `Learning/` folder is deleted only after you have checked the import.

## 9. Answered questions

- Paying per token or an existing subscription: both (API keys; ChatGPT plan, Antigravity and
  Claude Code).
- Operating systems: Linux, Windows and macOS, with an Android companion.
