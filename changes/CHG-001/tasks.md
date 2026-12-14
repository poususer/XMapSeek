# XMapSeek v1.0 波次任务拆解（CHG-001 · tasks.md）

> 依据：`changes/CHG-001/design.md`（终稿，IPC `xms.ipc 1.0.0`）与 `C:\harness\docs\standards\architecture-gate.md`。
> 原则：严格沿用 design.md 第 0 节的 4 个高内聚波次；波内按依赖串行，波间按出口门禁推进；契约冻结后前后端双线并行。
> 本文只拆任务、文件域、依赖与验收命令，不重复设计结论；不写前端视觉排版、栏数、色板或控件形态。前端视觉唯一输入为 `C:\harness\docs\standards\frontend-gate.md` 与 `docs/design-*.md`。

## 0. 执行约定

### 0.1 命令简写

以下简写均在仓库根执行；尖括号为占位符。

| 简写 | 完整命令 |
|---|---|
| `BT <test>` | `cargo test --manifest-path src-tauri/Cargo.toml --test <test>` |
| `BT-IGN <test>` | `cargo test --manifest-path src-tauri/Cargo.toml --test <test> -- --ignored --nocapture` |
| `FT <path>` | `npm run test -- --run <path>` |
| `TC` | `npm run typecheck` |
| `LINT` | `npm run lint` |
| `BLD` | `npm run build` |
| `E2E` | `npm run test:e2e` |
| `CLIPPY` | `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings` |
| `FMT` | `cargo fmt --manifest-path src-tauri/Cargo.toml -- --check` |
| `GITLEAKS` | `gitleaks detect --source . --no-git --redact` |

### 0.2 全局红线

- 契约冻结：`xms.ipc 1.0.0` 的 25 个命令、5 个事件、24 个错误码由 W1-B02 一次冻结；`src-tauri/src/dto.rs` 是源码真相，`src/lib/types.ts` 是同版镜像。任何字段语义、类型或兼容性变化必须暂停受影响的线、重请 Owner 确认并升版，旧版验收作废。
- 前端只经 `src/lib/ipc.ts` 调用；不得直接 `invoke`、不得持有数据库/密钥/任意路径能力。后端按 `file_id` 解析路径并校验“已管理目录内且未屏蔽”。
- 前端控件必须复用 `docs/design-*.md` 与公共 UI 目录；禁止裸原生 `<select>`、`<input type="checkbox|radio">`、裸 `<button>` 与 `alert/confirm/prompt`（纯极简工具页或明确要求原生除外）。
- `C:\xmind_doc` 与所有 `.xmind` 源文件只读；测试只读取，不写回；不开本地 HTTP 端口、不装系统服务、不引入遥测。
- API Key 只进系统密钥链，不落库、不进日志、不在任何响应回显；日志只含错误码、阶段、计数与耗时。
- 核心验收必须真实断言（节点数、集合、逐字文本、哈希、余弦、剪贴板序列号），禁止只验 HTTP 200、渲染不报错或全 Mock 假测试。Mock 仅用于前端并行开发，不作为后端或联调验收证据。
- v1 不引入 LLM、RAG 生成链、Reranker、ANN、图库、长期记忆或查询缓存；语义能力保持可整体关闭。

### 0.3 波次依赖总览

```
W1 契约冻结+存储+解析
      │
      ├── 线 A（后端）──▶ W2 扫描监听增量+字面检索+树/大纲 ──▶ W3 语义三后端+模型下载+融合 ──▶ W4 托盘/快捷键/定位/复制+联调验收
      │
      └── 线 B（前端，W1-B02 冻结后）──▶ W1-F 壳/Mock ──▶ W2-F 搜索/预览/目录 ──▶ W3-F 语义设置 ──▶ W4-F01 切真 IPC ──▶ W4-F03 E2E
```

## 1. 契约冻结与前后端双线并行边界

### 1.1 冻结点

- 冻结任务：`W1-B02` 完成且 `ipc_contract` 双端测试通过；冻结物为 25 个命令、5 个事件、24 个错误码、共享 DTO 与金样例 `src-tauri/tests/fixtures/ipc/*.json`。
- 前端 Mock 必须在冻结时覆盖全部命令与事件，组件不得因后端未完成而等待；W1-B02 之后 `src/lib/**` 只允许契约维护者改动。
- 视觉门禁 `W1-F01` 可与 W1-B01/B02 并行，但其产出 `docs/design-*.md` 必须先于任何业务 UI 任务。

### 1.2 双线边界

| 线 | 起止 | 允许改动 | 禁止事项 |
|---|---|---|---|
| 线 A 后端 | W1-B03 起至 W4-B11 | `src-tauri/**`、契约源码 `dto.rs`（仅 W1-B02 负责人） | 不碰 `src/lib/**`（`types.ts` 镜像除外，由契约负责人同步） |
| 线 B 前端 | W1-B02 冻结后至 W4-F04 | `src/app/**`、`src/features/**`、`src/components/ui/**`、`docs/design-*.md` | 不改 `dto.rs`、不绕过 `ipc.ts`、不直接读文件系统/数据库/密钥 |

前端 `src/features/*` 仅为文件域边界；具体组件树、组件文件名与目录细分由 W1-F01 视觉门禁后的前端线决定，本表不预先锁定。

### 1.3 汇合与冲突纪律

