# XMapSeek 品牌调性母版（docs/design-main.md）

> 依据 `C:\harness\docs\standards\frontend-gate.md` 第 3 节沉淀。仅约束品牌气质、基础色板/字体/材质变量、公共基础控件入口与客观防丑底线；不锁死后续页面布局骨架、动效曲线或创意空间。

## 1. 气质北极星
- **世界观**：**「墨 × 朱砂」**——暖调纸墨桌面速查工具，3 秒呼出、边敲边搜、用完即走。
- **主次原则**：大面积留白由宣纸白 / 暗炭墨承托，仅以一抹朱砂红标注焦点、命中高亮与主动作；不往主屏堆砌低频设置或装饰性仪表盘。
- **交互质感**：键盘流优先（`↑↓` / `Enter` / `Ctrl+Enter` / `Alt+1..9` / `Esc` 逐层退出），动效干脆克制，尊重系统 `prefers-reduced-motion: reduce`。

## 2. 色板、字体与材质变量（`src/styles/tokens.css`）
自动跟随系统 `color-scheme: light dark` 切换：

| 语义分类 | 变量名 | 浅色纸墨 | 深色暗墨 |
|---|---|---|---|
| 背景与层阶 | `--bg` / `--panel` / `--raised` / `--sunken` | `#f4efe6` / `#fffcf6` / `#ffffff` / `#f6f0e5` | `#0f0c0a` / `#1a1511` / `#241d18` / `#15110e` |
| 边框与分隔 | `--line` / `--line-strong` | `rgba(70, 48, 24, 0.1 / 0.18)` | `rgba(255, 232, 205, 0.08 / 0.16)` |
| 文字层级 | `--text` / `--dim` / `--faint` | `#2b2118` / `#6e6052` / `#a2937f` | `#f3eadd` / `#b3a392` / `#7d6f61` |
| 朱砂主色 | `--accent` / `--accent-soft` / `--accent-line` | `#e2491d` / `0.09` / `0.38` | `#ff6a3d` / `0.13` / `0.45` |
| 命中高亮 | `--mark-bg` / `--mark-ink` | `rgba(226, 73, 29, 0.15)` / `#b3340d` | `rgba(255, 106, 61, 0.22)` / `#ffb391` |
| 状态语义 | `--ok` / `--warn` / `--err` | `#2f8f5b` / `#b7791f` / `#c4382b` | `#5cc48a` / `#e5b45a` / `#ff7b6b` |
| 圆角与阴影 | `--radius` / `--radius-sm` / `--shadow-card` / `--shadow-pop` | `16px` / `10px` / 暖墨投影 | `16px` / `10px` / 深炭投影 |

- **字体栈**：`--font`（`Segoe UI Variable Text`, `Segoe UI`, `PingFang SC`, `Microsoft YaHei UI`, `Hiragino Sans GB`, `system-ui`, `sans-serif`）；`--mono`（`Cascadia Mono`, `SF Mono`, `ui-monospace`, `Consolas`, `monospace`）。

## 3. 公共基础控件入口
- **React 基础组件（`src/components/ui/`）**：
  - `Icon.tsx`：统一 SVG 线性图标（`strokeWidth=1.8`、`currentColor`）
  - `IconButton.tsx`：方形图标按钮（`.ui-iconbtn`，支持 `active` / `danger`）
  - `Switch.tsx`：自绘弹性开关（`role="switch"`，`.ui-switch`）
  - `Kbd.tsx`：键帽提示（`.ui-kbd`）
  - `Highlight.tsx`：基于 UTF-16 区间的纯文本高亮（`.hl`）
- **基础样式原语（`src/styles/base.css`）**：`.btn` / `.btn--primary` / `.btn--sm`、`.chip` / `.chip.is-on` / `.chip--static`、`.tag` / `.tag--warn` / `.tag--label`、`.linkbtn` / `.linkbtn--danger`、`.field`。
- **控件扩展纪律**：新增开关、分段选择、上下文菜单或确认操作须基于上述变量与组件封装，严禁引入裸原生 `<select>`、`<input type="checkbox|radio">`、裸 `<button>` 或 `alert`/`confirm`/`prompt`。

## 4. 客观防丑与工程底线
- **0 报错 / 0 溢出**：控制台零运行时报错，单窗及设置浮层在默认尺寸（`960×640`）与窄屏断点（`<720px`）下无横向溢出与遮挡裁切。
- **0 整页刷新 / 0 吞报错**：所有数据更新与状态切换局部响应；IPC 异常统一经 `src/utils/labels.ts` 转为脱敏中文提示，不吞错、不裸露原始 JSON、UUID 或内部堆栈。
- **安全与纯文本高亮**：节点标题与备注一律按纯文本渲染，高亮严格使用 `splitByRanges` + `<Highlight>`，禁止 `dangerouslySetInnerHTML` 与外部远程资源请求。
