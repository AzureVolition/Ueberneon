# AGENTS.md

本文件是仓库级的 Agent 约定。任何自动化或人工协作者在提交代码前都必须遵守。

---

## 0. 最重要的一条：每次改动都必须提交

**每一次改动都要产生一个 commit，不允许把多个不相关的改动堆在工作区里。**

- 完成一个可描述的最小改动 → 立刻 `git commit`。
- 不要留下 `git status` 有未提交改动的状态就结束工作。
- 一个 commit 只做一件事。如果同时改了两件不相关的事，拆成两个 commit。
- 改动被后续工作覆盖/推翻时，用新的 commit 修正，不要 amend 已推送的历史。

### 新任务：先建 worktree、先写变更文档、等用户确认

**适用范围**：任何会改动仓库文件的新任务。纯问答 / 只读调研不用，但只要准备写文件，就必须先走完本节。

1. **一个任务一个 worktree**，不要在共享 checkout 里直接改：

   ```bash
   git fetch origin                     # 有远端时先同步
   git worktree add .worktrees/<task-slug> -b agent/<task-slug> main
   cd .worktrees/<task-slug>
   ```

   - `<task-slug>` 用小写英文/数字/连字符，能描述任务，例如 `ui-learning-tabs`。
   - 一个任务一个 worktree、一个分支；多个 Agent 并行时互不覆盖。
   - 不要在主 checkout 或别人的 worktree 里改文件。
   - `.worktrees/` 已被 `.gitignore` 忽略，不会污染主仓库状态。

2. **先写变更文档，不写代码**：

   - 路径：`docs/changes/<YYYY-MM-DD>-<task-slug>.md`
   - 必填内容：
     - 目标与验收标准
     - 范围 / 非目标
     - 计划步骤（可核对的小步）
     - 涉及的文件、crate、数据/迁移
     - 风险、回滚方式
     - 验证命令与测试
     - 需要用户拍板的决策点
   - 文档先单独提交一个 `docs(scope): ...` commit，或至少先完整展示给用户。
   - 计划里每句「现在是这样」都要带 `path:line`，写入前用 `rg` 核过（见下节「现状核对」）。
   - **然后停下来等待用户明确确认。** 用户确认前不得开始实现。
   - 需求变化时先更新文档并重新确认，不要边写边改计划。

3. **实现与提交**：

   - 严格按变更文档的步骤小步提交，每个 commit 只做一件事。
   - 每完成一步，更新文档里的进度、决策与偏差。
   - 收尾时在文档里补：实际改动、测试结果、未做项、后续建议。
   - 完成后报告：worktree 路径、分支名、commit 列表、验证结果。

4. **用户确认后：合并 → 删除 worktree → 删除分支**

   用户明确说「合并 / 可以了」之后，按顺序做完这三步，并报告结果：

   ```bash
   cd /Users/linjiageng/code/rust/ueberneon     # 回到主 checkout，不要在工作树里合并
   git merge --ff-only agent/<task-slug>        # 合回 main
   git worktree remove .worktrees/<task-slug>   # 删工作树
   git branch -d agent/<task-slug>              # 删分支（-d，不用 -D）
   ```

   - 合并前：worktree 必须是干净状态，`cargo test -p <改动的包>` 已通过，
     且实现与变更文档一致；实现中偏离计划的部分要回写文档，不要边写边改计划。
   - 交付门：`/skill:code-review`（Standards + Spec 双轴）通过；装了 `--gates` 时连
     `ub-mode` 三闸门（CRAP / 重复度 / 变异测试）一起过。
   - 合并后：在 `main` 上再跑一次 `cargo check` / `cargo test -p <改动的包>`，**HEAD 必须可编译**。
   - 合并必须快进；出现非快进（`main` 已前进）就停下来问用户怎么处理，
     不要用 `-X ours` / `-s ours` 之类把冲突掩盖过去。
   - 用户没明确说合并之前：不合并、不删 worktree、不删分支。
   - 合并与清理不需要再写变更文档——它是本流程的固定收尾动作。

### 审查：只审代码，不审计划