- W4 汇合点：`W4-B08` 真实 IPC 门禁与 `W4-F01` 真模式切换必须使用同一 `xms.ipc 1.0.0`；`get_app_info` 主版本不一致时前端拒绝运行。
- 合并顺序：后端线 → 前端线 → 集成线；`W4-B11` 为最终集成验收任务。冲突不猜改，退回对应文件域原实现任务解决；前台不亲手合代码。
- 若中途契约变更：先暂停两条线，Owner 确认后升版；汇合前必须在新版契约上重跑全部受影响门禁。

## 2. W1：契约冻结+存储+解析

### 2.1 目标与前置

- 目标：一次性冻结 `xms.ipc 1.0.0`，完成 SQLite 库、迁移、核心 DAO 与 `.xmind` 解析器，并交付前端可并行开发的 Mock、公共控件与视觉门禁。
- 前置：design.md 终稿经 Owner 拍板；本波不写扫描/监听/检索/语义业务。
- 线 B 从 W1-B02 冻结后启动，不等待后端 W1-B03 起的存储与解析任务。

### 2.2 独占文件域

| 线 | 独占文件域 |
|---|---|
| 后端 | `src-tauri/Cargo.toml`、`Cargo.lock`、`build.rs`、`tauri.conf.json`、`capabilities/default.json`、`src-tauri/src/{main.rs,lib.rs,error.rs,dto.rs}`、`src-tauri/src/commands/system.rs`、`src-tauri/src/storage/**`、`src-tauri/src/parser/**`、`src-tauri/tests/fixtures/**`、`src-tauri/tests/{ipc_contract,storage_migrations,storage_core_dao,storage_aux_dao,error_contract,parser_*,gate_g1_parser,gate_g2_real_corpus}.rs` |
| 前端 | `package.json`、`package-lock.json`、`vite.config.ts`、`tsconfig*.json`、`index.html`、`src/main.tsx`、`src/lib/**`、`src/app/**`、`src/components/ui/**`、`src/styles/**`、`docs/design-*.md` |

### 2.3 任务

| 编号 | 线 | 任务与产出物 | 文件域 | 前置依赖 | 验收命令 |
|---|---|---|---|---|---|
| W1-B01 | 后端 | Tauri 2 + React/Vite/TS 可运行骨架；锁定 `Cargo.lock`/`package-lock.json`；最小 capability；空窗口可启动，不含业务命令 | `src-tauri/Cargo.toml`、`Cargo.lock`、`build.rs`、`tauri.conf.json`、`capabilities/default.json`、`src-tauri/src/{main.rs,lib.rs}`、`package.json`、`package-lock.json`、`vite.config.ts`、`tsconfig*.json`、`index.html`、`src/main.tsx` | 无 | `cargo build --manifest-path src-tauri/Cargo.toml`；`npm ci`；`BLD` |
| W1-B02 | 契约 | **冻结点**：`dto.rs` 定义 25 命令/5 事件/24 错误码 DTO；`types.ts` 同版镜像；`ipc.ts` 真/Mock 双适配；`ipc.mock.ts` 覆盖全部命令与事件；金样例与双端契约测试 | `src-tauri/src/dto.rs`、`src/lib/{types.ts,ipc.ts,ipc.mock.ts,events.ts}`、`src-tauri/tests/fixtures/ipc/*.json`、`src-tauri/tests/ipc_contract.rs`、`src/lib/__tests__/ipc.contract.test.ts` | W1-B01 | `BT ipc_contract`；`FT src/lib/__tests__/ipc.contract.test.ts`；`TC` |
| W1-B03 | 后端 | SQLite 打开/WAL/外键/`busy_timeout=5000`；`user_version` 迁移 v1；全量 schema DDL；迁移幂等与中断恢复测试 | `src-tauri/src/storage/mod.rs`、`src-tauri/src/storage/schema.rs`、`src-tauri/tests/storage_migrations.rs` | W1-B01 | `BT storage_migrations` |
| W1-B04 | 后端 | `AppError` 24 码与 `retryable` 映射；`get_app_info` 版本握手；`get_settings/update_settings` 幂等；错误消息脱敏 | `src-tauri/src/error.rs`、`src-tauri/src/commands/system.rs`、`src-tauri/src/storage/settings.rs`、`src-tauri/tests/error_contract.rs` | W1-B02、W1-B03 | `BT error_contract`；`BT ipc_contract` |
| W1-B05 | 后端 | 核心 DAO：directories/files/topics/topic_lex/topics_fts；单写串行；级联删除；FTS 与投影同事务、`rowid=topics.id` | `src-tauri/src/storage/{directories,files,topics,lex,fts}.rs`、`src-tauri/src/storage/mod.rs`（导出）、`src-tauri/tests/storage_core_dao.rs` | W1-B03 | `BT storage_core_dao` |
| W1-B06 | 后端 | 辅助 DAO：exclusions/embeddings/model_registry；`files.excluded` 物化字段；模型身份与向量主键 | `src-tauri/src/storage/{exclusions,embeddings,model_registry}.rs`、`src-tauri/tests/storage_aux_dao.rs` | W1-B05 | `BT storage_aux_dao` |
| W1-B07 | 后端 | `Parser` trait；Zip 预算常量；只读内存解压；程序生成 `.xmind` 夹具器（含危险样本） | `src-tauri/src/parser/{mod.rs,limits.rs}`、`src-tauri/tests/fixtures/mod.rs`、`src-tauri/tests/parser_limits.rs` | W1-B01 | `BT parser_limits` |
| W1-B08 | 后端 | `content.json` 严格优先；空/损坏/版本不支持不回退 XML；强类型 `serde(default)`；备注/标签/画布提取 | `src-tauri/src/parser/json.rs`、`src-tauri/tests/parser_json.rs` | W1-B07 | `BT parser_json` |
| W1-B09 | 后端 | `content.xml` 仅当无 `content.json`；quick-xml 拉取；禁 DTD/实体/外联；XMind 8 多画布 | `src-tauri/src/parser/xml.rs`、`src-tauri/tests/parser_xml.rs` | W1-B07 | `BT parser_xml` |
| W1-B10 | 后端 | 展平；缺失/重复 topic id 合成；breadcrumb；`lex_hash`/`embed_hash`/`embed_text_v1`；单节点异常跳过 | `src-tauri/src/parser/flatten.rs`、`src-tauri/tests/parser_flatten.rs` | W1-B08、W1-B09 | `BT parser_flatten` |
| W1-B11 | 后端 | **G1**：JSON/XML 冲突、JSON 损坏、仅 XML 多画布、重复条目、虚报大小、高压缩比、外部实体；断言不回退 XML、无落盘解压/外联/半成品 | `src-tauri/tests/gate_g1_parser.rs` | W1-B10 | `BT gate_g1_parser` |
| W1-B12 | 后端 | **G2**：`C:\xmind_doc` 59 个真实文件只读冒烟；0 panic；topic 数 ≥ 可见节点 98%；前后文件哈希一致 | `src-tauri/tests/gate_g2_real_corpus.rs` | W1-B10 | `$env:XMS_REAL_CORPUS='C:\xmind_doc'; BT-IGN gate_g2_real_corpus` |
| W1-F01 | 前端 | 视觉门禁定稿 `docs/design-*.md`：tokens、材质、圆角、字体、动效、控件状态、可访问性；不含业务代码 | `docs/design-*.md` | 无（可与 W1-B01/B02 并行） | `Get-ChildItem docs/design-*.md`；视觉门禁评审清单通过 |
| W1-F02 | 前端 | 前端壳与 IPC 适配：仅经 `src/lib/ipc.ts`；默认 Mock；app 壳、状态容器、事件订阅；不写视觉硬编码 | `src/app/{App.tsx,providers.tsx,store.ts}` | W1-B02、W1-F01 | `FT src/app`；`TC`；`BLD` |
| W1-F03 | 前端 | 公共 UI 控件封装：按钮/选择器/勾选/输入/弹窗/提示/文件选择；严格按 `docs/design-*.md`；禁止裸原生控件与 `alert/confirm/prompt` | `src/components/ui/**` | W1-F01 | `FT src/components/ui`；`rg -n -e "<select" -e "type=\"checkbox\"" -e "type=\"radio\"" -e "window\.alert" -e "window\.confirm" -e "window\.prompt" src/components src/features` 预期无输出 |

