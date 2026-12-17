# Settings and semantic

Settings and semantic controls let a user configure the global shortcut, toggle auto-locate and auto-hide behaviors, and switch semantic retrieval providers (Off, local ONNX models, local Ollama, or OpenAI-compatible HTTPS endpoints with explicit consent and write-only API key).

## Sub-features

- `prefs-switches` toggles `打开时定位到枝杈` and `用完自动收起`, dynamically updating the primary action button label.
- `prefs-version` displays `v0.1.0 · xms.ipc 1.0.0` and current hotkey in the footer summary.
- `semantic-onnx` switches provider to `本地模型`, renders `fast`/`precise` model cards and mirror source selector, and supports mock download/activate.
- `semantic-ollama` switches provider to `Ollama` and exposes loopback URL/model inputs and `保存并测试`.
- `semantic-openai` switches provider to `OpenAI`, requires `确认向云端接口发送节点文本` switch before enabling, and manages write-only API key status (`钥匙串已存` / `未配置密钥`).

## How to get to it (user POV)

- Click `目录与选项（Ctrl+,）` or press `Ctrl+,` to open `设置与管理`, then switch tabs (`目录与屏蔽`, `快捷键与选项`, `语义检索`).
- Toggle `role="switch"` controls in `快捷键与选项` or `语义检索`.
- Switch `语义提供方` between `关闭`, `本地模型`, `Ollama`, and `OpenAI`.

## Driving it with verify_ui.py

Preconditions:

- App is open on `http://127.0.0.1:4173` with search query cleared or active.

- **Toggle locate switch.** Open Settings (`目录与选项（Ctrl+,）`), select `get_by_role("radio", name="快捷键与选项")`, and click `get_by_role("switch", name="打开时定位到枝杈")`. Switch `aria-checked` changes from `"false"` to `"true"`, and the ActionBar primary button label updates from `在 XMind 打开` to `打开并定位`. Toggle it back to `"false"` before leaving.
- **Inspect version & status.** Verify `设置与管理` footer displays `xms.ipc 1.0.0`.
- **Switch semantic providers.** Select `get_by_role("radio", name="语义检索")`. Click `本地模型` (`get_by_role("radio", name="本地模型")`) and verify `fast`/`precise` tier cards (`轻量极速`, `高精度多语`) and mirror segmented selector render with zero overflow.
- **Verify OpenAI consent & write-only key guard.** Click `get_by_role("radio", name="OpenAI")`, verify `确认向云端接口发送节点文本` switch defaults to `"false"`, click `启用接口` without consent, and verify an error toast (`需要先确认`) appears. Next, toggle consent on, fill a dummy test string into password field, click `存入` -> `钥匙串已存` appears -> click `清除` -> reverts to `未配置密钥`.
- **Restore baseline Off.** Click `get_by_role("radio", name="关闭")` and close Settings with `Escape`.

## Gotchas

- Never put real API keys into verification scripts; use a clearly synthetic placeholder such as `sk-mock-verify-only` in `mockIpc` mode only, and clear it immediately.
- Pressing `Escape` while Settings is open closes the Settings popover first without clearing the search query (layered Escape contract).
- `SettingsPopover` has max-height `78vh` and internal scroll; verify at both `960x640` and `640x640` that no horizontal scrollbar (`scrollWidth > clientWidth`) appears.
