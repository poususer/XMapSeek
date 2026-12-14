# XMapSeek v1.0 架构终稿（CHG-001 · design.md）

> 状态：终审合稿，待 Owner 拍板后冻结。IPC 契约版本 **`xms.ipc` 1.0.0**（冻结后任何字段语义/类型/兼容性变更须暂停受影响线、重请 Owner 确认并升版，旧版验收作废）。
> 依据：`C:\harness\docs\standards\architecture-gate.md`；输入为提案 A、提案 B 与 6 项红队补盲。本文不含函数体、不含前端视觉排版（前端视觉以 `frontend-gate.md` 的独立视觉门禁为准）。

## 0. 大白话 5 项拍板摘要

**① 做成什么样**
一个常驻托盘的 Windows 优先桌面小工具（Tauri 2）。按快捷键呼出，输入几个字就能在你指定的若干 `.xmind` 目录里搜到节点：支持中文单字/双字、英文子串、拼音全拼和首字母（如 `swdt`→思维导图），每条结果带画布名和完整面包屑。选中一条，右侧看局部树或整图只读大纲，可一键复制整条分支的 Markdown、打开原文件（可选自动 `Ctrl+F` 定位）。默认零配置、断网可用；想要“语义相近也能搜到”时，再按需启用本地 ONNX 模型（轻量档/高精度多语档）、本机 Ollama 或 OpenAI 兼容 API。目录可加多个，一级子目录变成快捷胶囊，右键可屏蔽目录/文件。新旧两种 `.xmind` 格式都能读。

**② 主骨架为何选它 + 两案取舍**
- **主骨架选提案 A**：单 crate、按功能分模块（`parser / storage / watcher / search / semantic / commands`），一张 `topics` 主表，Tauri 命令一条一个，向量与节点同库。它概念少、依赖少、好拆给两条线并行。
- **只从提案 B 吸收 6 处经验证的局部亮点**：①“Rust 侧把单字+相邻双字编码成纯 ASCII 词项再进 FTS5”（解决 SQLite 无 ICU，A 原稿写“依赖 ICU”是错的）；②向量失效用“带祖先路径的文本指纹”，改名/拖拽自动重算；③`content.json` 严格优先 + 压缩包体积/比例上限（防 Zip Bomb）；④定位窗口“标题轮询 + 剪贴板序列号校验”的安全收尾；⑤模型清单 + `Range/If-Range` 续传 + 整包原子发布；⑥词法“先验真子串再排名”。
- **明确没吸收**（避免缝合怪）：B 的单入口 `xms_v1` 信封、`generations` 代际表、`embed_jobs` 租约表、`resultId` 游标缓存、`consentedRootIds` 逐根授权、`Coverage/Profile` 大型类型族。这些在单用户本地桌面工具里成本远大于收益；本稿用“`embed_hash` 与向量比对即待办”一条规则代替整套任务/租约机制。
- 也修正了 A 的缺陷：虚构 ICU、`content_hash` 含 `children_count` 导致无谓重算、拼音全拼 `LIKE` 全表扫、高亮用 `<mark>` HTML、屏蔽/胶囊/定位细节缺失。

**③ 动哪、不动哪**
- 动：仓库目前只有 README，所有 `src-tauri/`、`src/` 都是新建；只读扫描你配置的目录。
- **绝不动**：`.xmind` 源文件与 `C:\xmind_doc`（只读，测试只读取，不写回）；不改系统 SQLite、不装服务、不开网络端口；API Key 只进系统密钥链，不落库、不进日志。
- 数据只落在应用私有数据目录的一个 SQLite 文件和模型缓存目录，随时可整库删除重建（源文件即真相）。

**④ 风险与回退**
- 向量暴力扫描：10 万节点×1024 维约 400 MB，不能常驻内存 → 流式分块扫描 + 高精度档建议 ≤3 万节点（超限给出提示并回退轻量档）。
- `ort`/`bge-m3` 的打包体积与可得性是技术风险 → Wave 3 先做 1 天 spike；不通过则“高精度多语档”换 `multilingual-e5-base`，仅改模型清单一条，契约与前端不变。
- 窗口定位是“尽力而为”：任何一步失败都降级为只打开文件，并且一定还原剪贴板（用户期间自己复制了新内容则不覆盖）。默认关闭，按次开启。
- 解析失败/超限：只跳过该文件，保留上一次成功索引并标“过期”，不影响其他文件。
- 整体回退：语义功能一键关闭回到纯字面检索；数据库损坏则隔离备份后从源文件重建（目录与屏蔽设置先备份再迁移）。

**⑤ 分几步、怎么验**
共 **4 个波次**（见 `tasks.md`）：W1 契约冻结+存储+解析 → W2 扫描监听增量+字面检索+树/大纲 → W3 语义三后端+模型下载+融合 → W4 托盘/快捷键/定位/复制+联调验收。契约冻结后后端线与前端线并行（前端先对 Mock 开发）。验收看第 4.4 节门禁表：真实 ZIP 夹具（含 Zip Bomb、JSON/XML 同包）、`C:\xmind_doc` 59 个真实文件只读冒烟、CJK/拼音短词用例、改名/拖拽重算集合断言、真实 IPC 联调、剪贴板还原实测；每一项都要真实断言，不接受“返回 200 就算过”。

---

## 1. 系统边界与模块划分

### 1.1 技术栈与进程模型

- **Tauri 2**：Rust 后端独占文件系统、SQLite、网络、密钥链、模拟输入；React + Vite + TypeScript 前端只通过 Tauri IPC 读写，不持有数据库、密钥或任意路径能力。不开本地 HTTP 端口，不要求用户安装 Python/数据库/模型服务。
- 单实例（`tauri-plugin-single-instance`）；常驻托盘；全局快捷键（默认 `Alt+Space`，冲突时保留托盘入口并 `app-notification` 提示）；`Esc`/关闭窗口只隐藏，托盘“退出”才停止任务并关库。
- 仅依赖链：`commands → {search, tree, library(watcher+exclusion), semantic} → storage`，`parser` 与 `semantic` 互不依赖，`storage` 不依赖业务模块。前端仅 `src/lib/ipc.ts` 一处调用 `invoke`。