### 2.4 出口门禁

```powershell
cargo test --manifest-path src-tauri/Cargo.toml --test ipc_contract
cargo test --manifest-path src-tauri/Cargo.toml --test storage_migrations
cargo test --manifest-path src-tauri/Cargo.toml --test error_contract
cargo test --manifest-path src-tauri/Cargo.toml --test storage_core_dao
cargo test --manifest-path src-tauri/Cargo.toml --test storage_aux_dao
cargo test --manifest-path src-tauri/Cargo.toml --test parser_limits
cargo test --manifest-path src-tauri/Cargo.toml --test parser_json
cargo test --manifest-path src-tauri/Cargo.toml --test parser_xml
cargo test --manifest-path src-tauri/Cargo.toml --test parser_flatten
cargo test --manifest-path src-tauri/Cargo.toml --test gate_g1_parser
$env:XMS_REAL_CORPUS='C:\xmind_doc'; cargo test --manifest-path src-tauri/Cargo.toml --test gate_g2_real_corpus -- --ignored --nocapture
npm ci; npm run typecheck; npm run test -- --run; npm run build
git diff --cached --check
gitleaks detect --source . --no-git --redact
```

## 3. W2：扫描监听增量+字面检索+树/大纲

### 3.1 目标与前置

- 目标：在冻结契约上完成多目录扫描、监听防抖、节点级增量、CJK/拼音/英文/符号字面检索、树/大纲读模型与对应命令；前端用 Mock 并行完成搜索、预览、目录与胶囊视图。
- 前置：W1 出口全部通过；`xms.ipc 1.0.0` 未变更。

### 3.2 独占文件域

| 线 | 独占文件域 |
|---|---|
| 后端 | `src-tauri/src/library/**`、`src-tauri/src/search/{lexical/**,retriever.rs,service.rs}`、`src-tauri/src/storage/queries.rs`、`src-tauri/src/commands/{library,search,tree}.rs`、`src-tauri/tests/{library_*,search_*,gate_g3_*,gate_g4_*,gate_g5_hash,perf_lexical_10k}.rs`、`src-tauri/src/lib.rs`（仅命令注册接线） |
| 前端 | `src/features/search/**`、`src/features/preview/**`、`src/features/library/**`、`src/hooks/**`、`src/store/**`、`src/app/App.tsx`（仅视图槽接线） |

### 3.3 任务

