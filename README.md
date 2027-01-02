<div align="center">

<img src="src-tauri/icons/icon.svg" alt="" width="96">

# Break It Down

**A study tutor for your desktop that breaks a topic into pieces, and remembers which ones you know.**

Lessons, exams and note reviews, with the AI model you choose.

![Rust](https://img.shields.io/badge/Rust-000?logo=rust)
![Tauri 2](https://img.shields.io/badge/Tauri_2-000?logo=tauri)
![TypeScript](https://img.shields.io/badge/TypeScript-000?logo=typescript)
![Linux, Windows, macOS](https://img.shields.io/badge/Linux_%C2%B7_Windows_%C2%B7_macOS-000)

<img src="docs/screenshots/lesson.png" alt="A lesson proposing a plan, drawn as a map from what you know to the goal">

</div>

## What it does

**Plans from where you are.** Name a topic and the tutor proposes a path from what you already
know to the goal. You agree to it, or change it, before starting.

**Asks, instead of only telling.** It lets you reach the rough idea, explains it precisely, checks
it with a question, and notes your misconceptions. Math and code are drawn properly.

<img src="docs/screenshots/tutor.png" alt="The tutor explaining the cost of search with formulas, then asking a question">

**Shows you, with a helper.** The strong model teaches, and hands the long work to a cheaper one:
searching your files, and making interactive visuals and exercises. You always see what it is doing.

<img src="docs/screenshots/helper.png" alt="An interactive visual of two search trees next to the chat, while the helper searches the slides">

**Has you write code.** Exercises run Python on your computer, isolated from your files and the
network, with examples you see and tests you don't.

<img src="docs/screenshots/exercise.png" alt="A coding exercise with an editor, examples and hidden tests">

**Remembers what you know.** Each concept is solid, fading or shaky, from the evidence of your
lessons and exams, and you can correct it.

<img src="docs/screenshots/knowledge.png" alt="The knowledge map of a topic, with the detail of one concept">

And also:

- **Exams** on what you studied, and **reviews** of your Obsidian notes.
- **Your course PDFs**, which lessons can read and cite by page.
- **Handwriting** from a tablet, or a photo of paper from a phone, over your own network.
- **A tutor that knows the app**: it suggests the pen, dictation, code or a visual when they suit the task.
- **Dictation** in 55 languages, even mixed, with a Deepgram key of yours.
- **Sync** between computers through a private git repository of yours.
- Tokens, context and cost of each chat, always in sight, and split by model.

## Use the model you have

<img src="docs/screenshots/settings.png" alt="Settings, with API keys, the ChatGPT plan and Antigravity">

| | What you need | You pay |
|---|---|---|
| OpenRouter, Google, OpenAI, Anthropic | An API key | Per use, to the provider |
| ChatGPT plan | Sign in from Settings (preview) | Your plan's limits |
| Google AI plan | The Antigravity CLI, signed in | Your plan's limits |
| Claude Code | The Claude Code CLI, signed in | What it is signed in with: a plan's limits, or an API key |

A chat can use three models: a strong one as the tutor, a cheap one as its helper, and one that
reads handwriting and figures. Choose them in Settings, Models, or in the bar below a chat.

<img src="docs/screenshots/models.png" alt="Settings, with the tutor's, the helper's and the vision model">

API keys are kept in the system keyring, or read from `OPENROUTER_API_KEY`, `GEMINI_API_KEY`,
`OPENAI_API_KEY` and `ANTHROPIC_API_KEY`.

The ChatGPT plan uses OpenAI's [sign-in for open-source and locally run apps](https://developers.openai.com/siwc/token-sharing-open-source),
still a preview. It needs the system keyring.

For a Google AI plan, install the [Antigravity CLI](https://antigravity.google/docs/cli), run
`agy` once to sign in, then turn on Antigravity in Settings, Providers. The app runs that program
and never sees the sign-in. It gets its own empty settings and folder for each reply, and may use
only the tutor's tools. Only tried on Linux.

To use Claude Code, [install it](https://code.claude.com/docs/en/setup) yourself, run `claude` once
to sign in, then turn on "Use Claude Code CLI" in Settings, Providers. The app runs that program
unchanged (`claude -p`) and never sees the sign-in. For the tutor its built-in tools are off, and so
are your hooks, skills, MCP servers and `CLAUDE.md` files: it may use only the tutor's tools, and
saves no session. If `ANTHROPIC_API_KEY` is set where the app starts, Claude Code may use that key,
which is paid per use. Only tried on Windows. This app is not made or endorsed by Anthropic.

## Get started

### Download

From the [latest release](https://github.com/FedericoBustaffa/bid/releases/latest):

- **Windows** 10 or 11: run `BreakItDown_…_x64-setup.exe`. It is not signed, so Windows may ask you to
  confirm (More info, Run anyway). The installed app offers each new version with an **Update** button.
- **Android** 10 or later, optional, for handwriting: `break-it-down.apk`. It goes with the desktop
  app and doesn't run the tutor by itself.

There is no download for Linux or macOS yet: build it from source.

### Build from source

You need Git, Node.js 22.12 or later, the latest stable Rust, and your system's build tools.
[AGENTS.md](AGENTS.md) lists them for each system: follow it yourself, or ask your coding agent to.

```sh
git clone https://github.com/FedericoBustaffa/bid.git
cd bid
npm ci
npm run tauri build -- --no-bundle # the program: target/release/bid
```

On macOS (14.5 or later), `npm run tauri build` also makes the app and its `.dmg`.

Then open Settings, Providers, choose how to reach a model, and press **Learn**.

### Optional

Lessons, exams and note reviews can use your course PDFs: choose their folders in Settings, or
set `COURSE_DIR`. To review notes, choose your Obsidian vaults there too. Both are only read. The
tutor's helper searches these folders, and any other that you add there. What it reads goes to the
provider of its model.

Coding exercises need:

- Linux: [bubblewrap](https://github.com/containers/bubblewrap) (`bwrap`) and `python3`.
- Windows: WSL. Run `wsl --install -d Ubuntu` once, then in Ubuntu `sudo apt install bubblewrap python3 python3-numpy`.
- macOS: Python 3, from `xcode-select --install`, Homebrew or python.org.

Everything else works without them. Sync needs git, and a repository that git can open without
asking for a password.

To write by hand, press Handwriting (the pen) in a chat, with the tablet or phone on the same network, and
scan the code in one of two ways:

- **With the Android app**, from the [latest release](https://github.com/FedericoBustaffa/bid/releases/latest).
  No warnings, and no firewall to set up.
- **With the browser**, on any device. It warns about the certificate, because your computer made
  it, and a firewall must let port 8443 in from that network.

The tablet's board can be light or dark, with a grid of 1 cm squares. The
page is as wide as an A4 sheet and goes on downwards as you write. What you send
arrives dark on white and without the grid.

To dictate, add a [Deepgram](https://deepgram.com) API key in Settings, Providers, or set `DEEPGRAM_API_KEY`,
then press the microphone next to the message. The recording goes to Deepgram, which you pay, and
comes back as text to check before sending. Enter ends it, Esc throws it away.

## Shortcuts

| Keys | |
|---|---|
| Ctrl+L, E, R, N | Learn, practice, review a note, new chat |
| Ctrl+K | Knowledge, or back to the chat |
| Ctrl+F | Search every chat |
| Ctrl+Page Up, Page Down | Previous and next chat |
| Ctrl+B | Hide the sidebar |
| Ctrl+, | Settings |
| Ctrl+I | Go to the message box |
| Ctrl+. | Stop the reply |
| Ctrl+P | Link course files |
| Ctrl+M | The lesson's map |
| Ctrl+D | Dictate, and again to finish |
| Ctrl+Shift+H | Handwriting |
| Ctrl+Shift+R | Rename, export or delete the chat |
| Ctrl+T | Choose the tutor's model |
| Ctrl +, −, 0 | The chat's text size |
| Ctrl+S | Sync now |
| Esc | Close what is open: a menu, a window, the map, a visual, Knowledge |

Change them in Settings, Shortcuts. On a Mac use ⌘, except for Ctrl+M. The ⋯ next to a chat
renames, exports (Markdown, in the downloads folder) or deletes it.

## Your data

Sessions, settings and the tutor's rules (`config/tutor.md`, which you can edit) are in
`dev.breakitdown.desktop/data/`, inside `~/.local/share` on Linux, `%APPDATA%` on Windows
and `~/Library/Application Support` on macOS.

## Development

```sh
npm install
npm run tauri dev               # run while developing
cargo test                      # tests
cargo test -p bid -- --ignored  # keyring test, needs a desktop session
```

- `core/`: math and Markdown, sessions, lessons, learner memory, exams, code runner, visuals, PDFs, notes, model providers, handwriting from a tablet or phone, sync, and what the window shows of them. No window needed.
- `src-tauri/`: the desktop app around it.
- `ui/`: the interface.

[DESIGN.md](DESIGN.md) says why it works this way.

`ANDROID_HOME=… android/build.sh` builds the Android app; the script says what it needs. It is signed
with your own key, so it can't be installed over the released one: remove that first.

### Releases

1. Raise `version` in `src-tauri/tauri.conf.json` and push.
2. On GitHub, start the Build workflow with the release box ticked. It leaves a draft with the
   Windows installer and `latest.json`, which installed copies read to find updates.
3. Add `break-it-down.apk` to the draft, then publish it.

<sub>The screenshots show the interface with made-up example data.</sub>
