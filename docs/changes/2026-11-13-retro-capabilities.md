# 复盘：拿回对项目的判断力（目标能力规格 + 状态词对账）

日期：2026-11-13
分支：`agent/retro-capabilities`
评审：`docs/reviews/2026-11-13-retro-capabilities-plan.md`（第一轮 10 blocker，已全部修订）

## 0. 问题的由来

用户原话："我对它掌控力很差""我不知道项目功能完成的怎么样——比如这个 AI setting，
在这个分支之前完全是不可用的"。

探查确认（数量以实测为准）：

1. **进度记在两处，都自称权威**：`docs/prd-v1-alignment.md` §六 **109 行 ✅**（全文 139 个）、
   `docs/refactor-plan.md` **18 个 ✅**，分布是 §6×3 / §11×3 / §12×1 / **§13×5** / §18×6。
   其中 §13 本身就是一份「当前下一步」表（`refactor-plan.md:489-499`），也是进度记录。
2. **记录方式会骗人**：`5-D 模型配置` 是 12 行表（`:337-352`）、11 行 ✅、1 行 🟡，
   读起来像"只差一次手动验证"，而用户的实际体验是"整条链路不可用"。
   ✅ 是**零件级**的，"整条链路能跑通"这一级不存在。
3. **全仓库只有一处登记了"手动验证没跑"**（`prd-v1-alignment.md:350`）。
   其余 108 行没有任何一行留痕说明谁在什么时候亲手点过。

根因：`prd-v1-alignment.md:3` 写着对照对象是 `产品与技术总体设计文档 V1.0`（2026-11-10），
**这份基线文档不在仓库里**（全仓库仅此一处提及）。没有基线，进度只能是感觉。

## 1. 目标与验收标准

**Destination（一句话）**：一份能支撑三项判断的证据集——① 仓库内的目标能力规格
② 现状对账（5 个状态字面值）③ 每项判断的结论与代价，含流程本身是否要改。

三项判断：**是否要重构 / 需求是否合理 / 流程要不要变**。

验收标准（每条都可断言）：

- [ ] `docs/product/capabilities-spec.md` 存在；按「尺度 × 双 Wiki 三问」组织；
      **不把任何现有文档当权威引用**（可链 `GLOSSARY.md` / `docs/adr/`）；
      每节 ≤ 40 行；含 **7 种材料类型**（唯一清单：D12b 的表）与横切不变量一节
- [ ] `docs/capabilities.md` 存在：状态词图例 + 自带「表格式契约」一节（列名与含义）+
      `偏移` 独立列 + `亲手验证` 列；首批覆盖 **T1–T3 取证过程中被亲手验证过的行**
- [ ] 该表通过 §3.5 的**四组断言**（A 状态词合法 / B 偏移与状态相容 / C 可用必有留痕 /
      D 留痕没跑通必须降级）
- [ ] `cargo test -p ueberneon-desktop --test capabilities_evidence` 通过，且输出
      `N passed` 中 **N = 表内被校验行数**（不是 0）
- [ ] 反向验证做过一次：故意改错一行证据 → 测试红 → 改回 → 绿
- [ ] `GLOSSARY.md` 首批 7 词条（§3.3），每条带 `_Avoid_`
- [ ] `docs/wayfinder/` 下有 map + T1–T7，**每个 ticket 写明 blocked-by**（§3.4 依赖图）
- [ ] `docs/adr/0001-progress-truth-lives-in-the-repo.md`
- [ ] `AGENTS.md`：§2.2 改三层权威；同步表第 1 行目标改成 `docs/capabilities.md`；
      「✅ 的门槛」一节改成「本仓库只用 5 个状态字面值的词表」
- [ ] `cargo check -p ueberneon-desktop` + `cargo test -p ueberneon-desktop` 通过

## 2. 范围 / 非目标

**做**：文档（规格 / 对账 / glossary / ADR / wayfinder）+ 一条证据校验测试。

**不做（留债，写进规格与判决 ticket）**：

