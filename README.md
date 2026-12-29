# Break It Down

A study tutor for the desktop. See [DESIGN.md](DESIGN.md) for the plan.

To try it, ask your coding agent to follow [AGENTS.md](AGENTS.md), or follow it yourself.

```sh
npm install
npm run tauri dev                  # run while developing
npm run tauri build -- --no-bundle # optimized program: target/release/bid
cargo test                         # tests
cargo test -p bid -- --ignored     # keyring test, needs a desktop session
```

Windows and macOS (14.5 or later): start the Build workflow on GitHub, by hand, and download
the installer from its page. It is not signed, so the first time Windows asks you to confirm
(More info, Run anyway), and macOS wants it allowed in System Settings, Privacy & Security.

- `core/`: math and Markdown, sessions, lessons, learner memory, exams, code runner, visuals, PDFs, notes, model providers, handwriting from a tablet or phone, sync. No window needed.
- `src-tauri/`: the desktop app around it.
- `ui/`: the interface.

Sessions, settings and the tutor's rules (`config/tutor.md`, which you can edit) are in
`dev.breakitdown.desktop/data/`, inside `~/.local/share` on Linux, `%APPDATA%` on Windows
and `~/Library/Application Support` on macOS. API keys are in
the system keyring, or in `OPENROUTER_API_KEY`, `GEMINI_API_KEY`, `OPENAI_API_KEY`
and `ANTHROPIC_API_KEY`.

Instead of an OpenAI key you can use your ChatGPT plan: Settings, Providers, Continue with
ChatGPT. It is OpenAI's [sign-in for open-source and locally run apps](https://developers.openai.com/siwc/token-sharing-open-source),
still a preview, and replies count against the plan's usage limits. It needs the system keyring.

Lessons, exams and note reviews can use your course PDFs: choose their folder in Settings, or
set `COURSE_DIR`. To review notes, choose your Obsidian vault there too. Both are only read.

Coding exercises run Python isolated from your files and the network, so they need:

- Linux: [bubblewrap](https://github.com/containers/bubblewrap) (`bwrap`) and `python3`.
- Windows: WSL. Run `wsl --install -d Ubuntu` once, then in Ubuntu `sudo apt install bubblewrap python3 python3-numpy`.
- macOS: Python 3, from `xcode-select --install`, Homebrew or python.org.

Everything else works without them. Sync needs git on every system.

To write by hand, press Handwriting in a chat and scan the code with a tablet, or with a
phone to photograph paper, on the same network. A firewall must let port 8443 in from that network.

Shortcuts: Ctrl+, opens the settings, Ctrl+F searches every chat, Ctrl+B hides the sidebar, Ctrl+M shows the lesson's map,
Ctrl+P links course files, Ctrl with +, − and 0 changes the text size. On a Mac use ⌘, except for Ctrl+M. The ⋯ next to a chat
renames, exports (Markdown, in the downloads folder) or deletes it.

To sync, connect a private git repository in Settings. Git on that computer must
be able to open it without asking for a password.
