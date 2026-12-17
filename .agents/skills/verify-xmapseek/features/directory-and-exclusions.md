# Directory and exclusions

Directory and exclusion management lets a user add, toggle, rescan, or remove monitored XMind directories and exclude or restore specific subdirectories or individual mind maps without deleting source files.

## Sub-features

- `dir-add-remove` adds a workspace directory by path/alias and removes it with two-step confirmation.
- `dir-toggle-rescan` enables/disables a directory via switch and triggers manual rescan.
- `excl-capsule` excludes a subdirectory by right-clicking its scope capsule.
- `excl-row` excludes a specific file or subdirectory by right-clicking a search result row.
- `excl-restore` restores an excluded item from either the `已屏蔽` scope popup or the Settings `已屏蔽目录与文件` list.

## How to get to it (user POV)

- Click `目录与选项（Ctrl+,）` (or press `Ctrl+,`) to open Settings on the `目录与屏蔽` tab.
- Right-click a subdirectory capsule (`架构设计`) in the scope bar and choose `屏蔽「…」目录`.
- Right-click a search result row and choose `屏蔽此导图（…）` or `屏蔽「…」目录`.
- Click `已屏蔽` in the scope bar or open Settings `目录与屏蔽` and click `恢复`.

## Driving it with verify_ui.py

Preconditions:

- Baseline seeded state (`工作导图` directory active, no exclusions).

- **Context-menu exclude capsule.** Right-click `page.get_by_role("button", name=/架构设计/)` in `检索范围`. A `role="menu"` appears with `role="menuitem"` `屏蔽「架构设计」目录`; clicking it removes `架构设计` from active capsules, adds `已屏蔽 1` button, and shows a toast.
- **Verify exclusion takes effect.** Search `swdt` in `搜索思维导图`. Result shows `没找到「swdt」` because `XMapSeek架构.xmind` resides under excluded `架构设计`.
- **Restore exclusion.** Click `page.get_by_role("button", name=/已屏蔽/)` to open `page.get_by_role("dialog", name="恢复已屏蔽项目")`, then click `get_by_role("button", name="恢复")`. The `架构设计` capsule returns and searching `swdt` finds `思维导图节点展平` again.
- **Add and remove directory.** Open Settings (`目录与选项（Ctrl+,）`), fill `C:/Temp/VerifyMaps` into `get_by_role("textbox", name="目录路径")` and `临时测试` into `get_by_role("textbox", name="目录别名")`, then click `get_by_role("button", name="添加")`. `临时测试` appears in the directory list. Click `get_by_role("button", name="移除目录")` for `临时测试` and confirm with `get_by_role("button", name="确认移除")`; `临时测试` disappears cleanly.

## Gotchas

- `根目录文件` (`subdir === ''`) cannot be excluded as a directory; right-clicking it intentionally does not open a context menu.
- Removing a directory requires clicking `移除目录` then `确认移除` (inline two-step confirmation, never `window.confirm`).
- Always restore exclusions created during verification so subsequent test steps see the full seeded corpus.
