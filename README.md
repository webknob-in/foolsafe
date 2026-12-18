<div align="center">

# foolsafe

**A private, local-first AI desktop copilot that stays off screen shares.**

Built with **Tauri v2, Rust and Svelte 5**. It floats over your apps, stays hidden on Zoom, Google Meet, Microsoft Teams, Discord and OBS, listens to your mic and call audio, reads your screen in milliseconds, and streams answers with code you can auto-type into your editor.

<p>
  <a href="https://github.com/webknob-in/foolsafe/releases/latest"><img src="https://img.shields.io/github/v/release/webknob-in/foolsafe?style=for-the-badge&label=Latest&color=111111&labelColor=000000" alt="Latest release" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-111111?style=for-the-badge&labelColor=000000" alt="MIT License" /></a>
  <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-111111?style=for-the-badge&labelColor=000000" alt="Platform Windows x64" />
</p>

<a href="#download"><b>Download</b></a> &nbsp;|&nbsp;
<a href="#keyboard-shortcuts"><b>Shortcuts</b></a> &nbsp;|&nbsp;
<a href="#build-from-source"><b>Build From Source</b></a> &nbsp;|&nbsp;
<a href="#releases-and-updates"><b>Releases & Updates</b></a> &nbsp;|&nbsp;
<a href="CONTRIBUTING.md"><b>Contributing</b></a>

</div>

---

## What It Is

foolsafe is a free, open-source AI sidekick for coding interviews, live debugging, meetings and everyday dev work. It needs no account and sends no telemetry. API keys are stored in **Windows Credential Manager**, chats stay on your own drive until you delete them, and prompts go straight from your PC to the AI provider you pick, or stay fully offline with Ollama and local Whisper.

---

## Features

- **Hidden on screen share, never steals focus.** Uses Windows capture exclusion (`WDA_EXCLUDEFROMCAPTURE`) and non-activating windows (`WS_EX_NOACTIVATE`), so browsers don't fire "tab switched" alerts.
- **Fast answers.** Groq (`openai/gpt-oss-120b` at low reasoning effort) or Gemini 2.5 Flash with thinking off, with automatic failover across Gemini, Groq, OpenRouter, OpenAI, Claude, Ollama and custom OpenAI-compatible routes. Image requests go to each route's vision model.
- **Snap, Snip and Live Watch.** `Ctrl+Shift+S` captures the monitor under your cursor; `Ctrl+Shift+A` freezes the screen and lets you drag a region. Windows OCR reads text in milliseconds, with a vision fallback for diagrams.
- **Live voice.** Mic and speaker audio are captured separately so speaker labels stay correct. Engines: **Deepgram Flux** (real-time turn detection), **Gemini Live**, local **Whisper** (offline, free) and Groq Whisper.
- **Auto-answer the interviewer (optional).** When the other side finishes a question, the answer starts without a click. With Deepgram Flux it starts on an early end-of-turn guess and is dropped if they keep talking.
- **Code sidebar and auto-type.** In the DSA and Web Dev modes, code moves to a sidebar without comments. Auto-Type types it in with a countdown and Play, Pause and End controls; Tap-to-Type (experimental) types one character per key press.
- **Saved chats.** Every Snap, Snip, voice turn, dropped file and follow-up lands in the open chat. Switch chats with `< >`.
- **Signed in-app updates.** Checks GitHub releases of this repository after startup and verifies every update with this project's Minisign key.

---

## Download

