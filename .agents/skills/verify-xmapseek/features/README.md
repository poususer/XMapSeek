# XMapSeek verification map

This directory is the maintained source for verifying the user-facing behavior of XMapSeek. Read this index before driving the app, then follow the matching feature recipe.

## Baseline preconditions

- Build the frontend (`npm run build`) and launch `vite preview --host 127.0.0.1 --port 4173 --strictPort`.
- Verify `python .agents/skills/verify-xmapseek/scripts/verify_ui.py --doctor --url http://127.0.0.1:4173` reports `ok: true`.
- Mock IPC seeds directory `工作导图` with `XMapSeek架构.xmind` (subdir `架构设计`, 4 topics including `思维导图节点展平`, `FastAPI`) and `读书笔记.xmind` (root file, 1 topic).
- For Rust/IPC/real-corpus verification, run `cargo test --manifest-path src-tauri/Cargo.toml` and `gate_g2_real_corpus -- --ignored --nocapture` against read-only `C:\xmind_doc`.
- Never launch a second `xmapseek.exe` if a tray instance is already active (`tauri-plugin-single-instance`).

## Driving conventions

- Prefer ARIA roles and accessible names (`get_by_role`, `aria-label`) over CSS classes or DOM index.
- Treat every command and label literally. Keep quoted accessible names unchanged.
- Drive UI journeys via `python .agents/skills/verify-xmapseek/scripts/verify_ui.py --url http://127.0.0.1:4173 --out-dir "$env:TEMP\xmapseek-verify"`.
- Store screenshots and JSON/ARIA proof artifacts under `$env:TEMP\xmapseek-verify` (never inside the git repository).
- Restore any mock exclusion or setting state at the end of a mutation journey, and never write to `C:\xmind_doc`.

## Proof and skip reporting

- Capture both user actions and resulting observable state (list items, preview tree, toast text, ARIA state, screenshots).
- Verify zero `console.error`, zero `pageerror`, zero failed/404 network responses, zero horizontal overflow (`960x640` and `640x640`), and zero bare native controls (`<select>`, `<input type="checkbox|radio">`, unclassed `<button>`, `alert`/`confirm`/`prompt`).
- Report desktop-only behaviors that require an active OS tray/XMind window (global `Alt+Space` OS hook, real XMind `Ctrl+F` foreground window paste) explicitly if skipped in headless mode; never claim headless Edge verified an OS window hook.

## Feature entry contract

Each feature file starts with an H1 title and one paragraph describing the user-visible behavior, followed by exactly four H2 sections in order:

1. `Sub-features` lists short IDs with one line per behavior.
2. `How to get to it (user POV)` lists every user entry point.
3. `Driving it with <harness>` starts with `Preconditions:` and pairs each action with an exact command and observable result.
4. `Gotchas` lists traps that can invalidate or confuse a verification run.

## Features

- [Search and highlight](./search-and-highlight.md) covers standby Home state, Chinese/English/pinyin/initials matching, mode switching, scope chip filtering, empty state, and Escape clearing.
- [Branch preview and actions](./branch-preview-and-actions.md) covers result selection, local branch tree, full outline mode, Markdown copy, and open-and-locate actions.
- [Directory and exclusions](./directory-and-exclusions.md) covers adding/removing directories, context-menu excluding on capsules/rows, and restoring excluded items.
- [Settings and semantic](./settings-and-semantic.md) covers hotkey/locate/auto-hide switches and semantic providers (Off, ONNX, Ollama, OpenAI with consent & keychain).
- [Desktop and real corpus](./desktop-and-real-corpus.md) covers Rust gate suites G1–G10, read-only `C:\xmind_doc` corpus smoke, release binary freshness, and secret scan.
