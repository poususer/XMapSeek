<!--
  XMapSeek v1.0 可执行架构详案
  本文件锁定：目录结构、核心数据结构与 Schema、增量状态机、Tauri 命令契约、关键边界与错误回退、可量化验收标准。
  不涉及：具体业务代码实现、依赖版本号微调、UI 像素级设计稿。
-->

# XMapSeek v1.0 架构详案

## 1. 产品概述

XMapSeek 是一款基于 Tauri 2 的桌面端 XMind 本地混合检索引擎。

- **形态**：Tauri 2（Rust 后端 + React/Vite/TypeScript 前端），常驻系统托盘，全局快捷键呼出 / `Esc` 收起。
- **v1.0 核心**：
  1. 解析新版 (`content.json`) 与 XMind 8 旧版 (`content.xml`) 两种 `.xmind` 格式，提取画布、面包屑、父子同级树、备注、标签。
  2. 目录监听（1.5s 防抖）+ 启动兜底扫描 + 节点级 `(file_id, topic_id) + content_hash` 增量 Diff，仅重算变动节点。
  3. 三档混合检索：默认零配置 SQLite FTS5 + 大小写无关子串 + 拼音/首字母；按需开启语义检索，RRF 融合内置 ONNX 离线模型（支持国内镜像与断点续传）/ Ollama / OpenAI 兼容 API（Key 安全存储，不落导图目录）。
  4. 交互：多目录管理、目录快捷胶囊与右键屏蔽、按文件折叠分组 / 平铺切换、右侧局部树与整图只读大纲、一键复制分支 Markdown、打开原文件并可选自动 `Ctrl+F` 定位（备份还原剪贴板，失败优雅降级）。
  5. 解耦预留：独立 `Parser` trait 与 `SearchEngine` trait（v2 可扩展 `.mm/.opml`、CLI 桥接口与导图溯源问答），不碰 `.md`。

## 2. 目录结构

```
xmapseek/
├── src-tauri/                    # Rust 后端
│   ├── Cargo.toml
│   ├── tauri.conf.json
│   ├── capabilities/
│   │   └── default.json
│   ├── icons/
│   └── src/
│       ├── main.rs               # 入口：Tauri Builder + 托盘 + 快捷键
│       ├── error.rs              # 统一错误类型 AppError
│       ├── security.rs           # API Key 安全存储（OS 密钥链）
│       ├── commands.rs           # 全部 #[tauri::command] 定义
│       ├── parser/               # 解析器模块（独立 trait）
│       │   ├── mod.rs            # Parser trait + 工厂 + 格式自动检测
│       │   ├── types.rs          # ParsedTopic / ParsedSheet / ParsedFile
│       │   ├── json.rs           # content.json 解析（新版 XMind 2020+）
│       │   └── xml.rs            # content.xml 解析（XMind 8 旧版）
│       ├── storage/              # SQLite 数据层
│       │   ├── mod.rs            # 连接池 + WAL 模式初始化
│       │   ├── schema.rs         # Migration 框架 + 建表 DDL
│       │   └── models.rs         # DAO：CRUD for directories / files / topics / embeddings / model_registry
│       ├── watcher/              # 文件监听 + 增量 Diff
│       │   ├── mod.rs            # 编排：启动扫描 → 监听 → 调度索引
│       │   ├── scanner.rs        # 目录遍历 + 文件哈希
│       │   └── diff.rs           # 节点级增量 Diff 算法
│       ├── indexer/              # FTS 检索引擎（独立 trait）
│       │   ├── mod.rs            # SearchEngine trait + 统一入口
│       │   ├── fts.rs            # SQLite FTS5 全文索引
│       │   ├── pinyin.rs         # 拼音 / 首字母生成与索引
│       │   ├── substring.rs      # 大小写无关子串匹配
│       │   └── hybrid.rs         # RRF 融合排名
│       └── semantic/             # 语义检索引擎（可选，按需启用）
│           ├── mod.rs            # SemanticEngine trait + ModelRegistry
│           ├── embedding.rs      # Embedding 统一接口
│           ├── onnx.rs           # ONNX Runtime 后端（ort crate）
│           ├── ollama.rs         # Ollama HTTP API 后端
│           └── openai.rs         # OpenAI 兼容 API 后端
│
├── src/                          # React/Vite/TypeScript 前端
│   ├── main.tsx
│   ├── App.tsx
│   ├── components/
│   │   ├── layout/
│   │   │   ├── AppShell.tsx      # 整体布局：搜索栏 + 主内容区
│   │   │   ├── SearchBar.tsx     # 搜索输入框 + 模式切换
│   │   │   └── DirCapsules.tsx   # 目录快捷胶囊（右键屏蔽）
│   │   ├── search/
│   │   │   ├── SearchResults.tsx # 搜索结果列表（含折叠/平铺切换）
│   │   │   ├── ResultItem.tsx    # 单条结果卡片
│   │   │   └── FileGroup.tsx     # 按文件分组折叠面板
│   │   ├── preview/
│   │   │   ├── TreePreview.tsx   # 右侧局部树（可展开层级）
│   │   │   ├── OutlineView.tsx   # 整图只读大纲（扁平缩进列表）
│   │   │   └── Breadcrumb.tsx    # 面包屑导航
│   │   └── settings/
│   │       ├── DirManager.tsx    # 多目录增/删/启禁管理
│   │       └── SemanticConfig.tsx# 语义模型配置（ONNX / Ollama / OpenAI 三 Tab）
│   ├── hooks/
│   │   ├── useSearch.ts
│   │   ├── useDirectories.ts
│   │   ├── useTree.ts
│   │   └── useGlobalHotkey.ts
│   ├── lib/
│   │   ├── types.ts             # 前端共享类型（对应 Rust struct）
│   │   └── tauri.ts             # invoke 封装函数
│   └── styles/
│       ├── variables.css         # CSS 变量（色板、圆角、间距、字体）
│       └── index.css
│
├── package.json
├── vite.config.ts
├── tsconfig.json
├── index.html
└── .gitignore
```