### 1.2 目录结构（仅锁骨架，前端组件树由视觉门禁后的前端线决定）

```
src-tauri/src/
  main.rs / lib.rs          # Builder、托盘、快捷键、单实例、状态装配（AppState）
  error.rs                  # AppError + 错误码（序列化契约，见 §3.4）
  dto.rs                    # 契约 DTO（serde camelCase），契约唯一源码位置
  commands/                 # 按功能分文件，仅做参数校验/编排：library.rs search.rs tree.rs system.rs semantic.rs
  parser/                   # Parser trait、limits.rs（Zip 预算）、json.rs、xml.rs、flatten.rs（展平+哈希）
  storage/                  # open/WAL/迁移 schema.rs、各表 DAO
  library/                  # scanner.rs watcher.rs diff.rs exclusion.rs（目录/屏蔽/胶囊）
  search/                   # lexical/{fold,pinyin,encode,query}.rs retriever.rs fusion.rs service.rs
  semantic/                 # Embedder trait、onnx.rs ollama.rs openai.rs、manifest.rs download.rs、worker.rs、vector.rs
  desktop/                  # locate.rs（窗口轮询+剪贴板+按键）、clipboard.rs、keystore.rs（keyring）
  tests/                    # 集成测试、fixtures（程序生成的 .xmind）、eval/（可替换评测集）
src/lib/ { types.ts, ipc.ts, ipc.mock.ts, events.ts }   # 前端契约层（Wave 1 产出，视觉层不得绕过）
```

### 1.3 模块职责（高内聚，不为凑并行而拆）

| 模块 | 职责 | 对外承诺 |
|---|---|---|
| `parser` | 把单个 `.xmind` 变成统一的有序画布森林 | 见 §1.4，纯函数、无 I/O 副作用（只读文件）、受体积预算约束 |
| `storage` | 唯一的 SQLite 访问层：单写连接 + 只读连接，迁移，事务 | 其他模块不写裸 SQL 文件系统路径；写入走 `Mutex<Connection>` 串行 |
| `library` | 目录/屏蔽/胶囊、启动扫描、监听、节点级 Diff | 唯一写 `files/topics/topic_lex/topics_fts` 的模块（单文件一个事务） |
| `search` | 字面检索（CJK/英文/拼音）、`Retriever` 抽象、RRF 融合、分页分组 | `search::service::search(req)` 是 IPC 与未来 CLI 共用的唯一入口 |
| `semantic` | `Embedder` 三后端、模型清单/下载/校验、后台向量 worker、向量扫描 | 只读 `topics` 的待算文本，只写 `embeddings`；可整体关闭 |
| `desktop` | 剪贴板、定位、密钥链、托盘/快捷键 | 所有“碰操作系统”的副作用集中于此，可在非 Windows 降级 |

### 1.4 `Parser` 契约（红队 6：Zip Bomb + 新旧版优先级）

- **格式选择（严格）**：只匹配 ZIP 中央目录里**根目录精确条目名**。存在 `content.json` ⇒ **只**解析它；它即便为空/损坏/版本不支持也**不回退** `content.xml`，该文件整体失败（保留旧索引并标 `stale`）。仅当 `content.json` 不存在才读 `content.xml`（XMind 8）。两者皆无 ⇒ `UNSUPPORTED_FORMAT`。**不得依赖条目顺序或 `manifest.json` 判断**。依据：真实样本（`C:\xmind_doc`，只读抽检 8/59 个）均同时含 `content.json` 与兼容桩 `content.xml`。
- **体积预算（常量集中在 `parser/limits.rs`，可调但必须有）**：`.xmind` 文件 ≤ 512 MiB；ZIP 条目数 ≤ 10,000；目标条目声明解压 ≤ 64 MiB 且**实际读取量**用 `Read::take(limit+1)` 持续验限（不信声明）；膨胀比 ≤ 200；单文件 topic 数 ≤ 100,000；嵌套深度 ≤ 128（与 `serde_json` 默认递归上限一致）；单文件解析墙钟 ≤ 10 s；同时解析 ≤ 2 份。
- **只读内存解压**：仅流式读取目标一个条目到有界缓冲，绝不写盘解压、不递归打开附件、拒绝路径穿越/加密/重复条目名。JSON 用带 `#[serde(default)]` 的强类型结构（忽略未知字段，避免 `Value` 内存膨胀）；XML 用 `quick-xml` 拉取模式，遇 `DOCTYPE`/实体直接失败（禁 DTD、不展开实体、不外联）。
- **输出**：`ParsedFile{ format, sheets[ {id,title,ordinal,root:ParsedTopic} ] }`；`ParsedTopic{ id, kind(root/attached/detached), title, notes_plain, labels[], children[] }`。备注优先 `plain`，缺失则剥富文本标签（保留段落分隔）；标签保留独立值。缺失/重复的 topic id 生成确定性合成 ID（`~{sheetOrdinal}.{祖先序号链}`）。展平阶段计算 §2.3 的三个哈希。拒绝环/悬空父/无画布。单节点异常跳过该子树，其余继续。
- **失败隔离**：任何解析失败/超限 ⇒ `files.status=failed|stale` + `last_error`（脱敏原因码），不发布半棵树，继续下一个文件。

---

## 2. 数据模型与存储设计

### 2.1 选型

单文件 **SQLite（`rusqlite` bundled，含 FTS5）**，WAL + 外键 + `busy_timeout=5000`。不引入图库/向量库/对象存储/缓存服务：邻接表足以表达有序森林，向量以 BLOB 与节点同库，随节点级联失效。模型文件独立存放于应用数据目录 `models/`。凭据仅在系统密钥链。

**红队 1（SQLite 无 ICU）**：FTS5 **不依赖 ICU、不依赖 `unicode61` 分词中文**。Rust 侧把文本切成“单字 + 相邻双字”，编码为纯 ASCII 词项后交给内置 `ascii` tokenizer；FTS5 只做**候选召回**，命中必须回查 `topic_lex` 投影做**连续子串验证**后才排名。

### 2.2 物理 Schema（迁移版本用 `PRAGMA user_version`；首次建库 = 版本 1）

