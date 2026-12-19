# notigravity

A lightweight, native **Rust + Direct2D** top-center overlay notification utility for **Google Antigravity** on Windows.

Works even when Windows Notifications are completely turned off—so you get crisp, non-intrusive notifications for Antigravity without letting every other app on your PC spam you.

## Features

- **Native Win32 + Direct2D / DirectWrite overlay** — per-pixel alpha rounded card with drop shadow, Antigravity icon, DPI-aware ClearType typography, and smooth cubic-ease top-center roll-down / roll-up animation.
- **Zero background daemon** — triggered on demand by Antigravity's `PreToolUse` and `Stop` lifecycle hooks (`0 MB` RAM / `0%` CPU when idle; hook returns in ~50 ms).
- **Color-coded statuses & smart detection:**
  - `DONE` (green) — task completed
  - `QUESTION` (blue) — interactive `ask_question` prompts and plain-text questions
  - `PAUSED` (amber) — max steps or token limit reached
  - `BLOCKED` (red) — errors, hook stops, or explicit blockers (skips manual `USER_CANCELED` runs)
- **Built-in tactile synth sounds + custom WAV overrides** — ships with 4 original 44.1 kHz stereo synthesized UI sounds (no external audio dependencies), or drop your own `.wav` files into `%USERPROFILE%\.gemini\config\sounds\`.
- **Zero focus stealing** — `WS_EX_NOACTIVATE` + `WS_EX_TOOLWINDOW` (never steals keyboard focus, stays out of `Alt+Tab`), hover to pause auto-dismiss, vertical stacking when multiple agents finish at once.
- **Click to jump straight to the chat** — clicking the overlay focuses Antigravity and jumps to that conversation (`✕` dismisses).

## Quick Install (Windows)

### From source (requires [Rust](https://rustup.rs))

```powershell
git clone https://github.com/primeyeat/notigravity.git
cd notigravity
.\install.ps1
```

### From a GitHub Release

1. Download `notigravity-windows-x86_64.zip` from Releases and extract it.
2. Run `.\install.ps1` inside the extracted folder.

The installer copies `antigravity-notify.exe` to `%USERPROFILE%\.gemini\config\bin\` and safely merges the `windows-notify` entry into `%USERPROFILE%\.gemini\config\hooks.json`.

### Uninstall

```powershell
.\install.ps1 -Uninstall
```

## Preview Notifications

Test any notification badge and sound from PowerShell:

```powershell
& "$env:USERPROFILE\.gemini\config\bin\antigravity-notify.exe" test done
& "$env:USERPROFILE\.gemini\config\bin\antigravity-notify.exe" test question
& "$env:USERPROFILE\.gemini\config\bin\antigravity-notify.exe" test paused
& "$env:USERPROFILE\.gemini\config\bin\antigravity-notify.exe" test blocked
```

## Custom Sounds

By default, `antigravity-notify` plays its built-in synthesized chimes. To use your own sounds, place any standard PCM `.wav` files in `%USERPROFILE%\.gemini\config\sounds\`:

- `done.wav`
- `question.wav`
- `paused.wav`
- `blocked.wav`

Any missing file automatically falls back to the built-in sound.

## How It Works

1. Antigravity invokes `antigravity-notify.exe hook --event <Stop|PreToolUse>` with hook JSON on `stdin`.
2. The hook reads the conversation title (from `~/.gemini/antigravity/annotations/<id>.pbtxt` or `ConversationService`), extracts a clean message preview from the transcript, spawns `antigravity-notify.exe show <payload>` detached (`CreateProcessW` with `bInheritHandles = false`), and immediately writes `{"decision":"stop"}` or `{"decision":"allow"}` to `stdout`.
3. The detached process renders the layered Direct2D window at the top-center of your primary display, plays the sound in memory via `PlaySoundW`, and exits cleanly once dismissed.

## License

MIT — see [LICENSE](LICENSE).