## 3. 核心数据结构

### 3.1 SQLite 物理 Schema（`src-tauri/src/storage/schema.rs`）

```sql
-- 受管理的监控目录
CREATE TABLE IF NOT EXISTS directories (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    path        TEXT    NOT NULL UNIQUE,          -- 绝对路径，平台规范化
    alias       TEXT,                             -- 用户自定义别名
    enabled     INTEGER NOT NULL DEFAULT 1,       -- 0=暂停监听
    created_at  TEXT    NOT NULL DEFAULT (datetime('now'))
);

-- 发现的 .xmind 文件
CREATE TABLE IF NOT EXISTS files (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    dir_id          INTEGER NOT NULL REFERENCES directories(id) ON DELETE CASCADE,
    relative_path   TEXT    NOT NULL,             -- 相对于 dir.path 的路径
    file_hash       TEXT,                         -- SHA-256（文件内容）
    format_version  TEXT    NOT NULL DEFAULT 'json', -- 'json' | 'xml'
    file_size       INTEGER NOT NULL DEFAULT 0,
    sheet_count     INTEGER NOT NULL DEFAULT 0,
    topic_count     INTEGER NOT NULL DEFAULT 0,
    last_indexed_at TEXT,
    UNIQUE(dir_id, relative_path)
);
CREATE INDEX IF NOT EXISTS idx_files_dir_id ON files(dir_id);
CREATE INDEX IF NOT EXISTS idx_files_hash ON files(file_hash);

-- 主题节点（一棵导图可有数千节点，需按 file_id 聚簇）
CREATE TABLE IF NOT EXISTS topics (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    file_id         INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    topic_id        TEXT    NOT NULL,             -- XMind 内部 topic id (UUID)
    parent_topic_id TEXT,                         -- NULL 表示根节点
    sheet_id        TEXT    NOT NULL,
    sheet_title     TEXT    NOT NULL DEFAULT '',
    title           TEXT    NOT NULL,
    notes_plain     TEXT    NOT NULL DEFAULT '',   -- 提取的纯文本备注
    labels_json     TEXT    NOT NULL DEFAULT '[]', -- JSON 字符串数组
    depth           INTEGER NOT NULL DEFAULT 0,
    sort_order      INTEGER NOT NULL DEFAULT 0,   -- 同级排序
    breadcrumb      TEXT    NOT NULL DEFAULT '',   -- "根 > 父 > 当前"，以分隔符 \x1F 连接
    content_hash    TEXT    NOT NULL,              -- SHA-256(title+notes+labels) 用于增量 Diff
    UNIQUE(file_id, topic_id)
);
CREATE INDEX IF NOT EXISTS idx_topics_file_id ON topics(file_id);
CREATE INDEX IF NOT EXISTS idx_topics_parent ON topics(file_id, parent_topic_id);
CREATE INDEX IF NOT EXISTS idx_topics_diff ON topics(file_id, topic_id, content_hash);

-- FTS5 全文索引（内容同步自 topics 表）
CREATE VIRTUAL TABLE IF NOT EXISTS topics_fts USING fts5(
    title,
    notes_plain,
    labels_text,
    sheet_title,
    content='topics',
    content_rowid='id',
    tokenize='unicode61 remove_diacritics 2'
);

-- 拼音/首字母扩展索引（非 FTS，供 LIKE 和自定义匹配）
CREATE TABLE IF NOT EXISTS topics_pinyin (
    topic_id    INTEGER NOT NULL REFERENCES topics(id) ON DELETE CASCADE PRIMARY KEY,
    pinyin_full TEXT    NOT NULL DEFAULT '',       -- 全拼（空格分隔）："si wei dao tu"
    pinyin_init TEXT    NOT NULL DEFAULT ''        -- 首字母："swdt"
);

-- 语义向量存储
CREATE TABLE IF NOT EXISTS embeddings (
    topic_id        INTEGER NOT NULL REFERENCES topics(id) ON DELETE CASCADE,
    model_id        TEXT    NOT NULL,
    embedding       BLOB    NOT NULL,              -- f32 little-endian 字节
    dimension       INTEGER NOT NULL,
    schema_version  INTEGER NOT NULL DEFAULT 1,
    created_at      TEXT    NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (topic_id, model_id)
);
CREATE INDEX IF NOT EXISTS idx_embeddings_model ON embeddings(model_id);

-- 模型注册表（元数据管理）
CREATE TABLE IF NOT EXISTS model_registry (
    model_id        TEXT PRIMARY KEY,              -- 如 "bge-small-zh-v1.5"
    model_type      TEXT NOT NULL CHECK(model_type IN ('onnx','ollama','openai')),
    model_name      TEXT NOT NULL,
    dimension       INTEGER NOT NULL,
    schema_version  INTEGER NOT NULL DEFAULT 1,
    config_json     TEXT NOT NULL DEFAULT '{}',     -- 如 onnx 模型路径、ollama endpoint
    is_active       INTEGER NOT NULL DEFAULT 0,
    created_at      TEXT NOT NULL DEFAULT (datetime('now'))
);

-- Schema 版本管理（Migration 追踪）
CREATE TABLE IF NOT EXISTS _migrations (
    version     INTEGER PRIMARY KEY,
    applied_at  TEXT NOT NULL DEFAULT (datetime('now'))
);
```