```sql
CREATE TABLE directories (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  path TEXT NOT NULL UNIQUE,              -- 规范化绝对路径（真实路径，不穿越软链接）
  alias TEXT, enabled INTEGER NOT NULL DEFAULT 1,
  state TEXT NOT NULL DEFAULT 'scanning', -- scanning|watching|offline
  created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE files (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  dir_id INTEGER NOT NULL REFERENCES directories(id) ON DELETE CASCADE,
  rel_path TEXT NOT NULL,                 -- 以 '/' 分隔、NFC，用于展示
  rel_key  TEXT NOT NULL,                 -- rel_path 大小写折叠（Windows 大小写不敏感匹配用）
  subdir   TEXT NOT NULL DEFAULT '',      -- 一级子目录名（折叠键同规则）；根直属文件为 ''
  file_name TEXT NOT NULL,                -- 含扩展名，展示用
  file_stem TEXT NOT NULL,                -- 不含扩展名，参与 embed 文本
  file_size INTEGER NOT NULL DEFAULT 0, mtime_ms INTEGER NOT NULL DEFAULT 0,
  file_hash TEXT,                         -- SHA-256；size+mtime 不变则不重算
  format TEXT NOT NULL DEFAULT 'json',    -- json|xml
  parser_version INTEGER NOT NULL DEFAULT 1,
  sheet_count INTEGER NOT NULL DEFAULT 0, topic_count INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL DEFAULT 'ok',      -- ok|failed|stale
  last_error TEXT,
  excluded INTEGER NOT NULL DEFAULT 0,    -- 物化的屏蔽结果，所有读路径必须 excluded=0
  rev INTEGER NOT NULL DEFAULT 0,         -- 每次成功发布 +1
  last_indexed_at TEXT,
  UNIQUE(dir_id, rel_key)
);
CREATE INDEX idx_files_dir_subdir ON files(dir_id, subdir);

CREATE TABLE topics (
  id INTEGER PRIMARY KEY AUTOINCREMENT,   -- topic_pk，不回收
  file_id INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
  topic_id TEXT NOT NULL,                 -- XMind 源 ID（缺失/重复时为合成 ID）
  parent_topic_id TEXT,                   -- NULL = 画布根
  sheet_id TEXT NOT NULL, sheet_title TEXT NOT NULL DEFAULT '', sheet_ordinal INTEGER NOT NULL DEFAULT 0,
  kind TEXT NOT NULL DEFAULT 'attached',  -- root|attached|detached
  title TEXT NOT NULL, notes_plain TEXT NOT NULL DEFAULT '',
  labels_json TEXT NOT NULL DEFAULT '[]',
  depth INTEGER NOT NULL DEFAULT 0, sort_order INTEGER NOT NULL DEFAULT 0,
  breadcrumb TEXT NOT NULL DEFAULT '',    -- 画布\x1F祖先…\x1F当前，\x1F 连接，仅展示用，可由结构更新刷新
  lex_hash   TEXT NOT NULL,               -- 字面指纹：title+notes+labels（决定是否重写 FTS/投影）
  embed_hash TEXT NOT NULL,               -- 语义指纹：见 §2.3，与结构字段解耦
  UNIQUE(file_id, topic_id)
);
CREATE INDEX idx_topics_file_parent ON topics(file_id, parent_topic_id, sort_order);

-- 字面投影（Rust 生成；验证与排名读它，不用 LIKE 扫 topics）
CREATE TABLE topic_lex (
  topic_pk INTEGER PRIMARY KEY REFERENCES topics(id) ON DELETE CASCADE,
  title_fold TEXT NOT NULL, notes_fold TEXT NOT NULL, labels_fold TEXT NOT NULL,
  pinyin_full TEXT NOT NULL DEFAULT '',   -- 标题全拼，无声调、无空格连写，ü→v
  pinyin_init TEXT NOT NULL DEFAULT '',   -- 标题首字母串
  lex_version INTEGER NOT NULL DEFAULT 1
);

-- 独立同步 FTS5（非 external-content、非触发器；与 topic_lex 同事务由 Rust 写入，rowid = topics.id）
CREATE VIRTUAL TABLE topics_fts USING fts5(terms, tokenize='ascii', detail='none');

CREATE TABLE exclusions (                 -- 红队 4
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  dir_id INTEGER NOT NULL REFERENCES directories(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK(kind IN ('dir','file')),
  rel_path TEXT NOT NULL, rel_key TEXT NOT NULL,   -- 相对 dir.path，'/' 分隔
  created_at TEXT NOT NULL DEFAULT (datetime('now')),
  UNIQUE(dir_id, kind, rel_key)
);

CREATE TABLE embeddings (
  topic_pk INTEGER NOT NULL REFERENCES topics(id) ON DELETE CASCADE,
  model_id TEXT NOT NULL,
  embed_hash TEXT NOT NULL,               -- 生成该向量时节点的 embed_hash
  dim INTEGER NOT NULL, vec BLOB NOT NULL,-- L2 归一化 f32 little-endian
  created_at TEXT NOT NULL DEFAULT (datetime('now')),
  PRIMARY KEY (topic_pk, model_id)
);
CREATE INDEX idx_embeddings_model ON embeddings(model_id);

CREATE TABLE model_registry (
  model_id TEXT PRIMARY KEY,              -- 如 onnx:bge-small-zh-v1.5@<rev>#s1；换权重/模板/池化即换 ID
  kind TEXT NOT NULL CHECK(kind IN ('onnx','ollama','openai')),
  tier TEXT,                              -- onnx: fast|precise
  display_name TEXT NOT NULL, dim INTEGER NOT NULL,
  schema_version INTEGER NOT NULL DEFAULT 1,  -- 输入模板/分词/截断/池化/归一化规则版本
  config_json TEXT NOT NULL DEFAULT '{}',     -- endpoint、model 名等；禁止出现密钥
  is_active INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);  -- shortcut、locate_enabled、search 默认项等
```

### 2.3 指纹与增量（红队 2：父改名/子树拖拽自动重算，结构更新解耦）

