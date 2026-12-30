# Break It Down: build it and run it

For coding agents helping someone try this app. It is a desktop study tutor (Rust and
Tauri 2, with a TypeScript interface). `README.md` says what it does, `DESIGN.md` why.

On Windows, the installer from the [latest release](https://github.com/FedericoBustaffa/bid/releases/latest)
is enough: skip to step 3. The steps before it build the app from source and run it from a terminal.

## Rules

- Never ask for, read, print or type the person's API key. They type it into the app.
- Ask before installing anything or using `sudo`, and say what it is for.
- Don't change security settings to get past a problem, beyond what is written here.
- Don't change the code to make it build. If these steps fail, report it (see the end).

## 1. What it needs

Check what is there first, and install only what is missing.

| | Version | Check |
|---|---|---|
| Git | any | `git --version` |
| Node.js | 22.12 or later | `node --version` |
| Rust | latest stable, from [rustup](https://rustup.rs) | `rustup update stable`, `rustc --version` |

Rust from a Linux distribution's packages is often too old. Then, for each system:

**macOS** 14.5 or later: `xcode-select --install`, which also brings Git and Python.

**Windows** 10 or 11, in PowerShell:

- The C++ build tools: `winget install Microsoft.VisualStudio.2022.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"`
- WebView2, already part of Windows 11.
- If they are missing: `winget install Git.Git OpenJS.NodeJS.LTS Rustlang.Rustup`, then open a new terminal.

**Linux**:

- Ubuntu 24.04, Debian 13: `sudo apt install build-essential curl pkg-config libwebkit2gtk-4.1-dev librsvg2-dev libasound2-dev`
- Arch: `sudo pacman -S --needed base-devel webkit2gtk-4.1 librsvg alsa-lib`
- Fedora (not tried): `sudo dnf install gcc gcc-c++ make webkit2gtk4.1-devel librsvg2-devel alsa-lib-devel`

## 2. Build and run

In the repository's folder:

```sh
npm ci
npm run tauri build -- --no-bundle
```

The first build downloads and compiles several hundred libraries. It takes about 5 minutes on a
fast computer, 15 or more on a slow one, and 1.5 GB of disk: give it a long time limit, or run
it in the background. It has worked when it ends with
`Built application at: …`. Then start it, in the background, since it runs until the window is closed:

- macOS and Linux: `./target/release/bid`
- Windows: `.\target\release\bid.exe`

A window called "Break It Down" opens, with Settings on Providers if there is no key yet.
To update later: `git pull`, then the same two commands.

## 3. First use, for the person

1. In Settings, Providers, paste an API key of your own for OpenRouter, Google, OpenAI or
   Anthropic. It is kept in the system's keyring. You pay the provider for what you use, and the
   app shows the cost of each chat. Instead of a key, you can use a ChatGPT plan, or the
   Antigravity or Claude Code CLI: see `README.md`.
2. Click the model's name at the top to choose a model.
3. Start with New lesson, and name a topic. Folders and Sync in Settings are optional.

If there is no keyring (some Linux desktops), set `OPENROUTER_API_KEY`, `GEMINI_API_KEY`,
`OPENAI_API_KEY` or `ANTHROPIC_API_KEY` yourself in the terminal that starts the app.

## 4. Coding exercises (optional)

They run Python isolated from the person's files. Without this, everything else still works.

- macOS: ready, with the Python of `xcode-select --install`.
- Windows: `wsl --install -d Ubuntu`, restart if asked, then in Ubuntu
  `sudo apt install bubblewrap python3 python3-numpy`.
- Linux: install `bubblewrap` and `python3`. Ubuntu 24.04 also blocks bubblewrap until its own
  profile for it is turned on:

  ```sh
  sudo apt install apparmor-profiles
  sudo cp /usr/share/apparmor/extra-profiles/bwrap-userns-restrict /etc/apparmor.d/
  sudo apparmor_parser -r /etc/apparmor.d/bwrap-userns-restrict
  ```

To check: `cargo test -p bid-core --lib coding`.

## If something goes wrong

- `rustc … is not supported`, or a package needs a newer one: `rustup update stable`, and check that `which rustc` is the one in `~/.cargo/bin`.
- `link.exe` not found (Windows): the C++ build tools are missing, or the terminal is older than them.
- `webkit2gtk-4.1`, `javascriptcoregtk-4.1` or `alsa` not found (Linux): the packages of step 1.
- An empty window (Linux, often with NVIDIA): start it with `WEBKIT_DISABLE_DMABUF_RENDERER=1`.
- Handwriting doesn't open on the tablet: same network, and the firewall must let port 8443 in.

To report a problem, give the system and its version, the command, the last 30 lines it printed, and
what the person was doing. Leave out keys and chats.

## Removing it

Delete this folder, or uninstall the app in Windows' settings, and delete `dev.breakitdown.desktop`, which holds the chats and settings:
in `~/.local/share`, `~/.config` and `~/.cache` on Linux, `%APPDATA%` and `%LOCALAPPDATA%` on Windows,
`~/Library/Application Support`, `~/Library/Caches` and `~/Library/WebKit` on macOS. Remove saved keys first, in Settings.