### 3.2 Rust 核心类型（简化定义）

```rust
// parser/types.rs — 解析后的统一结构

#[derive(Debug, Clone)]
pub struct ParsedFile {
    pub sheets: Vec<ParsedSheet>,
    pub format: XMindFormat,
}

#[derive(Debug, Clone)]
pub enum XMindFormat { Json, Xml }

#[derive(Debug, Clone)]
pub struct ParsedSheet {
    pub id: String,
    pub title: String,
    pub root_topic: ParsedTopic,
}

#[derive(Debug, Clone)]
pub struct ParsedTopic {
    pub id: String,
    pub title: String,
    pub notes_plain: String,        // HTML 已剥离，仅存纯文本
    pub labels: Vec<String>,
    pub structure_class: Option<String>,
    pub children: Vec<ParsedTopic>, // attached + detached 合并
}

// 展平后的数据库写入结构
pub struct FlatTopic {
    pub topic_id: String,
    pub parent_topic_id: Option<String>,
    pub sheet_id: String,
    pub sheet_title: String,
    pub title: String,
    pub notes_plain: String,
    pub labels_json: String,
    pub depth: u32,
    pub sort_order: u32,
    pub breadcrumb: String,
    pub content_hash: String,
}
```

### 3.3 前端 TypeScript 类型（`src/lib/types.ts`）

