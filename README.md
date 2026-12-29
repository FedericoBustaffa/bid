# Break It Down

A study tutor for the desktop. See [DESIGN.md](DESIGN.md) for the plan.

```sh
npm install
npm run tauri dev                  # run while developing
npm run tauri build -- --no-bundle # optimized program: target/release/bid
cargo test                         # tests
cargo test -p bid -- --ignored     # keyring test, needs a desktop session
```

- `core/`: math and Markdown, sessions, OpenRouter, sync. No window needed.
- `src-tauri/`: the desktop app around it.
- `ui/`: the interface.

On Linux, sessions, settings and the tutor's rules (`config/tutor.md`, which you
can edit) are in `~/.local/share/dev.breakitdown.desktop/data/`. The API key is in
the system keyring.

To sync, connect a private git repository in Settings. Git on that computer must
be able to open it without asking for a password.