| 不做的事 | 现状与代价（实测） |
|---|---|
| `MaterialType` 枚举 | 今天 `material_type` 只有一个取值 `"pdf"`（`material/lib.rs:760`）、DB 无 CHECK（`0001:94`）；`domain::Material` 用 `String` 承载（`domain/src/lib.rs:476`）。落地等于开始材料体系重构，而重构正是 T6 要判决的事 |
| `web_snapshots` 表 | 规格写清；实现留债 |
| 概念 / Wiki 正文的依据表 | `wiki_pages` 无任何来源列（`0001:16-25`）；但同库**已有** `material_references(page_id, material_id, locator)`（`0001:44-49`）→ 缺口应精确表述为「**页 → block 缺，页 → 材料有**」 |
| 非 PDF 材料的阅读路径 | `mime_for` 只认 `.pdf` 并直接报错（`material/lib.rs:967-975`）；PDF 位图路径是 `reader.rs:104-145`（`render_page_png` + `page_text_chars`） |
| 多类型定位 | `json_extract(locator_json,'$.page')` 共 **14 处**（`storage/src/store.rs` 13 处 + `storage/src/lib.rs:186`）+ **表达式索引** `idx_blocks_page`（`0008_lookup_indexes.sql:27-28`）+ **拼写守卫测试**（`storage/src/lib.rs:181-192`）。多类型化需新迁移重建索引，且查询表达式要逐字一致才命中——schema 级债 |
| 逃生口（材料原件打开） | 今天不存在；只有 `open_in_file_manager`（`settings.rs:1033-1041`）。原件确实在磁盘上（`originals/<material_id>/original.<ext>`，`material/lib.rs:740-756`），可实现 |
| 提案六扇门减为一扇 / `app/mod.rs` 拆分 | 进 wayfinder `Not yet specified` |
| 解析器选择收口（D11c） | 今天 `MaterialService` 硬持 `PdfParser`、`supports` 零调用；收敛到 `Box<dyn DocumentParser>` 属于重构动作，归 T6 |

## 3. 关键决策

### 3.1 进度权威与词表

| # | 决策 | 依据 |
|---|---|---|
| D1 | **进度权威 = 新建 `docs/capabilities.md`**。`prd-v1-alignment` §六 **保留表格**、顶部加「历史，仅供追溯，状态不再更新」横幅；`refactor-plan` §13 同样加横幅。**同一次 commit 内**把 `AGENTS.md` 同步表第 1 行的目标从 §六 改成 `docs/capabilities.md`——只做前半就等于「两处权威」 | 评审核实：§六 109 行 ✅、refactor-plan 18 个 ✅（含 §13×5）、AGENTS.md 同步表把 §六 当同步目标、两份历史 change 文档也指向 §六 |
| D1b | 为什么不给 §六 加两列（`偏移` / `亲手验证`）而是新建文件：§六 的条目编号（`5-A`/`5-D`/`UI-7-A`）绑在页面上，新主键是**工程条目 × 尺度**，两者对不齐；且 §六 混了 schema 差异清单与决策记录 | `prd-v1-alignment.md:337-352` 表头已是 `项/状态/证据`，加列可行但主键不匹配 |
| D2 | **状态词由两个二值问推导**，共 5 个字面值（推导见 §3.1 末的二维表，唯一列举处是 §3.5 A 组）；`偏移` 独立成列 | 用户原话“功能和我预期有偏移”，现有文档无词可表达 |
| D2b | **判定规则**（写入 §3.5，逐条可断言）：① 状态只能由二维表的行列组合得出，不得自选；② **唯一 tiebreak**：`偏移` 非空且**无人跑通**时，状态是 `偏移` 而不是 `半通`（`半通` 仅限 `偏移` 为空） | 评审第三/四轮：前两版让「半通 + 偏移非空」两种标法都能过 A–D |
| D3 | 「可用」必须带一行人手留痕（日期 + 点了什么 + 看到什么）；没有就是 `半通` | 108 行 ✅ 只有 1 处诚实标注 |
| D3b | 词表唯一：AGENTS.md「状态标注规则（✅ 的门槛）」一节改成「本仓库只用 `docs/capabilities.md` 的状态词表（5 个字面值，见 §3.5 A 组）；`✅ / 🟡 / ⬜` 只允许出现在历史文档里」 | 评审 concern 17：两份词表并存，能力落地时不知道往哪标 |