```typescript
interface SearchResult {
  fileId: number;
  fileName: string;
  filePath: string;
  topicId: string;
  title: string;
  titleHighlight: string;   // 含 &lt;mark&gt; 标签
  notesSnippet: string;
  labels: string[];
  sheetTitle: string;
  breadcrumb: string[];
  depth: number;
  score: number;
  matchType: 'fts' | 'substring' | 'pinyin' | 'semantic';
}

interface SearchResponse {
  total: number;
  groups: FileGroup[];
  flatResults: SearchResult[];
  tookMs: number;
}

interface FileGroup {
  fileId: number;
  fileName: string;
  count: number;
  results: SearchResult[];
}

interface TreeNode {
  topicId: string;
  title: string;
  notesPlain: string;
  labels: string[];
  depth: number;
  children: TreeNode[];
}

interface Directory {
  id: number;
  path: string;
  alias: string | null;
  enabled: boolean;
  fileCount: number;
}

interface IndexingStatus {
  state: 'idle' | 'scanning' | 'indexing';
  current: number;
  total: number;
  currentFile: string | null;
}

type SearchMode = 'fts' | 'semantic' | 'hybrid';
```

## 4. 增量状态机

### 4.1 生命周期状态

```
                    ┌─────────┐
         启动       │  IDLE   │
    ┌──────────────▶│         │◀──────────────────────┐
    │               └────┬────┘                       │
    │                    │ 有启用的目录                  │
    │               ┌────▼────┐                       │
    │               │SCANNING │ 全量遍历 + 文件哈希      │
    │               └────┬────┘                       │
    │                    │ 扫描完成                     │
    │               ┌────▼────┐                       │
    │               │INDEXING │ 解析 + 写入 FTS + Diff  │
    │               └────┬────┘                       │
    │                    │ 索引入库完成                  │
    │               ┌────▼────┐   文件变更事件（防抖后）  │
    │               │WATCHING │───────────────────────┘│
    │               └─────────┘    重新进入 INDEXING     │
    │                    │                             │
    │   用户新增/启禁目录  │                             │
    └────────────────────┘（回到 SCANNING，仅扫描变更目录）│
```

### 4.2 增量 Diff 算法

输入：`file_id`、新旧 `Vec<FlatTopic>`。

```
1. 以 (topic_id) 为键构建新旧 HashMap<topic_id, content_hash>
2. 三步比对：
   added   = new.keys() - old.keys()
   removed = old.keys() - new.keys()
   modified = { k | old[k] != new[k] }
3. 事务写入：
   - DELETE FROM topics       WHERE file_id=? AND topic_id IN (removed)
   - DELETE FROM topics_fts   WHERE rowid IN (removed_topic_db_ids)
   - UPDATE topics            SET ... WHERE (file_id, topic_id) IN (modified)
   - INSERT INTO topics       ...  (added)
   - INSERT INTO topics_fts   ...  (added + modified 的新内容)
4. 若启用了语义检索：对 added + modified 节点触发 embedding 重算
5. 更新 files.last_indexed_at 与 files.file_hash
```

**content_hash 计算公式**：
`SHA-256(title || '\0' || notes_plain || '\0' || labels_json || '\0' || children_count)`

### 4.3 文件监听流程

```
notify::Event ──▶ 防抖通道 (tokio::time::sleep 1.5s, 同文件重置计时器)
    │
    └──▶ 去重后对每个变更文件：
         1. 读取文件，计算 SHA-256
         2. 查询 DB 中 file_hash，相同则跳过
         3. 不同 → 解析 .xmind → 提取 FlatTopic[] → 执行增量 Diff（§4.2）
         4. 通过 Tauri Event 通知前端 files-changed
```

## 5. 解析器设计

### 5.1 统一 Parser Trait

```rust
pub trait Parser: Send + Sync {
    /// 尝试解析一个 .xmind 文件，失败返回 ParseError
    fn parse(&self, path: &Path) -> Result<ParsedFile, ParseError>;

    /// 该解析器支持的格式标识
    fn format(&self) -> XMindFormat;
}
```

### 5.2 格式自动检测

1. 打开 ZIP，检查 `manifest.json` 中的 `file-entries`。
2. 若包含 `content.json` → 使用 `JsonParser`。
3. 若包含 `content.xml` 且无 `content.json` → 使用 `XmlParser`。
4. 两者皆无 → `ParseError::UnsupportedFormat`。

### 5.3 JSON 解析器（XMind 2020+）