| 编号 | 线 | 任务与产出物 | 文件域 | 前置依赖 | 验收命令 |
|---|---|---|---|---|---|
| W2-B01 | 后端 | 目录/屏蔽/胶囊：路径段匹配（屏蔽 `a` 不伤 `ab`）、根直属集合、`files.excluded` 物化、增删立即生效、恢复标记待算（W3 worker 消费） | `src-tauri/src/library/exclusion.rs`、`src-tauri/tests/library_exclusion.rs` | W1-B06 | `BT library_exclusion` |
| W2-B02 | 后端 | 多目录启动扫描；先挂监听再遍历；size+mtime 快速跳过；SHA-256；offline；占用重试 1/2/4 s；完整遍历后才删消失文件 | `src-tauri/src/library/scanner.rs`、`src-tauri/tests/library_scanner.rs` | W2-B01、W1-B10 | `BT library_scanner` |
| W2-B03 | 后端 | notify 监听；同路径 1.5 s 防抖；临时替换/重命名两端合并；事件风暴与队列满触发目录复扫 | `src-tauri/src/library/watcher.rs`、`src-tauri/tests/library_watcher.rs` | W2-B02 | `BT library_watcher` |
| W2-B04 | 后端 | 节点级 Diff：`lex_hash` 变重写投影/FTS；`embed_hash` 变只改哈希；仅结构变只 UPDATE；单文件事务与 `rev+1`；预留迟到向量复核接口（W3 使用） | `src-tauri/src/library/diff.rs`、`src-tauri/tests/library_diff.rs` | W2-B02、W1-B05、W1-B10 | `BT library_diff` |
| W2-B05 | 后端 | NFKC+小写折叠；标题全拼/首字母；单字+相邻双字 ASCII 词项编码；英文/数字/符号按字符编码 | `src-tauri/src/search/lexical/{fold,pinyin,encode}.rs`、`src-tauri/tests/search_encode.rs` | W1-B05 | `BT search_encode` |
| W2-B06 | 后端 | 查询编码；1 字单字词项、≥2 字相邻双字 AND；每通道候选 2000；回查 `topic_lex` 连续子串；分层排名与 `matchedBy`；降级顺序验证 | `src-tauri/src/search/lexical/query.rs`、`src-tauri/src/search/retriever.rs`、`src-tauri/tests/search_lexical.rs` | W2-B05 | `BT search_lexical` |
| W2-B07 | 后端 | `search::service::search` 唯一入口；路径筛选、屏蔽优先、500 候选上限、limit/offset、平铺与分组、`requestId` 取消旧请求 | `src-tauri/src/search/service.rs`、`src-tauri/tests/search_service.rs` | W2-B06、W2-B04 | `BT search_service` |
| W2-B08 | 后端 | `LocalTree`（路径/父/焦点/同级/子级）与 `Outline`（全画布先序）；`fileRev`；屏蔽/离线返回 `NOT_FOUND` | `src-tauri/src/storage/queries.rs`、`src-tauri/tests/tree_outline.rs` | W1-B05、W1-B04 | `BT tree_outline` |
| W2-B09 | 后端 | 命令接线：目录/胶囊/屏蔽、search、get_local_tree/get_outline、get_indexing_status；`indexing-progress`/`files-changed` 事件；命令注册 | `src-tauri/src/commands/{library,search,tree}.rs`、`src-tauri/src/lib.rs`（仅注册）、`src-tauri/tests/ipc_commands_w2.rs` | W2-B02 至 W2-B08 | `BT ipc_commands_w2` |
| W2-B10 | 后端 | **G3**：两目录同名一级子目录、停机改文件、事件风暴/原子替换、断盘、屏蔽路径段、search/tree/outline 三命令 `NOT_FOUND`、remove 后恢复；copy/open 的屏蔽校验由 W4 覆盖 | `src-tauri/tests/gate_g3_library.rs` | W2-B09 | `BT gate_g3_library` |
| W2-B11 | 后端 | **G4**：中文单字/双字、`FastAPI` 子串、`zhongwen`/`zw`/`chongqing`、`%`/`_` 字面、乱序双字与跨字段负例、`swdt`→思维导图 | `src-tauri/tests/gate_g4_lexical.rs` | W2-B09 | `BT gate_g4_lexical` |
| W2-B12 | 后端 | **G5（哈希部分）**：`A→B→C` 改 B 标题/B 换父/同级调序/改备注/同名父互移/文件改名；断言 `embed_hash` 待算集合与 `lex` 重写集合；此时不要求向量 | `src-tauri/tests/gate_g5_hash.rs` | W2-B04 | `BT gate_g5_hash` |
| W2-B13 | 后端 | 10k topic 字面检索性能基线；P95 ≤ 300 ms；输出候选量/词项体积；禁止靠删短词召回达标 | `src-tauri/tests/perf_lexical_10k.rs` | W2-B07 | `$env:XMS_PERF_TOPICS='10000'; BT-IGN perf_lexical_10k` |
| W2-F01 | 前端 | 搜索/结果/文件分组/平铺与折叠/高亮区间视图；仅经 `ipc.ts` 读 Mock；复用公共控件；不写布局/色板硬编码 | `src/features/search/**` | W1-F02、W1-F03、W1-B02 | `FT src/features/search` |
| W2-F02 | 前端 | 局部树、整图大纲、面包屑预览；空态/过期/离线态；复用公共控件 | `src/features/preview/**` | W1-F03、W2-F01 | `FT src/features/preview` |
| W2-F03 | 前端 | 目录管理、一级子目录胶囊、屏蔽/恢复、索引进度；Mock 断言筛选与屏蔽优先级 | `src/features/library/**` | W1-F02、W1-F03、W2-F01 | `FT src/features/library` |

