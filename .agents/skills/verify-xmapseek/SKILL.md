---
name: verify-xmapseek
description: "Verify XMapSeek end-to-end: frontend build + headless Edge UI flows (search, scope chips, exclusions, branch/outline preview, actions, settings/semantic, responsive layout & zero bare native controls), Rust engine gates (fmt, clippy, cargo test G1/G3-G10/acceptance_v1), read-only C:\\xmind_doc real corpus smoke (G2), release xmapseek.exe build freshness, and gitleaks secret scan. Use when verifying UI/IPC/parser/search/desktop changes or running pre-release acceptance."
---

# Verify XMapSeek

Scripted end-to-end verification for **XMapSeek** (Tauri 2 desktop app: Rust core engine + SQLite FTS5 + React/Vite frontend).

## Surface & Architecture

- **Primary surface:** Tauri 2 desktop window (`XMapSeek`, default `960x640`, global shortcut `Alt+Space`, tray resident).
- **Web UI preview surface:** Compiled `dist/` served by `vite preview` (`http://127.0.0.1:4173`) backed by `src/lib/ipc.mock.ts` (`createMockIpc()`), which exercises the real React components, keyboard shortcuts, layout CSS (`tokens.css` / `base.css` / `panels.css` / `app.css`), and `xms.ipc 1.0.0` contract types without requiring a live Tauri webview.
- **Rust core & IPC surface:** `src-tauri` integration tests (`acceptance_v1`, `gate_g1`..`gate_g10`, `ipc_contract`) run directly against real ZIP `.xmind` fixtures, bundled SQLite WAL + FTS5, and real IPC command handlers.
- **Real corpus surface:** `gate_g2_real_corpus` reads `C:\xmind_doc` (or `$env:XMS_REAL_CORPUS`) strictly read-only with before/after SHA-256 verification.
- **Isolation:**
  - `vite preview` uses ephemeral browser state and in-memory `mockIpc` — safe to run concurrently on an unused port.
  - Rust tests create isolated temp directories via `temp_workspace(...)` — safe to run concurrently.
  - **Desktop binary (`xmapseek.exe`)** uses `tauri-plugin-single-instance` and the OS user app-data dir (`com.xmapseek.app`). Never double-launch `xmapseek.exe` if a user instance is already running in the system tray.

## Launch

### 1. Build frontend & start isolated preview server (UI verification)

```powershell
npm run build
$proc = Start-Process -FilePath "npx.cmd" -ArgumentList "vite","preview","--host","127.0.0.1","--port","4173","--strictPort" -PassThru -WindowStyle Hidden
```

Ready condition: `Invoke-WebRequest -UseBasicParsing http://127.0.0.1:4173/` returns HTTP `200`, and Playwright headless Edge renders `main[data-testid="xmapseek-shell"]` with home stat `"已收录 2 份导图 · 来自 1 个目录"`.

### 2. Build desktop release binary (for desktop verification)

```powershell
cargo build --manifest-path src-tauri/Cargo.toml --release --features tauri/custom-protocol
```

Ready condition: `src-tauri/target/release/xmapseek.exe` exists and its `LastWriteTime` is newer than `dist/index.html` and `src-tauri/src/**`.

## Doctor

Run this read-only health check before driving the UI or desktop binary:

```powershell
python .agents/skills/verify-xmapseek/scripts/verify_ui.py --doctor --url http://127.0.0.1:4173
```

What `--doctor` checks:
- Preview URL returns HTTP `200` and serves `XMapSeek` HTML (no Vite error overlay).
- `main[data-testid="xmapseek-shell"]` mounts, `get_app_info` handshake succeeds (`versionError` is absent), and `Home` shows seeded directories (`已收录`).
- Desktop release artifact `src-tauri/target/release/xmapseek.exe` freshness relative to `dist/index.html` and `src-tauri/src` (reported in JSON output).
- `C:\xmind_doc` availability (for G2) and `gitleaks` availability.

## Drive

### A. Frontend Unit/Contract & Headless Edge E2E (via `scripts/verify_ui.py`)

```powershell
npm run typecheck
npm run test -- --run
npm run build
python .agents/skills/verify-xmapseek/scripts/verify_ui.py --url http://127.0.0.1:4173 --out-dir "$env:TEMP\xmapseek-verify"
```