**状态词推导表（D2，全文只此一处列举组合关系）**

| 亲手跑通整条链路？ | 有偏移？ | 状态 |
|---|---|---|
| 是 | 否 | `可用` |
| 是 | 是 | `可用(偏移)` |
| 否 | 否 | `半通` |
| 否 | 是 | `偏移` |
| —— | —— | `不存在`（不适用上面两问：没有实现或只有占位） |

两列之间的**全部**关系就是这五行，没有遗漏组合；`不存在` 与其余四行互斥。

### 3.2 组织轴与材料口径

| # | 决策 | 依据 |
|---|---|---|
| D4 | 主键 = **工程条目**；组织轴 = **尺度（概念 / 材料 / 学习计划）× 双 Wiki 三问**。三问的可核对措辞：①「Knowledge 侧：这件事被描述了吗」②「Learner 侧：用户对它的状态是什么」③「Agent：这个差怎么闭合」——每格必须三句齐全，缺一句即为空格 | 用户三种用法：一本书 / 一个计划 / 一个概念；六阶段轴容不下"只搞懂一个概念" |
| D4b | 六阶段（Import→Discover→Explore→Deepen→Curate→Learn）降为「材料」格内细节，不再当脊柱 | 六阶段假设先有材料，与 AGENTS.md §1 第二条原则冲突 |
| D5 | wayfinder 先按 (a) 试跑：只规划这次复盘；`docs/wayfinder/` 本地 markdown，不用 GitHub Issues | `gh` 就绪，但进度真相必须跟代码一起提交 |
| D11 | 网页快照：`materials` 留一行（`material_type='web_snapshot'`）当统一入口 + `web_snapshots(material_id FK, source_url, fetched_at, content_path, sha256)` 存专属数据；正文落本地文件；`document_blocks` 是派生 | 依据硬外键指向 blocks（`0001:189`、`0002:19`），不挂 materials 则所有读依据的代码开叉 |
| D11b | **URL 以谁为准**：`web_snapshots.source_url` 记**抓取时的 URL**（含重定向后的落地 URL），`SourceLocator::Html { url }` 是**解析时快照**；两者冲突以 `web_snapshots` 为准 | 评审 concern 21：同一事实两个真相 |
| D11c | 「不抽注册表」的**实际含义**（写进规格，**本轮不动代码**）：`MaterialService` 应改持 `Box<dyn DocumentParser>`，选谁**只**由 `supports(mime)` 决定，调用点只有一处。今天 `supports` / `parse` 全仓库**零调用**，`MaterialService` 以具体类型 `PdfParser` 持有（`material/lib.rs:518`、`:525`），所以第二个实现上线前必须先收敛这一处——否则只能长一个 `if mime == "pdf"` 特例。**落地归 T6** | 评审 concern 11（第三轮要求补“本轮不动代码”的交代） |
| D12 | 材料类型要枚举，但枚举只落 Rust 层（`domain::MaterialType`），DB 保持 TEXT；未知值**报错**，不用 `from_str_lossy` | SQLite 加 CHECK 要重建表，与「迁移只追加」擦边 |
| D12b | **材料类型 ≠ `SourceLocator` 变体**。唯一清单是紧接本表的 7 行表；规格里每种写「原件保留 / 解析产出 / 定位方式 / 阅读路径」四格，并写明 `SourceLocator` 的 5 个变体只是**定位方式**，不是材料类型 | 评审 concern 12：把定位枚举当产品口径会漏掉扫描件与网页快照 |

**材料类型清单（D12b，全文只此一处列举）**