- `lex_hash = SHA256(len-prefixed(title, notes_plain, labels))`。
- **`embed_text`（模型输入文本，确定性模板 `embed_text_v1`）**：`文件名(stem) › 画布标题 › 祖先标题链(根→父) › 当前标题`，换行后接备注与标签。**祖先只带标题，不带祖先备注**；不含 `depth/sort_order/children_count/路径`。
- **`embed_hash = SHA256("embed_text_v1" ‖ embed_text)`**：因此文件改名、画布改名、任一祖先改名、整棵子树换父、本节点标题/备注/标签变化都会改变受影响节点的 `embed_hash`；同父拖动排序、折叠、增删兄弟都不会。
- **待算判定唯一规则**：对活动模型 `M`，节点“需要向量” ⇔ 不存在 `embeddings(topic_pk, M)` 或其 `embed_hash ≠ topics.embed_hash`。不需要任务表、租约或版本号扫描；崩溃重启自然续算。
- **节点级 Diff（`library/diff.rs`，以 `(file_id, topic_id)` 匹配）**：
  - 新增/删除：增删 `topics`、`topic_lex`、`topics_fts`、`embeddings`（级联）。
  - `lex_hash` 变：重写 `topic_lex` 与 `topics_fts`。
  - `embed_hash` 变：只更新 `topics.embed_hash`，向量自然变成“待算”。
  - 仅结构字段（`parent/sort_order/depth/breadcrumb`）变：只 `UPDATE topics`，**零字面重写、零向量重算**。
  - 单文件一个事务（节点+投影+FTS+`files.rev`），向量在事务外异步计算；写回向量须在事务内再校验 `embeddings.embed_hash == topics.embed_hash` 且文件未被屏蔽，防止迟到结果覆盖新内容。
  - 目标断言：`A→B→C`，改 B 标题 ⇒ 重算集 `{B,C}`；B 移到另一父 ⇒ `{B,C}`；同级调序 ⇒ `∅`；只改 B 备注 ⇒ `{B}`；同名父互移不串用旧向量。

### 2.4 字面检索编码（红队 1 细节）

- **折叠**：NFKC + 小写；保留原文展示。`topic_lex.*_fold` 存折叠后文本。
- **拼音**：随包拼音词库（`pinyin` crate，词组优先、多音字取确定读音，不展开组合）；标题生成无声调连写全拼与首字母串。仅标题参与拼音通道（标签/备注不生成拼音，控制体积）。
- **词项编码（`search/lexical/encode.rs`）**：通道前缀 `t`(标题) `n`(备注) `l`(标签) `p`(全拼) `i`(首字母) + 单字 6 位十六进制码点；相邻双字为前缀 + 两个 6 位码点。示例标题“中文检索” → `t004e2d t006587 t004e2d006587 …`。所有词项为 `[a-z0-9]`，用空格分隔写入 `topics_fts.terms`。英文/数字/拼音字母同样按字符单字+双字编码，因此 `staP`（折叠为 `stap`）可命中 `FastAPI`，`zhongwen`、`zw`、`chongqing` 可命中对应通道。
- **查询**：折叠后按同规则编码；1 字用单字词项，≥2 字取相邻双字词项做 AND（`MATCH` 表达式仅由内部编码拼装，用户输入的引号/通配符/运算符一律按字面）；每通道取候选上限 2,000，**回查 `topic_lex` 做连续子串验证后才参与排名**（防止乱序双字、跨字段拼接命中）；`%` `_` 等符号按字面。
- **排名**：节点级确定性分层：标题完全相等 > 标题子串 > 标签 > 备注 > 全拼 > 首字母，同层按首次出现位置、字段长度、`topics.id`。每节点保留全部命中依据 `matchedBy`。
- **降级**：FTS5 自检失败或重建期间，对 `topic_lex` 做可取消的顺序验证（带 `degraded.reason`），不得把“索引缺失”当零命中。

---

## 3. API 与通信契约（前后端并行唯一合同）

**契约：`xms.ipc` 版本 `1.0.0`；唯一维护者：后端线 Wave 1 的契约负责人（`src-tauri/src/dto.rs` 为源码真相，`src/lib/types.ts` 由其同版镜像）。** Owner 拍板后冻结；Wave 1 同步交付：`dto.rs`、`types.ts`、`ipc.ts`（`invoke` 封装）、`ipc.mock.ts`（前端线无后端也能开发）、`src-tauri/tests/fixtures/ipc/*.json`（金样例，Rust 序列化测试与前端类型/Mock 测试共用，防两端失配）。

### 3.1 通则

- 传输：Tauri 命令（`invoke`）。命令名 snake_case；JS 侧参数 camelCase（Tauri 自动映射）；DTO 字段统一 `camelCase`（`#[serde(rename_all="camelCase")]`）。ID 为 `number`（`i64`，不超过 2^53）。时间为 ISO-8601 字符串。
- 启动握手：`get_app_info` 返回 `{ appVersion, ipcVersion:"1.0.0" }`；前端发现主版本不一致 ⇒ 拒绝运行并提示。
- 错误：命令失败返回 `AppError`：`{ code:string, message:string, retryable:boolean, field?:string }`，`message` 脱敏（不含路径之外的内容正文、不含密钥）。
- 并发与幂等：写操作（目录/屏蔽/设置）为幂等语义（相同参数重复调用结果一致，重复 `add` 返回已有记录而非报错）；索引写入全局串行；搜索并发。`search` 携带 `requestId?: string`，后端只处理最新请求（旧请求被取消返回 `CANCELLED`）。
- 安全面：capability 仅授权主窗口所需最小集合（`core:default`、事件、`dialog:open`），**不授权 shell/fs/opener 给前端**；所有打开/读取均由后端按 `file_id` 从数据库解析路径并校验“位于已管理目录内且未屏蔽”，前端不能传任意路径（唯一例外 `add_directory` 的路径来自原生目录对话框并在后端规范化校验）。
- 屏蔽路径：`files.excluded=1` 的文件对 `search / get_local_tree / get_outline / copy_branch_markdown / open_file_and_locate` 一律视为不存在（`NOT_FOUND`），向量 worker 也不处理。

### 3.2 共享类型（TypeScript 视角，Rust 同构）

