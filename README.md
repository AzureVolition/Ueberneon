# ueberneon

本地优先的**双 Wiki** 个人知识系统：**Knowledge Wiki 描述世界，Learner Wiki 描述你**，
Agent 负责让两者不断对齐。桌面工作台用 GPUI 写，材料的**原件**在磁盘上是权威，
结构 / 关系 / 学习者状态在本机 SQLite，Wiki 正文是 Markdown 文件——断网可用。

<p align="center">
  <img src="https://img.shields.io/badge/Rust-2024_edition-000000?style=flat-square&logo=rust" alt="Rust">
  <img src="https://img.shields.io/badge/GUI-GPUI_Kit-5b6ee1?style=flat-square" alt="GPUI Kit">
  <img src="https://img.shields.io/badge/PDF-PDFium-cc3333?style=flat-square" alt="PDFium">
  <img src="https://img.shields.io/badge/OCR-ONNX_Runtime-005ced?style=flat-square" alt="ONNX">
  <img src="https://img.shields.io/badge/license-MIT-inherit?style=flat-square" alt="License">
</p>

---

## 材料库

封面区左上角的「目录」收放分组树，在专注模式中点击会退出专注并展开目录。点击右上角「选择文件…」，进入文件夹，选中一份 PDF 后点「导入」。也可按 ⌘K 或 Ctrl+K，在命令面板中选「导入材料」或「导入网页」。

项目和材料共用选择器。左侧可跳转到常用位置，顶部可后退、前进、前往上级或点击路径。⌘F / Ctrl+F 搜索当前目录，上下键移动，Enter 确认。Esc 依次取消新建、清空搜索、关闭窗口。

- 导入 PDF 时，单击文件夹进入，选中文件后确认。键盘移到文件夹时按 Enter 进入。
- 选择项目目录时，单击选中，双击进入，也可以选当前目录或新建文件夹。确认后路径回填到项目表单。

## 架构概览

```
┌──────────────────────┐
│  apps/desktop        │  三栏工作台 + 独立阅读窗口（GPUI Kit）
└──────────┬───────────┘
           │ 同步调用（本地 SQLite 是亚毫秒级；异步只属于走网络的 LLM 层）
┌──────────▼───────────┐
│  crates/agent        │  AgentTools / ProposalService / 策展策略   ┐
│  crates/agent-loop   │  工具集 + 流式/执行状态机 + 审批            ├─ 服务层
│  crates/knowledge    │  概念 / Wiki 正文 / 关系                    │
│  crates/learner      │  能力分数 / 学习证据 / 计划                 ┘
│  crates/material     │  导入 / 解析 / 文档块 / 源定位
└──────────┬───────────┘
           │
┌──────────▼───────────┐   ┌──────────────────────────────────────┐
│  crates/storage      │   │  AI 只到候选与提案：正式知识必须人工审批 │
│  SQLite + Markdown   │   └──────────────────────────────────────┘
│  + 材料原件（磁盘）   │
└──────────────────────┘
   底层 FFI / 侧进程：crates/pdf（PDFium）、crates/ocr + crates/page_ocr（ONNX）、
                     crates/math（MathJax）、crates/verify（SymPy）
```

## 现在能做什么

| 面 | 能做的 |
|---|---|
| 材料 | 导入 PDF（原件落盘、抽段落、章节树、封面、阅读进度记忆）；独立阅读窗口按页渲染；跨页选区与复制 |
| Wiki | 概念（暂定 / 正式 / 废弃）与别名；概念依据；正文 Markdown 读写与版本号 |
| 学习者 | 五项能力打分（`NULL` = 没有证据，与 `0.0` 严格区分）；学习证据；学习计划与任务依赖 |
| Agent | 读材料（按页 / 搜索 / 记引用）、网页搜索与抓取、候选知识、修改提案（**不写正式知识**） |
| 本机模型 | 扫描件按需 PaddleOCR；公式识别 UniMERNet（ONNX，缺模型只降级） |

