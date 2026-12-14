<!--
  XMapSeek v1.0 模块任务拆解
  原则：每波独占文件域、波内依赖顺序执行、波间依赖按需串行。
  不涉及：具体代码行数估计、人员分配、上线日期。
-->

# XMapSeek v1.0 任务拆解

## 依赖关系总览

```
Wave A (骨架) ──┬──▶ Wave B (解析器) ──────────────────────┐
                │                                            │
                ├──▶ Wave C (存储层) ──────────────────────┐ │
                │                                            │ │
                │                                            ▼ ▼
                │                                    Wave E (FTS 检索引擎)
                │                                            │
                │                          ┌─────────────────┤
                │                          ▼                 │
                │                    Wave D (文件监听与增量)  │
                │                          │                 │
                │                          ▼                 ▼
                │                    Wave G (命令与安全) ◀───┘
                │                          │
                │                          ▼
                │                    Wave H (前端界面)
                │                          │
                │                          ▼
                │                    Wave I (系统集成与收尾)
                │
                └──▶ Wave F (语义检索引擎) ──▶ Wave G (命令层扩展)
```

## Wave A：项目骨架（`src-tauri/` 根、前端根、配置文件）

**文件域**：`Cargo.toml`, `tauri.conf.json`, `capabilities/default.json`, `package.json`, `vite.config.ts`, `tsconfig.json`, `index.html`

| 编号 | 任务                         | 产出                                                         | 依赖 |
| ---- | ---------------------------- | ------------------------------------------------------------ | ---- |
| A1   | Tauri 2 项目初始化           | `Cargo.toml` 含全部依赖（详见 design.md 附录 A），`tauri.conf.json` 配置窗口尺寸/标题/identifier | 无   |
| A2   | React/Vite/TypeScript 脚手架 | `package.json`、`vite.config.ts`、`tsconfig.json`、`index.html`，含前端依赖（design.md 附录 B） | 无   |
| A3   | Rust 入口 `main.rs` 骨架     | Tauri Builder 最小可运行（空窗口 + `tauri::run`），日志初始化（`tracing-subscriber`） | A1   |
| A4   | 前端入口骨架                 | `src/main.tsx` + `src/App.tsx` 空壳渲染，"XMapSeek" 占位文字 | A2   |
| A5   | 构建验证                     | `cargo build` + `npm run build` 均通过，`cargo tauri dev` 可打开空白窗口 | A3, A4 |

## Wave B：解析器（`src-tauri/src/parser/`）

**文件域**：`parser/types.rs`, `parser/mod.rs`, `parser/json.rs`, `parser/xml.rs`

| 编号  | 任务                                      | 产出                                                                          | 依赖 |
| ----- | ----------------------------------------- | ----------------------------------------------------------------------------- | ---- |
| B1    | 统一解析类型定义                          | `types.rs`：`ParsedFile`, `ParsedSheet`, `ParsedTopic`, `FlatTopic`, `XMindFormat`, `ParseError` | A1   |
| B2    | JSON 解析器（content.json）               | `json.rs`：`JsonParser` 实现 `Parser` trait，递归遍历 topic 树，提取纯文本备注、标签，展平为 `Vec<FlatTopic>` | B1   |
| B3    | XML 解析器（content.xml / XMind 8）       | `xml.rs`：`XmlParser` 实现 `Parser` trait，quick-xml 拉取解析，处理命名空间，输出与 B2 相同结构 | B1   |
| B4    | Parser 工厂 + 自动检测                    | `mod.rs`：`detect_format()` 读 manifest.json 自动选择解析器；`parse_file()` 统一入口 | B2, B3 |
| B5    | 解析器测试                                | 用 `C:\xmind_doc` 下至少 3 个新版 + 2 个旧版 .xmind 文件写单元测试，验证节点数、标题、备注提取 | B4   |

## Wave C：存储层（`src-tauri/src/storage/`）

**文件域**：`storage/mod.rs`, `storage/schema.rs`, `storage/models.rs`

