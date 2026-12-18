<p align="center">
  <img src="docs/assets/xmapseek-icon.png" alt="XMapSeek 朱印寻枝图标" width="96">
</p>

<h1 align="center">XMapSeek</h1>

<p align="center">
  <strong>三秒呼出的本地 XMind 枝杈速查器</strong><br>
  不重做 XMind，只把你带回正确的枝杈。
</p>

<p align="center">
  <strong>简体中文</strong> | <a href="README_EN.md">English</a>
</p>

<p align="center">
  <a href="https://github.com/poususer/XMapSeek/actions/workflows/ci.yml"><img src="https://github.com/poususer/XMapSeek/actions/workflows/ci.yml/badge.svg" alt="GitHub Actions CI"></a>
  <a href="https://github.com/poususer/XMapSeek/releases"><img src="https://img.shields.io/badge/Latest%20Release-GitHub%20Releases-e2491d.svg" alt="Latest Release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-e2491d.svg" alt="License: MIT"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%2F%2011-2b2118.svg" alt="Windows 10/11">
  <img src="https://img.shields.io/badge/Tauri-2-24c8db.svg" alt="Tauri 2">
  <img src="https://img.shields.io/badge/Rust-stable-000000.svg" alt="Rust">
</p>

## 一眼看懂

<p align="center">
  <a href="docs/assets/preview-main.png"><img src="docs/assets/preview-main.png" alt="XMapSeek 主检索界面：左侧命中高亮，右侧枝杈上下文预览" width="100%"></a>
</p>

<p align="center"><sub>主检索、命中高亮与右侧局部枝杈预览</sub></p>

<table>
  <tr>
    <td width="50%" align="center">
      <a href="docs/assets/preview-context-menu.png"><img src="docs/assets/preview-context-menu.png" alt="XMapSeek 右键快捷菜单：打开与定位、复制、筛选与屏蔽三组操作" width="100%"></a><br>
      <sub>按任务分组的右键快捷菜单</sub>
    </td>
    <td width="50%" align="center">
      <a href="docs/assets/preview-settings.png"><img src="docs/assets/preview-settings.png" alt="XMapSeek 快捷键与选项设置浮层" width="100%"></a><br>
      <sub>轻量设置浮层：热键、定位与收起选项</sub>
    </td>
  </tr>
</table>

> 截图均来自仓库内置的纯本地 Mock 演示语料，不包含真实笔记、个人目录或用户数据。

## 为什么做 XMapSeek

XMind 擅长把想法展开，却不擅长在几十上百份 `.xmind` 里，帮你找回上周写下的半句话。

XMapSeek 不试图替代 XMind。它常驻系统托盘，按下 `Alt+Space` 就把一个单输入框递到眼前：你可以输入中文、英文、拼音或首字母，左侧看到命中，右侧看清节点所在的枝杈。打开或复制之后，就可以继续手头的事。

它只做两件事：**更快地找到**，以及**找得准之后更容易用起来**。

## 核心亮点

- **3 秒用完即走**：全局呼出、边敲边搜、键盘直达；不堆仪表盘，不重造导图编辑器。
- **四层混合检索**：精确、子串（同时覆盖标签与备注）、拼音全拼与首字母、可选语义召回；混合模式使用 RRF（`k = 60`）融合，语义未就绪、索引未完成或超时时自动降级为关键词检索。
- **先看枝杈，再做动作**：默认展示“祖先 → 焦点 → 子级 → 同级”的局部枝杈，也可切换整图只读大纲；一键复制整条分支 Markdown。
- **常驻托盘，全键盘可用**：`↑/↓` 选择、单击锁定、`Enter` 打开、`Ctrl+Enter` 复制、`Alt+1..9` 直达；右键提供分组操作。
- **本地优先的隐私边界**：语义能力默认关闭、默认零联网；本地 ONNX 与回环 Ollama 之外的云端请求必须显式授权。

## 下载与快速开始

### 直接下载