```ts
type Id = number;
interface Directory { id: Id; path: string; alias: string|null; enabled: boolean;
  state: 'scanning'|'watching'|'offline'; fileCount: number; }
interface Capsule {                 // 一级子目录快捷胶囊
  dirId: Id; subdir: string;        // subdir==='' 表示“根直属文件”集合
  displayName: string; fileCount: number; excluded: boolean; // 该子目录被整体屏蔽
}
interface Exclusion { id: Id; dirId: Id; kind: 'dir'|'file'; relPath: string; }
interface PathFilter { dirId: Id; subdir?: string|null }  // subdir 省略/null=整个目录；''=仅根直属文件
type SearchMode = 'lexical'|'semantic'|'hybrid';
interface SearchRequest {
  query: string;                    // 去首尾空白后 1–256 个 Unicode 标量
  mode: SearchMode;                 // 默认 'hybrid'；语义不可用自动降级为 lexical
  limit?: number; offset?: number;  // limit 1–200，默认 50；候选集总上限 500
  pathFilters?: PathFilter[];       // 空/缺省=全部启用目录；多项取并集
  fileId?: Id;                      // 额外限制到单个文件
  requestId?: string;
}
type MatchBy = 'exact'|'substring'|'label'|'notes'|'fullPinyin'|'initials'|'semantic';
interface Hit {
  fileId: Id; dirId: Id; fileName: string; relPath: string; fileStale: boolean;
  topicId: string; title: string; titleRanges: [number, number][]; // UTF-16 区间，禁 HTML 高亮
  snippet: string;                  // 纯文本备注摘要
  labels: string[]; sheetTitle: string; breadcrumb: string[]; depth: number;
  matchedBy: MatchBy[]; score: number; rank: number;
}
interface FileGroup { fileId: Id; fileName: string; relPath: string; count: number; bestRank: number; hits: Hit[]; }
interface SearchResponse {
  total: number;                    // 受 500 候选上限约束
  truncated: boolean;
  hits: Hit[];                      // 全局顺序（平铺视图）
  groups: FileGroup[];              // 由同一批 hits 按文件分组，组序取组内最佳 rank（折叠视图）
  coverage: { mode: 'lexical'|'hybrid'; vectorReady: number; eligible: number };
  degraded?: { reason: 'semanticOff'|'modelMissing'|'building'|'timeout'|'providerError'|'partialCoverage' };
  tookMs: number;
}
interface Crumb { topicId: string|null; title: string; }   // 首项为画布(topicId=null)
interface TreeNode { topicId: string; parentTopicId: string|null; title: string; notes: string; labels: string[];
  depth: number; hasChildren: boolean; ordinal: number; kind: 'root'|'attached'|'detached'; }
interface LocalTree { path: Crumb[]; parent: TreeNode|null; focus: TreeNode; siblings: TreeNode[]; children: TreeNode[]; fileRev: number; }
interface OutlineNode { topicId: string; parentTopicId: string|null; sheetId: string; depth: number; title: string; notes: string; labels: string[]; }
interface Outline { fileId: Id; fileRev: number; sheets: {sheetId:string; title:string}[]; nodes: OutlineNode[]; } // 先序、按画布序
interface IndexingStatus { state: 'idle'|'scanning'|'indexing'; current: number; total: number;
  currentFile: string|null; failedFiles: number; embedPending: number; }
interface LocateResult { opened: boolean;
  locate: 'skipped'|'unsupported'|'sent'|'aborted';
  clipboard: 'untouched'|'restored'|'changed'|'restoreFailed'; reason?: string; }
type ModelTier = 'fast'|'precise';
interface SemanticConfig {
  provider: 'off'|'onnx'|'ollama'|'openai';
  onnxTier?: ModelTier;
  baseUrl?: string; model?: string;               // ollama/openai
  cloudConsent?: boolean;                         // provider==='openai' 必须为 true
}
interface SemanticStatus {
  config: SemanticConfig; modelId: string|null; ready: boolean;
  packages: { tier: ModelTier; state: 'missing'|'partial'|'installed'|'invalid'; bytes: number; total: number }[];
  hasApiKey: boolean; lastError: string|null; vectorReady: number; eligible: number;
}
interface Settings { shortcut: string; locateEnabled: boolean; }
```

### 3.3 命令表（`xms.ipc` 1.0.0，共 25 个）

| 分组 | 命令 | 参数 | 返回 | 说明 |
|---|---|---|---|---|
| 系统 | `get_app_info` | — | `{appVersion, ipcVersion}` | 版本握手 |
| 系统 | `get_settings` / `update_settings` | — / `Settings` | `Settings` | 快捷键注册失败返回 `HOTKEY_CONFLICT` 并保留旧值 |
| 目录 | `list_directories` | — | `Directory[]` | |
| 目录 | `add_directory` | `path, alias?` | `Directory` | 校验存在、规范化；拒绝重复及祖孙重叠；不跟随软链接/联接点 |
| 目录 | `remove_directory` / `toggle_directory` | `dirId` / `dirId, enabled` | `void` | 移除不删源文件；级联清除索引与屏蔽规则 |
| 目录 | `rescan_directory` | `dirId` | `void` | 异步，进度走事件 |
| 胶囊/屏蔽 | **`list_directory_capsules`** | `dirId?` | `Capsule[]` | 省略则返回全部启用目录；含 `subdir=''` 根直属集合；每个一级子目录一项 |
| 胶囊/屏蔽 | `list_exclusions` | `dirId?` | `Exclusion[]` | |
| 胶囊/屏蔽 | **`add_exclusion`** | `dirId, kind, relPath` | `Exclusion` | 提交即物化 `files.excluded`；目录按**路径段**匹配（屏蔽 `a` 不误伤 `ab`），文件精确匹配；根直属集合不可整体屏蔽 |
| 胶囊/屏蔽 | **`remove_exclusion`** | `exclusionId` | `void` | 立即恢复可见（索引保留），并触发该范围向量补算 |
| 检索 | `search` | `req: SearchRequest` | `SearchResponse` | 含 `pathFilters` 路径筛选；屏蔽恒优先于筛选 |
| 预览 | `get_local_tree` | `fileId, topicId, siblingLimit?` | `LocalTree` | 局部树：路径、父、焦点、同级、子级（源顺序） |
| 预览 | `get_outline` | `fileId` | `Outline` | 整图只读大纲，全部画布先序 |
| 复制/打开 | `copy_branch_markdown` | `fileId, topicId` | `{nodeCount, bytes}` | 后端生成（两空格缩进列表、转义、含全部后代）并写入剪贴板；>4 MiB 拒绝 |
| 复制/打开 | **`open_file_and_locate`** | `fileId, topicId, locate: boolean` | `LocateResult` | 见 §4.3；`locate=false` 或非 Windows 仅打开 |
| 状态 | `get_indexing_status` | — | `IndexingStatus` | |
| 语义 | `get_semantic_status` | — | `SemanticStatus` | |
| 语义 | `configure_semantic` | `SemanticConfig` | `SemanticStatus` | `provider=off` 立即停用；切换模型即新 `model_id`，后台重建 |
| 语义 | `set_api_key` / `clear_api_key` | `secret: string` / — | `void` | 只写不读，写入 OS 密钥链；任何响应/日志不回显 |
| 语义 | `download_model` / `cancel_model_download` | `tier, source` / — | `void` | `source: 'auto'|'huggingface'|'hf-mirror'|'modelscope'`；进度走事件，支持断点续传 |
| 语义 | `test_semantic_connection` | — | `{ok, dim?, latencyMs?, error?}` | 用于 Ollama/OpenAI 连通性与维度探测 |