| material_type | 今天的状态 | 定位方式（`SourceLocator`） |
|---|---|---|
| `pdf` | 唯一实现（`material/lib.rs:760` 硬编码） | `Pdf { page, rect, lines }` |
| `scanned_pdf` | 存在形态是「PDF 但没有文字层」；无独立类型 | `Pdf`，`content` 为 NULL 直至 OCR |
| `docx` | 无 | `Docx { paragraph_index }` |
| `epub` | 无 | `Epub { chapter, element_id }` |
| `html` | 无 | `Html { url, selector }` |
| `web_snapshot` | 无（D11 设计，留债） | `Html`，URL 以 `web_snapshots.source_url` 为准（D11b） |
| `plain_text` | 无 | `PlainText { start_offset, end_offset }` |
| D13 | 「跳转/高亮」的能力措辞统一为"定位到原件的一段"；高亮属实现质量 | `SourceLocator` 5 变体已存在，`json_extract($.page)` 只对 PDF 成立 |

### 3.3 依据与派生层

| # | 决策 | 依据 |
|---|---|---|
| D10 | 依据 = 「`document_blocks` 里一行，**且 `content` 非空**」的一段原文（或 D10b 的页级依据）。**硬规则（用户 2026-11-13 拍板）：新建概念必须有依据**——「个人理解」**不能**当知识侧依据，它只能当 Learner 侧证据（`learning_evidence`）。现实反例：今天 UI 新建概念传的是 `create_concept(&title, None, None)`（`apps/desktop/src/app/mod.rs:1424-1431`），即零依据就能建概念 | `content TEXT` 可空（`0001:138`）；扫描件导入时页块为空（`material/lib.rs:531`）；实测新建概念零依据 |
| D10b | `content IS NULL` 时依据降级为**页级依据（原文未解析）**，与 D16 用同一个标记 | 同上 |
| D10c | **推论（需用户一句确认）**：概念必须有依据 ⇒「只想搞懂一个概念」这条路径**不是"无材料"，而是"按需取材料"**（联网搜索 + 网页快照，即 D11）。于是 D11 对「概念」尺度是**前置依赖**，不再是可选增强；双 Wiki 也自洽："我个人这么理解"属 Learner 侧，不是知识侧依据 | 用户前轮：“落库的知识都要有依据，单个概念我想可以用联网搜索工具，可以把网页快照作为材料” |
| D14 | blocks 是**派生视图**（不是"缓存"）：允许持久缓存；重建触发 = **四元组** `material_versions.sha256` / `parser_name` / `parser_version` / `processing_runs.config_json`；`parser_version` 对**新写入**的 run 必填 | `processing_runs` 已有 `parser_name NOT NULL`（`:115`）、`parser_version`（`:116`，可空）、`config_json`（`:118`） |
| D14b | **OCR 补写的块不能靠重建恢复**：OCR 只为正在读的那页跑、事后 `replace_block_content` 直接 UPDATE 且不落 `processing_runs`（`material/lib.rs:529-536`、`store.rs:1803-1824`）。重建前必须保留 `block_type='page' AND content IS NOT NULL` 的块，或把 OCR 结果单独存放 | 评审 blocker 5：三元组会静默丢 OCR 文本 |
| D14c | `parser_version` 必填是**目标不变量**，不是现状：`0001:116` 仍可空且本轮无 migration。AGENTS.md 那句必须写成「新写入的 `processing_runs.parser_version` 必须非空（尚未由 schema 强制，见 T2/T4）」，否则就是在红线文件里造一条代码不执行的规则 | 评审 blocker 6 |
| D15 | 渲染**不得**成为读到原件的唯一路径（逃生口：非 PDF 也能用外部程序打开原件）。今天只有 `open_in_file_manager` 且只给设置页用 | 评审核实：逃生口今天不存在，但原件路径存在 |
| D16 | 解析不完整 → **复用**既有 `ParsedDocument.warnings` + `ProcessingStatus::Partial`（`material/lib.rs:333-339`、`:875-879`）；本轮不新增质量标记，只在依据展示层把它带出来（今天没带） | 评审 concern 14：否则长出第二套质量标记 |

### 3.4 取证与判决 ticket 依赖图

```
T1 概念尺度 ─┐
T2 材料尺度 ─┤
T3 计划尺度 ─┼─→ T5 判决·需求是否合理 ─→ T6 判决·是否重构 ─→ T7 判决·流程要不要改
T4 横切不变量 ┘
```

