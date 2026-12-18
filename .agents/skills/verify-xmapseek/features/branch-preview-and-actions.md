# Branch preview and actions

Branch preview lets a user inspect the selected topic in context—either as a local ancestor-focus-children-siblings branch tree or a full-map read-only outline—and copy the branch as Markdown or open the source XMind file.

## Sub-features

- `preview-navigate` moves selection across result rows with `ArrowDown`/`ArrowUp` or left-click (hover highlights without stealing focus).
- `preview-local` shows ancestor trail, focus node (labels and notes), child topics, and siblings.
- `preview-outline` toggles to `整图大纲` and highlights the focused node across sheets.
- `action-inline` shows floating mini `复制分支` and `在 XMind 打开` icon buttons on hovered/selected rows without shifting title layout.
- `action-context-menu` opens a 3-group viewport-clamped context menu (`打开与定位`, `多格式复制`, `筛选与屏蔽`) on row right-click.
- `action-copy` copies the selected branch as indented Markdown (`复制分支` or `Ctrl+Enter`) and records recent search.
- `action-open` triggers `在 XMind 打开` / `打开并定位` (`Enter`, double-click, or click) and keeps window open by default.

## How to get to it (user POV)

- Press `ArrowDown` / `ArrowUp` or click any row in the result list (`检索结果`).
- Toggle `局部枝杈` / `整图大纲` in the `预览视图` segmented control on the right panel.
- Click `复制分支` or press `Ctrl+Enter` to copy branch Markdown.
- Click `在 XMind 打开` (or `打开并定位` when locate is enabled), press `Enter`, or press `Alt+1`..`Alt+9`.

## Driving it with verify_ui.py

Preconditions:

- Search query `检索` is active so at least 2 hits appear in `page.get_by_role("listbox", name="检索结果")`.

- **Select and navigate.** Press `ArrowDown` on the page. The second `role="option"` in `检索结果` acquires `aria-selected="true"`, and `page.get_by_role("complementary", name="枝杈预览")` updates its focus node title to match the selected row.
- **Local branch inspection.** Press `ArrowUp` back to the first hit (`XMapSeek 桌面检索` or `中文检索与拼音索引`). Preview displays `.tr--anc` ancestors, `.tr--focus` labels/notes, `.tr--child` children, and `.siblings` items.
- **Outline view toggle.** Inside `page.get_by_role("radiogroup", name="预览视图")`, click `get_by_role("radio", name="整图大纲")`. Outline renders `.outline__sheet-title` (`系统总览`) and `.outline` nodes; clicking `局部枝杈` restores the local branch tree.
- **Copy branch Markdown.** Click `page.get_by_role("button", name=/复制分支/)` (or press `Control+Enter`). Status toast (`role="status"`) displays `已复制「…」整条分支 · 共 … 个节点`.
- **Open file.** Click `page.get_by_role("button", name=/在 XMind 打开|打开并定位/)`. Status toast displays `已在 XMind 中打开` (or locate feedback when `locateEnabled` is true).
- **Recent query persistence.** Press `Escape` to return to Home. The executed query appears as a recent chip under `最近搜过`.

## Gotchas

- `autoHide` (`用完自动收起`) defaults to `false` (off) so actions keep the window open unless explicitly enabled; in browser preview `inTauri()` is false so `hideWindow()` is a safe no-op.
- Do not rely on `navigator.clipboard` inside headless browser preview: `copy_branch_markdown` executes in Rust in Tauri and returns `{ nodeCount, bytes }` in `mockIpc`.
- Always check `action-open` with `locateEnabled` both off (`在 XMind 打开`) and on (`打开并定位`) if testing settings integration.