### 3.4 事件（后端→前端，仅传状态与计数，不传命中正文）

| 事件 | Payload |
|---|---|
| `indexing-progress` | `{state, current, total, currentFile}` |
| `files-changed` | `{dirId, added:number, removed:number, modified:number}`（前端据此重拉当前查询/树） |
| `semantic-progress` | `{vectorReady, eligible}` |
| `model-download-progress` | `{tier, downloaded, total, source, state:'downloading'|'verifying'|'done'|'failed'}` |
| `app-notification` | `{level:'info'|'warn'|'error', code:string, message:string}` |

### 3.5 错误码（`AppError.code`，枚举固定）

`VERSION_MISMATCH`、`INVALID_ARGUMENT`、`NOT_FOUND`、`OUT_OF_SCOPE`、`DIRECTORY_OVERLAP`、`UNSUPPORTED_FORMAT`、`ARCHIVE_LIMIT`、`PARSE_FAILED`、`STALE_FILE`、`CANCELLED`、`BUSY`、`OFFLINE`、`IO_ERROR`、`DISK_FULL`、`TIMEOUT`、`HOTKEY_CONFLICT`、`KEYCHAIN_UNAVAILABLE`、`CONSENT_REQUIRED`、`MODEL_INVALID`、`MODEL_DOWNLOAD_FAILED`、`PROVIDER_ERROR`、`CLIPBOARD_ERROR`、`OPEN_FAILED`、`INTERNAL`。`retryable` 由后端按码给定（`BUSY/TIMEOUT/IO_ERROR/PROVIDER_ERROR/MODEL_DOWNLOAD_FAILED` 为 true）。

---

## 4. 非功能底线与异常回退

### 4.1 数据、权限与隔离

- 索引库、WAL、模型缓存位于当前 OS 用户私有应用数据目录；不声称加密 SQLite。无遥测、无远程字体/脚本；CSP 仅允许本地资源。日志（`tracing`）仅含错误码、阶段、计数、耗时，**禁止**查询词、路径全文、标题、备注、剪贴板、密钥、服务原始响应。
- 源文件只读；`C:\xmind_doc` 仅作只读测试语料，测试代码不得写入该目录。
- 展示内容一律视为不可信纯文本（高亮用区间，不用 HTML）；Markdown 复制时转义标题/备注/标签中的特殊字符。
- **云端外发边界**：仅 `provider=openai` 且 `cloudConsent=true` 且密钥链有密钥才会发送 `embed_text`（文件名、画布、祖先标题、标题、备注、标签，绝不含绝对路径/原 ZIP）；被屏蔽文件和禁用目录永不外发；撤销同意/清除密钥立即停止后续请求。密钥链不可用拒绝明文兜底（`KEYCHAIN_UNAVAILABLE`）。HTTPS 强制（Ollama 仅限回环地址 `http://127.0.0.1`/`localhost`）；禁止 URL 内嵌凭据与跨源重定向转发授权头。

### 4.2 扫描、监听与并发

- 多目录：`add_directory` 规范化真实路径，拒绝重复及祖孙重叠，不跟随软链接/联接点；一级子目录生成胶囊，根直属文件单列。
- 监听：先挂 `notify` 再遍历；同路径 **1.5 s 防抖**（合并临时文件替换/重命名两端）；启动做 size+mtime 快速跳过，不一致才算 SHA-256；监听溢出/队列满 ⇒ 该目录整体待复扫。仅在**成功遍历完整**后才删除“磁盘上已消失”的文件记录；目录不可达标 `offline`，保留索引并禁止打开。
- 读取被占用（Windows `os error 32`）：按 1 s/2 s/4 s 重试，仍失败保持旧版本标 `stale`，等下次变更。
- 单写连接（`Mutex<Connection>`）串行索引；搜索使用独立只读连接（WAL 并发读）；单次事务≤500 节点分批提交；`SQLITE_BUSY` 最多 3 次退避。后台向量 worker 让位于交互查询（查询进行中批间暂停，后台批大小 ≤16）。
- 资源上限：脏路径队列 2,048（超量合并为目录复扫）；磁盘不足暂停建库/下载/向量，已提交结果仍可读；退出限时 3 s 收尾。

### 4.3 `open_file_and_locate`（红队 5）

默认**关闭**：仅当前端传入 `locate=true`（来源于设置开关 `locateEnabled`）且为 Windows 才尝试；否则只打开文件，返回 `locate:'skipped'|'unsupported'`。