- 从 ZIP 中读取 `content.json`，使用 `serde_json::from_reader` 流式解析。
- 递归遍历 `rootTopic → children.attached` 与 `children.detached`（浮动主题）。
- `notes`：优先取 `notes.plain.content`（纯文本），降级为从 HTML 剥离标签。
- `labels`：直接读取 `Vec<String>`。
- 输出：每个 Sheet 展平为 `Vec<FlatTopic>`（BFS/DFS 遍历，维护 depth 与 sort_order）。

### 5.4 XML 解析器（XMind 8）

- 从 ZIP 中读取 `content.xml`，使用 `quick_xml::Reader` 拉取解析。
- 命名空间：`xmlns="urn:xmind:xmap:xmlns:content:2.0"`。
- 结构：`<xmap-content> → <sheet> → <topic> → <title>` / `<children> → <topics type="attached"> → <topic>`。
- 备注：`<notes> → <plain>` 提取纯文本。
- 标签：`<labels> → <label>` 提取文本数组。
- 与 JSON 解析器输出相同 `ParsedFile` 结构。

### 5.5 错误恢复策略

| 场景             | 处理                                               |
| ---------------- | -------------------------------------------------- |
| ZIP 损坏         | 记录警告，跳过该文件                               |
| JSON/XML 格式错误 | 记录错误详情（文件名 + 偏移），跳过该文件           |
| 缺少 rootTopic   | 记录错误，跳过该文件                               |
| 单节点解析异常   | 跳过该节点及子树，继续解析兄弟节点                 |
| 文件 > 100MB     | 流式解析（非全量载入内存），进度通过 event 上报      |

## 6. 检索引擎设计

### 6.1 SearchEngine Trait

```rust
pub trait SearchEngine: Send + Sync {
    fn search(
        &self,
        query: &str,
        limit: u32,
        offset: u32,
        file_id: Option<i64>,
    ) -> Result<Vec<SearchResult>, AppError>;

    fn engine_type(&self) -> SearchMode; // "fts" | "semantic"
}
```

### 6.2 FTS5 全文索引

- 使用 SQLite FTS5 外部内容模式（`content='topics'`），自动同步。
- Tokenizer：`unicode61 remove_diacritics 2`，支持中文分词（依赖 SQLite ICU）。
- 查询语法：
  - 普通词：`"si wei dao tu"`（自动 AND 逻辑）
  - 前缀匹配：`"si wei"*`
  - 短语：`"思维导图"`（引号包围）
- 返回带 `highlight()` 的高亮片段与 `bm25()` 评分。

### 6.3 拼音 / 首字母匹配

- 索引：解析阶段对每个 topic 标题调用 `pinyin` crate 生成全拼与首字母，写入 `topics_pinyin`。
- 查询时：
  1. 检测 query 是否为纯 ASCII 字母字符串
  2. 若全是小写字母 → 匹配全拼：`topics_pinyin.pinyin_full LIKE '%query%'`
  3. 若全是小写字母（短于 10 字符）→ 额外匹配首字母：`topics_pinyin.pinyin_init LIKE '%query%'`
  4. 将拼音匹配结果与 FTS5 结果合并去重

### 6.4 大小写无关子串（LIKE 降级）

- 对中文或混排查询，补充 `topics.title LIKE '%query%' COLLATE NOCASE`。
- 结果加入候选集，统一评分。

### 6.5 FTS 混合排名（RRF）

- 三路候选集：FTS5 (bm25) ∪ 拼音 (编辑距离) ∪ 子串 (匹配长度比例)
- 每路独立排序后取 Top-K（K=100）
- RRF 公式合并：`score(d) = Σ (1 / (k + rank_i(d)))`，其中 k=60
- 最终按 RRF 分数降序输出

### 6.6 语义检索引擎（SemanticEngine）

**Embedding 统一接口**：
```rust
pub trait EmbeddingBackend: Send + Sync {
    fn dim(&self) -> usize;
    fn encode(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, AppError>;
}
```

**三后端实现**：

| 后端   | 实现要点                                                       |
| ------ | -------------------------------------------------------------- |
| ONNX   | `ort` crate 加载模型文件；单次 encode 上限 32 条，CPU 推理      |
| Ollama | `reqwest` POST `/api/embeddings`，超时 10s，自动重试 1 次      |
| OpenAI | `reqwest` POST `/v1/embeddings`，API Key 从 OS 密钥链读取       |