前往 [GitHub Releases](https://github.com/poususer/XMapSeek/releases) 获取 Windows 便携单文件 **`xmapseek.exe`**。无需安装，运行后在设置中添加一个或多个 XMind 目录即可开始检索。

检索、枝杈预览和 Markdown 复制不依赖 XMind 运行；若要从结果打开导图或定位到节点，需要本机已安装 XMind 桌面端。

### 从源码构建

环境要求：

- Windows 10 / 11
- Microsoft Edge WebView2 Runtime（Windows 11 通常已内置）
- Node.js 20+
- Rust stable
- Git

```powershell
git clone https://github.com/poususer/XMapSeek.git
cd XMapSeek
npm install
npm run build
cargo build --manifest-path src-tauri/Cargo.toml --release --features tauri/custom-protocol
```

构建产物位于：

```text
src-tauri\target\release\xmapseek.exe
```

## 交互与快捷键

| 操作 | 行为 |
| --- | --- |
| `Alt+Space` | 全局呼出 / 隐藏窗口；可在设置中更换热键 |
| 直接输入 | 搜索中文、英文、拼音全拼或首字母；`混合 / 精确 / 语义` 三种模式可切换 |
| `↑` / `↓` | 在结果间移动；`PageUp` / `PageDown` 每次移动 5 条 |
| 单击结果 | 锁定当前选择，右侧枝杈预览同步更新 |
| 双击结果 / `Enter` | 在 XMind 中打开；开启“打开时定位到枝杈”后同时定位到节点 |
| `Ctrl+Enter` | 复制当前节点整条分支为 Markdown |
| `Alt+1..9` | 直接打开第 1–9 条结果 |
| 右键结果 | 打开三组菜单：**打开与定位**、**复制**、**筛选与屏蔽**（按当前结果显示可用项） |
| `Ctrl+,` | 打开或关闭设置浮层 |
| `Esc` | 按层退出：先关右键菜单，再关设置，再清空搜索与范围；默认**不会隐藏窗口** |

单击窗口关闭按钮会把 XMapSeek 收至托盘；通过托盘图标或全局快捷键可再次唤出。重复启动会唤回已有实例。

## 可选语义后端

语义搜索默认关闭。仅当关键词无法表达你的意图时，再选择下列任一后端；界面顶部始终可以切换回“精确”或“混合”。

| 方案 | 运行位置 | 模型与特点 | 数据边界 |
| --- | --- | --- | --- |
| **内置 ONNX** | 完全本机 | `bge-small-zh-v1.5`：轻量极速，512 维，约 24 MB；`multilingual-e5-base`：高精度多语，768 维，约 295 MB | 手动下载模型包；支持多镜像源、断点续传、SHA-256 校验与试加载。安装后推理不出网 |
| **本机 Ollama** | 本机回环地址 | 默认模型名 `nomic-embed-text`，地址与模型均可配置 | 仅允许回环地址，不把节点文本发送到局域网或公网 |
| **OpenAI 兼容接口** | 自定义 HTTPS 端点（回环地址可用 HTTP） | 可填写兼容 `/embeddings` 的端点与模型名 | 必须显式同意；只发送文件名与节点纯文本（含画布 / 祖先标题、备注、标签），不发送本地路径或原始 `.xmind`；API Key 存入系统凭据管理器；撤销授权会立即停止工作线程并中止在途请求与探测请求 |

模型下载由你主动触发，可选择自动选源、Hugging Face 官方源、国内镜像或魔搭社区。混合检索同时取得关键词与语义候选后，用 RRF 合并排序；任一路不可用时仍能返回关键词结果，不会让搜索失败。

## 隐私与本地优先

- **默认零联网**：语义后端初始为关闭；仅关键词与拼音检索即可完整使用，搜索过程不访问网络。
- **目录由你授权**：只读扫描显式添加的目录，不写回 `.xmind`；可屏蔽单个导图或子目录，并随时恢复。
- **本地模型优先**：ONNX 推理在进程内完成；Ollama 仅接受回环地址。
- **云端可控且可撤回**：OpenAI 兼容接口需要显式同意；撤销后立即取消在途请求，不只是改一个开关状态。
- **凭据不落库**：API Key 只写入系统凭据管理器 / 钥匙串，不回显、不写入 SQLite 或日志；日志中的令牌、敏感键值和绝对路径会脱敏。
- **最小化外发内容**：云端向量化不发送本地目录路径、原始导图文件或附件；只发送生成向量所需的文件名与节点纯文本。

## 技术架构

```mermaid
flowchart LR
    UI["Tauri 2 窗口 · React UI"] --> IPC["受控 IPC 命令"]
    TRAY["托盘 · 全局快捷键"] --> UI
    IPC --> INDEX["目录监听 · XMind 解析 · SQLite 索引"]
    INDEX --> LEX["精确 / 子串 / 标签 / 备注 / 拼音"]
    INDEX --> VEC["可选语义向量"]
    ONNX["内置 ONNX 模型"] --> VEC
    OLLAMA["本机 Ollama（回环）"] --> VEC
    CLOUD["OpenAI 兼容接口（显式同意）"] --> VEC
    LEX --> RRF["混合模式：RRF（k = 60）"]
    VEC --> RRF
    LEX --> VIEW["枝杈预览 · 整图大纲 · Markdown"]
    RRF --> VIEW
    VIEW --> ACT["XMind 定位 · 文件管理器 · 剪贴板"]
```

前端只负责界面与交互，文件系统、SQLite、网络、剪贴板和模拟输入能力都收口在 Rust / Tauri 侧；两端通过版本化的 `xms.ipc` 契约通信。

## 文档与参与

- [贡献指南](CONTRIBUTING.md)：开发环境、本地运行、测试矩阵与 PR 约定
- [视觉与交互基线](docs/design-main.md)：墨 × 朱砂色板、基础控件与防回归底线
- [问题反馈](https://github.com/poususer/XMapSeek/issues/new/choose)：Bug 与功能建议模板
- [英文主页](README_EN.md)

欢迎提交聚焦、可验证的改进。涉及界面、搜索语义、数据边界或安全策略的变更，请在 PR 中说明取舍与验证证据。

## 开源协议

本项目采用 [MIT License](LICENSE) 开源，Copyright (c) 2026 poususer。