1. 重新校验：文件在已管理目录、未屏蔽、存在；过期/离线先提示。通过系统关联打开（后端 `opener` 能力，禁拼命令行）；失败 ⇒ `OPEN_FAILED`。
2. **剪贴板备份**：读取并记录 `GetClipboardSequenceNumber`；仅文本类剪贴板可无损备份，若含图片/文件等无法备份 ⇒ 跳过定位（`locate:'aborted'`，`clipboard:'untouched'`）。
3. **窗口标题轮询**：每 100 ms，最长 5 s，要求同时满足：属于 XMind 进程、可见顶层窗口标题**唯一**包含目标文件名（stem）、且为前台窗口。多个/零个/无权限 ⇒ 不模拟输入，仅保留“已打开”，提示手动查找。禁止强抢焦点。
4. **按键序列**：把节点标题写入剪贴板（记录新序列号）→ `Ctrl+F` → 等待 150 ms → `Ctrl+V` → `Enter`。每步之前复核前台窗口仍是目标窗口且剪贴板序列号仍是本次写入的；失焦或用户改写 ⇒ 立即中止。
5. **统一收尾（成功/失败/超时均执行）**：仅当剪贴板序列号仍为本次写入时还原备份（用户期间自行复制的新内容优先，返回 `clipboard:'changed'`）；占用时 500 ms 内有限重试，失败返回 `restoreFailed` 并提示。进程被强杀无法保证还原，不持久化剪贴板内容。
6. 全程 `spawn_blocking` + 全局互斥（同一时刻仅一个定位）；`sent` 仅表示按键已发送，同名主题不保证唯一定位。实现依赖：`windows`（枚举窗口/序列号）、`enigo`（按键）、`arboard`（剪贴板）。

### 4.4 可执行验收门禁（后续实现必须以真实 ZIP、随包 SQLite、真实 Tauri IPC 验证）

| 编号 | 场景与操作 | 必须观察到的结果 |
|---|---|---|
| G1 | 程序生成 `.xmind` 夹具：JSON+XML 标题冲突 / JSON 损坏而 XML 正常 / 仅 XML 多画布 / 重复条目 / 声明大小虚报 / 高压缩比 / 含外部实体 | 分别：只命中 JSON；整文件失败且**不回退 XML**；完整还原旧版面包屑、备注、标签；危险样本无落盘解压、无外联、无半成品，后续文件正常入库 |
| G2 | `C:\xmind_doc` 59 个真实文件（只读） | 0 panic；解析 topic 数 ≥ 客户端可见节点数 98%（抽样人工对照）；文件未被修改（前后哈希一致） |
| G3 | 两目录含同名一级子目录；停机改文件后启动；事件风暴/原子替换；断盘 | 不串目录；漏事件由扫描补齐；断盘不删索引；屏蔽 `a` 不误伤 `ab`；屏蔽后 `search/tree/outline/copy/open` 全部 `NOT_FOUND`；`remove_exclusion` 后立即恢复 |
| G4 | 断网、无模型，录入“中文检索”“FastAPI”“重庆”及含 `%`、`_` 的备注 | `中`、`文检`、`staP`、`zhongwen`、`zw`、`chongqing` 与字面符号命中预期字段；乱序双字、跨字段拼接不命中；`swdt`→“思维导图” |
| G5 | 构建 `A→B→C`、`D→E`：改 B 标题；B 移到 D；同级调序；只改 B 备注；同名父互移；文件改名 | 新增待算集依次为 `{B,C}`、`{B,C}`、`∅`、`{B}`、（互移节点自身及其后代）、（该文件全部节点）；迟到旧结果不覆盖新向量 |
| G6 | 模型下载：中断续传、换源、摘要错误、缺 `tokenizer.json`；切换同维异模型/仅改 `schema_version` | 续传自断点；摘要错误/缺分词器不得激活且保留旧包；不混用 `model_id`；覆盖数最终等于可见节点数；拒绝同意或密钥链不可用时外发请求数为 0 |
| G7 | ONNX 两档对同批文本与参考向量比对；Ollama 本机；OpenAI 兼容真实或本地桩（桩须单列标注） | 余弦 ≥0.999；维度漂移/零向量/非有限数被拒；超时 800 ms 降级为字面结果并带 `degraded.reason` |
| G8 | 同版 IPC：多页分组与平铺、跨画布大纲、局部树、复制；并发两次相同配置写 | 分组展开与平铺节点集合一致；复制文本逐字匹配期望；写操作幂等；错版本调用 `VERSION_MISMATCH` |
| G9 | 实机：托盘/快捷键/Esc/打开/定位；依次注入同名窗口、失焦、剪贴板被用户改写 | 收起后仍可检索；可信窗口收到查找并还原原剪贴板；其余场景不向错误窗口粘贴、不覆盖新剪贴板，返回值准确区分打开与定位 |
| G10 | 迁移中断、磁盘写满、库损坏、模型错维、持续限流 | 库损坏时备份隔离并重建，目录与屏蔽设置从备份恢复；关闭语义后字面检索仍可用 |
| G11 | 凭据与日志检查 | 仓库与日志中无密钥明文；`gitleaks`/等价扫描通过 |

性能目标（记录不阻断，数据集 10,000 topic 为门禁、100,000 为观察）：字面搜索 P95 ≤ 300 ms；单文件 10 节点变更到索引更新 ≤ 3 s（含 1.5 s 防抖）；冷启 100 文件/5,000 topic 全量 ≤ 30 s；空闲内存 ≤ 150 MB、10,000 topic 查询 ≤ 300 MB；全局快捷键呼出/`Esc` 收起 ≤ 200 ms；ONNX 轻量档单条 ≤ 100 ms、32 条 ≤ 1 s。超标先分析词项体积/候选量/扫描耗时，不得靠删短词召回达标。

### 4.5 迁移与老数据

首个版本无历史数据。规则预留：`user_version` 升级前先复制 `.bak-v{n}`；`lex_version`/`parser_version`/`embed_text` 模板变化 ⇒ 仅重建对应派生数据（词项/重解析/向量），用户配置（directories、exclusions、settings、model_registry）保留；库完整性检查失败 ⇒ 隔离坏库，从备份恢复用户配置并重扫；无法恢复屏蔽规则时暂停扫描与外发直到用户确认。较旧程序遇到更高 `user_version` 拒绝写入。

---

## 5. AI 能力编排与可插拔边界

### 5.1 范围

v1 只有两种可替换能力：**`Retriever`（字面/语义召回）** 与 **`Embedder`（向量化）**。不引入 LLM、RAG 生成链、Reranker、图库、长期记忆、语义查询缓存；不持久化查询向量与搜索历史。导图溯源问答、CLI 桥、`.mm/.opml` 属 v2：CLI 复用 `search::service::search`，新格式只增加 `Parser` 实现。