**向量检索**：
- 使用余弦相似度（内积在归一化向量中等价）
- 暴力扫描（v1 不上 IVF/HNSW，<10 万节点时性能充足）
- SQL 近似：`SELECT ... FROM embeddings ... ORDER BY ... LIMIT K`（配合 Rust 侧内积计算）

**语义 + FTS RRF 融合**（hybrid 模式）：
- 分别调用 `FtsEngine::search` 与 `SemanticEngine::search`
- 两路结果进行 RRF 融合（k=60）
- 最终按融合分数降序输出

**模型下载与镜像**：
- 默认内置模型：`BAAI/bge-small-zh-v1.5`（512 维，≈95MB ONNX）
- 主源：HuggingFace `https://huggingface.co/BAAI/bge-small-zh-v1.5/resolve/main/onnx/model.onnx`
- 镜像：ModelScope `https://modelscope.cn/models/BAAI/bge-small-zh-v1.5/resolve/master/onnx/model.onnx`
- 下载：HTTP Range 请求支持断点续传，SHA-256 校验完整性
- 进度通过 Tauri event `model-download-progress` 推前端
- 失败重试 3 次（指数退避 2s/4s/8s），仍失败则提示用户手动配置

**元数据校验与自动重建**：
- `model_registry` 中存储 `schema_version`
- 启动时比对模型实际 `schema_version`，不匹配则：
  1. DROP 该 model_id 的所有 embeddings
  2. 标记所有 files 需要重算 embedding
  3. 后台渐进重建

## 7. Tauri 命令契约

### 7.1 命令总览

所有命令均返回 `Result<T, AppError>`，由 Tauri 自动序列化。`State<'_, AppState>` 持有连接池与配置。

#### 搜索

| 命令             | 参数                                                                               | 返回              |
| ---------------- | ---------------------------------------------------------------------------------- | ----------------- |
| `search`         | `query: String, mode: String, limit: Option<u32>, offset: Option<u32>, file_id: Option<i64>` | `SearchResponse`  |

#### 树/预览

| 命令              | 参数                                                  | 返回              |
| ----------------- | ----------------------------------------------------- | ----------------- |
| `get_tree`        | `file_id: i64, topic_id: Option<String>, depth: u32`  | `TreeNode`        |
| `get_outline`     | `file_id: i64`                                        | `Vec<OutlineNode>` |
| `get_breadcrumb`  | `file_id: i64, topic_id: String`                      | `Vec<String>`     |

#### 目录管理

| 命令                | 参数                                | 返回              |
| ------------------- | ----------------------------------- | ----------------- |
| `add_directory`     | `path: String, alias: Option<String>` | `Directory`       |
| `remove_directory`  | `dir_id: i64`                       | `()`              |
| `toggle_directory`  | `dir_id: i64, enabled: bool`        | `()`              |
| `list_directories`  | _(无)_                              | `Vec<Directory>`  |

#### 复制与打开

| 命令                     | 参数                             | 返回    |
| ------------------------ | -------------------------------- | ------- |
| `copy_branch_markdown`   | `file_id: i64, topic_id: String` | `String` |
| `open_file_and_locate`   | `file_id: i64, topic_id: String` | `()`    |

#### 状态与配置

| 命令                    | 参数                                         | 返回              |
| ----------------------- | -------------------------------------------- | ----------------- |
| `get_indexing_status`   | _(无)_                                       | `IndexingStatus`  |
| `configure_semantic`    | `model_type: String, config: JsonValue`      | `()`              |
| `get_semantic_status`   | _(无)_                                       | `SemanticStatus`  |
| `download_model`        | `model_id: String`                           | `()`              |

### 7.2 Tauri Events（后端 → 前端）

| Event 名称                   | Payload                                       | 触发时机                       |
| ---------------------------- | --------------------------------------------- | ------------------------------ |
| `indexing-progress`          | `{ current: u32, total: u32, file: String }`  | 索引进行中                      |
| `files-changed`              | `{ added: [], removed: [], modified: [] }`    | 文件监听检测到变更              |
| `model-download-progress`    | `{ model_id, downloaded: u64, total: u64 }`   | ONNX 模型下载进度               |
| `app-notification`           | `{ level: String, message: String }`          | 警告/错误通知                   |

### 7.3 前端 invoke 封装示例（`src/lib/tauri.ts`）