- **T1–T4 取证**：每张 ticket = 该尺度的规格节 + 同尺度的现状对账行；产出物是文档，不写代码
- **T5**：拿 T1–T4 的对账结果判断"需求本身是否合理"（哪些能力该有但没有、哪些有了但没人要）
- **T6**：判断"是否重构"，引用 T5；`MaterialType`/`web_snapshots`/依据表/六扇门/`app/mod.rs` 的动手决策都落在这里
- **T7**：判断"流程要不要改"，最后一张
- 依赖用 blocked-by 写在每个 ticket 文件头；无依赖的 T1–T4 可并行（各自独立 worktree）

### 3.5 对账表的四组断言 + 证据契约

测试 `capabilities_evidence` 读 `docs/capabilities.md`，按**列名**（不按列序）解析，做四组断言：

| 断言组 | 规则 |
|---|---|
| A. 状态词合法 | `状态` ∈ {`可用`, `可用(偏移)`, `半通`, `偏移`, `不存在`}（唯一列举处） |
| B. 偏移与状态相容 | `偏移` 非空 ⇔ 状态 ∈ {`可用(偏移)`, `偏移`}；`偏移` 为空 ⇔ 状态 ∈ {`可用`, `半通`, `不存在`}（即 D2 的二维表） |
| C. 可用必有留痕 | 状态 ∈ {`可用`, `可用(偏移)`} → `亲手验证` 非空且以 `YYYY-MM-DD` 开头 |
| D. 没跑通必须降级 | `亲手验证` 含「没跑通 / 跑不通 / 不一致 / 与预期不符」任一 → 状态不得含「可用」 |

**证据契约（原 D7，按评审 blocker 10 写死）**

**只有四种形态算证据**，其余内容写在表格正文里、**不加反引号**：

| 形态 | 例子 | 校验 |
|---|---|---|
| `path` | `apps/desktop/src/app/model.rs` | 路径存在（含 `/` 且以扩展名结尾） |
| `path::sym` | `model.rs::ModelSettings` | 文件里能 grep 到该符号的定义（`struct` / `enum` / `fn` / `mod` / `trait` / `const`） |
| `path::{a,b}` | `pages/settings.rs::{providers_tab,models_tab}` | 展开成两条再校验 |
| `test` | `tasks_resolve_independently` | 能在 `crates/` + `apps/` 里 grep 到 `fn <name>`，且其上方 3 行内有 `#[test]` / `#[gpui::test]` |

- 不含 `/`、不含 `::`、不是测试名的反引号内容（如 `GET /models`、`M1–M6`）**不算证据**，测试跳过；
  若一行里一条有效证据都没有 → 红（「不存在」态除外）
- **测试只扫 `docs/capabilities.md`**，不扫 spec / wayfinder / changes——否则「规格写尚不存在的
  符号」会逼着改代码，与 D17 成环
- 报错附最近候选（编辑距离），避免被 `#[ignore]` 掉

### 3.6 概念状态、提案边界、依据落点（2026-11-13 第二轮拍板）