### 3.4 出口门禁

```powershell
cargo test --manifest-path src-tauri/Cargo.toml --test gate_g3_library
cargo test --manifest-path src-tauri/Cargo.toml --test gate_g4_lexical
cargo test --manifest-path src-tauri/Cargo.toml --test gate_g5_hash
$env:XMS_PERF_TOPICS='10000'; cargo test --manifest-path src-tauri/Cargo.toml --test perf_lexical_10k -- --ignored --nocapture
npm run test -- --run src/features; npm run typecheck; npm run build
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
```

## 4. W3：语义三后端+模型下载+融合

### 4.1 目标与前置

- 目标：完成 ONNX 两档、Ollama、OpenAI 兼容三后端，签名模型清单与断点续传，后台向量 worker，RRF 融合、降级与评测集；前端用 Mock 并行完成语义设置与状态视图。
- 前置：W2 出口全部通过；契约仍为 `xms.ipc 1.0.0`。
- 风险前置：ONNX 打包 spike 先于两档实现；不通过只换 precise 模型清单，契约与前端不变。

### 4.2 独占文件域

| 线 | 独占文件域 |
|---|---|
| 后端 | `src-tauri/src/semantic/**`、`src-tauri/src/desktop/keystore.rs`、`src-tauri/src/commands/semantic.rs`、`src-tauri/src/search/fusion.rs`、`src-tauri/src/search/service.rs`（仅语义接线段）、`src-tauri/tests/eval/**`、`src-tauri/tests/{semantic_*,model_download,search_hybrid,ipc_commands_w3,gate_g5_vectors,gate_g6_model,gate_g7_semantic}.rs` |
| 前端 | `src/features/settings/**`、`src/features/semantic/**`、`src/app/App.tsx`（仅视图槽接线） |

### 4.3 任务

| 编号 | 线 | 任务与产出物 | 文件域 | 前置依赖 | 验收命令 |
|---|---|---|---|---|---|
| W3-B01 | 后端 | `Embedder` trait/`ModelSpec`；模型注册、活动模型与 `model_id` 身份（provider+模型+修订/清单摘要+`schema_version`）；待算规则唯一判定 | `src-tauri/src/semantic/mod.rs`、`src-tauri/tests/semantic_registry.rs` | W1-B06、W2-B04 | `BT semantic_registry` |
| W3-B02 | 后端 | **1 天 spike**：`ort` + `tokenizers` 在 Windows 的绑定/动态库打包/CPU 推理；输出结论与回退决策；失败则 precise 清单换 `multilingual-e5-base` | `src-tauri/tests/spike_onnx_packaging.rs`、`src-tauri/src/semantic/onnx.rs`（原型段） | W3-B01 | `BT-IGN spike_onnx_packaging` |
| W3-B03 | 后端 | ONNX 两档：fast `bge-small-zh-v1.5`、precise `bge-m3`（或 e5 回退）；CLS/mean 池化、L2、query/doc 前缀、512 tokens、batch≤32 | `src-tauri/src/semantic/onnx.rs`、`src-tauri/tests/semantic_onnx.rs` | W3-B02 | `BT semantic_onnx` |
| W3-B04 | 后端 | Ollama：仅回环 `127.0.0.1`/`localhost`；`POST /api/embed`、`truncate=false`；按返回顺序映射；离线暂停不转云 | `src-tauri/src/semantic/ollama.rs`、`src-tauri/tests/semantic_ollama.rs` | W3-B01 | `BT semantic_ollama` |
| W3-B05 | 后端 | OpenAI 兼容：`baseUrl` + `/embeddings`；`data[].index` 还原；拒缺项/重复/越界/非有限/零/维度漂移；`keyring` + `zeroize`；`cloudConsent` | `src-tauri/src/semantic/openai.rs`、`src-tauri/src/desktop/keystore.rs`、`src-tauri/tests/semantic_openai.rs` | W3-B01 | `BT semantic_openai` |
| W3-B06 | 后端 | 签名 `models.manifest.json`；镜像 URL；`.part` + `Range/If-Range`；仅 206 且偏移匹配追加；SHA-256；`tokenizer.json` 试加载；整包原子发布；超时/重试/`Retry-After` | `src-tauri/src/semantic/{manifest,download}.rs`、`src-tauri/tests/model_download.rs` | W3-B01 | `BT model_download` |
| W3-B07 | 后端 | `embeddings` 批量写/清理；L2 归一化 f32 LE BLOB；流式分块内积 Top-K、不整表常驻；写入前复核 `embed_hash` 与未屏蔽 | `src-tauri/src/semantic/vector.rs`、`src-tauri/tests/semantic_vector.rs` | W3-B01、W1-B06 | `BT semantic_vector` |
| W3-B08 | 后端 | 后台 worker 按待算规则回填；批≤16；交互查询时让位；连续 3 次暂时失败暂停 60 s；失败不影响字面检索 | `src-tauri/src/semantic/worker.rs`、`src-tauri/tests/semantic_worker.rs` | W3-B03 至 W3-B05、W3-B07、W2-B04 | `BT semantic_worker` |
| W3-B09 | 后端 | RRF `k=60`；字面/向量各前 200；并列规则；融合去重→截断→分组→分页；800 ms 语义预算；`degraded`/`coverage` 如实 | `src-tauri/src/search/fusion.rs`、`src-tauri/src/search/service.rs`（语义接线段）、`src-tauri/tests/search_hybrid.rs` | W3-B08、W2-B07 | `BT search_hybrid` |
| W3-B10 | 后端 | 语义组命令：get/configure_semantic、set/clear_api_key、download/cancel_model_download、test_semantic_connection；事件与命令注册 | `src-tauri/src/commands/semantic.rs`、`src-tauri/src/lib.rs`（仅注册语义命令）、`src-tauri/tests/ipc_commands_w3.rs` | W3-B03 至 W3-B09、W1-B04 | `BT ipc_commands_w3` |
| W3-B11 | 后端 | `tests/eval/` 可替换 JSONL；默认合成语料；Recall@10、MRR@10、p95、内存、向量调用次数；字面基线→两档 ONNX→Ollama→OpenAI | `src-tauri/tests/eval/**`、`src-tauri/tests/eval_harness.rs` | W3-B09 | `$env:XMS_EVAL_SET='src-tauri/tests/eval/cases.jsonl'; BT eval_harness` |
| W3-B12 | 后端 | **G5（向量部分）**：待算集 `{B,C}`、`{B,C}`、`∅`、`{B}`；迟到旧结果不覆盖；同名父互移；最终覆盖数=可见节点数 | `src-tauri/tests/gate_g5_vectors.rs` | W3-B08 | `BT gate_g5_vectors` |
| W3-B13 | 后端 | **G6**：中断续传、换源、摘要错误、缺 `tokenizer.json`、同维异模型、仅改 `schema_version`；不混 `model_id`；拒绝同意/密钥链不可用时外发 0 | `src-tauri/tests/gate_g6_model.rs` | W3-B06、W3-B08 | `BT gate_g6_model` |
| W3-B14 | 后端 | **G7**：ONNX 余弦 ≥ 0.999；维度漂移/零/非有限拒收；Ollama 本机；OpenAI 真实或本地桩（桩单列标注）；800 ms 降级 | `src-tauri/tests/gate_g7_semantic.rs` | W3-B03 至 W3-B05、W3-B09 | `BT-IGN gate_g7_semantic` |
| W3-F01 | 前端 | 语义设置视图：provider/tier/baseUrl/model/consent/连接测试/密钥只写不读；仅经 `ipc.ts` Mock；复用公共控件 | `src/features/settings/**` | W1-F03、W1-B02 | `FT src/features/settings` |
| W3-F02 | 前端 | 语义状态、模型包下载进度、向量覆盖与 `degraded` 提示；复用公共控件 | `src/features/semantic/**` | W1-F03、W3-F01 | `FT src/features/semantic` |