### 5.2 抽象与默认 Baseline

```rust
trait Retriever { fn retrieve(&self, q: &ScopedQuery) -> Result<Vec<RankedNode>, AppError>; } // LexicalRetriever | VectorRetriever
trait Embedder  { fn model(&self) -> ModelSpec;           // model_id, dim, max_tokens, locality
                  fn embed(&self, purpose: Purpose, texts: &[String]) -> Result<Vec<Vec<f32>>, AppError>; }
```

- **默认 Baseline（立即可跑通）**：`provider=off` 的 `LexicalRetriever`，零配置、断网、无 ICU、无模型。
- **混合**：字面与向量各取前 200 个不同节点，`RRF(d)=Σ 1/(60+rank_i(d))`，并列先字面名次再语义名次再 `topics.id`；先融合去重再截断、分组、分页。语义可召回无字面重合的节点。仅一路可用则沿用该路顺序。
- **查询时序**：授权范围（目录筛选+屏蔽）在查询开始时固定；字面召回与查询编码并行；语义总预算 800 ms，超时取消并返回字面结果 + `degraded.reason`；向量只来自 `embeddings.embed_hash == topics.embed_hash` 且未屏蔽的行，`coverage` 如实汇报。向量精确内积流式分块扫描维护 Top-K，不整表常驻内存；v1 不上 ANN。

### 5.3 三档提供方（红队 3）

| 提供方 | 基线 |
|---|---|
| **ONNX 轻量极速档 `fast`** | `BAAI/bge-small-zh-v1.5`，512 维，CPU，CLS 池化 + L2 归一化，查询加官方检索指令前缀、文档不加；输入上限 512 tokens |
| **ONNX 高精度多语档 `precise`** | `BAAI/bge-m3`（dense，1024 维，量化 ONNX，CLS + L2，多语言）。风险：体积与 `ort` 可得性在 Wave 3 spike 验证，不通过则清单替换为 `intfloat/multilingual-e5-base`（768 维，mean 池化，`query: `/`passage: ` 前缀）；契约与前端不变 |
| **Ollama** | 仅回环地址（默认 `http://127.0.0.1:11434`），`POST /api/embed`，`truncate=false`，按返回顺序映射；本地模型缺失/离线则该提供方暂停，不自动改走云端；应用不代拉模型 |
| **OpenAI 兼容** | 用户确认的 `baseUrl` + `/embeddings`（标准 `POST /v1/embeddings`），按 `data[].index` 还原；缺项/重复/越界/非有限数/零向量/维度漂移一律拒收；Key 经 `keyring` 存取，内存仅在请求时短暂持有（`zeroize`） |

- **两档 ONNX 配齐 `tokenizer.json`**：随应用签名发布 `models.manifest.json`，每个模型列出：上游修订、文件名（`model.onnx`、`tokenizer.json`、必要的 `config.json`/`special_tokens_map.json`）、字节数、SHA-256、维度、池化、`query_prefix/doc_prefix`、`max_tokens`、`schema_version`、各镜像 URL。分词一律用 `tokenizers` crate 加载 `tokenizer.json`；ONNX 推理用 `ort`（CPU；绑定/动态库打包方式在 Wave 3 spike 确定）。推理单批 ≤32（后台 ≤16）。
- **镜像与断点续传**：`source=auto` 时顺序尝试 HuggingFace 官方 → `hf-mirror.com`（HF Mirror）→ ModelScope，也可手动指定；**镜像分发同一制品，不信镜像自报摘要，只信清单 SHA-256**。写入 `.part` 临时文件并记录已收字节与强 `ETag`，用 `Range` + `If-Range` 续传，仅在 `206` 且起始偏移匹配时追加，`200`/验证器变化则从头；每个文件校验 SHA-256，整包校验（含 `tokenizer.json` 存在、试加载、固定输入输出维度断言）通过后**原子发布整包目录**；任何失败保留旧包。连接超时 5 s、无数据 30 s 中止；网络错误/429/5xx 最多重试 3 次（2 s/4 s/8 s 退避，遵守 `Retry-After`）；禁止执行下载内容。
- **模型身份与重建**：`model_id` 绑定提供方、模型名、修订/清单摘要、`schema_version`；任一变化即新 `model_id`，旧向量不复用；切换后后台按“待算判定规则”回填，完成后清理非活动 `model_id` 的向量；失败不影响字面检索。熔断：后台连续 3 次暂时失败暂停 60 s 后单探测放行；鉴权/证书/维度/摘要错误不重试。

### 5.4 评测集替换入口

`src-tauri/tests/eval/` 读取可替换的 UTF-8 JSONL（`XMS_EVAL_SET` 环境变量覆盖默认路径），每行 `{caseId, fixtureId, query, scope?, relevantNodeIds[], forbiddenNodeIds[], category}`，逻辑节点 ID 由夹具清单映射，不绑定行号。默认语料为公开合成导图（中英混合、单字双字、全拼首字母、多音词、同名异父、近义无字面重合、跨目录与屏蔽）。输出 Recall@10、MRR@10、p95、峰值内存、向量调用次数，先跑字面基线，再跑两档 ONNX、Ollama、OpenAI 兼容。放行：确定性字面用例全过；禁入节点命中为 0；近义样本在混合前十含相关项；语义关闭/故障后顺序与字面基线一致。

---

## 附录 A：Rust 依赖（版本在 Wave 1 锁定）

`tauri 2` + `tauri-plugin-{global-shortcut,single-instance,dialog}`、`rusqlite`(bundled)、`serde/serde_json`、`notify`、`sha2`、`walkdir`、`quick-xml`、`zip`、`tokio`、`reqwest`(rustls)、`thiserror`、`tracing`、`pinyin`、`unicode-normalization`、`ort`、`tokenizers`、`keyring`、`zeroize`、`arboard`、`open`(或 opener 插件仅后端调用)；Windows 专用：`windows`、`enigo`。

## 附录 B：前端依赖（视觉方案与组件库由视觉门禁决定）

`react 19`、`vite`、`typescript`、`@tauri-apps/api`、`zustand`、`@tanstack/react-virtual`、`vitest`。控件形态与样式按 `frontend-gate.md` 与后续 `docs/design-*.md` 执行，本文不规定。