```typescript
import { invoke } from '@tauri-apps/api/core';

export async function search(params: {
  query: string; mode: string; limit?: number; offset?: number; fileId?: number;
}): Promise<SearchResponse> {
  return invoke('search', {
    query: params.query,
    mode: params.mode,
    limit: params.limit ?? 50,
    offset: params.offset ?? 0,
    fileId: params.fileId ?? null,
  });
}
```

## 8. 关键边界与异常回退

### 8.1 文件解析失败

| 场景                   | 行为                                                       |
| ---------------------- | --------------------------------------------------------- |
| ZIP 损坏 / 非 ZIP       | 记录 `app-notification` event（level: warn），跳过该文件    |
| JSON/XML 格式非法        | 同上，附加文件名与偏移量                                    |
| 解析成功但无有效 topic  | 视为空文件，正常入库（files 表有记录，topics 表为空）      |

### 8.2 文件被 XMind 占用

- 检测：`std::fs::read` 返回 `os error 32` (Windows) / `EBUSY` (Linux)
- 重试：3 次，间隔 1s/2s/4s，仍失败则跳过，标记文件 `last_indexed_at` 不更新
- UI 提示："文件被占用，稍后自动重试"

### 8.3 SQLite 锁竞争

- 编译启用 WAL 模式（`PRAGMA journal_mode=WAL`）
- 写入使用事务 + 重试（最多 3 次，`SQLITE_BUSY` 时退避）
- 搜索（只读）与索引（写入）可并发

### 8.4 ONNX 模型下载失败

- 重试 3 次（指数退避 2s/4s/8s）
- 自动切换镜像源（主源失败 → ModelScope 镜像）
- 支持断点续传（HTTP Range）
- 下载完成后 SHA-256 校验，不匹配则删除文件重新下载
- 前端展示下载进度与错误信息

### 8.5 Ollama / OpenAI 不可达

- 连接超时 10s
- 错误缓存到 `SemanticStatus.last_error`
- UI 显示连接状态（绿色/红色指示灯）+ 最近错误信息
- 不影响 FTS 搜索正常使用

### 8.6 剪贴板备份还原（open_file_and_locate）

```
1. 读取当前剪贴板内容 → 保存
2. 复制 topic 标题到剪贴板
3. 调用 open::that(file_path) 打开文件
4. sleep 500ms 等待窗口激活
5. 模拟 Ctrl+F（平台差异：Windows 用 enigo，macOS 用 CGEvent，Linux 用 xdotool）
6. sleep 50ms
7. 恢复原始剪贴板内容

任一非关键步骤失败 → 优雅降级为仅打开文件（不定位）
```

### 8.7 大文件处理（>100MB .xmind）

- ZIP 读取：流式读取（避免全部解压到内存）
- 解析：serde 流式 / quick-xml 拉取模式
- 索引写入：分批（每 500 node 提交一次事务）
- 进度通过 `indexing-progress` event 报告

### 8.8 搜索与索引并发

- SQLite WAL 模式允许 1 Writer + N Readers
- 索引任务通过 `tokio::sync::Mutex` 串行化
- 搜索请求并发执行，各持只读连接

### 8.9 前端错误展示

所有 `AppError` 通过 Tauri Command 返回后，前端 `invoke` catch 后统一 toast：
- `warn`：黄色 toast（如文件解析跳过）
- `error`：红色 toast + 详情展开（如模型下载失败）

## 9. 安全设计

### 9.1 API Key 存储

- **绝不落盘明文**：不写入 SQLite、.env 或 XMind 目录。
- 使用 OS 原生密钥链：
  - Windows：Credential Manager（`windows-rs` crate）
  - macOS：Keychain（`security-framework` crate）
  - Linux：Secret Service（`libsecret` crate + `secret-service` feature）
- 统一抽象为 `KeyStore` trait：
  ```rust
  pub trait KeyStore {
      fn get(&self, key: &str) -> Result<Option<String>, AppError>;
      fn set(&self, key: &str, value: &str) -> Result<(), AppError>;
      fn delete(&self, key: &str) -> Result<(), AppError>;
  }
  ```
- 内存中仅在发起 HTTP 请求时短暂持有，用完立刻 `zeroize`。

### 9.2 文件系统边界

- 目录监听仅在被管理的目录范围内，不递归到系统目录。
- 前端选择目录使用 Tauri Dialog（`tauri-plugin-dialog`），沙箱保证不可自由输入任意路径（可回退到手动输入但要校验路径存在性）。