| 编号  | 任务                         | 产出                                                                                       | 依赖 |
| ----  | ---------------------------- | ------------------------------------------------------------------------------------------ | ---- |
| C1    | Migration 框架 + 初始 Schema | `schema.rs`：`run_migrations()` 按版本号顺序执行 DDL（建表 SQL 详见 design.md §3.1），`_migrations` 表追踪 | A1   |
| C2    | 连接池初始化                  | `mod.rs`：`AppState` 含 `rusqlite::Connection`（WAL 模式 + `busy_timeout=5000`），`init_db()` 初始化 | C1   |
| C3    | DAO：directories + files     | `models.rs`：`DirectoryDao`（增删查改/启禁）、`FileDao`（增/按 hash 查/更新索引时间/级联删除）            | C2   |
| C4    | DAO：topics + topics_fts     | `models.rs`：`TopicDao`（批量 insert/upsert/按 file_id 查询/删除）、FTS5 同步（触发器或手动）            | C3   |
| C5    | DAO：pinyin + embeddings + model_registry | `models.rs`：拼音表、向量表、模型注册表的 CRUD                                        | C3   |
| C6    | 存储层测试                    | 测试 migration 幂等性、DAO CRUD 正确性、FTS5 查询命中、级联删除                                          | C4, C5 |

## Wave D：文件监听与增量（`src-tauri/src/watcher/`）

**文件域**：`watcher/mod.rs`, `watcher/scanner.rs`, `watcher/diff.rs`

| 编号  | 任务                         | 产出                                                                                       | 依赖 |
| ----  | ---------------------------- | ------------------------------------------------------------------------------------------ | ---- |
| D1    | 文件扫描器                    | `scanner.rs`：`scan_directories()` 遍历启用目录，过滤 `.xmind`，计算 SHA-256，返回 `Vec<FileEntry>` | C3   |
| D2    | 增量 Diff 引擎                | `diff.rs`：`compute_diff()` 比较新旧 `Vec<FlatTopic>`，返回 added/removed/modified 集合（算法详见 design.md §4.2） | B4, C4 |
| D3    | 文件监听取器（notify + 防抖） | `mod.rs`：`WatchService` 启动 notify 监听，按文件 1.5s 防抖，变更后触发解析→Diff→入库→event | D1, D2 |
| D4    | 启动编排（扫描→索引）          | `mod.rs`：`startup_scan()` 启动时全量扫描 + 增量 Diff，通过 `indexing-progress` event 报告进度   | D3   |
| D5    | 监听层测试                    | 模拟文件新增/修改/删除，验证防抖、Diff 正确性、event 发送                                        | D4   |

## Wave E：FTS 检索引擎（`src-tauri/src/indexer/`）

**文件域**：`indexer/mod.rs`, `indexer/fts.rs`, `indexer/pinyin.rs`, `indexer/substring.rs`, `indexer/hybrid.rs`

| 编号  | 任务                         | 产出                                                                                       | 依赖 |
| ----  | ---------------------------- | ------------------------------------------------------------------------------------------ | ---- |
| E1    | SearchEngine trait + FTS5 后端 | `mod.rs`：`SearchEngine` trait 定义；`fts.rs`：`FtsEngine` 实现，FTS5 查询 + highlight + bm25 排名 | C4   |
| E2    | 拼音/首字母索引与匹配         | `pinyin.rs`：`PinyinIndexer` 在索引阶段为每个 topic 生成全拼/首字母写入 `topics_pinyin`；`PinyinMatcher` 查询匹配 | C5   |
| E3    | 子串匹配                     | `substring.rs`：`SubstringMatcher` 大小写无关 LIKE 查询，中文/混排降级                       | C4   |
| E4    | RRF 混合排名                  | `hybrid.rs`：`HybridRanker` 合并 FTS5 + 拼音 + 子串三路候选集，RRF (k=60) 公式融分              | E1, E2, E3 |
| E5    | 统一搜索入口                  | `mod.rs`：`search()` 函数整合三路 → RRF → 分页 → `SearchResponse`                             | E4   |
| E6    | 检索引擎测试                  | 中文/拼音/子串搜索命中测试，RRF 排序合理性验证，空查询/特殊字符边界                               | E5   |

## Wave F：语义检索引擎（`src-tauri/src/semantic/`）

**文件域**：`semantic/mod.rs`, `semantic/embedding.rs`, `semantic/onnx.rs`, `semantic/ollama.rs`, `semantic/openai.rs`

