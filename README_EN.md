<p align="center">
  <img src="docs/assets/xmapseek-icon.png" alt="XMapSeek icon" width="96">
</p>

<h1 align="center">XMapSeek</h1>

<p align="center">
  <strong>Local-first XMind branch search, built for a three-second lookup</strong><br>
  Not another mind-map editor. Just the fastest route back to the right branch.
</p>

<p align="center">
  <a href="README.md">简体中文</a> | <strong>English</strong>
</p>

<p align="center">
  <a href="https://github.com/poususer/XMapSeek/actions/workflows/ci.yml"><img src="https://github.com/poususer/XMapSeek/actions/workflows/ci.yml/badge.svg" alt="GitHub Actions CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-e2491d.svg" alt="License: MIT"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%2F%2011-2b2118.svg" alt="Windows 10/11">
  <img src="https://img.shields.io/badge/Tauri-2-24c8db.svg" alt="Tauri 2">
  <img src="https://img.shields.io/badge/Rust-stable-000000.svg" alt="Rust">
</p>

## At a Glance

<p align="center">
  <a href="docs/assets/preview-main.png"><img src="docs/assets/preview-main.png" alt="XMapSeek main search view with highlighted matches and a tree-context preview" width="100%"></a>
</p>

<p align="center"><sub>Search with highlighted matches and local branch context</sub></p>

<table>
  <tr>
    <td width="50%" align="center">
      <a href="docs/assets/preview-context-menu.png"><img src="docs/assets/preview-context-menu.png" alt="XMapSeek context menu with Open and Locate, Copy, and Filter and Exclude groups" width="100%"></a><br>
      <sub>A task-grouped context menu</sub>
    </td>
    <td width="50%" align="center">
      <a href="docs/assets/preview-settings.png"><img src="docs/assets/preview-settings.png" alt="XMapSeek compact settings popover for shortcuts and preferences" width="100%"></a><br>
      <sub>Compact settings for shortcuts and behavior</sub>
    </td>
  </tr>
</table>

> All screenshots use the repository's local mock corpus. They contain no real notes, personal paths, or user data.

## Why XMapSeek

XMind is excellent at unfolding ideas. It is not designed to help you find half a sentence you wrote last week across dozens or hundreds of `.xmind` files.

XMapSeek does not try to replace XMind. It lives quietly in the system tray and puts a single search field in front of you when you press `Alt+Space`. Type in Chinese, English, pinyin, or initials. See ranked matches on the left and their place in the mind map on the right. Open or copy the result, then get back to what you were doing.

It focuses on two things: **finding the right node faster**, and **making a found node immediately useful**.

## Highlights

- **A three-second in-and-out workflow**: global hotkey, search-as-you-type, and keyboard-first actions. No dashboard, no rebuilt mind-map editor.
- **Four-layer hybrid retrieval**: exact matches, substrings across titles, labels, and notes, full pinyin and initials, plus optional semantic recall. Hybrid mode combines channels with RRF (`k = 60`) and degrades to keyword search when semantics are unavailable, still building, or timed out.
- **Context before action**: inspect a local branch of ancestors → focus → children → siblings, or switch to a read-only full outline. Copy the entire branch as Markdown in one action.
- **Tray-resident and keyboard-first**: `↑/↓` to move, click to lock selection, `Enter` to open, `Ctrl+Enter` to copy, `Alt+1..9` to open a result directly, and a grouped context menu for everything else.
- **Privacy boundaries that are local-first**: semantic search is off by default and the default setup makes no network requests. Local ONNX and loopback Ollama need no cloud consent; any cloud request requires explicit approval.

## Download and Quick Start

### Published Builds