### 4.4 出口门禁

```powershell
cargo test --manifest-path src-tauri/Cargo.toml --test gate_g5_vectors
cargo test --manifest-path src-tauri/Cargo.toml --test gate_g6_model
cargo test --manifest-path src-tauri/Cargo.toml --test gate_g7_semantic -- --ignored --nocapture
$env:XMS_EVAL_SET='src-tauri/tests/eval/cases.jsonl'; cargo test --manifest-path src-tauri/Cargo.toml --test eval_harness -- --nocapture
npm run test -- --run src/features/settings; npm run typecheck; npm run build
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
```

## 5. W4：托盘/快捷键/定位/复制+联调验收

### 5.1 目标与前置

- 目标：完成托盘、单实例、全局快捷键、复制分支、打开并定位、通知与日志脱敏；前端切换到真实 IPC；在最终集成代码上跑 G1-G11 全量门禁与性能观测。
- 前置：W3 出口全部通过；前后端均为 `xms.ipc 1.0.0`。

### 5.2 独占文件域

| 线 | 独占文件域 |
|---|---|
| 后端 | `src-tauri/src/desktop/{clipboard,locate}.rs`、`src-tauri/src/main.rs`、`src-tauri/src/lib.rs`（托盘/快捷键/生命周期/日志）、`src-tauri/src/commands/{tree,system}.rs`（复制/打开/快捷键段）、`capabilities/default.json`、`tauri.conf.json`（CSP/窗口）、`src-tauri/tests/{desktop_lifecycle,hotkey_lifecycle,copy_markdown,locate_state,open_locate_contract,log_redaction,gate_g8_ipc,gate_g9_desktop,gate_g10_resilience,acceptance_v1,perf_targets}.rs` |
| 前端 | `src/features/desktop/**`、`src/features/integration/**`、`src/app/bootstrap.ts`、`src/test/**`、`scripts/package-smoke.ps1`、`package.json`（脚本）、`src/app/App.tsx`（仅视图槽接线） |

### 5.3 任务