**没有计划审查。** 实施计划是代码的预言，而写预言的与写实现的是同一个 agent——审两遍是
重复劳动（`docs/decisions/0003-process.md`）。审查只发生在两处：

1. **交付前**：`/skill:code-review <起点>` —— 从某个 commit 起审 diff，双轴并行：
   - **Standards**：是否符合本仓库文档化的规范（本文件、`docs/product/`、`docs/adr/`）
   - **Spec**：是否忠实实现变更文档 / ticket；**并显式核对变更文档里的现状断言**
     （"现在是这样"这类句子），逐句要求在代码里定位到 `path:line`
2. **质量闸门**（`ub-mode` 三件工具）：`crapper`（CRAP < 10）、`dryer`（结构重复 ≥ 0.8）、
   `mutator`（变异测试）。**跑不了就写"未验证"，不要声称跑过。** 装了没有、装到哪，
   记在 `docs/decisions/0003-process.md`，不记在这里。

报告放 `docs/reviews/<date>-<task-slug>.md`，blocker / concern 分级，末行给结论。

### 现状核对（取消计划审查后，这一格由规矩补上）

- 计划、决策、`capabilities.md` 里每句「现在是这样」都必须带 `path:line`
- 写入前用 `rg` 核过；**commit message 里每句「已修」都要对得上一条 `rg` 输出**
- 事故：一个脚本第 5 处 `assert` 失败，结尾那句写盘从未执行，文件一字未变，
  commit 却写成"已修"，靠下一轮评审才揭穿
- 「修好了」必须附一条**在 bug 形状下会红的测试**，否则记为"未验证"。
  事故：两条测试在单页 fixture 上恒真，把 bug 改回去仍然全绿

### 不要截图

**agent 不用截图做验证。** 起窗口、抓像素、人眼比对，代价远高于它能发现的问题；
截图也不进仓库，不可回归，下次还得重来一遍。

视觉正确性**只有用户能判**。agent 能做的三件事：

1. 把形状写成**源码 lint**（`apps/desktop/src/app/visual_lints.rs`）：
   "不绘制""被覆盖""忘了挂层"这类结构性错误，用文本规则挡在 `cargo test` 里。
2. 用 `debug_bounds` 量**布局**（尺寸、位置、是否为零）——但它只证明布局，
   **不代表屏幕上有像素**。
3. 在变更文档里写明"这一项只能人眼看"，交付时把启动命令交给用户。

- 事故（2026-12-08）：`canvas` 那层用 `absolute` + `size_full()`，
  `debug_bounds` 量得到 1920×1080、编译与测试全绿，**一个像素都没画出来**。
  这类错误 lint 能挡，截图只能事后发现。
- 视觉项在 `capabilities.md` 里最多标 `半通`；`可用` 要用户亲手留痕。

### 让用户手动验证时：给出 worktree 的一行启动命令

只要你要用户「跑一下看看」（`可用` 门槛的 UI 验证、M 项手动清单、让你自己判断
diff 之外的东西），**必须给出可直接粘贴的命令**，并且指向**本次任务的 worktree**：
未合并的改动只在分支上，主 checkout 里没有。

写成**两行**：第一行 `cd <worktree>`，第二行 `scripts/dev-desktop.sh`。不要写成一整行
绝对路径——终端会把长路径折行，`&&` 或路径被断在中间就成了一条不存在的命令（踩过三次）。

```bash
cd <repo>/.worktrees/<task-slug>
scripts/dev-desktop.sh
```

- `<repo>` / `<task-slug>` 填成实际值，例：
  `cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-learning-tabs`，下一行 `scripts/dev-desktop.sh`。
- **不要把 `cd` 和启动拆成两段**让用户自己拼，也不要只说「跑一下 dev-desktop.sh」。
- 纯后端 / CLI 的验证给对应的一行：`cargo test -p <crate> --test <name>`，同样带 `cd` 前缀。
- 只读调研、纯问答不需要这条。

### 让用户读文档时：直接给路径，别让用户猜「§4 是啥」

任何「请你确认 / 你看一下」的场合，**交付物是路径，不是章节编号**。