| Platform | Installer | Notes |
| :--- | :--- | :--- |
| **Windows 10 / 11 (x64)** | [foolsafe Setup `.exe`](https://github.com/webknob-in/foolsafe/releases/latest) | NSIS installer, per-user (no admin prompt). Installs WebView2 if missing. Needs a CPU with AVX2. |

> **Windows SmartScreen:** the installer is not Authenticode-signed yet, so Windows shows *"Windows protected your PC"*. Click **More info**, then **Run anyway**. Each release lists the installer's SHA-256 so you can check it with `Get-FileHash`.

---

## Quick Flow

1. **Setup:** the first launch opens onboarding. Check that the overlay is hidden on screen share, add an AI key (Gemini, Groq, OpenRouter, OpenAI, Claude, or local Ollama) and press **Test**, then pick a voice engine.
2. **Snap (`Ctrl+Shift+S`) or Snip (`Ctrl+Shift+A`):** the answer box opens and streams the explanation, with code in the sidebar in the coding modes.
3. **Voice (`Alt+R`):** live captions for both sides; press **Answer** on a question, or turn on auto-answer in Settings.
4. **Follow up:** type or speak in the answer box; everything stays in the open chat.
5. **Type:** press **Type** and steer with Play, Pause and End (or `Esc`). Typing waits while you hold `Ctrl`, `Alt` or `Win`.

---

## Keyboard Shortcuts

| Action | Shortcut | Description |
| :--- | :--- | :--- |
| **Snap Screen** | `Ctrl + Shift + S` | Capture the monitor under your cursor and solve |
| **Snip Area** | `Ctrl + Shift + A` | Freeze the screen and drag a region to solve |
| **Toggle Voice** | `Alt + R` | Start or stop mic and speaker transcription |
| **Open / Focus Chat** | `Ctrl + Shift + C` | Open the answer box and focus the follow-up input |
| **Click-Through Mode** | `Alt + A` | Let clicks pass through the toolbar and answer box |
| **Show / Hide Overlay** | `Ctrl + Shift + V` | Hide or restore all foolsafe windows |
| **Preferences** | `Ctrl + ,` | Open or close Preferences |
| **Panic Clear** | `Ctrl + Alt + Q` | Hide everything, stop audio, typing and Auto-Watch, and clear the session |
| **Stop Action** | `Esc` | Stop Auto-Type or Tap-to-Type, or cancel a snip |

---

## Build From Source

### Prerequisites (Windows 10 / 11 x64)

- **Node.js 22+** and **npm**
- **Rust (`stable-x86_64-pc-windows-msvc`)** via [rustup.rs](https://rustup.rs)
- **Visual Studio 2022 Build Tools** (Desktop development with C++, Windows SDK, CMake, Ninja)
- **LLVM `libclang.dll`** for `whisper-rs-sys` bindgen. Set `$env:LIBCLANG_PATH` to the folder that contains it.

### Checks and dev mode

```powershell
git clone https://github.com/webknob-in/foolsafe.git
cd foolsafe
npm ci

npm run check
npm test

cd src-tauri
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
cd ..

npm run tauri dev
```

### Local installer

Release builds also produce signed updater files, which need the private signing key. To build an installer without it:

```powershell
npx tauri build --bundles nsis -c '{"bundle":{"createUpdaterArtifacts":false}}'
```

The installer is written to `src-tauri/target/release/bundle/nsis/foolsafe_<version>_x64-setup.exe`.

---

## Releases and Updates

The app checks `https://github.com/webknob-in/foolsafe/releases/latest/download/latest.json` and only installs files signed with the key in `src-tauri/tauri.conf.json` (`plugins.updater.pubkey`).

To publish a release:

1. Add two repository secrets: `TAURI_SIGNING_PRIVATE_KEY` (the contents of the private key file) and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` (empty if the key has no password).
2. Raise the version in `package.json`, `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json`. The updater only offers versions higher than the installed one.
3. Push a tag such as `v0.1.0`. The **Release Windows** workflow builds the installer, signs it, writes `latest.json`, and publishes the GitHub release.

Keep the private key out of the repository. Anyone who has it and can upload releases can push an update to every user.

---

## Contributing & Security

- Read [CONTRIBUTING.md](CONTRIBUTING.md) first and keep each PR to one bug or feature. Follow [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
- Report security issues privately as described in [SECURITY.md](SECURITY.md).

---

## Privacy & Ethics

foolsafe collects no analytics and needs no account. Audio capture, voice detection, local Whisper, Windows OCR, chats (`chats.json`) and settings (`settings.json`) stay on your disk. Cloud engines (AI providers, Deepgram, Gemini Live, Groq Whisper) receive only what you send them, with your own keys.

foolsafe is meant for learning, interview practice and personal productivity. You are responsible for following the rules of any platform, employer or assessment you take part in.

---

## License

Released under the [MIT License](LICENSE).

## Acknowledgments

- [Tauri v2](https://tauri.app/), [whisper.cpp](https://github.com/ggerganov/whisper.cpp) and [whisper-rs](https://codeberg.org/tazz4843/whisper-rs) for the native core and offline speech
- Google Gemini, Groq, Deepgram, OpenRouter, OpenAI, Anthropic and Ollama for inference and speech backends
- [Vysper by varun-singhh](https://github.com/varun-singhh/Vysper) for early UI and stealth inspiration
