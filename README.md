# UeberNeon

UeberNeon 是一个本地优先的个人知识工作台。你可以从一份 PDF 或一篇网页开始，边读边提问，把讨论中形成的理解写进自己的 Markdown 文件。

知识 Wiki 用独立的 Markdown 页面记录概念、洞见、问题和关联。Agent 可以协助查阅材料、解释和编辑，最后由你确认保存。

**只想读书？** 启动后直接进入「材料库」。阅读本地 PDF 不需要配置模型，也不需要先整理知识库。

[启动桌面端](#启动桌面端) · [从阅读到提问](#从阅读到提问) · [配置模型](#配置模型) · [数据与备份](#数据与备份) · [参与开发](#参与开发)

## 启动桌面端

以下步骤以 Apple Silicon Mac 为例。先安装 Git、Xcode 命令行工具和 [rustup](https://rustup.rs/)。仓库的 [工具链配置](rust-toolchain.toml) 指定 Rust 1.100.1。

```bash
git clone https://github.com/AzureVolition/Ueberneon.git
cd Ueberneon
scripts/dev-desktop.sh
```

也可以在仓库根目录指定一份 PDF，启动时直接导入。把示例路径换成自己的文件。

```bash
scripts/dev-desktop.sh "$HOME/Documents/数学分析.pdf"
```

首次构建需要下载 Rust 依赖。macOS arm64 的 [PDFium 构建脚本](crates/pdf/build.rs) 还会下载、校验并嵌入 PDFium。若下载受限，可在构建前将 `PDFIUM_BUNDLE_LIB` 指向已有的本地动态库。运行时可用 `PDFIUM_LIB_PATH` 指定动态库，未嵌入 PDFium 的构建需要这项设置。

## 从阅读到提问

### 导入和阅读

1. 在「材料库」点「选择文件…」，选中一份 PDF，点「导入」。要保存网页快照，按 ⌘K 或 Ctrl+K 打开命令面板，选择「导入网页」并输入网址。
2. 双击封面可独立阅读。单击封面可查看详情、章节目录，或点「用外部程序打开原件」。
3. 用封面区的「目录」收放左侧分组树。可以新建嵌套分组，也可以直接把材料拖到分组上。在专注模式下点「目录」会退出专注并展开分组。

导入会保留原件，并尽可能提取文本、章节和搜索索引。扫描页可能需要 OCR，解析结果也可能缺页或缺段。核对引文和公式时请以原件为准。导入本身不会生成 Wiki 概念。

### 把一段原文变成概念

先[配置对话模型](#配置模型)，然后按下面的步骤试一次。

1. 在「知识」点「＋ 新建项目」，选一个空文件夹，或选已有的 Markdown 笔记目录。项目直接使用这个目录，建议第一次用空文件夹体验。
2. 回到「材料库」，单击封面，在详情里点「在对话中阅读」。检查对话头部的项目，若为空，点「＋项目」选择刚建的项目。发送问题前至少要选一个项目。
3. 在对话内的阅读器里选中一段文字，右键选「引用到对话」。独立阅读窗口没有这个选项。
4. 发出问题。比如读到极限定义时，可以试试下面这个问题。

   > 请结合这段原文解释为什么先给定 ε，再寻找 δ。举一个具体函数的例子，并把解释和原文出处写进「函数极限」概念。

5. 打开概念核对正文与引用，确认后点「保存」。Agent 新建或编辑的概念处于「修改中」。如果 Agent 再次编辑已保存的概念，需要你重新确认。

**文件选择器快捷操作**　材料和项目共用侧栏选择器。点击路径可返回上级目录，前进和后退可重访本次打开过的位置。⌘F 或 Ctrl+F 只搜索当前目录。用上下键移动，再按 Enter 确认。Esc 依次取消新建、清空搜索和关闭窗口。

| 用途 | 选择方式 |
| --- | --- |
| 导入材料 | 单击文件夹进入，选中一份 PDF 后点「导入」 |
| 选择项目目录 | 单击选中，双击进入。也可用「选当前目录」或「新建文件夹」，确认后路径回填到项目表单 |

## 配置模型

打开「设置」中的「AI 与 Agent」，按顺序配置以下三个页签。只使用对话时，先配好 Fast 即可。

| 页签 | 操作 |
| --- | --- |
| Providers | 点「＋ 新增 Provider」，填写 OpenAI 兼容服务的名称、地址及 API Key，再点「保存」 |
| Models | 选择服务，点「从服务拉取」或点「＋ 新增 Model」手填模型 ID 并保存 |
| Task Routing | 给 Fast（对话）、Advanced（学习计划等任务）、Translate（选区翻译）指定模型，按需点「测试连接」 |

任务路由选定后立即保存。模型配置位于 `~/.ueberneon/llm.json`。该文件可能包含密钥，请勿提交或分享。**文件存在时以文件为准**，即使读取失败也不会回退到环境变量。仅在文件不存在时读取以下变量。

| 环境变量 | 用途 |
| --- | --- |
| `UEBERNEON_LLM_API_KEY` | 服务密钥，也可用 `OPENAI_API_KEY`，前者优先 |
| `UEBERNEON_LLM_BASE_URL` | OpenAI 兼容接口地址 |
| `UEBERNEON_LLM_MODEL` | 模型 ID |

使用远程模型时，问题、引用和模型处理所需的上下文可能发送给所选服务。处理敏感材料前，请先确认服务地址和数据使用范围。

## 可选运行时

| 功能 | 准备工作 |
| --- | --- |
| Markdown 公式排版 | 安装 Node.js 18+ 和 npm，运行 [scripts/setup-math.sh](scripts/setup-math.sh) 安装 MathJax。未安装时显示 LaTeX 源码 |
| 推导的代数校验 | 给应用使用的 Python 3 环境安装 SymPy。缺少依赖时，推导保持未验证 |
| 扫描页 OCR | 将模型包放入 `~/.ueberneon/page-ocr-models/<模型名>/`，参见 [PaddleOCR 导出脚本](scripts/export_paddle_ocr_onnx.py) |
| 公式识别 | 使用 UniMERNet ONNX 模型，参见 [公式模型导出脚本](scripts/export_unimernet_onnx.py) |

## 数据与备份

**备份时请先退出应用，复制整个本地工作区和每一个项目根目录。** 项目可以放在工作区之外，仅复制数据库会漏掉正文和材料原件。

| 位置 | 内容 |
| --- | --- |
| 你为每个项目选择的目录 | 概念的 Markdown 文件，子目录对应分组 |
| `~/.ueberneon/knowledge-os/materials/originals/` | PDF、网页快照等材料原件 |
| `~/.ueberneon/knowledge-os/.app/database.sqlite` | 结构、关系、学习者状态和索引等 |
| `~/.ueberneon/llm.json` | 机器级模型配置。若要迁移，请单独安全保管 |

## 参与开发

桌面端使用 Rust、GPUI Kit 和 SQLite。在仓库根目录运行以下检查。

```bash
cargo check --workspace
cargo test -p ueberneon-desktop
cargo test -p ueberneon-storage
```

| 代码位置 | 职责 |
| --- | --- |
| [apps/desktop](apps/desktop) | 工作台、对话、材料库和阅读窗口 |
| [domain](crates/domain) · [storage](crates/storage) · [migrations](migrations) | 领域模型、Markdown、SQLite 和迁移 |
| [knowledge](crates/knowledge) · [learner](crates/learner) | 知识关系与学习者状态 |
| [material](crates/material) · [providers](crates/providers) · [pdf](crates/pdf) | 材料导入、来源、定位与 PDF 渲染 |
| [agent](crates/agent) · [agent-loop](crates/agent-loop) · [llm](crates/llm) · [macros](crates/macros) | Agent 工具、执行循环、模型接口与工具元数据 |
| [page_ocr](crates/page_ocr) · [ocr](crates/ocr) · [math](crates/math) · [verify](crates/verify) | 页面识别、公式识别、数学排版与校验 |

查看[能力现状与验证记录](docs/capabilities.md)可以了解哪些功能已经手动验证。设计与贡献资料包括[产品能力规格](docs/product/capabilities-spec.md)、[决策记录](docs/decisions)、[术语表](GLOSSARY.md)、[路线与未决问题](docs/wayfinder)和[协作约定](AGENTS.md)。

## 许可

项目采用 [MIT 许可证](LICENSE)。第三方组件见[第三方声明](THIRD_PARTY_NOTICES.md)。

### Wiki 保存与备份

项目 Markdown 是编辑中的工作副本。发送消息会暂存修改，让 Agent 读到当前内容。点击保存或在编辑器中按 ⌘S 才更新其他知识页能预览的阅读版。备份时保留每个项目根和整个知识库目录，包括 `.app/wiki-saved` 的 Markdown 和 `.app/wiki-drafts` 的对话草稿。没有阅读版快照的旧页面（包括旧版已保存页面）需要手动保存一次才有阅读版。

### 对照阅读与对话编辑

1. 在知识项目中新建 Wiki，选择概念、洞见、问题或关联，填写正文并保存。
2. 在「知识」里打开概念，选择「阅读」。左侧显示当前正文，右侧显示同项目中已经保存的关联页。按洞见、问题、关联等类型筛选，点「独立阅读」打开目标知识页，再点「返回」回到原页。点「回看讨论」打开有编辑记录的对话。
3. 点「在对话中编辑」。正文居中，输入框在下方，气泡沿用阅读时的位置、淡化与换边操作。首轮问答前不会显示空气泡。可以引用选段、看改动、预览和保存。
4. 用「＋ 相关页」在同目录新建页面并自动链接当前页。也可以复制链接粘到其他页面，保存后双向展示。项目内的 `[名称](wiki:页面ID)` 可随文件移动，外部编辑器可能无法跳转。旧相对链接仍能打开，移动后需检查相对路径。