1. **先给绝对路径**，单独一行，纯文本：
   `/Users/linjiageng/code/rust/ueberneon/.worktrees/<task-slug>/docs/changes/<date>-<slug>.md`
2. **再给一条能直接粘贴成功的命令**，同样**两行**：先 `cd <worktree>`，再
   `open docs/changes/<date>-<slug>.md`（相对路径）。**绝对不要**把长路径塞进一行
   `open /...long.../file.md`——终端折行后 `open` 会拿半个路径去执行，报
   `Usage: open ...` 加 `No such file or directory`（踩过一次）。
3. **引用章节时必须就地给出内容**：要么把那一节贴进回复，要么说清「§4 = 计划步骤」。
   不要让用户去翻文档才能知道 §4 指什么。
4. **「见文档」「按上面」不算交付**——用户没有打开文件时，等于你什么都没说。

### 提交前必须过的检查

```bash
cargo fmt -p <改动的包>          # 格式（见下方说明，不要用 --all）
cargo check -p <改动的包>        # 至少覆盖改动的 crate
cargo test  -p <改动的包>        # 有测试的包必须跑
cargo check --workspace          # 改动涉及公共依赖（llm / domain / storage）时，验证不回归
```

> **`cargo fmt`**：workspace 现在全是新世界的代码，`cargo fmt --all` 是干净的（0 diff）。
> 改动局限在一个包时可以只跑 `cargo fmt -p <改动的包>`，但提交前不要留未格式化的改动。

规则：**HEAD 必须可编译**。测试失败要么修好，要么在 commit message 里明确写出「已知失败 + 原因」，不能默默提交。

### Commit message 格式

沿用仓库原有的中文短标题风格，但要求带类型前缀和作用域：

```
<type>(<scope>): <一句话说明>

<可选的正文：为什么这么改、有什么取舍>
```

`type` 取值：

| type | 用途 |
|---|---|
| `feat` | 新功能 / 新能力 |
| `fix` | 修 bug |
| `refactor` | 不改行为的结构调整 |
| `perf` | 性能 |
| `docs` | 文档 |
| `test` | 只加/改测试 |
| `chore` | 构建、依赖、工具链、gitignore |
| `schema` | 数据库迁移 |

`scope` 取值：`domain` / `storage` / `knowledge` / `learner` / `material` / `agent` / `pdf` / `desktop` / `workspace`。

示例：

```
feat(storage): 前置知识递归查询带成环保护

UNION 去重 + depth 上限，避免知识图谱出现环时递归不终止。
```

### 文档同步：和代码同一次改动落地

**能力落地但文档停在旧状态，视同改动未完成。** 每做完一项可描述的能力，必须在同一个 commit（或紧邻的一个 `docs` commit）里更新对应文档：

| 改动内容 | 必须同步的文档 |
|---|---|
| 某项能力落地 / 收尾 | `docs/capabilities.md`（该行状态 + 证据 + 亲手验证）；人工验证只有用户能做 |
| 目标能力的增删改 | `docs/product/capabilities-spec.md` |
| 领域术语的增删改 | `GLOSSARY.md` |
| 未决事项与路线 | `docs/wayfinder/` 下的 map（一个努力一个文件） 与对应 ticket |
| 某项判断的结论 | `docs/decisions/<NNNN>-<slug>.md` |
| 某项能力的缺口 / 未做 | `docs/capabilities.md` 的对应行（`不存在` 行的偏移列写缺口说明、`偏移` 行动机写清）；**不写进本文件** |
| ticket 关闭 | 该 ticket 文件加「结论」一节 + 在 map 的 `Decisions so far` 补一行 |

**归档规矩（自动执行，不需要人提醒）**：一份文档被新的判断推翻时，**当次改动内**就
`git mv` 到 `docs/archive/`，并在所有引用处把路径改过去。**不要**在原位留一份带
「历史，仅供追溯」横幅的文档——留在原位的旧文档会被下一个会话当成现行依据。
`docs/` 根下只放现行的东西；`docs/archive/` 可追溯、不作依据。