`verify_ui.py` drives the real compiled `dist/` in headless Microsoft Edge (`channel="msedge"`) using accessible roles, ARIA labels, and real keyboard/mouse actions across:
1. **Home & Recent:** checks seeded status (`已收录 2 份导图 · 来自 1 个目录`), `scope` chips (`全部`, `架构设计`, `根目录文件`).
2. **Search & Modes:** fills `get_by_role("textbox", name="搜索思维导图")` with `"swdt"` (pinyin initials -> `"思维导图节点展平"`), `"FastAPI"` (notes hit), `"不存在的词xyz"` (empty state `"没找到"`), switches `get_by_role("radiogroup", name="检索模式")` (`混合` / `精确` / `语义`), and tests `Escape` layered clear (keeping shell visible in empty state).
3. **Result Navigation, Click-Lock & Inline Quick Actions:** confirms mouse hover highlights without stealing `aria-selected="true"` or changing `get_by_role("complementary", name="枝杈预览")`, left-click locks selection, inline mini buttons (`复制「…」分支` / `在 XMind 中打开「…」`) act without stealing selection or hiding window, `ArrowDown`/`ArrowUp` moves selection, and `get_by_role("radiogroup", name="预览视图")` switches between `"整图大纲"` and `"局部枝杈"`.
4. **Actions (Copy, Double-Click & Open):** clicks ActionBar `复制分支` (`Ctrl+Enter` shortcut too) and `在 XMind 打开` (plus double-click row), verifying visible toast feedback (`已复制「…」整条分支` / `已在 XMind 中打开`) and recent-query persistence on Home.
5. **Grouped Result Context Menu & Exclusion/Restore:** right-clicks result rows (including near edge at `960x640` and `640x640`) to verify auto-lock selection, 3 menu groups (`打开与定位`, `多格式复制`, `筛选与屏蔽`), viewport clamping (zero clipping), `Esc` close, `在资源管理器中显示文件` mock toast, `复制当前节点标题`, `仅看所属目录的结果`, and capsule/row exclusions + `恢复`.
6. **Settings Popover (3 Tabs):** opens via `目录与选项（Ctrl+,）` (`get_by_role("dialog", name="设置与管理")`), verifies `"目录与屏蔽"` (adds/removes a mock directory cleanly), `"快捷键与选项"` (`"用完自动收起"` defaults OFF `false`, toggles `role="switch"` `"打开时定位到枝杈"` -> ActionBar label updates to `"打开并定位"`, verifies `xms.ipc 1.0.0`), and `"语义检索"` (`关闭` / `本地模型` / `Ollama` / `OpenAI`, verifying cloud consent switch & API key write-only input).
7. **Layout & DOM Hygiene Audit:** checks both `960x640` and narrow `640x640` viewports for `scrollWidth <= clientWidth` (0 horizontal overflow), 0 `console.error`, 0 `pageerror`, 0 failed network requests / HTTP >= 400 / broken `<img>`, and 0 bare native `<select>`, `<input type="checkbox">`, `<input type="radio">`, or unclassed `<button>`.

### B. Rust Engine, IPC & Real Corpus Verification

```powershell
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml --test gate_g2_real_corpus -- --ignored --nocapture
```

### C. Release Binary & Secret Scan

```powershell
cargo build --manifest-path src-tauri/Cargo.toml --release --features tauri/custom-protocol
gitleaks git --no-banner --redact
```

## Evidence (No-Cheating Standards)

- Save all proof artifacts outside the git working tree in `--out-dir` (default `$env:TEMP\xmapseek-verify`) so `git status` remains clean:
  - `report.json`: structured pass/fail assertions, console/network counts, viewport overflow measurements, DOM native-control audit, and exact steps executed.
  - `home.png`, `search-preview.png`, `outline.png`, `settings-semantic.png`, `narrow-640.png`: screenshots proving visual integrity at `960x640` and `640x640`.
  - `aria-snapshot.txt`: accessibility/DOM summary of active controls and results.
- Never bypass UI controls by calling `mockIpc` directly in browser evaluation; drive via Playwright user clicks, typing, right-clicks, and keyboard events.
- Never modify `C:\xmind_doc` or write corpus titles/paths into repository files or logs.
- Verify `gate_g2_real_corpus` prints `SHA-256 unchanged` and `files >= 59`.

## Cleanup

- Stop ONLY the preview process started by this run (`Stop-Process -Id $proc.Id -Force`). Never `Stop-Process -Name node` or kill unrelated Edge windows.
- Keep proof artifacts in `$env:TEMP\xmapseek-verify` (outside the repository). Remove any temporary files inside the repository before committing.
- Verify `git status -sb` shows no untracked scratch artifacts.

## Helpers

- [scripts/verify_ui.py](./scripts/verify_ui.py): self-contained Playwright + headless Edge verification script (`--doctor` and full E2E suite).
- [features/README.md](./features/README.md): maintained Feature Map covering all user-facing journeys.