| 编号  | 任务                         | 产出                                                                                       | 依赖 |
| ----  | ---------------------------- | ------------------------------------------------------------------------------------------ | ---- |
| F1    | Embedding 统一接口 + 模型注册 | `embedding.rs`：`EmbeddingBackend` trait；`mod.rs`：`ModelRegistry` 管理模型生命周期          | C5   |
| F2    | ONNX 后端                     | `onnx.rs`：`OnnxBackend` 实现 `EmbeddingBackend`，用 `ort` crate 加载模型、批量 encode (batch≤32) | F1   |
| F3    | Ollama 后端                   | `ollama.rs`：`OllamaBackend` HTTP POST `/api/embeddings`，超时 10s + 重试 1 次               | F1   |
| F4    | OpenAI 兼容后端               | `openai.rs`：`OpenAIBackend` HTTP POST `/v1/embeddings`，从 KeyStore 读取 API Key            | F1, G2 |
| F5    | 向量存储与检索                | `mod.rs`：`VectorStore` 批量写入/删除 embedding；`cosine_search()` 暴力内积检索 Top-K          | C5, F1 |
| F6    | 模型下载（断点续传 + 镜像）   | `mod.rs`：`download_model()` HTTP Range 下载、SHA-256 校验、镜像自动切换、事件推送进度          | F1   |
| F7    | RRF 语义+全文融合             | `mod.rs`：`HybridSearch` 分别调 FTS + 语义，RRF 合并排序（k=60）                               | E5, F5 |
| F8    | Schema 版本校验与自动重建     | `mod.rs`：启动时检测 `model_registry.schema_version` vs 实际，不匹配则清理 embeddings + 标记重建  | F1, C5 |
| F9    | 语义引擎测试                  | ONNX encode 输出维度验证，Ollama/OpenAI mock 测试，RRF 融合结果正确性                           | F7   |

## Wave G：命令与安全（`src-tauri/src/commands.rs`, `error.rs`, `security.rs`, `main.rs` 扩展）

**文件域**：`commands.rs`, `error.rs`, `security.rs`，以及 `main.rs` 中注册命令的部分

| 编号  | 任务                         | 产出                                                                                       | 依赖 |
| ----  | ---------------------------- | ------------------------------------------------------------------------------------------ | ---- |
| G1    | 统一错误类型                  | `error.rs`：`AppError` enum（Parse/Database/FileNotFound/Network/Config/OperationFailed），实现 `Serialize` | 无   |
| G2    | 安全密钥存储                  | `security.rs`：`KeyStore` trait，Windows（Credential Manager）/ macOS（Keychain）/ Linux（Secret Service）三平台实现 | 无   |
| G3    | 搜索命令                      | `commands.rs`：`search` 命令，参数校验后调用 `SearchEngine`                                  | E5, G1 |
| G4    | 树/预览命令                   | `commands.rs`：`get_tree`、`get_outline`、`get_breadcrumb` 实现                              | C4, G1 |
| G5    | 目录管理命令                  | `commands.rs`：`add_directory`（触发扫描）、`remove_directory`（级联清理）、`toggle_directory`、`list_directories` | C3, D4, G1 |
| G6    | 复制与打开命令                | `commands.rs`：`copy_branch_markdown`（递归遍历生成缩进 Markdown）、`open_file_and_locate`（剪贴板备份+打开+Ctrl+F，设计见 §8.6） | C4, G1 |
| G7    | 状态与语义配置命令            | `commands.rs`：`get_indexing_status`、`configure_semantic`、`get_semantic_status`、`download_model` | D4, F6, G1 |
| G8    | `main.rs` 命令注册 + AppState | `main.rs`：组装 `AppState`（连接池 + 配置），`tauri::Builder::default().manage(state).invoke_handler(tauri::generate_handler![...])` | A3, G3-G7 |

## Wave H：前端界面（`src/` 全部）

**文件域**：`src/lib/`, `src/components/`, `src/hooks/`, `src/styles/`

