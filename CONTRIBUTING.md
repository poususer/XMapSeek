# 参与贡献

感谢你愿意改进 XMapSeek。这个项目重视三件事：**检索是否可信、隐私边界是否清楚、改动是否可复现**。提交前请尽量让一次贡献只解决一个明确问题。

## 开发环境

- Windows 10 / 11
- Microsoft Edge WebView2 Runtime
- Node.js 20+（CI 使用 Node.js 22）
- Rust stable
- Git

首次安装依赖：

```powershell
npm install
```

## 本地运行

### 浏览器 Mock 预览

```powershell
$env:VITE_XMS_IPC = 'mock'
npm run dev
```

打开 `http://127.0.0.1:1420`。该模式只使用 `src/lib/ipc.mock.ts` 的演示语料，不会读取真实笔记或本机目录，适合开发界面、截图和复现交互。

### 真实桌面运行时

先构建前端，再以嵌入式前端资源启动桌面端：

```powershell
npm run build
cargo run --manifest-path src-tauri/Cargo.toml --features tauri/custom-protocol
```

这一步会使用真实的本地应用数据，并受单实例机制约束；若托盘里已有 XMapSeek，请先退出已有实例。

## 验证

按改动范围运行以下检查；交付前请至少完成与本次改动直接相关的项目。

### 前端与 IPC 契约

```powershell
npm run typecheck
npm run test -- --run
npm run build
```

### Rust 后端

```powershell
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml
```

### 敏感信息检查

```powershell
gitleaks dir --no-banner
gitleaks git --no-banner
```

修复缺陷时优先补能复现问题的回归测试；新增核心链路时补真实结果断言，不只检查“接口返回 200”或“页面没有报错”。不要通过删除或弱化已有有效测试来换取 CI 通过。

## 代码与界面约定

- 先读 `docs/design-main.md`、相关源码和当前行为，再决定最小可行改动。
- 复用现有组件、CSS 变量与公共控件；视觉风格和交互行为保持一致。
- 避免无关重构、顺手格式化或引入并未被需求使用的新依赖。
- 搜索、目录、排除、语义与隐私相关改动必须说明数据流、失败路径和兼容性影响。
- 提交信息采用 `type(scope): 摘要`，例如 `fix(search): 修复拼音候选去重`。

## Pull Request 约定

1. 从最新 `main` 创建聚焦的分支，一个 PR 只处理一个逻辑主题。
2. 在 PR 模板中写清问题、实现、验证命令、结果与已知限制。
3. 界面改动附上基于 Mock 语料的前后截图；不要使用真实笔记或本机路径截图。
4. 涉及行为变化时同步文档和测试；保持 `README.md`、`README_EN.md` 的事实一致。
5. 新功能或隐私边界变化应说明失败降级、撤销路径与兼容影响。

## 隐私与敏感信息

- 不要在 Issue、PR、测试夹具或截图中粘贴真实 `.xmind`、节点正文、个人目录、日志原文件、API Key、Token 或 Cookie。
- 演示数据和测试密钥必须是明显的假数据；凭据自检发现疑似真实凭据时，请先移除并轮换，再继续提交。
- 截图、录屏和复现步骤优先使用 Mock 语料；确需描述真实目录问题时，只保留最小必要信息并打码。
- 涉及凭据泄露、越权外发或可被直接利用的安全问题，请先通过 GitHub 私下联系维护者，不要在公开 Issue 中披露利用细节。

## 文档与截图

- 中文主页：`README.md`
- English README：`README_EN.md`
- 视觉与基础控件基线：`docs/design-main.md`
- 截图资产：`docs/assets/`

新增截图应使用与仓库一致的 2× 高清渲染，保证无裁切、无敏感信息，并在提交前删除临时脚本、截图缓存和个人环境文件。