这条由测试守着：`cargo test -p ueberneon-desktop --test docs_hygiene`
（`docs/`、`README.md`、`AGENTS.md` 里出现「历史，仅供追溯」即红，`docs/archive/`、
`docs/changes/`、`docs/reviews/` 豁免）。
| 架构红线、锁语义、工具链、crates 清单变化 | 本文件 `AGENTS.md` |
| 使用方式、启动命令、目录变化 | `README.md` |
| 新增 migration | 迁移文件本身 + `docs/capabilities.md` 对应行（`docs/archive/` 里的旧清单不再更新） |

**状态词表（唯一）**：

本仓库只用 `docs/capabilities.md` 的 5 个状态字面值——`可用` / `可用(偏移)` / `半通` /
`偏移` / `不存在`，由两个二值问推导（亲手跑通了吗 / 有偏移吗）。**新增内容不得**再用
`✅ / 🟡 / ⬜` 表达进度；这三个符号只保留在两份已标注「历史，状态不再更新」的文档里。
（§2.1 权限表里的 `✅ / ❌` 不是进度，是「可否」，不在此禁令内。）

- `可用` 的门槛是**人手留痕**：日期 + 点了什么 + 看到什么。没有留痕就是 `半通`；
  agent 写完代码最多标到 `半通`，`可用` 只能由用户填。
- 文档里描述的范围必须与实际实现逐字对得上。只做到「跳页」就不要写「跳页并高亮」。
- 反向核对强制：证据列里的符号、测试名必须真实存在，由
  `cargo test -p ueberneon-desktop --test capabilities_evidence` 机械校验。
- 明确写「未做」的部分要留在原地，不要因为主体完成就整段删掉。

**每条能力记录都要带一行「证据」**：函数名、测试名或文件路径，且必须被
`capabilities_evidence` 校验通过。历史文档里的 `✅` 不再回填证据，也不修——它们已经是
历史档案。

---

## 1. 项目定位

**UeberNeon**：本地优先、由用户与 Agent 协作维护的**双 Wiki** 个人知识系统（Personal Knowledge OS 是它的定位描述，不是产品名）。

两条不可动摇的原则：

1. **Knowledge Wiki 描述世界，Learner Wiki 描述用户，Agent 负责让两者不断对齐。**
2. **不要把 Wiki 的完整程度作为用户学习的前置条件。** 只导入一本书就能直接读、问、学；知识体系随使用生长。

设计口径的入口（按顺序读）：

1. `docs/product/capabilities-spec.md` —— 系统**应该**能做什么
2. `docs/decisions/` —— 已经拍板的判断与代价
3. `GLOSSARY.md` —— 词义以它为准
4. `docs/wayfinder/` —— 未决事项与路线

`docs/archive/` 是**历史档案，不得作为现行依据引用**。

---

## 2. 架构红线

违反以下任意一条的改动都必须先讨论，不能直接提交。

### 2.1 Agent 不能把知识定稿

概念只有两个状态：**修改中**（`editing`）与**已保存**（`saved`）
（`docs/decisions/0009-knowledge-grows-in-conversation.md`）。

| 能力 | Agent 可否直接做 |
|---|---|
| 读知识 / 读材料 / 读学习者状态 | ✅ |
| 创建 / 编辑概念正文（`CreateConcept` / `EditConcept`） | ✅ 写完一律落在**修改中** |
| 改一条**已保存**的概念 | ✅ 但会把它退回**修改中**——「已保存」只能由人再点一次 |
| 把任何概念置为**已保存** | ❌ 工具做不到 |
| 写 `learner_states` | ❌ |

**「修改中」承担的是"没人确认过"这个身份**，不是"证据不足"。依据（evidence）是概念的
属性，不是定稿的条件——不能再用"没有依据所以不许保存"去挡人。

**提案体系已删**（2026-12-04）：不再有 `change_proposals`、审批、撤销。写概念的边界
现在靠状态本身兜住，而不是靠一条审批流。

### 2.2 三层权威，不要混淆

- **Wiki 正文**以 Markdown 文件为权威（`crates/storage/src/markdown.rs`）。**正文散在项目根
  目录里**：项目 = 磁盘上一个真实目录（可在库外），概念的子目录就是分组
  （`docs/decisions/0012`）。所以**工作区不再是一个可整体备份的目录**——备份 = 逐个项目根 + 库。
