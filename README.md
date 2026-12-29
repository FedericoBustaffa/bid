# Break It Down

A study tutor for the desktop. See [DESIGN.md](DESIGN.md) for the plan.

```sh
npm install
npm run tauri dev                  # run while developing
npm run tauri build -- --no-bundle # optimized program: target/release/bid
cargo test                         # tests
cargo test -p bid -- --ignored     # keyring test, needs a desktop session
```

- `core/`: math and Markdown, sessions, lessons, learner memory, exams, code runner, visuals, PDFs, notes, model providers, handwriting from a tablet or phone, sync. No window needed.
- `src-tauri/`: the desktop app around it.
- `ui/`: the interface.

On Linux, sessions, settings and the tutor's rules (`config/tutor.md`, which you
can edit) are in `~/.local/share/dev.breakitdown.desktop/data/`. API keys are in
the system keyring, or in `OPENROUTER_API_KEY` and `GEMINI_API_KEY`.

Lessons, exams and note reviews can use your course PDFs: choose their folder in Settings, or
set `COURSE_DIR`. To review notes, choose your Obsidian vault there too. Both are only read.

Coding exercises run Python isolated with [bubblewrap](https://github.com/containers/bubblewrap),
so they need the `bwrap` and `python3` commands, on Linux.

To write by hand, press Handwriting in a chat and scan the code with a tablet, or with a
phone to photograph paper, on the same network. A firewall must let port 8443 in from that network.

Shortcuts: Ctrl+F searches every chat, Ctrl+B hides the sidebar, Ctrl+M shows the lesson's map,
Ctrl+P links course files, Ctrl with +, − and 0 changes the text size. The ⋯ next to a chat
renames, exports (Markdown, in the downloads folder) or deletes it.

To sync, connect a private git repository in Settings. Git on that computer must
be able to open it without asking for a password.
