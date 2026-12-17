# Search and highlight

Search lets a user immediately type Chinese, English, full pinyin, or pinyin initials to find matching mind-map topics with pure-text highlights, filter by top-level directory capsules, and step back cleanly with Escape.

## Sub-features

- `search-home` renders the standby Home page with indexed file count and capability chips before typing.
- `search-pinyin` matches topics via pinyin initials (`swdt` -> `思维导图节点展平`) and full pinyin.
- `search-notes` matches words inside topic notes (`FastAPI`) and displays the snippet row.
- `search-mode` switches between `混合`, `精确`, and `语义` retrieval modes via the mode segmented control.
- `search-scope` filters hits using top-level directory capsules (`全部`, `架构设计`, `根目录文件`).
- `search-empty-clear` shows the no-result state for unmatched queries and clears query/scope cleanly with `Escape`.

## How to get to it (user POV)

- Launch XMapSeek; focus starts inside the search box (`搜索思维导图`).
- Click a recent-search chip on the Home screen to re-run that query.
- Click a scope capsule (`架构设计`, `根目录文件`, `全部`) under the search bar.
- Click `混合` / `精确` / `语义` in the `检索模式` control.
- Click `清空（Esc）` or press `Escape` to clear query and scope.

## Driving it with verify_ui.py

Preconditions:

- `http://127.0.0.1:4173` serves the compiled `dist/` build and `verify_ui.py --doctor` passes.
- Default seeded workspace has 2 files across `架构设计` and `根目录文件`.

- **Standby Home.** Open `http://127.0.0.1:4173`. `page.get_by_role("heading", name="敲几个字，直达那根枝杈")` and `"已收录 2 份导图 · 来自 1 个目录"` are visible; `page.get_by_role("textbox", name="搜索思维导图")` is focused.
- **Pinyin initials match.** Fill `swdt` into `page.get_by_role("textbox", name="搜索思维导图")`. `page.get_by_role("listbox", name="检索结果")` shows `思维导图节点展平` with breadcrumb `架构设计` and match tag `首字母`.
- **Notes substring match.** Fill `FastAPI` into `page.get_by_role("textbox", name="搜索思维导图")`. The matching row shows snippet text containing `FastAPI` highlighted via `<mark class="hl">`.
- **Mode switch.** Inside `page.get_by_role("radiogroup", name="检索模式")`, click `get_by_role("radio", name="精确")`, then back to `get_by_role("radio", name="混合")`. Footer displays hit count and latency (`共 … 处命中 · … 毫秒`) when semantic is off (no intrusive warning).
- **Scope capsule filter.** Search `笔记` or `检索`, then click `page.get_by_role("button", name=/根目录文件/)` inside `page.get_by_role("group", name="检索范围")`. Only `读书笔记` hits remain; clicking `page.get_by_role("button", name="全部")` restores all hits.
- **Empty state & Escape.** Fill `不存在的关键词xyz`. Heading `没找到「不存在的关键词xyz」` appears; pressing `Escape` clears the query and returns to Home.

## Gotchas

- `useSearch` debounces queries; wait for the `listbox` or `没找到` heading rather than asserting immediately after `fill()`.
- In `ScopeChips`, capsules only render when at least 2 usable capsules exist or at least 1 exclusion exists.
- Never assert raw `innerHTML` for `<mark>`; highlights are rendered as React `<mark class="hl">` spans via `splitByRanges` without `dangerouslySetInnerHTML`.