### 9.3 敏感信息日志

- 所有 `tracing` 日志中禁止打印 API Key、文件内容哈希、topic 完整内容。
- 仅打印脱敏标识：`[API_KEY_REDACTED]`。

## 10. 可量化验收标准

| 编号 | 项目                         | 验收标准                                                                                     |
| ---- | ---------------------------- | -------------------------------------------------------------------------------------------- |
| A1   | 解析兼容性                   | 成功解析全部 `C:\xmind_doc` 下 `.xmind` 文件（新版 content.json 与旧版 content.xml），0 崩溃   |
| A2   | 解析覆盖率                   | 每个可解析文件提取出 topic 数 ≥ 该文件在 XMind 客户端中可见节点数的 98%                        |
| A3   | 启动扫描                     | 冷启动（100 文件，5000 topic）首次全量扫描+索引完成 ≤ 30 秒                                    |
| A4   | 增量 Diff                    | 单文件修改（10 topic 变更）后，从检测到索引更新完成 ≤ 3 秒（含 1.5s 防抖）                      |
| A5   | FTS 搜索延迟                 | 10000 topic 库中，关键词搜索（≤3 词）返回结果 ≤ 300ms（P95）                                   |
| A6   | 拼音搜索                     | 输入 "swdt" 可命中标题为 "思维导图" 的节点                                                    |
| A7   | 语义 ONNX 编码               | 单条编码 ≤ 100ms，32 条批量编码 ≤ 1s（CPU，bge-small-zh-v1.5）                                 |
| A8   | 模型下载                     | 支持断点续传，网络中断恢复后可从中断处继续，SHA-256 校验不过则自动重新下载                      |
| A9   | 剪贴板恢复                   | `open_file_and_locate` 执行后，原始剪贴板内容不丢失（失败时回退到仅打开文件）                    |
| A10  | 系统集成                     | 全局快捷键注册成功且无冲突（`Alt+Space` 默认），`Esc` 收起窗口延迟 ≤ 200ms                      |
| A11  | 内存                        | 空闲 ≤ 150MB，10000 topic 搜索时 ≤ 300MB                                                      |
| A12  | 零崩溃                       | 对所有 `C:\xmind_doc` 文件执行搜索 100 次，进程无 panic/abort                                   |

## 附录 A：关键依赖（Rust）

| Crate                         | 用途                     | 版本约束 |
| ----------------------------- | ------------------------ | -------- |
| `tauri`                       | 桌面框架                 | 2.x      |
| `tauri-plugin-global-shortcut`| 全局快捷键               | 2.x      |
| `tauri-plugin-shell`          | 打开外部文件             | 2.x      |
| `tauri-plugin-dialog`         | 目录选择对话框           | 2.x      |
| `rusqlite` (bundled, fts5)    | SQLite + FTS5            | 0.32+    |
| `serde` / `serde_json`        | 序列化                   | 1.x      |
| `notify`                      | 文件系统监听             | 7.x      |
| `sha2`                        | SHA-256 哈希             | 0.10     |
| `walkdir`                     | 目录遍历                 | 2.x      |
| `quick-xml`                   | XML 拉取解析             | 0.37     |
| `zip`                         | ZIP 解压                 | 2.x      |
| `tokio` (full)                | 异步运行时               | 1.x      |
| `ort`                         | ONNX Runtime 绑定        | 2.x      |
| `reqwest`                     | HTTP 客户端              | 0.12     |
| `pinyin`                      | 中文拼音转换             | 0.11     |
| `thiserror`                   | 错误派生                 | 2.x      |
| `tracing` / `tracing-subscriber`| 结构化日志             | 0.1      |

## 附录 B：关键依赖（前端）

| Package                            | 用途                   |
| ---------------------------------- | ---------------------- |
| `react` / `react-dom`              | UI 框架（v19）         |
| `@tauri-apps/api`                  | Tauri 前端桥           |
| `@tauri-apps/plugin-global-shortcut`| 前端快捷键监听         |
| `zustand`                          | 状态管理               |
| `@tanstack/react-virtual`          | 虚拟滚动（大结果集）    |
| `react-markdown`                   | Markdown 预览（可选）  |

<!-- vim: set textwidth=100: -->
*** End of File