Check [GitHub Releases](https://github.com/poususer/XMapSeek/releases) for published versions. When a Windows release is available, download the portable **`xmapseek.exe`**; no installer is required. After launch, add one or more XMind directories in settings. If no release is available yet, follow the source-build steps below.

Search, branch preview, and Markdown copy do not require XMind to be running. Opening a file in XMind or locating a topic requires XMind Desktop to be installed locally.

### Build from Source

Prerequisites:

- Windows 10 / 11
- Microsoft Edge WebView2 Runtime (usually included on Windows 11)
- Node.js 20+
- Rust stable
- Git

```powershell
git clone https://github.com/poususer/XMapSeek.git
cd XMapSeek
npm install
npm run build
cargo build --manifest-path src-tauri/Cargo.toml --release --features tauri/custom-protocol
```

The executable is written to:

```text
src-tauri\target\release\xmapseek.exe
```

## Keyboard and Interaction

| Action | Behavior |
| --- | --- |
| `Alt+Space` | Globally show or hide the window; the hotkey is configurable |
| Start typing | Search Chinese, English, full pinyin, or initials; switch between `Hybrid`, `Exact`, and `Semantic` modes |
| `↑` / `↓` | Move through results; `PageUp` / `PageDown` move five rows at a time |
| Click a result | Lock selection and update the branch preview |
| Double-click / `Enter` | Open in XMind; when “Locate branch on open” is enabled, also locate the topic |
| `Ctrl+Enter` | Copy the selected branch as Markdown |
| `Alt+1..9` | Open the first through ninth result directly |
| Right-click a result | Open three groups: **Open and Locate**, **Copy**, and **Filter and Exclude** (items depend on the result) |
| `Ctrl+,` | Open or close the settings popover |
| `Esc` | Exit one layer at a time: context menu, settings, then query and scope. It does **not** hide the window by default |

Closing the window sends XMapSeek to the system tray. Use the tray icon or the global shortcut to bring it back. Launching a second instance focuses the existing one.

## Optional Semantic Backends

Semantic search is off by default. Enable it only when keyword search cannot express your intent. You can always switch back to `Exact` or keep `Hybrid` at the top of the window.

| Option | Where It Runs | Models and Behavior | Data Boundary |
| --- | --- | --- | --- |
| **Built-in ONNX** | Fully local | `bge-small-zh-v1.5`: fast, 512-dimensional, about 24 MB; `multilingual-e5-base`: precise and multilingual, 768-dimensional, about 295 MB | Downloads are user-initiated and support mirrors, resume, SHA-256 verification, and a trial load. Once installed, inference makes no outbound requests |
| **Local Ollama** | Loopback only | Default model name `nomic-embed-text`; endpoint and model are configurable | Only loopback addresses are accepted. Node text is never sent to a LAN or public endpoint |
| **OpenAI-compatible API** | Custom HTTPS endpoint (HTTP is allowed for loopback) | Works with compatible `/embeddings` endpoints and any named embedding model | Requires explicit consent. Sends only file names and plain node text (sheet/ancestor titles, notes, and labels), never local paths or the original `.xmind`. The API key is stored in the OS credential vault. Revoking consent stops the worker and aborts in-flight embedding and connection-test requests |

Model downloads are always user-initiated. You can select automatic source selection, the official Hugging Face source, a mirror, or ModelScope. Hybrid search combines keyword and semantic candidates with RRF. If either channel is unavailable, keyword results are still returned instead of failing the search.

## Privacy by Default

- **Zero network by default**: semantic providers start in `Off`; keyword and pinyin search work without any network access.
- **Explicit directory scope**: XMapSeek scans only directories you add, read-only, and never writes back to `.xmind` files. Individual maps or subdirectories can be excluded and restored.
- **Local models come first**: ONNX inference runs in-process; Ollama accepts loopback addresses only.
- **Cloud access is consent-bound and revocable**: OpenAI-compatible embeddings require explicit approval; revoking consent cancels in-flight requests immediately rather than merely changing a flag.
- **Credentials stay out of app data**: API keys go to the OS credential manager/keychain, are write-only in the UI, and never enter SQLite or logs. Logs redact tokens, sensitive key-value pairs, and absolute paths.
- **Minimal outbound content**: cloud embedding sends only the file name and plain node text needed to compute vectors. Local paths, original mind-map files, and attachments are not uploaded.

## Architecture

```mermaid
flowchart LR
    UI["Tauri 2 window · React UI"] --> IPC["versioned IPC commands"]
    TRAY["system tray · global hotkey"] --> UI
    IPC --> INDEX["directory watcher · XMind parser · SQLite index"]
    INDEX --> LEX["exact / substring / labels / notes / pinyin"]
    INDEX --> VEC["optional semantic vectors"]
    ONNX["built-in ONNX models"] --> VEC
    OLLAMA["local Ollama (loopback)"] --> VEC
    CLOUD["OpenAI-compatible API (explicit consent)"] --> VEC
    LEX --> RRF["hybrid mode: RRF (k = 60)"]
    VEC --> RRF
    LEX --> VIEW["branch preview · full outline · Markdown"]
    RRF --> VIEW
    VIEW --> ACT["XMind locate · file manager · clipboard"]
```

The frontend renders UI and interaction only, while filesystem access, SQLite, networking, and simulated input stay behind Rust/Tauri and a versioned `xms.ipc` contract. Clipboard behavior is split by content: branch Markdown copy runs through the Tauri IPC command `copy_branch_markdown` and is rendered and written on the Rust side; plain-text context-menu copies for titles, breadcrumbs, and file paths are handled by `src/utils/clipboard.ts` in the frontend.

## Documentation and Contributing

- [Contributing guide](CONTRIBUTING.md): development setup, local preview, test matrix, and pull-request expectations
- [Visual and interaction baseline](docs/design-main.md): ink-and-cinnabar tokens, shared controls, and regression guardrails
- [Issue templates](https://github.com/poususer/XMapSeek/issues/new/choose): bug reports and feature requests
- [Chinese README](README.md)

Focused, testable improvements are welcome. For changes to UI behavior, search semantics, data boundaries, or security policy, explain the trade-offs and include verification evidence in the pull request.

## License

Released under the [MIT License](LICENSE), Copyright (c) 2026 poususer.
