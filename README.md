<p align="center">
  <img src="assets/lizi_256.png" width="128" alt="Lizi">
</p>

<h1 align="center">Lizi</h1>

<p align="center">
  A private AI helper that sees your screen and does the next step.<br>
  Everything runs on your laptop. Nothing is sent to the cloud.
</p>

---

Press **Ctrl+Shift+Space** in any app. Lizi captures the active window, reads it with Windows' built-in OCR, works out what you're doing, asks a local model (Ollama, or a cloud API if you choose one) for the next step, and shows it in a small Dynamic-Island-style card at the top of the screen. **Nothing runs until you press Tab.**

Built in Rust for the Kaya hackathon (PS4: *A private AI helper that sees your screen*).

![Lizi: ready, listening, reply draft, terminal fix, voice task and table to Excel](docs/island.png)

<sub>Top: the island when idle and while listening. Below: a chat reply, a terminal fix, a voice task, and a PDF table to Excel. Each card shows how long it took; hover the time for the breakdown.</sub>

## Features

| You're in… | Lizi offers |
|---|---|
| A terminal with an error | The fixed command, then **Tab** pastes and runs it in that terminal |
| A PDF with a table | A table preview, then **Tab** saves it to Excel and opens it. The table comes from OCR geometry, so no model is used and numbers are never invented |
| WhatsApp, Gmail, Slack, Teams… | A reply to the **latest** message (it rebuilds the chat from the screen), then **Tab** pastes it into the box. It's never sent |
| Anything else | A short summary and a suggestion to copy |
| A screen with little text | The same, using a vision model |

**Voice (Ctrl+Alt+Space):** ask or command in English, Hindi or Hinglish. Speech-to-text runs locally with whisper.cpp, and recording stops when you stop talking.
- *"reply saying I'll be there by 7"*
- *"summarise this"*
- *"isko Hindi mein translate karo"*

**Tasks:** voice commands that do things. Lizi shows a short plan, and one **Tab** runs it all.
- *"open YouTube and play lofi"*
- *"make a folder called hackathon on desktop and open it"*
- *"save this table in Downloads"*
- *"type hello team and send"*
- *"awaaz 30 kar do"*
- *"remind me in 10 minutes to call mom"*