| # | 决策 | 依据 |
|---|---|---|
| D9b | **提案 = 一次文本变更提交**（像 git commit）：可见 diff（新建或修改）、可批注、可**在 Agent 的修改上继续改**、审批后应用。三份东西分开存：`payload`（Agent 原始建议）/ `draft`（你的草稿，审批应用 draft）/ `comments`（带行号的批注）。**提案只管正文文本，不改任何状态** | 用户原话：“agent 的提案像 git 的提交…完成的是文本的更改，而不是状态的改变” |
| D10d | **概念状态闸门**：`active` 必须有 ≥1 依据，且**只能由人在概念页手动转**；`provisional → active` **不进提案**。反过来，**提案创建的概念只能是 `provisional`**（今天 `apply_create_concept_proposal` 直接写 `active`，`store.rs:4441-4444`，这是要改的行为，归 T6） | `ConceptStatus` 三值已存在（`domain/lib.rs:23-27`），但默认路径直给 `Active`（`store.rs:215-222`） |
| D10e | `provisional` 概念**可以被看见、被引用**（带「暂定·缺依据」标记），但不参与前置遍历、不能有 `accepted` 关系、不能进学习计划的必需项（与 §2.6 同构） | 用户选 (A)：隐藏会让“只想搞懂一个概念”的第一步走不通 |
| D18 | **概念的依据用直接表** `concept_evidence(concept_id, block_id, created_at)`，与 `candidate_evidence` / `knowledge_relation_evidence` 同构。代价：晋升时需复制一次 `candidate_evidence` → `concept_evidence`（一次性，归 T6） | 手动补依据的路径不经过候选；间接推导会把“这个概念凭什么”变成跳表推导，且中间夹着一个可被删的候选 |
| D19 | **依据在正文里就是引用**：正文只写 `[1]`、`[2]`，渲染层变成 chip（与 Agent 回复的引用一致，`app/mod.rs:385`）；`page → [block_id]` 的映射存 SQLite。**代价（必须写进规格，T6 复审）**：Markdown 变得**不自包含**——页面 md 单拷走只剩 `[1]`。另：脚注语法 `[^1]` 在本项目渲染器下不可用（gpui-kit 0.9.1 无 footnote） | 用户：“依据在 wiki 页面的样子就是引用那样”；渲染器事实 |

## 4. 计划步骤

1. `docs/product/capabilities-spec.md`：尺度 × 三问（三句措辞见 D4）；材料格写全
   **D12b 那张表的 7 行**（四格：原件保留 / 解析产出 / 定位方式 / 阅读路径）；
   材料节的「解析器选择」小节点名收口点（D11c）：今天 `MaterialService` 以具体类型
   `PdfParser` 持有（`material/lib.rs:518`、`:525`）且 `supports` 零调用，所以第二个实现
   上线前必须先把选择收敛到 `Box<dyn DocumentParser>` + `supports(mime)` 一处；
   横切不变量一节（审批闸门、`NULL ≠ 0`、只有 `accepted` 关系进图谱、依据规则
   D10/D10b、本地优先、三层权威 + 逃生口）
2. `docs/capabilities.md`：状态词图例（D2 的二维表）+ 「表格式契约」一节（列名 `工程条目 | 状态 | 偏移 |
   证据 | 亲手验证`，并写明测试按**列名**读，不按列序）+ 按尺度分组的对账表
3. `GLOSSARY.md` 7 词条：提案 / 候选知识 / 知识关系 / 待确认关系 / **依据** / **材料** / **待你拍板**
4. `docs/adr/0001-progress-truth-lives-in-the-repo.md`
5. `docs/wayfinder/{map.md, tickets/T1..T7.md}`（依赖图见 §3.4）
6. `AGENTS.md` 三处：§2.2 三层权威（含 D14c 的"目标不变量"措辞、D15 逃生口）；
   同步表第 1 行目标 → `docs/capabilities.md`；「✅ 的门槛」→ 只用 D2 的五个字面值（D3b）
7. `apps/desktop/tests/capabilities_evidence.rs`（契约见 §3.5）
8. 每步一个 commit

## 5. 涉及文件 / crate / 数据

- 新增文档：`docs/product/capabilities-spec.md`、`docs/capabilities.md`、`GLOSSARY.md`、
  `docs/adr/0001-*.md`、`docs/wayfinder/*`、`docs/decisions/*`（判决结论）
- 修改：`AGENTS.md`（三处）、`docs/prd-v1-alignment.md`（§六 顶部横幅，**不改条目**）、
  `docs/refactor-plan.md`（§13 顶部横幅）
- 新增代码：`apps/desktop/tests/capabilities_evidence.rs`（只读文件系统，不碰 DB）。
  放这里的理由：不新增 crate（根 `tests/` 属 legacy `ueberneon` 包）、且
  `cargo test -p ueberneon-desktop` 本来就在提交前检查清单里会被跑到
- **无 migration、无 schema 变更、不新增依赖**

## 6. 风险 / 回滚