| 编号  | 任务                         | 产出                                                                                       | 依赖 |
| ----  | ---------------------------- | ------------------------------------------------------------------------------------------ | ---- |
| H1    | 前端类型 + invoke 封装        | `lib/types.ts`（design.md §3.3）、`lib/tauri.ts`（design.md §7.3）                           | A4, G3  |
| H2    | CSS 变量与基础样式            | `styles/variables.css`（色板/圆角/间距/字体）、`styles/index.css`（reset + 全局排版）          | A4   |
| H3    | AppShell 布局                 | `components/layout/AppShell.tsx`：三栏布局（左：目录管理 | 中：搜索+结果 | 右：预览树）          | H1, H2 |
| H4    | 搜索栏 + 模式切换             | `components/layout/SearchBar.tsx`：输入框 + 防抖 300ms + 模式下拉（FTS/语义/混合）              | H3   |
| H5    | 目录胶囊 + 右键菜单           | `components/layout/DirCapsules.tsx`：显示启用目录列表，右键可暂停/恢复监听                      | H3, H1 |
| H6    | 搜索结果 + 文件分组           | `components/search/SearchResults.tsx`、`FileGroup.tsx`、`ResultItem.tsx`：折叠/平铺切换、高亮关键词 | H4, H1 |
| H7    | 树预览 + 面包屑               | `components/preview/TreePreview.tsx`、`Breadcrumb.tsx`：左侧选中结果后，右侧展示局部树与面包屑导航 | H6, H1 |
| H8    | 整图大纲                      | `components/preview/OutlineView.tsx`：选中文件后展示扁平缩进大纲（可折叠层级）                   | H1   |
| H9    | 目录管理面板                  | `components/settings/DirManager.tsx`：添加/删除目录（Tauri Dialog 选择），显示索引状态          | H5, H1 |
| H10   | 语义配置面板                  | `components/settings/SemanticConfig.tsx`：三 Tab 切换 ONNX/Ollama/OpenAI，模型下载进度条，连接测试按钮 | H1, G7 |
| H11   | 自定义 Hooks                  | `hooks/useSearch.ts`、`useDirectories.ts`、`useTree.ts`、`useGlobalHotkey.ts`                 | H1   |
| H12   | 复制 Markdown + 打开文件      | `ResultItem.tsx` 右键菜单含"复制分支"（调用 `copy_branch_markdown`）、"打开文件"（调用 `open_file_and_locate`） | H6, G6 |

## Wave I：系统集成与收尾

**文件域**：`main.rs`（扩展）、`tauri.conf.json`（扩展）、构建配置

| 编号  | 任务                         | 产出                                                                                       | 依赖 |
| ----  | ---------------------------- | ------------------------------------------------------------------------------------------ | ---- |
| I1    | 系统托盘                      | `main.rs`：`TrayIconBuilder` 创建托盘图标 + 右键菜单（显示/隐藏/退出）                         | H3   |
| I2    | 全局快捷键                    | `main.rs`：`tauri-plugin-global-shortcut` 注册 `Alt+Space` 呼出、`Esc` 收起窗口动画            | I1   |
| I3    | 窗口管理                      | `main.rs`：窗口显示/隐藏动画，任务栏图标可选显示，失焦时自动隐藏（可选）                          | I2   |
| I4    | 错误 toast + 通知             | 前端全局 `invoke` 错误拦截，`app-notification` event 监听，toast 组件（warn/error）            | H3, G1 |
| I5    | 键盘快捷键                    | 前端全局键盘事件：`Ctrl+F` 聚焦搜索框、`Escape` 关闭预览、方向键导航结果                         | H6   |
| I6    | 主题（亮/暗）                 | CSS 变量切换 + `localStorage` 持久化，跟随系统主题或手动选择                                   | H2   |
| I7    | 性能优化                      | 虚拟滚动（`@tanstack/react-virtual`）应用于搜索结果和整图大纲（>500 条时）                       | H6, H8 |
| I8    | 构建与 CI                     | `cargo build --release` + `npm run build` 产物验证；`.github/workflows/ci.yml` 三平台构建（可选） | 全部  |
| I9    | 端到端冒烟                    | 至少 3 条冒烟用例：搜索命中 → 预览树 → 打开文件；新增目录 → 自动扫描 → 文件出现在结果中；拼音搜索命中中文节点 | 全部  |

## 波次汇总

| 波次 | 名称             | 任务数 | 关键依赖条 | 文件域                                       |
| ---- | ---------------- | ------ | --------- | -------------------------------------------- |
| A    | 项目骨架         | 5      | 无        | 根配置、入口文件                              |
| B    | 解析器           | 5      | A         | `parser/`                                    |
| C    | 存储层           | 6      | A         | `storage/`                                   |
| D    | 文件监听与增量   | 5      | B, C      | `watcher/`                                   |
| E    | FTS 检索引擎     | 6      | C         | `indexer/`                                   |
| F    | 语义检索引擎     | 9      | A, C, G(部分) | `semantic/`                                |
| G    | 命令与安全       | 8      | D, E, F   | `commands.rs`, `error.rs`, `security.rs`     |
| H    | 前端界面         | 12     | G         | `src/` 全部                                  |
| I    | 系统集成与收尾   | 9      | H         | `main.rs` 扩展、配置、CI                      |

> **并行建议**：Wave B + C 可并行；Wave E + F 可并行（E 不依赖 D，F 依赖 C）；Wave G 串行等待 D/E/F 完成后统一注册命令；Wave H 串行等待 G 命令就绪后开始。

<!-- vim: set textwidth=100: -->
*** End of File