- **材料**以**原件文件**为权威（PDF 原件、网页快照原件，以及以后更多种类）。任何文本化结果
  （`document_blocks`、OCR 文本、将来可能有的 markdown 缓存）都是**派生**：与原件不一致时以
  原件为准。**不允许**把材料正文只存进 SQLite，也**不允许**声称某份材料已被“完整解析”——
  解析不完整必须标记。
- **SQLite** 是结构、关系、学习者状态、索引的权威。

两条硬要求：

1. **重建与缓存**：派生层可以缓存（OCR 很慢），可以重建，但重建的触发是四元组：
   原件指纹（`sha256`）、`parser_name`、`parser_version`、`processing_runs.config_json`。
   新写入的 `processing_runs.parser_version` **必须非空**。**例外**：OCR 事后补写的段落是派生层里
   特例——它是花钱买来的结果，重建之前必须先保留或单独存放，否则会静默丢掉。
2. **逃生口**：渲染永远不能是读到原件的唯一路径。任何材料即使解析全挂，也必须能
   「用外部程序打开原件」。

### 2.3 `NULL ≠ 0`

学习者能力分数 `score` 允许为 `NULL`，含义是**没有证据**；`0.0` 的含义是**有证据表明该项很弱**。任何把它们当同一个值的改动都是 bug。数据库已有 `CHECK` 约束，UI 也不能把 `NULL` 渲染成 0。

### 2.4 导入材料 ≠ 建立 Wiki

导入只做三件事：**原文、章节、全文索引**。导入之后知识库是空的，直到有人开口问、
和 Agent 一起写下第一条概念（`docs/decisions/0009-knowledge-grows-in-conversation.md`）。

没有"自动扫描出一批候选概念"这回事——那条管线已经拆掉。知识只从被问过的地方长出来。

### 2.5 服务层是同步的

`storage` / `knowledge` / `learner` / `agent` 的工具接口是**同步**的：本地 SQLite 是亚毫秒级，`rusqlite::Connection` 是 `Send` 但非 `Sync`，套 `async` 只会在 `MutexGuard` 与 `Send` future 之间打转。异步只属于真正走网络的那一层（LLM）。

### 2.6 只有 `accepted` 关系才进入知识图谱

`knowledge_relations.status` 为 `proposed` 的关系**不能**参与前置知识遍历。Agent 的猜测一旦被当成事实，用户的学习路径就被悄悄改写了。

### 2.7 数据库连接锁不可重入

`Store::conn()` 用 `lock()` + 一个 thread-local 重入标记：**同线程重入会立刻 panic 并给出提示**，而不是永久挂死；**跨线程争用正常阻塞**——后台导入/规划线程和 UI 线程共用同一个 `Arc<Store>`，阻塞是预期行为。

（曾经用过 `try_lock`，那样会把正常的跨线程争用误判成重入，已经改掉。）

写新方法时，如果要在循环里逐条查附加数据，先把外层 guard 用 `{ }` 作用域释放掉。这个坑已经踩过两次（`list_materials`、`proposed_relations`）。

### 2.8 迁移是只追加的

`migrations/` 下的文件一旦提交就不再修改。`0001` 写成完全幂等；之后允许用 `ALTER TABLE`，靠 `schema_migrations` 保证只执行一次。

### 2.9 中文检索用 `LIKE`，不要换成 FTS5

FTS5 的 `trigram` 有最小查询长度限制，`unicode61` 对中日韩分词很差——两字查询（如「空间」）会直接失效。当前数据量下 `LIKE`（带转义）更简单也更正确。FTS5 只用于 `document_blocks`。

---

## 3. 仓库结构