| 编号 | 线 | 任务与产出物 | 文件域 | 前置依赖 | 验收命令 |
|---|---|---|---|---|---|
| W4-B01 | 后端 | 托盘/单实例/窗口显示隐藏/`Esc`/退出 3 s 收尾；关闭即隐藏；托盘退出停任务并关库 | `src-tauri/src/main.rs`、`src-tauri/src/lib.rs`（托盘/生命周期）、`tauri.conf.json`、`src-tauri/tests/desktop_lifecycle.rs` | W3-B08、W2-B09 | `BT desktop_lifecycle` |
| W4-B02 | 后端 | 全局快捷键 `Alt+Space`；注册失败返回 `HOTKEY_CONFLICT` 并保留托盘入口；`Esc` 收起；设置更新幂等 | `src-tauri/src/lib.rs`（快捷键段）、`src-tauri/src/commands/system.rs`（快捷键段）、`src-tauri/tests/hotkey_lifecycle.rs` | W4-B01 | `BT hotkey_lifecycle` |
| W4-B03 | 后端 | `copy_branch_markdown`：两空格缩进列表、全后代、特殊字符转义、>4 MiB 拒绝、写剪贴板；纯文本 | `src-tauri/src/desktop/clipboard.rs`、`src-tauri/src/commands/tree.rs`（复制段）、`src-tauri/tests/copy_markdown.rs` | W2-B08 | `BT copy_markdown` |
| W4-B04 | 后端 | 定位尽力而为：剪贴板可备份判定、窗口标题 100 ms/5 s 轮询、唯一匹配且前台、按键序列、失焦/改写中止、统一还原 | `src-tauri/src/desktop/locate.rs`、`src-tauri/tests/locate_state.rs` | W4-B03 | `BT locate_state` |
| W4-B05 | 后端 | `open_file_and_locate`：`locate=false`/非 Windows 仅打开；重新校验范围/屏蔽/存在；`opener` 不拼命令行；capability 最小；CSP | `src-tauri/src/commands/tree.rs`（打开段）、`capabilities/default.json`、`tauri.conf.json`（CSP）、`src-tauri/tests/open_locate_contract.rs` | W4-B04、W2-B09 | `BT open_locate_contract` |
| W4-B06 | 后端 | `app-notification` 通知；`tracing` 脱敏（无查询词/路径全文/标题/备注/剪贴板/密钥/原始响应） | `src-tauri/src/lib.rs`（日志初始化）、`src-tauri/tests/log_redaction.rs` | W4-B01 | `BT log_redaction` |
| W4-B07 | 后端 | release 构建、CSP、capability 审计（不向前端授权 shell/fs/opener）、依赖锁、密钥扫描 | `tauri.conf.json`、`capabilities/default.json`、`src-tauri/Cargo.toml`（release 段）、`.github/workflows/ci.yml`（可选） | W4-B01 至 W4-B06 | `cargo build --manifest-path src-tauri/Cargo.toml --release`；`GITLEAKS`；`git diff --cached --check` |
| W4-B08 | 后端 | **G8**：同版真实 IPC 25 命令；分页/平铺/分组一致；跨画布大纲；局部树；复制逐字；并发相同配置写幂等；错版本 `VERSION_MISMATCH` | `src-tauri/tests/gate_g8_ipc.rs` | W4-B01 至 W4-B07、W3-B10 | `BT gate_g8_ipc` |
| W4-B09 | 后端 | **G9**：实机托盘/快捷键/`Esc`/打开/定位；同名窗口、失焦、剪贴板被用户改写；准确区分 `opened`/`locate`/`clipboard` | `src-tauri/tests/gate_g9_desktop.rs` | W4-B01 至 W4-B05 | `BT-IGN gate_g9_desktop` |
| W4-B10 | 后端 | **G10**：迁移中断、磁盘写满、库损坏备份隔离并重建、目录与屏蔽恢复、模型错维、持续限流；关闭语义后字面仍可用 | `src-tauri/tests/gate_g10_resilience.rs` | W4-B07、W1-B03、W3-B08 | `BT gate_g10_resilience` |
| W4-B11 | 后端 | 全量 G1-G11 回归、eval、性能 10k 门禁/100k 观察、内存/冷启/快捷键延迟；输出证据与未验证项 | `src-tauri/tests/acceptance_v1.rs`、`src-tauri/tests/perf_targets.rs` | 全部后端任务 | `BT acceptance_v1`；`BT-IGN perf_targets`；`GITLEAKS` |
| W4-F01 | 前端 | 真 IPC 切换：`VITE_XMS_IPC=real`（或等价构建开关）；`get_app_info` 版本握手；错误映射；事件订阅；不改契约层类型 | `src/app/bootstrap.ts`、`src/test/integration/**` | W4-B08、W3-F02 | `$env:VITE_XMS_IPC='real'; BLD`；`FT src/test/integration` |
| W4-F02 | 前端 | 复制分支、打开并定位、托盘/快捷键相关前端状态；准确保留 `opened`/`locate`/`clipboard` 结果；复用公共控件 | `src/features/desktop/**` | W4-F01、W4-B05 | `FT src/features/desktop` |
| W4-F03 | 前端 | 真实 Tauri 应用 E2E：搜索→预览→复制→打开；新增目录→扫描→结果；拼音/语义；失败场景；断言真实节点/文本，不验 HTTP 200 | `src/test/e2e/**`、`tests/e2e/**` | W4-F02、W4-B08 | `E2E` |
| W4-F04 | 前端 | 打包冒烟：release 构建/安装包启动/托盘/快捷键/首启建库；记录未验证项 | `scripts/package-smoke.ps1`、`package.json`（脚本） | W4-F03、W4-B07 | `cargo build --manifest-path src-tauri/Cargo.toml --release`；`npm run build`；`powershell -File scripts/package-smoke.ps1` |

### 5.4 出口门禁

