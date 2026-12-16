# Drishti (Rust): private on-device screen helper

Press **Ctrl+Shift+Space** in any app. Drishti captures the active window, reads it with Windows' built-in OCR, works out the task, asks a local Ollama model for the next step, and shows a popup. **Nothing runs until you click Approve.** Nothing leaves the computer.

## What it does

| You're in… | Drishti offers | Model call? |
|---|---|---|
| A terminal showing an error | A fixed command → **paste and run in that terminal** (or a new window) | Yes (`qwen3:1.7b`) |
| A PDF with a table | Table preview → **save to Excel and open**, or copy | **No**: geometry from OCR word boxes, so it's fast and never invents numbers |
| WhatsApp / Gmail / Slack / Teams… | A reply draft → **paste into the chat box** (never sent) | Yes |
| Anything else with text | A one-line summary + suggestion → copy | Yes |
| A screen with little text | The same, using the vision model | Yes (`qwen3-vl:4b-instruct`) |

Every run is logged to `metrics.csv` next to the exe (capture / OCR / route / model / total ms). Your demo numbers come from there.

## Quick start

1. Double-click **`setup.bat`** (once): pulls the Ollama models, downloads whisper.cpp + the speech model into `whisper\`, and builds the app.
2. Double-click **`run.bat`**: Drishti starts in the tray (eye icon under **^**).

The manual steps are below if you prefer them.

## Setup (once)

1. **Rust** (already on your machine): `rustup default stable-x86_64-pc-windows-msvc`. You need the **Visual Studio Build Tools** with "Desktop development with C++".
2. **Ollama**, bound to localhost only. In PowerShell:
   ```powershell
   setx OLLAMA_HOST 127.0.0.1
   # restart Ollama from the tray, then:
   ollama pull qwen3:1.7b             # main model (≈1.0 s end to end on an RTX 3050)
   ollama pull qwen3-vl:4b-instruct   # vision fallback for screens with little text
   ```
3. **Windows OCR language**: Settings → Time & language → Language → make sure **English** is installed (OCR uses it).

## Voice (optional, also fully local)

Press **Ctrl+Alt+Space**, say what you want, and stop talking. Drishti stops by itself after ~1 s of silence, or you can press the keys again. Examples:
- in a chat: *"reply saying I'll be there by 7"*
- on a PDF: *"put this table in Excel"*
- anywhere: *"summarise this"*, *"explain this error"*, *"isko Hindi mein translate karo"*

The window is captured when you **start** speaking, so the island never gets in the way. The timer runs from when you **stop** speaking. Speech is turned into text by **whisper.cpp** running on your laptop (localhost only), and the audio is never saved.

**Setup (once):**
1. From the whisper.cpp releases page on GitHub (ggml-org/whisper.cpp), download **`whisper-cublas-12.4.0-bin-x64.zip`** (NVIDIA GPU) or `whisper-bin-x64.zip` (CPU only).
2. Unzip it into a folder named **`whisper`** inside `drishti-rs` (next to `Cargo.toml`).
3. Download a model into that same folder:
   ```powershell
   curl.exe -L -o whisper\ggml-small-q5_1.bin https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin
   ```
   `small` (~190 MB) handles Hindi and Hinglish well. For more speed use `ggml-base-q5_1.bin` (English-only: `ggml-base.en-q5_1.bin` + `$env:DRISHTI_WHISPER_LANG="en"`).
4. Allow microphone access: Settings → Privacy & security → Microphone → **Let desktop apps access your microphone**.

Drishti finds the `whisper` folder, starts `whisper-server` hidden on `127.0.0.1:8178`, and stops it when you Quit from the tray. To run the server yourself instead:
```powershell
whisper\Release\whisper-server.exe -m whisper\ggml-small-q5_1.bin --host 127.0.0.1 --port 8178 -l auto
```

## Build and run

```powershell
cd drishti-rs
cargo run --release
```

The first build takes a few minutes. A small window says "Drishti is running". Click **Hide**, then go to any app and press **Ctrl+Shift+Space**.

Popup keys: **Ctrl+Enter** = Approve, **Esc** or a click outside the island = Cancel.

## The UI

- A **dark glass, Dynamic Island–style pill** at the top-centre of the screen. It says "Reading your screen…" with a live timer, then grows into a glass card with the suggestion, the time chip (green under 1.5 s) and the step timings.
- **Tray icon:** Drishti isn't in the taskbar. It lives in the **show hidden icons (^)** area like Ollama. Left-click shows the island. Right-click → **Show / Quit**. Drag it out of the overflow onto the taskbar if you want it always visible.

**Transparency:** the glass is ~78% opaque by default. Lower = more see-through (but harder to read over busy wallpapers):
```powershell
$env:DRISHTI_GLASS_ALPHA="170"   # 0–255, default 200
```

### Dashboard

Tray icon → right-click → **Dashboard & settings…** (or double-click the tray icon). Running `run.bat` again while Drishti is already running also opens it.

- **Overview:** Ollama / Whisper / Drishti status, run count, p50 / p95, % under 1.5 s, a chart of the last 40 runs, and per-task medians. These are your demo numbers.
- **Shortcuts:** click *Change* and press a new combination. It's checked against other apps before saving.
- **Models:** pick the text, terminal-fix and vision models from the ones installed in Ollama.
- **Voice:** language (auto / English / Hindi), silence timeout, max length.
- **Appearance:** island opacity (live preview), and the chat-list width used to find the latest message.
- **History:** every run with OCR / model / total time.
- **Privacy:** what stays local and how to prove it in the demo.

**Save & apply** writes `%APPDATA%\Drishti\settings.json`. The running app picks it up within a second, shortcuts included, with no restart. Env vars like `DRISHTI_TEXT_MODEL` still override settings, which is handy for benchmarks.

![Dashboard](docs/dashboard.png)

### Preview the UI without a model (good for rehearsing)

```powershell
$env:DRISHTI_DEMO="command"   # or: table, reply, voice, listening, working, banner, error
cargo run --release
```
Add `$env:DRISHTI_DEMO_BG="1"` to draw a fake colourful desktop behind it. Close the window (or remove the variables) to go back to normal mode.

![UI preview](docs/ui-preview.png)

## Trying other models (no recompile)

```powershell
$env:DRISHTI_TEXT_MODEL="qwen3-vl:4b-instruct"   # smarter, but ~1.7 s on a 3050
cargo run --release
```

Keep one model if you can: on a 6 GB card, switching models means reloading, which costs seconds.

## Hitting < 1.5 s

- Ollama keeps the model loaded (`keep_alive=-1`), and the app warms it up at launch. **Wait ~10 s after starting before the first demo press.**
- Terminals: only the bottom 45% of the window is read (`TERMINAL_CROP_BOTTOM` in `src/config.rs`).
- Prompts ask for short JSON. Output is capped at 120–180 tokens.
- Check `metrics.csv` and fix the slowest column first.

## Proving nothing goes over the network

- `reqwest` is compiled **without TLS**, so the app can only make plain HTTP calls, and only to `127.0.0.1:11434` (Ollama) and `127.0.0.1:8178` (whisper).
- `netstat -ano | findstr 11434` shows Ollama listening on `127.0.0.1` only.
- Turn on airplane mode and run all tasks.
- Resource Monitor → Network: `drishti.exe` and `ollama.exe` send 0 B to the outside.

## Code map

```
src/
  main.rs       starts the UI, warm-up and hotkey threads
  config.rs     models, timeouts, crop sizes
  pipeline.rs   hotkey → capture → OCR → route → model → popup (+ timings)
  router.rs     rule-based task detection (app name + keywords)
  tasks.rs      one function per task
  table.rs      OCR word boxes → table rows (no model)
  llm.rs        Ollama client (localhost, JSON mode)
  prompts.rs    system prompts
  safety.rs     blocklist: dangerous commands can't be approved
  actions.rs    paste / run / save xlsx / copy (Approve only)
  metrics.rs    metrics.csv
  ui.rs         Dynamic-Island glass UI (egui)
  audio.rs      microphone capture → 16 kHz WAV
  stt.rs        whisper.cpp client + auto-start of whisper-server
  tray.rs       notification-area icon + menu
  dashboard.rs  Dashboard window (drishti.exe --dashboard)
  settings.rs   settings.json load/save + live reload
  hotkey.rs     "Ctrl+Shift+Space" ⇄ Win32 key codes
  chat.rs       rebuilds chat bubbles to reply to the latest message
  demo.rs       DRISHTI_DEMO preview states
  platform/win.rs  Win32 + WinRT: hotkey, capture, OCR, focus, key input
```

Run `cargo test` for the unit tests (router, safety, table extraction, JSON parsing).

## Known limits

- A terminal command is pasted into the terminal you were in, so it runs in that folder. "Run in new window" starts in Drishti's folder instead.
- Some apps running as Administrator won't accept pasted keys from a normal app. Run Drishti as admin for those, or use Copy.
- Table extraction works best on tables with clear column gaps. Zoom the PDF to ~100–125%.