```
ueberneon/
├── apps/desktop/          # GPUI Kit 三栏知识工作台（唯一的 App）
├── crates/
│   ├── domain/            # 领域模型，不依赖 UI/DB/模型
│   ├── storage/           # Store + Workspace + Markdown + SQLite
│   ├── knowledge/         # KnowledgeService
│   ├── learner/           # LearnerService
│   ├── material/          # DocumentBlock / SourceLocator / DocumentParser
│   ├── agent-loop/        # agent 循环：工具集 + 流式/执行状态机 + 审批
│   ├── agent/             # AgentTools / ProposalService / CurationPolicy / 各层 workflow
│   ├── pdf/               # PDFium FFI（渲染 + 字符盒）
│   ├── ocr/               # UniMERNet ONNX 公式识别
│   ├── page_ocr/          # PaddleOCR 整页 OCR（扫描件按需）
│   ├── verify/            # SymPy 侧进程，推导步骤代数校验
│   ├── math/              # MathJax 侧进程，LaTeX → SVG
│   ├── providers/         # 合法材料来源（Project Gutenberg / OpenStax / 搜索）
│   ├── llm/               # LLM 抽象层（Provider / 流式 / 重试 / 工具调用）
│   └── macros/            # `#[derive(ToolMetaImpl)]` 过程宏（包名 ueberneon-macros）
├── migrations/            # SQLite schema
├── tests/fixtures/        # PDF 样张（crates/pdf、crates/material、apps/desktop 共用）
├── scripts/               # dev-desktop.sh / setup-math.sh / ONNX 导出脚本
├── docs/
│   ├── product/capabilities-spec.md   # 应该能做什么
│   ├── decisions/                     # 已拍板的判断
│   ├── capabilities.md                # 现在能不能用（唯一进度权威）
│   ├── wayfinder/                     # 未决路线
│   └── archive/                       # 历史档案，不作依据
├── Cargo.toml             # 虚拟 workspace manifest（没有根包）
└── GLOSSARY.md
```

**仓库只有一个项目。** 遗留的 Dioxus 版 App 已整棵删除，代码留在
`archive/legacy-agent` 分支与 tag `legacy-final-2026-12-03`（见
`docs/decisions/0008-drop-legacy-src.md`）。需要翻旧实现时从那个分支取，
不要往 `main` 上搬第二份。

---

## 4. 工具链

`rust-toolchain.toml` 固定在 **1.99.1**。

原因：`gpui-kit 0.9.1` → `gpui-pre 0.3.12` 使用了 `Option::map_or_default`，1.96 stable 上会报 `E0658`。

`gpui-kit` 的 GPUI 来自 **`gpui-pre`（Zed 快照 crate）**，不是 crates.io 的 `gpui`。升级时三个快照 crate（`gpui-pre` / `gpui-pre-platform` / `gpui-pre-macros`）必须一起升。

---

## 5. 常用命令

**cargo 必须在含 `Cargo.toml` 的目录（或祖先）里运行。** 在 `$HOME` 直接跑 `cargo run -p ueberneon-desktop` 会报 `could not find Cargo.toml`。

```bash
cd /Users/linjiageng/code/rust/ueberneon

scripts/dev-desktop.sh                 # 启动三栏工作台（自动 cd 到仓库根）
scripts/dev-desktop.sh <path.pdf>      # 指定材料 PDF
cargo run -p ueberneon-desktop         # 等价写法，但必须先 cd

cargo test  -p ueberneon-desktop       # PDFium 渲染 + Phase 1 验收
cargo test  -p ueberneon-storage       # schema / 约束 / 前置链 / Markdown
cargo test  --workspace                # 全量（提交前推荐）
```

本地数据目录：`~/.ueberneon/knowledge-os/`（与遗留版本留下的 `~/.ueberneon/data.db`、`books/`
并列，互不覆盖）；`data.db` / `books/` 是旧版运行期数据，代码已不在仓库里，不要读也不要写。
模型配置在 `~/.ueberneon/llm.json`（机器级、`0600`、不进仓库）：**文件存在即为权威**，
不存在才看 `UEBERNEON_LLM_*` 环境变量。

---

## 6. 写测试的要求

改动涉及以下任一内容时，**必须**带测试：

- SQL / migration / 约束
- 知识图谱遍历（前置链、环）
- `NULL` 与 `0` 的语义
- Markdown 读写与版本
- 策展策略（何时需要人工介入）
- 数据在**重启后仍然存在**

已有测试是行为契约，改行为时同步改测试，不要为了通过而放宽断言。