| 风险 | 应对 |
|---|---|
| `capabilities.md` 一开始半空，被误读成"新权威说系统就这些" | 表头写明「本表只记录被亲手验证过的能力；空白 ≠ 不存在」，并在 D1 的横幅同款说明 |
| 证据测试误报，被 `#[ignore]` | 最近候选 + 只扫 `capabilities.md` + 四种形态严格限定 |
| 文档量太大，退化成"又一份没人读的 PRD" | 规格每节 ≤ 40 行；判决 ticket 只引用不改写 |
| 与 `prd-v1-alignment` 重复叙述 | §六 只加横幅不复制条目；D1 的 commit 一次性把 AGENTS.md 指向新表 |
| 7 个 worktree 各自冷编译（主 `target` 已 12G） | 明确申报：每次 worktree 首次 `cargo test` 会有一次冷编译成本；T1–T4 可并行但不必同时开 |

回滚：全部为文档 + 一个独立测试文件，`git revert` 单次即可；无数据迁移，无运行时影响。

## 7. 验证命令

```bash
cargo check -p ueberneon-desktop
cargo test  -p ueberneon-desktop --test capabilities_evidence   # 必须输出 N passed，N = 校验行数
cargo test  -p ueberneon-desktop
```

反向验证：把 `capabilities.md` 里某个符号名改错 → `capabilities_evidence` 必须红 → 改回 → 绿。
**不接受按函数名 `cargo test capabilities_evidence` 的写法**（实测会 `running 0 tests` 并退出 0）。

## 8. 已拍板的决策点（2026-11-13 用户确认）

1. **生成概念必须要有依据**（D10 改写，「个人理解」不得出现在知识侧；见 D10c 的推论待确认）
2. **首批覆盖范围 = T1–T3 取证中被亲手验证过的行**（写死，不追求一次覆盖 §六 那 109 条）
3. **判决结论落 `docs/decisions/`**（不进 `capabilities.md` 附录，也不改写 `refactor-plan.md`）

### 已确认

D10c 的推论：概念必须有依据 ⇒ “一个概念”这条路径的真实形态是**按需取材料**（联网搜索 + 网页快照）。
规格里「概念」尺度的 `Knowledge 侧` 写成“概念 + 至少一份依据（可即时抓取）”，
不再有“允许无依据的正式概念”。（用户 2026-11-13 原话：“给概念加状态，正式的概念必须有依据”）

## 9. 实现中的偏差（写回计划，供复审）

| # | 偏差 | 原因 |
|---|---|---|
| E1 | **`偏移` 列的语义扩了一点**：`不存在` 的行可以用它写「缺口说明」，因此 §3.5 B 组从「⇔」改成「可用/半通 必空；可用(偏移)/偏移 必非空；不存在 可空」 | 测试第一次运行就抓到：9 行 `不存在` 的缺口说明没处可放，只能塞进 `偏移`。契约缺一条规则，不是表写错 |
| E2 | **GLOSSARY 首批发 8 条**（计划写 7）：加了 `概念` | 「概念有状态、正式概念必须有依据」是这次最核心的语义，不收进 glossary 就无处定义 |
| E3 | **`capabilities.md` 首批 27 行，但不是计划里说的「被亲手验证过的行」** | 本次会话用户没有亲手验证任何能力，若严格按计划首批会是空表。改为「取证过程中拿得到证据的行」，状态上限 `半通`；`可用` 要等用户点过才填 |
| E4 | 计划说「四态」，实现与文档统一为 **5 个字面值** | 评审第四轮指出两套数量并存；`可用(偏移)` 是复合写法，必须算一个字面值才能被机器断言 |

偏差 E1/E3 需要复审确认；E2/E4 是措辞收敛，不改变设计。

### E1 的连带反转（必须记）

第一轮评审曾要求「`不存在` ⇒ `偏移` 必空」；E1 把这条**反转**了：`不存在` 的行现在允许
用 `偏移` 写缺口说明。理由是 9 行 `不存在`（占全表三分之一）的「差在哪」没有第二处可放，
而 `偏移` 的语义本来就是「与规格的差」——缺失是最大的差。

反转后 `docs/capabilities.md` 的相容规则改成三段式（三种状态各组，无例外），
tiebreak 明确不适用于 `不存在`。若将来出现第六个状态字面值，必须重新审这条。