**进度以 [`docs/capabilities.md`](./docs/capabilities.md) 为准**——那是唯一权威，
一行一个能力、带状态与证据。本节只是导览，不要拿它当验收依据。

## 技术栈

| 层级 | 技术 |
|------|------|
| 语言 | Rust 1.100.1（edition 2024，`rust-toolchain.toml` 钉住） |
| GUI | GPUI Kit 1.0.0（官方 `gpui` 0.3.0） |
| LLM | `crates/llm`：自建 provider 抽象，OpenAI 兼容 + 流式工具调用 + 重试 |
| 数据库 | SQLite（rusqlite, bundled） |
| PDF | PDFium FFI（`crates/pdf`） |
| OCR | ONNX Runtime（`crates/ocr` 公式 / `crates/page_ocr` 整页） |
| 侧进程 | MathJax（公式渲染）/ SymPy（推导校验） |
| 过程宏 | `ueberneon-macros`（inventory 编译期工具注册） |

## 快速开始

### 前置要求

- [Rust](https://rustup.rs/)：`rust-toolchain.toml` 固定 **1.100.1**（rustup 会自动安装）
- PDFium：macOS arm64 由 `crates/pdf/build.rs` 在首次构建时下载并校验内嵌；
  其它平台编译仍通过，运行时用 `PDFIUM_LIB_PATH` 指定动态库

### 构建与运行

```bash
# 克隆仓库
git clone https://github.com/AzureVolition/ueberneon
cd ueberneon

# 编译运行（cargo 必须在含 Cargo.toml 的目录里跑，脚本会自动 cd）
scripts/dev-desktop.sh                 # 三栏工作台
scripts/dev-desktop.sh ~/book.pdf      # 带一份材料启动
```

数据写在 `~/.ueberneon/knowledge-os/` 目录下。

### 配置模型

启动后打开 **设置 → 模型**，三个页签：

1. **Providers** — 一个服务端点（名称 / 接口地址 / API Key），可并存多个；
   徽标显示 `Connected` / `No API Key` / `Disabled`。
2. **Models** — 模型是独立实体，属于某个 Provider（可以改归属）。
   「从服务拉取」会调 `GET {接口地址}/models` 批量加入（可取消），也可以手填 ID。
3. **Task Routing** — **三档**任务，各自下拉选一个模型：`Level 1 · Fast`（对话）、
   `Level 2 · Advanced`（扫描 / 深挖 / 学习计划）、`Level 3 · Translate`（阅读器选区翻译）。
   每档都有「测试连接」，它先调 `/models`（**不生成 token**），只有网关不支持时才用 1 token 探测。

模型设置**没有保存按钮**：填完就生效（每次改动立刻落盘）。

阅读器里选中文字后点「翻译」，用的就是「任务路由」里配的翻译模型（Fast 优先，缺则 Advanced）。

配置写在 `~/.ueberneon/llm.json`（权限 `0600`）。旧版单套配置与上一版
`providers + routes` 都会在读入时自动迁移；**读不改文件**，保存时才写成新格式。

也可以用环境变量（适合 CI / 临时试验），优先级是**文件优先**：

| 变量 | 作用 |
|---|---|
| `UEBERNEON_LLM_API_KEY` | key（也可以用 `OPENAI_API_KEY`） |
| `UEBERNEON_LLM_BASE_URL` | 默认 `https://api.openai.com/v1` |
| `UEBERNEON_LLM_MODEL` | 默认 `gpt-4o-mini` |

`~/.ueberneon/llm.json` **存在即为权威**：它坏了会直接报错（设置页会说明原因，
并提示哪几个环境变量因此被忽略），而不是悄悄回退到环境变量——否则你以为在用自己的
key，实际跑的是另一个账号。

### 可选运行时

工作台有两处能力依赖外部运行时，**缺了只降级，不影响使用**：

| 能力 | 依赖 | 缺失时的表现 |
|---|---|---|
| 推导的代数校验 | `python3` + `sympy` | 推导状态保持 `unverified`，不假装通过 |
| Wiki 正文公式渲染 | `node` + MathJax（`scripts/setup-math.sh` 一次性安装） | 公式显示 LaTeX 原文，正文顶部标注「N 个公式未渲染」 |

```bash
scripts/setup-math.sh      # 把 mathjax-full 装到 ~/.ueberneon/knowledge-os/sidecars/math
```

扫描件 OCR 需要把模型包（含 `manifest.json` / `det_model.onnx` / `rec_model.onnx` /
`rec_dict.txt`，可选 `cls_model.onnx` / `libonnxruntime.dylib`）放到
`~/.ueberneon/page-ocr-models/<模型名>/`；导出脚本见 `scripts/export_paddle_ocr_onnx.py`
（`UEBERNEON_PAGE_OCR_SIZE=tiny|small|medium` 切档位，默认 small）。没有模型包时扫描页
仍能导入，只是标为「需要 OCR」。

## 项目结构

```
ueberneon/
├── apps/desktop/          # GPUI Kit 三栏知识工作台（唯一的 App）
├── crates/
│   ├── domain/            # 领域模型，不依赖 UI/DB/模型
│   ├── storage/           # Store + Workspace + Markdown + SQLite
│   ├── knowledge/         # KnowledgeService（概念、正文、关系）
│   ├── learner/           # LearnerService（分数、证据、计划）
│   ├── material/          # 导入 / 解析 / 文档块 / 源定位
│   ├── agent/             # AgentTools / ProposalService / 策展策略 / workflow
│   ├── agent-loop/        # 工具集 + 流式/执行状态机 + 审批
│   ├── pdf/               # PDFium FFI（渲染 + 字符盒）
│   ├── ocr/               # UniMERNet ONNX 公式识别
│   ├── page_ocr/          # PaddleOCR 整页 OCR（扫描件按需）
│   ├── verify/            # SymPy 侧进程，推导步骤代数校验
│   ├── math/              # MathJax 侧进程，LaTeX → SVG
│   ├── providers/         # 合法材料来源（Gutenberg / OpenStax / 搜索）
│   ├── llm/               # LLM 抽象层（Provider / 流式 / 重试 / 工具调用）
│   └── macros/            # #[derive(ToolMetaImpl)] 过程宏（包名 ueberneon-macros）
├── migrations/            # SQLite schema（只追加）
├── tests/fixtures/        # PDF 样张（pdf / material / desktop 的测试共用）
├── scripts/               # dev-desktop.sh / setup-math.sh / ONNX 导出脚本
├── docs/                  # 产品规格、决策、能力对账、路线、归档
├── Cargo.toml             # 虚拟 workspace manifest（没有根包）
└── GLOSSARY.md            # 词义以它为准
```

## 设计风格

调色板是**语义令牌 + 深浅两套**，唯一来源是
[`apps/desktop/src/app/theme.rs`](./apps/desktop/src/app/theme.rs)：

- 中性底色偏暖灰绿（暗色底 `#20231F`，亮色底 `#F7F7F5`）
- 主强调是灰绿（暗色 `#91AD9E`，亮色 `#526B61`），配 `accent_soft` 作选中行与 Agent 气泡的浅底
- 成功 / 警告 / 危险 / 信息各一档，全部走 `ThemeColor` 的语义字段

**不要在页面里写十六进制颜色**：缺哪个语义令牌就往 `DesignTokens` 里加。

## 文档入口（按顺序读）

1. [`docs/product/capabilities-spec.md`](./docs/product/capabilities-spec.md) —— 系统**应该**能做什么
2. [`docs/decisions/`](./docs/decisions/) —— 已经拍板的判断与代价
3. [`GLOSSARY.md`](./GLOSSARY.md) —— 词义
4. [`docs/wayfinder/`](./docs/wayfinder/) —— 未决事项与路线
5. [`docs/capabilities.md`](./docs/capabilities.md) —— **现在**能不能用

`docs/archive/` 是历史档案，不作依据。

## License

MIT