**Memory:** Lizi remembers what it saw and what you approved, so answers fit your context. When you approve a reply, a background step pulls out the lasting **facts** ("demo is Friday 6 pm in Lab 3") instead of keeping your old wording, like [Mem0](https://arxiv.org/abs/2504.19413). Chat replies only ever see facts: a model shown its earlier reply to the same person tends to copy it. A memory is used only if it's close in meaning to the *current* message (a relevance gate, as in [CRAG](https://arxiv.org/abs/2401.15884)), because even one irrelevant line can throw a model off ([Shi et al.](https://arxiv.org/abs/2302.00093)). Old snapshots of the window on screen are never recalled, and a restated fact replaces the old one. Search is keyword (SQLite FTS5) plus meaning (local embeddings), about 20–40 ms. It's stored only on your laptop.

**Dashboard:** right-click the tray icon → **Dashboard & settings…**
- Status, your typical reply time and a chart of recent runs
- On/off switches for Memory, Voice, Tasks and "Explain before replying"
- Shortcuts (click Change and press the keys), models, voice settings
- Theme (Night or Day), glass opacity, and how long a reply card stays before it hides itself (10 s by default, or never)
- A memory viewer with search and delete, and run history

| Overview | Memory |
|---|---|
| ![Dashboard overview](docs/dashboard.png) | ![Memory page](docs/memory.png) |

**Look:** components follow [Rust/UI](https://rust-ui.com) (shadcn-style buttons, cards, switches, tabs, badges and key caps), redrawn natively in egui so the island stays fast. **Themes:** the look matches the Lizi website: a black island, white ink and buttons, a night-sky card. Night is the default and Day is one click away in Dashboard → Appearance.

![Night and Day](docs/themes.png)

## Download

Get the latest build from [Releases](https://github.com/Abhaysoft-inc/lizi/releases):

- **Lizi-standalone.exe**: one file with voice included (whisper and the speech model are unpacked to `%LOCALAPPDATA%\Lizi\whisper` on first run).
- **Lizi.exe**: the app only; set up voice with `setup.bat`.

You still need [Ollama](https://ollama.com); the setup wizard checks it and downloads the models. **Nightly** is rebuilt from every push to `main`; `v*` releases are stable.

To publish a release: `git tag v1.0.0` then `git push origin v1.0.0`. GitHub Actions ([release.yml](.github/workflows/release.yml)) tests, builds on Windows, packages both files with `ci/make_standalone.py`, and attaches them with checksums.

## Quick start (Windows)

You need **Rust** (with Visual Studio Build Tools → "Desktop development with C++") and **[Ollama](https://ollama.com)**.

1. Double-click **`setup.bat`** once. It pulls the models, downloads whisper.cpp and the speech model into `whisper\`, and builds the app.
2. Double-click **`run.bat`**. The first time, the **setup wizard** opens (see below). After that Lizi starts in the tray (the cat icon, under **^**).
3. Wait about 10 s for the models to load, then press **Ctrl+Shift+Space** in any app.

### Setup wizard

On first launch Lizi shows four short screens:

1. **Welcome**
2. **Engine**: Ollama, LM Studio, llama.cpp or any OpenAI-compatible server, plus its address. It checks the connection by itself.
3. **Model**: it detects your GPU and picks a fast model; missing Ollama models download in one click. A model for images is optional.
4. **Ready**: your shortcuts (click one to change it) and a voice on/off switch.

Then Lizi appears at the top-centre of the screen as the island and waits in the tray.

Voice, memory, theme and everything else keep sensible defaults and can be changed in the Dashboard. **Run setup again** is on the Overview page.

Addresses must be plain `http://`. Lizi has no TLS on purpose, so it can't reach cloud APIs. If you point it at another machine on your network, the wizard warns you that screen text would go there.

![Setup wizard](docs/onboarding.png)

| Keys | Does |
|---|---|
| **Ctrl+Shift+Space** | Read the screen and suggest the next step |
| **Ctrl+Alt+Space** | Voice: ask or command |
| **Tab** | Approve |
| **Esc** or click outside | Cancel |

Hover the time chip on the card to see the timing breakdown.

<details>
<summary>Manual setup</summary>

```powershell
ollama pull qwen3:1.7b             # main model (≈1.0 s end to end on an RTX 3050)
ollama pull qwen3-vl:4b-instruct   # vision fallback
ollama pull nomic-embed-text       # memory search
cargo build --release
```

**Voice:** download a Windows build of whisper.cpp (`whisper-cublas-12.x-bin-x64.zip` for NVIDIA, or `whisper-bin-x64.zip` for CPU) from the [whisper.cpp releases](https://github.com/ggml-org/whisper.cpp/releases). Unzip it into `whisper\` next to `Cargo.toml`, and add `ggml-small-q5_1.bin` from [Hugging Face](https://huggingface.co/ggerganov/whisper.cpp). Lizi starts `whisper-server` on `127.0.0.1:8178` by itself. Allow microphone access in Settings → Privacy & security → Microphone.

**OCR:** Windows needs the English language pack (Settings → Time & language → Language).
</details>

## Privacy and safety

- **Local by default.** With a local engine (Ollama, LM Studio, llama.cpp), Lizi only talks to this computer: engine addresses must be `127.0.0.1`, and it works in airplane mode.
- **Cloud is opt-in.** In setup or Dashboard → Models you can pick **Cloud API** instead: OpenAI, Google Gemini, Claude, Groq or OpenRouter, with your own API key (saved only in `%APPDATA%\Lizi\settings.json`). Then the text Lizi reads from the window you're in, and the notes it condenses for memory, are sent to that provider over https. Voice and the memory database stay on your PC, and password manager, banking and sign-in windows are never sent.
- **Screenshots stay in memory** and are discarded after OCR. Audio is never saved.
- **Nothing happens without Tab.** Dangerous terminal commands (`rm -rf`, `format`, `del /s`…) can't be approved.
- **Tasks use a fixed set of safe tools**: no shell commands, at most 6 steps, paths only inside your user folder, and files are **never overwritten or deleted**.
- **Memory** (`%APPDATA%\Lizi\memory.db`) skips password managers, banking/UPI apps and private windows, and replaces long numbers (OTPs, phones, cards) with `[number]`. You can turn it off or clear it in the Dashboard.

**Proving it in the demo** (with a local engine): turn on airplane mode and run every task, then check Resource Monitor → Network (no traffic from `lizi.exe` or `ollama.exe`). `netstat -ano | findstr 11434` shows Ollama listening on `127.0.0.1` only.

## Speed (target: under 1.5 s)

Measured on an RTX 3050 6 GB laptop with `qwen3:1.7b`: reply drafts take **≈1.0–1.1 s** end to end. PDF tables take **≈0.3 s**, because no model is used. Every run is logged to `metrics.csv` next to the exe and charted in the Dashboard.

What keeps it fast:
- One small model is kept loaded in GPU memory and warmed up at launch.
- Terminals are cropped to the bottom of the window before OCR.
- Prompts ask for short JSON answers.
- Memory is saved in the background.

## Settings

Settings are saved to `%APPDATA%\Lizi\settings.json` and applied live, with no restart. Environment variables override them (handy for benchmarks):

```powershell
$env:LIZI_TEXT_MODEL="qwen3-vl:4b-instruct"   # smarter, ~1.7 s on a 3050
$env:LIZI_LLM_URL="http://127.0.0.1:1234/v1"  # override the engine address
$env:LIZI_GLASS_ALPHA="170"                   # more see-through island
$env:LIZI_DEMO="reply"                        # preview the UI without a model:
                                              # command, table, reply, voice, task, notice, listening, working, banner, error
```

## Code map

```
src/
  main.rs        startup: tray, hotkeys, warm-up, settings watcher
  pipeline.rs    hotkey → capture → OCR → route → memory → model → island (with timings)
  router.rs      rule-based task detection (app name + keywords)
  tasks.rs       one function per task
  chat.rs        rebuilds chat bubbles from OCR to reply to the latest message
  table.rs       OCR word boxes → table rows (no model)
  agent.rs       task agent: safe tools, plan parsing, path checks, execution
  memory.rs      local memory: SQLite FTS5 + embeddings, recall and remember
  llm.rs         AI engine client: Ollama or OpenAI-compatible (chat, models, embeddings, pull)
  onboarding.rs  first-run setup wizard (lizi.exe --onboarding)
  stt.rs         whisper.cpp client and auto-start
  audio.rs       microphone → 16 kHz WAV
  safety.rs      blocked terminal commands
  actions.rs     paste / run / save xlsx / copy (on approve only)
  ui.rs          the island (egui)
  dashboard.rs   Dashboard window (lizi.exe --dashboard)
  kit.rs         Rust/UI-style components for egui: Button, Card, Switch, Tabs, Badge, Kbd
  theme.rs       colours from the website (Night / Day)
  settings.rs    settings.json load/save and live reload
  platform/win.rs  Win32 + WinRT: hotkeys, capture, OCR, focus, key input
```

Run `cargo test` for the unit tests: router, safety, tables, chat parsing, memory, the task agent and hotkeys.

## Known limits

- Some apps running as Administrator won't accept pasted keys from a normal app. Run Lizi as admin for those.
- Table extraction works best with clear column gaps. Zoom the PDF to about 100–125%.
- If replies pick the wrong messages in WhatsApp Web, adjust **Dashboard → Appearance → chat list width**.