```powershell
cargo test --manifest-path src-tauri/Cargo.toml --test gate_g8_ipc
cargo test --manifest-path src-tauri/Cargo.toml --test gate_g9_desktop -- --ignored --nocapture
cargo test --manifest-path src-tauri/Cargo.toml --test gate_g10_resilience
cargo test --manifest-path src-tauri/Cargo.toml --test acceptance_v1
cargo test --manifest-path src-tauri/Cargo.toml --test perf_targets -- --ignored --nocapture
npm run test:e2e; npm run typecheck; npm run lint; npm run build
cargo build --manifest-path src-tauri/Cargo.toml --release
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
gitleaks detect --source . --no-git --redact
git diff --cached --check
```

## 6. 门禁总表与风险落点

### 6.1 G1-G11 与评测集落点

| 门禁 | 波次 | 任务 | 必须观察到的真实结果 |
|---|---|---|---|
| G1 | W1 | W1-B11 | 只命中 JSON；JSON 损坏不回退 XML；危险样本无落盘解压/外联/半成品，后续文件正常入库 |
| G2 | W1 | W1-B12 | 59 个真实文件 0 panic；topic 数 ≥ 可见节点 98%；源文件前后哈希一致 |
| G3 | W2/W4 | W2-B10、W4-B03、W4-B05、W4-B11 | 不串目录；漏事件扫描补齐；断盘不删索引；屏蔽 `a` 不伤 `ab`；search/tree/outline 在 W2 断言 `NOT_FOUND`，copy/open 在 W4 回归；remove 后恢复 |
| G4 | W2 | W2-B11 | `中`/`文检`/`staP`/`zhongwen`/`zw`/`chongqing` 与符号命中预期字段；乱序双字、跨字段不命中；`swdt`→思维导图 |
| G5 | W2/W3 | W2-B12、W3-B12 | 待算集 `{B,C}`/`{B,C}`/`∅`/`{B}`；同名父互移不串向量；迟到旧结果不覆盖；最终覆盖数=可见节点数 |
| G6 | W3 | W3-B13 | 断点续传；摘要错误/缺分词器不激活且保留旧包；不混 `model_id`；拒绝同意/密钥链不可用外发 0 |
| G7 | W3 | W3-B14 | ONNX 余弦 ≥ 0.999；维度漂移/零/非有限拒收；800 ms 超时降级字面并带 `degraded.reason` |
| G8 | W4 | W4-B08 | 分组与平铺节点集合一致；复制逐字匹配；写操作幂等；错版本 `VERSION_MISMATCH` |
| G9 | W4 | W4-B09 | 有把握时可信窗口收到查找并还原剪贴板；其余场景不向错误窗口粘贴、不覆盖新剪贴板 |
| G10 | W4 | W4-B10 | 坏库隔离备份并重建；目录与屏蔽从备份恢复；关闭语义后字面仍可用 |
| G11 | W1/W4 | W1 出口、W4-B07、W4-B11 | 仓库与日志无密钥明文；`gitleaks` 或等价扫描通过 |
| Eval | W3/W4 | W3-B11、W4-B11 | 确定性字面用例全过；禁入节点命中 0；近义样本混合前十含相关项；语义关闭/故障顺序与字面基线一致 |

### 6.2 风险与回退落点

| 风险 | 任务落点 | 回退或约束 |
|---|---|---|
| `ort`/`bge-m3` 打包体积与可得性 | W3-B02、W3-B03 | spike 不通过则 precise 换 `multilingual-e5-base`；只改模型清单，契约/前端不变 |
| Zip Bomb、DTD/实体、路径穿越 | W1-B07、W1-B11 | `parser/limits.rs` 预算 + `Read::take(limit+1)` + 拒绝 DTD；失败只标 `failed/stale` |
| 10 万节点向量暴力扫描内存 | W3-B07、W3-B12、W4-B11 | 流式分块 Top-K；precise 建议 ≤3 万节点，超限提示并回退轻量档 |
| 窗口定位误粘贴/剪贴板污染 | W4-B04、W4-B09 | 任何一步失败仅打开文件；统一收尾还原；用户新复制优先 |
| 契约漂移 | W1-B02、W4-B08 | 暂停两线、Owner 确认、升版；旧验收作废，汇合前新版重跑 |
| 事件风暴/队列溢出 | W2-B03 | 合并为目录复扫，不丢最终状态 |
| 磁盘不足/库损坏 | W1-B03、W4-B10 | 暂停建库/下载/向量；坏库隔离备份后重建，配置从备份恢复 |
| 解析失败影响其他文件 | W1-B10、W1-B11 | 失败隔离、保留旧索引标 `stale`，继续下一个文件 |

## 7. 任务计数

| 波次 | 后端任务 | 前端任务 | 合计 |
|---|---:|---:|---:|
| W1 契约冻结+存储+解析 | 12 | 3 | 15 |
| W2 扫描监听增量+字面检索+树/大纲 | 13 | 3 | 16 |
| W3 语义三后端+模型下载+融合 | 14 | 2 | 16 |
| W4 托盘/快捷键/定位/复制+联调验收 | 11 | 4 | 15 |
| **合计** | **50** | **12** | **62** |

> 62 个任务均落在 4 个波次内；W1-B02 是唯一契约冻结点，W4-B08 与 W4-F01 是唯一真 IPC 汇合点，W4-B11 是最终验收任务。
