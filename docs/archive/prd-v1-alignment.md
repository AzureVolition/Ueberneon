# PRD V1.0 对照表（Uberneon 实现现状）

对照对象：`产品与技术总体设计文档 V1.0`（2026-11-10）
生成日期：本文档
结论标注：✅ 已实现 · 🟡 部分实现 · ⬜ 未实现 · ⚠️ 与文档冲突（需决策）

> 产品名保持 **UeberNeon**（文档 UI 草图里写的 "Personal Knowledge OS" 是定位描述，不作为应用名）。

---

## 一、总体结论

| 维度 | 状态 |
|---|---|
| 架构方向（四空间 / 双 Wiki / 提案制 / 本地优先） | ✅ 已按文档落地 |
| 数据模型 | 🟡 主干表齐全，字段有缺口（见 §3） |
| Phase 1 工程基础 | ✅ |
| Phase 2 Knowledge Wiki | ✅ 别名 + 概念状态已补（0002）；概念搜索有意用 `LIKE`，不接 FTS5（`AGENTS.md` §2.9） |
| Phase 3 Material Storage | ✅ PDF 导入 + 渲染 + 逐页文本 + 章节树 + FTS5 + 命中行高亮 |
| Phase 4 Progressive Ingestion | ✅ Level 1 全书扫描 + Level 2 按章深化 + **Level 3 深度整理** |
| Phase 5 Agent Workspace | ✅ **对话 + 上下文组装 + 页码引用 + 跨页选区 + 多栏重排 + 公式识别**；无工具调用（多步 ReAct） |
| Phase 6 Proposal System | ✅ 提案生成/应用/拒绝/冲突检测 + 逐行 diff + 撤销 + 提案中心页（`app/pages/proposals.rs`） |
| Phase 7 Learner Wiki | ✅ 五项能力自评 + 证据录入 + 仪表盘 + 复习字段 |
| Phase 8 高级能力 | ⬜ |

代码量：新代码约 26k 行（`crates/*` + `apps/desktop`）/ 236 个测试
（storage 66 · agent 81 · desktop 33 · knowledge 12 · material 10 · ocr 12 · providers 9 · verify 13）；
遗留 `src/` 52.9k 行未改动。

---

## 二、阶段顺序：以文档为准，修正我的早期计划

文档的「第一版闭环」（§18）是：

```
导入材料 → 保留页面视觉 + 搜索 → Agent 读选中内容 → Agent 解释并引用页码
→ 提取候选知识 → 用户整理成正式 Wiki → 保存知识与来源
```

**这条链路里没有 Learner Wiki。** 我早期的计划把 Learner 排在 Phase 2，与文档冲突。

**决定：采纳文档顺序。** Phase 7（Learner）后移，下一步做 Phase 3 收尾 → Phase 4 → Phase 5。

---

## 三、Schema 差异清单

### 3.1 concepts —— 缺 2 个字段

| 文档字段 | 现状 |
|---|---|
| `id, title, description, domain` | ✅ |
| `aliases: string[]` | ⬜ 缺 |
| `status: provisional \| active \| deprecated` | ⬜ 缺（文档里用于区分候选晋升前的临时概念） |

### 3.2 wiki_pages —— 枚举值不匹配

| 文档 | 现状 |
|---|---|
| `pageType: concept / theorem / definition / method / note / overview` | 🟡 自由文本，默认 `'knowledge'` |
| `status: draft / published / archived` | 🟡 默认 `'active'`，无 `draft/published` |
| `markdownPath` | ✅（列名 `path`） |

需要一次迁移把既有 `'knowledge'` 映射成 `'concept'`，`'active'` 映射成 `'published'`。

### 3.3 knowledge_relations —— 缺 2 个字段 + 2 种类型

| 文档 | 现状 |
|---|---|
| 7 种类型：`prerequisite_of / derived_from / related_to / part_of / supported_by / contradicts / applied_in` | 🟡 5 种，缺 `supported_by`、`applied_in` |
| `confidence` | ✅ |
| `evidenceIds: string[]` | ⬜ 缺 —— **这条重要**：文档要求「重要关系必须保留证据，不能只存 Agent 的推断」 |
| `status: proposed / accepted / rejected` | ⬜ 缺 |

> ⚠️ 设计冲突待决策：文档允许关系以 `proposed` 状态存在，而我们已经用 `candidate_relations` 表达「未确认的关系」。两者职责重叠。
> **已实施（迁移 0002）：**
- `knowledge_relations.status`：`proposed / accepted / rejected`，默认 `accepted`
- `knowledge_relation_evidence(relation_id, block_id)`：关系指向原文块
- **前置知识遍历只走 `accepted`**，否则 Agent 的猜测会悄悄改写用户的学习路径

`candidate_relations` 保留，负责「候选↔候选」这一层，两者职责不重叠。

### 3.4 learner_states / learning_evidence

| 文档 | 现状 |
|---|---|
| `learner_states.lastReviewedAt` / `nextReviewAt` | ⬜ 缺（复习功能是 Phase 7/8） |
| `abilities` 五维 | ✅ 独立表 `learner_abilities`（比文档的固定列更好扩展） |
| `learning_evidence.evidenceType`（7 种：reading/explanation/exercise/derivation/application/transfer/self_assessment） | 🟡 5 种：exercise/explanation/derivation/conversation/user_confirmation |
| `ability`、`score`、`confidence` | ⬜ 缺 |
| `sourceMaterialId` / `sourceBlockId` | 🟡 只有一个泛化 `source_id` |

证据是 Learner Wiki 的立身之本，这些字段建议在 Phase 7 前补齐。

### 3.5 表名对照

| 文档 | 现状 | 说明 |
|---|---|---|
| `concept_page_links` | `page_concepts` | 同一实体，命名不同 |
| `proposals` / `proposal_changes` / `change_history` | `change_proposals` / `proposal_operations` / `audit_logs` | 同一职责，命名不同 |
| `knowledge_sources` | ⬜ | 缺（来源的独立实体） |
| `review_records`、`learning_sessions` | 🟡 | `learning_sessions` 已在 0007；`review_records` 仍缺（复习已有 `learner_states.next_review_at`） |
| `agent_sessions`、`agent_messages` | ✅ | 0004 |

**新增列**：`change_proposals.previous_body`（0010）—— 撤销要恢复的「应用前正文」。

保留现有命名，不重命名（迁移成本高、收益低）；在文档里注明对应关系即可。

---

## 四、功能差异

### Phase 3 Material Storage

| 文档要求 | 现状 |
|---|---|
| PDF 导入 / 原件保存 / SHA-256 去重 | ✅ |
| MaterialVersion / ProcessingRun 分离 | ✅ |
| PDF 页面渲染 | ✅（PDFium → PNG → GPUI） |
| 文本抽取 | ✅ 逐页 |
| Document / Section / **Block** | 🟡 有 Block（逐页），**`document_sections` 从未写入** —— 没有目录/章节树 |
| 页码定位 | ✅（`{"type":"pdf","page":N}`，1-based） |
| **FTS5 索引** | ✅ `document_blocks_fts`（trigram，触发器同步） |
| 搜索结果跳转原始页码 | ✅ 命中项带页码 + 章节，点击跳页 |
| Document / Section 章节树 | ✅ PDF 书签 → `document_sections`，块归属到章节 |

### Phase 4 Progressive Ingestion

Level 1 全未做：目录识别、章节识别、关键词、摘要、概念候选提取。
`knowledge_candidates` / `candidate_evidence` / `analysis_jobs` 三张表建好但**零写入**。

### Phase 5–6 Agent / Proposal

完全没有：Model Provider、Prompt、Context Builder、Agent Tools 的实际接线、Proposal UI 与应用。
`crates/agent` 目前只有：`AgentTools` 只读封装、`ProposalService` trait、`CurationPolicy`（含测试）。

### 十一、UI

| 文档页面 | 现状 |
|---|---|
| Dashboard | ⬜ |
| Knowledge Explorer（列表 + 图谱） | 🟡 只有列表 |
| Learner Dashboard | ⬜ |
| Material Library | ✅（左栏下半） |
| Reading Workspace（PDF + Agent 双栏） | 🟡 只有 PDF，无 Agent |
| Agent Workspace | ⬜ |
| Proposal Center | ⬜ |

当前是**单工作台三栏**，不是文档的 7 个页面。建议保持三栏为主，把其余页面做成切换视图（不新开窗口）。

---

## 五、4 个冲突的决策结果（已拍板）

### 5.1 SQLx vs rusqlite —— **维持 rusqlite** ✅

**决定（用户，2026-11-10）：维持 rusqlite。** 文档 §11.1 / §12.7 的 SQLx 需要改写。

文档 §11.1、§12.7 写 **SQLx**；实现用 **rusqlite**。

理由（已写入 AGENTS.md）：本地 SQLite 是亚毫秒级，服务层同步；`rusqlite` 依赖轻、SQL 直白、migration 完全自控。SQLx 的收益主要在编译期 SQL 校验与异步，而我们的存储层是同步的。

**建议维持 rusqlite**，并把文档改成 rusqlite。若你坚持 SQLx，现在改成本最低（Store 只有 1.2k 行），但要重做 migration 与异步边界。

### 5.2 FTS5 时机 —— **按数据量分治** ✅ 已实施

文档 Phase 3 就要 FTS5；我目前用 `LIKE`。

理由：中文两字查询在 FTS5 `trigram` 下失效，`unicode61` 分词差。

**已实施（迁移 0003）**：

| 数据 | 检索方式 | 理由 |
|---|---|---|
| 概念（几百~几千条） | `LIKE` | 中文两字查询在 trigram 下失效；此量级全表扫描 < 1ms |
| 材料正文（十万级） | FTS5 `trigram` + BM25 + snippet | 需要相关度排序与高亮 |
| 1~2 字查询 | 回落 `LIKE` | trigram 要求 ≥3 字符，否则必然 0 条 |

实测（SQLite 3.51，22 万行中文）：`LIKE` 43ms vs FTS5 16ms（2.7×，非数量级倍）；trigram 索引使 11MB 文本膨胀到 109MB。所以只在正文这一层付这个代价。

### 5.3 关系状态 —— **和文档一致：加在 knowledge_relations** ✅

**决定（用户）：按文档做，`knowledge_relations` 增加 `status` 与证据关联。**

见 §3.3：`knowledge_relations.status` **还是** `candidate_relations`？两者不要都做。

### 5.4 概念别名与状态 —— **已补上** ✅

**决定（用户）：补上。已实施（迁移 0002）。**

文档有 `aliases` 与 `status`，目前都没有。别名对「同一概念的多种叫法」（线性变换 / 线性映射 / linear transformation）很关键，建议 Phase 4 前补上，否则 Agent 匹配候选时会产生大量重复概念。

---

## 六、下一步任务清单（按文档顺序）

> **历史，仅供追溯，状态不再更新。** 进度权威是 `docs/capabilities.md`：
> 本节的 ✅/🟡 用的是已作废的词表，且对照对象是仓库外的一份设计文档。
> 新增或修改能力时不要改这里。

### 7-A Learner Wiki 交互 ✅ 已完成

| 能力 | 实现 |
|---|---|
| 仪表盘 | 已评估 / 未评估 / 有薄弱项 / 超过 30 天未复习（回答 PRD §14 四问） |
| 五项能力 | recognize / explain / derive / apply / transfer，0/25/50/75/100% 预设 + 「未评估」 |
| 证据录入 | 9 种证据类型（阅读…迁移），带权重记为 confidence |
| 证据历史 | 按时间倒序，含类型、内容、时间 |
| 复习 | `last_reviewed_at` / `next_review_at`，「标记已复习」 |
| 数据模型 | `learning_evidence` 补 ability/score/confidence/material/block 定位 |

**核心区分（有测试）**：未评估 ≠ 薄弱。`weakest_ability` 只统计**有分数且 < 0.5** 的维度；
`clear_ability` 删除记录而不是置 0。

**未做**：自动复习调度（间隔重复算法）、Agent 评估提案、能力趋势图。

### 2-A Wiki 正文渲染（阅读 / 编辑双模式）✅ 已完成

| 项 | 证据 |
|---|---|
| `PageMode { Read, Edit }`，默认阅读 | `apps/desktop/src/app.rs` `page_mode` / `set_page_mode` / `page_mode_button` |
| 渲染器 | `page_body_view` 里的 `TextView::markdown`（gpui-component） |
| frontmatter 不进正文 | `renderable_body`（`split_frontmatter`） |
| 预览跟随编辑器 | `page_source` 读 `editor` 而非磁盘 |
| 测试 | `read_and_edit_views_both_paint`（真画一帧）、`rendered_page_never_contains_its_frontmatter`、`page_opens_in_read_mode_and_previews_unsaved_edits` |

| 公式渲染 | `ueberneon-math`：MathJax 长驻 sidecar（`crates/math`，`scripts/setup-math.sh` 装运行时）→ SVG → `ImageFormat::Svg` 图片；失败保留 LaTeX 原文并在顶部标注原因 |

**未做**：行内公式的基线对齐（由 TextView 的图片布局决定）、阅读模式的目录/锚点。

### 3-A 收尾 Material（Phase 3 补完）— 已完成，除「页面上高亮命中」

| 项 | 状态 | 证据 |
|---|---|---|
| PDFium 书签 → `document_sections` 章节树 | ✅ | `crates/material/src/lib.rs` `PdfParser::parse`（`doc.bookmarks()` → `RawSection`）；`Store::insert_sections` / `assign_blocks_to_sections`；测试 `outline_becomes_a_section_tree_and_blocks_are_assigned`、`pdf_outline_produces_nested_sections` |
| `document_blocks_fts`（trigram）+ 短查询回退 `LIKE` | ✅ | `migrations/0003_sections_and_fts.sql`；`Store::search_blocks_fts` / `search_blocks_like`（`>3` 字符走 FTS，否则 `LIKE`）；UI 状态栏显示本次命中的是「倒排索引」还是「子串匹配」；测试 `long_query_uses_ranked_full_text_search`、`short_cjk_query_falls_back_to_substring_search` |
| 搜索面板 → 点击跳页 | ✅ | `WorkspaceView::run_material_search` / `jump_to_hit`（经 `open_evidence`，会切换材料，不跨书错页）；测试 `jumping_to_a_hit_switches_to_the_materials_book`、`material_search_only_returns_hits_from_the_open_material` |
| 命中文字在页面上高亮 | ✅ | 导入时把每页的行几何（`LineBox`: rect + 行文本）写进 `SourceLocator::Pdf.lines`；跳转时 `ueberneon_material::matching_lines` 找出命中行，`page_element` 按 `page.scale` 画行带（在选区之下）；测试 `import_keeps_line_geometry_for_search_highlighting`、`a_search_hit_highlights_the_lines_it_came_from` |

**原始计划的一条被推翻**：「用标题启发式生成章节」没有做，也不打算做 ——
没有书签的 PDF 就拿不到章节树，而不是从字号/加粗去猜（猜错的章节会污染
Level 2 的深化作用域）。见 `crates/material/src/lib.rs` 中该处的注释。

### 4-A Progressive Ingestion Level 1 ✅ 已完成

- `analysis_jobs`：`scan_book` 任务，进度 0→1，结束状态 completed/partial/failed
- 扫描拆三层：`build_scan_request` / `parse_extracted` / `apply_extracted`，
  后两者纯逻辑，16 个测试覆盖（含代码围栏、裸数组、字符串里的花括号、低置信度）
- 候选必须带页码证据，否则丢弃：无证据的候选是不可验证的模型意见
- 重扫按 (material_id, title) 去重；**用户已接受/拒绝的候选不被重置**
- 别名匹配：候选名命中已有概念的别名 → `matched`，不产生重复概念
- UI：候选页签 + 置信度/来源页/章节 + 「沉淀到 Wiki」/「拒绝」
- 沉淀：候选 → 概念 + 页面 + 来源页码，唯一路径且由用户点击触发

### 4-B Level 2 按章深化 ✅ 已完成

| 能力 | 实现 |
|---|---|
| 作用域 | 单个 `document_sections` 章节（按章取块，长章按段落切分） |
| 抽取 | 概念 + **命题/定理**（显式 `type` 字段） |
| 概念关系 | `candidate_relations`（source/target 必须是本次抽到的概念，否则丢弃） |
| 前置知识 | 提交为 **`proposed`** `knowledge_relations`；Wiki 缺概念则计入跳过 |
| 上下文 | 把现有 Wiki 概念名与已抽候选名一起喂给模型，减少重复概念 |
| 幂等 | 重复深化不重复建关系；候选按 (material,title) upsert |
| 触发 | 候选页签的章节芯片，用户点击 |

**关键约束**：proposed 关系不进入前置链遍历，测试 `prerequisites_become_proposed_relations_only` 固定了「提出 → 用户接受 → 才可遍历」这条路径。

### 4-D Level 3 深度整理 ✅ 已完成

针对**单个概念**，不针对章节：

| 能力 | 实现 |
|---|---|
| 跨材料依据 | `gather_evidence` 扫所有材料的命中（含别名），按 (材料, 页) 去重 |
| 严谨推导 | 每步带 `rule`（用了哪条定义/定理）；无 rule 的「显然」不被鼓励 |
| 证明状态 | `derivations.verification_status` 独立列，写入一律 `unverified` |
| 常见误区 | 单独章节 |
| 跨材料分歧 | `conflicts` 章节，明确指出分歧点 |
| 待确认 | `open_questions`，模型不确定的地方必须落在这里而不是编 |
| 产出 | **change_proposal**（body + derivations + evidence + base_version） |
| 应用 | 版本冲突检测 + 审计日志 |

**关键诚实性设计**：页面正文自带一行 `> ⚠️ 以上推导由 Agent 生成，尚未验证` —— 只读页面的人不会误以为那是已证明的结论。`parse_deepening` 会丢弃没有 steps 或没有 conclusion 的「推导」。

### 4-E 推导验证（SymPy sidecar）✅ 已完成

Level 3 的每一步可附 `check`（等值 / 恒零 / 解代入），生成提案前跑一遍符号验证。

| 项 | 实现 |
|---|---|
| 形态 | 长驻 `python3` 子进程，行分隔 JSON；不每次 shell out（省 1~2s/次） |
| 进程管理 | 握手探活、10s 超时、失败自动重启一次、退出即 kill |
| 状态 | `verified_algebraic` / `partially_verified` / `rejected` / `unverified` |
| 降级 | 未装 sympy → `NoopVerifier`，系统照常工作 |
| 注入防护 | 收窄 global_dict、禁 `__builtins__`、拒 `__` 与属性访问 |

**实测踩出的 4 个坑**（都已修 + 有测试）：

| 坑 | 现象 | 修法 |
|---|---|---|
| `lambda` 是 Python 关键字 | `A - λ*I` → `invalid syntax` | λ → `lam` 映射 |
| 隐式乘法 | `lam` 被拆成 `l*a*m` | 关掉 implicit multiplication |
| `I`/`E` 绑成常量 | 单位矩阵被当成虚数单位 | 从命名空间移除 |
| `sqrt(x²)=abs(x)` 只在实数域成立 | 误判 rejected | 失败后带 `real=True` 重试 |

**能验**：标量代数等价、恒为零、解代入、小网格反例搜索。
**不能验**：矩阵/算子（`det`/`ker`/`rank`）、推理规则、缺假设的等式 —— 遇到会给明确错误而不是假装通过。

**未做**：Lean（形式化证明）、逐行 diff、撤销。

### 4-C 关系审核面板 ✅ 已完成

第四个页签「关系审核 (N)」：

| 能力 | 实现 |
|---|---|
| 待审核列表 | `list_proposed_relations`，按置信度倒序，含概念标题 |
| 语义展示 | 「A → 需要先学 → B」+ 人话解释（不同关系类型不同箭头/说明） |
| 证据 | `(material_id, page)` 芯片，**点击跳转到原文页** |
| 裁决 | 接受 → 进入前置链；拒绝 → 保留行、状态 `rejected`、不进图谱 |
| 幂等 | 重复裁决报错，不静默改状态 |
| 刷新 | 启动时计数；Level 2 结束后自动刷新 |

不变量（有测试）：`direct_prerequisites` 在**接受之前看不到**这条边。

### 5-A Agent Workspace 最小版 ✅ 已完成

| 能力 | 实现 |
|---|---|
| Model Provider | 复用遗留 `src/llm`（provider/streaming/retry）；配置见下方「5-D 应用内模型配置」 |
| Context Builder | 当前页/选区 → Wiki 概念正文 → 材料检索 → 学习者档案，带预算 |
| 引用 | prompt 要求 `[n]`；解析后**重新编号**，UI `[1]` = 第一个 chip |
| 跳转 | 材料引用跳页、Wiki 引用跳概念 |
| 对话记录 | `agent_sessions`（按材料唯一）/ `agent_messages` + `citations_json` |
| 诚实性 | 无来源时 prompt 明确写「没有检索到相关来源」；自身知识须标注「补充知识」 |

### 5-D 模型配置（Provider / Model / 任务路由）🟡 代码与测试就绪，UI 手动验证待跑

| 项 | 状态 | 证据 |
|---|---|---|
| provider / model / 任务路由三层 | ✅ | `apps/desktop/src/app/model.rs::{Provider,Model,TaskRoute,ModelSettings}`；`tasks_resolve_independently` |
| 两档任务（Fast=对话 / Advanced=后台抽取）接进动作点 | ✅ | `level_for(LlmAction)`：`ask`→Fast，`scan`/`deepen`/`plan`/`deep_curate`→Advanced；`level_for_action_maps_each_workflow` |
| 翻译是独立一档任务 | ✅ | `TaskLevel::Translate`；`translation_is_its_own_task`、`legacy_translation_fields_migrate_to_the_translate_task` |
| 旧配置自动迁移（v1 扁平、v2 providers+routes） | ✅ | `migrate_v1` / `migrate_v2`；`v1_migrates_to_provider_model_and_both_tasks`、`v2_migrates_routes_to_models_and_tasks` |
| 形状判别顺序（先认 models/tasks） | ✅ | `read_settings`；`saved_v3_file_is_not_read_as_v2` |
| 保存校验 / 级联删除 / 只配一档的提醒 | ✅ | `validate`、`Draft::{remove_provider,remove_model}`、`saved_notice`；`validate_rejects_empty_providers_and_unrouted_tasks`、`deleting_a_provider_cascades_models_and_task_refs` |
| 0 token 测试连接 | ✅ | `verify` → 先 `GET /models`，仅 404/405/501 退化到 1 token；`verify_step_falls_back_only_for_404_405_501` |
| 从服务拉模型列表（可手填） | ✅ | `model::list_models` → `llm::list_models`；`cap_models_keeps_fifty_and_reports_the_rest` |
| 阅读器选区翻译（用任务路由的翻译模型） | ✅ | `WorkspaceView::translate_selection`；`translation_without_a_translation_model_reports_it` |
| 设置页三页签 + 覆盖层编辑 + 改动即保存 | ✅ | `pages/settings.rs::{providers_tab,models_tab,routing_tab,editor_overlay,select_overlay}`、`WorkspaceView::persist`；`changes_are_persisted_immediately`、`cancelling_an_editor_does_not_touch_another_provider`、`provider_editor_round_trips` |
| key 不上屏、不进 SQLite、0600 | ✅ | 手写 `Debug` 打码（`LlmConfig` / `Provider`）；`saving_draft_writes_v3_and_stays_0600`、`debug_redacts_the_key` |
| 真实连通性（401 / 超时 / 拉列表 / 两档分开） | 🟡 | 只能手动验证：`docs/changes/2026-11-12-llm-routing.md` §10 的 M1–M6，**尚未跑** |

**未做**：embedding / reranking 的消费者（标签可标，但没有检索/重排会用到）、
按问题复杂度在 Fast/Advanced 之间自动分流、provider 级自定义模型列表端点、
Keychain 存 key、文件监听与跨窗口广播。
page-OCR 的模型目录入口仍是**另一笔债**（见 UI-5-A 的未做项），与本条无关。

### 5-B PDF 跨页选区 ✅ 已完成

| 能力 | 实现 |
|---|---|
| 自绘选区 | 字形包围盒命中测试（不依赖 WebView/DOM 的 selection） |
| **跨页选择** | 选区是 `(page, char)` 坐标对，按阅读顺序归一化；上页底部拖到下页顶部得到一段连续文字 |
| 页窗口 | 一次加载当前页 ±1（共三页），不做全书预渲染 |
| 词吸附 | 拖拽按空白边界吸附，避免切半词 |
| 绘制 | 按行合并矩形，每行一条色带 |
| 交接 | 「让 Agent 解释」把选中文字作为 `Focus.selection` 带入对话 |

### 5-C 多栏 / 复制 / 公式识别 ✅ 已完成

| 能力 | 实现 |
|---|---|
| 多栏版面 | 字形投影找竖直空白带 → 按 (栏, 行, x) 重排字形；命中、高亮、文本重建全部随之正确 |
| 剪贴板复制 | 选区栏「复制」 |
| 公式识别 | 选区裁剪 → UniMERNet(ONNX) → LaTeX；`crates/ocr` 从 legacy 抽出 |
| LaTeX 清理 | 去掉 `\mathrm{}` 噪声与尾部标点（实测输出需要） |

**实测（本机 M 系列，PP-FormulaNet_plus-S / UniMERNet）**

| 样本 | 输出 | 可用性 |
|---|---|---|
| `Av = λv` | `A v=\lambda v` | ✅ 正确 |
| `det(A − λI) = 0` | `\operatorname*{ d e t}(\mathbf{ A}-\lambda{\mathbf{ I}})=00` | 🟡 多一个 0 |
| `e^{iπ} + 1 = 0` | `\mathbf{ e}^{\wedge}\{\mathrm{ i u}\{03\mathrm{ C}0\}\}` | ❌ 上标/π 失败 |
| 整页散文 | 大段垃圾 | ❌ 只能喂公式裁剪区 |

耗时 226–350 ms/次。**结论**：线性公式可用，含上下标/分数/多行结构不可靠；
每次只喂一个公式（多公式同一行会互串）。

**未做**：Agent 工具调用（多步 ReAct）、流式输出展示。

### 6-A Proposal 最小版 — ✅

| 项 | 状态 | 证据 |
|---|---|---|
| `promote_candidate` 提案：候选 → 概念 + 页面 + 关系 | ✅ | `KnowledgeService::promote_candidate`；`Store::apply_create_concept_proposal` |
| 接受/拒绝/应用 + 审计 | ✅ | `apply_proposal` / `reject_proposal`（`UPDATE ... WHERE status='pending'` 内含占用条件）+ `audit_logs` |
| 冲突检测 | ✅ | `change_proposals.base_version` 比对，不一致标 `conflict` |
| 逐行 diff 展示 | ✅ | `ueberneon_knowledge::diff`（LCS + `collapsed`）；提案中心详情区显示 +/− 与上下文 |
| 撤销 | ✅ | `migrations/0010_proposal_undo.sql`（`previous_body`）+ `Store::undo_proposal`；只允许 `applied`，页面改动过则拒绝 |

**撤销的边界**：恢复旧正文写成一个**新版本**，不改写历史；已应用提案在提案中心可撤销，
导航徽标只数待审。测试：`undo_restores_the_previous_body_as_a_new_version`、
`undo_refuses_when_the_page_changed_after_applying`、`undo_refuses_a_pending_proposal`、
`proposals_show_a_diff_and_can_be_undone`。

### UI-1-A 应用外壳（Phase 1）✅ 已完成

| 项 | 状态 | 证据 |
|---|---|---|
| 设计令牌（浅/深色） | ✅ | `apps/desktop/src/app/theme.rs`：`color_theme`、`DesignTokens` |
| 三栏布局 + 可拖拽 / 折叠 | ✅ | `app/shell/mod.rs`：`render_shell` |
| 顶栏 + 全局搜索入口 | ✅ | `app/shell/app_bar.rs` |
| 主导航（知识与学习者同级） | ✅ | `app/shell/navigation.rs` |
| 工作区标签（可开关，概览常驻） | ✅ | `app/shell/tabs.rs`、`go_to` / `close_tab` |
| Agent 面板（上下文 + 四页签） | ✅ | `app/shell/agent_panel.rs` |
| 概览 / 设置 | ✅ | `app/pages/overview.rs`、`app/pages/settings.rs` |
| 知识 / 材料页面组合 | ✅ | `app/pages/knowledge.rs`、`app/pages/materials.rs` |
| 布局持久化 | ✅ | `app/prefs.rs`；`ui_prefs_survive_a_new_window` |
| 后台失败态 | ✅ | `JobFailure` / `record_failure`；`failures_are_recorded_newest_first_and_clearable` |
| 测试 | ✅ | `shell_navigation_tabs_and_layout_toggles` 等；bin 测试 41 个全过 |

| 命令面板 | ✅ | `app/shell/command_palette.rs`；`cmd_k_opens_and_closes_the_command_palette` |
| 栏宽持久化 | ✅ | `ResizableState` + `ui.json`；`panel_widths_follow_visible_columns` |

| 文档级标签 + 拖拽重排 | ✅ | `shell/mod.rs`：`open_concept` / `activate_tab` / `move_tab`；`document_tabs_keep_their_own_draft` |
| 标签持久化 | ✅ | `prefs::TabPref`；`ui_prefs_survive_a_new_window` |

**未做**：跨类型全局搜索、命令面板的上下键/Esc、标签拖出成新窗口。
详见 `docs/refactor-plan.md` §17.4。

### UI-2-A 知识与学习者详情（Phase 2）✅ 已完成

| 项 | 状态 | 证据 |
|---|---|---|
| 学习者独立概念列表 | ✅ | `app/pages/learner.rs` |
| 学习详情回链知识概念 | ✅ | `learner-open-knowledge` 按钮 |
| 五项能力独立显示 | ✅ | `learner_view`；`NULL` → 「未评估」 |
| 证据历史 | ✅ | `learner_view` 证据区块 |
| 衍生概念（反向前置） | ✅ | `Store::direct_dependents`、`KnowledgeService::get_dependents` |
| 关系来源（材料 + 页码） | ✅ | `Store::prerequisite_sources`、`KnowledgeService::prerequisite_sources` |

**未做**：概念正文结构化分节、非前置关系的来源检查器、证据回放学习会话。
详见 `docs/refactor-plan.md` §15.2。

### UI-3-A 材料与阅读器（Phase 3）✅ 已完成

| 项 | 状态 | 证据 |
|---|---|---|
| 材料库 | ✅ | `app/pages/materials.rs`、`materials_pane` |
| 导入对话框 | ✅ | `app/shell/import_dialog.rs` |
| 阅读器大纲 / 详情 / 知识上下文 | ✅ | `outline_panel`、`detail_panel`、`context_panel` |
| 页码跳转 / 缩放 / 翻页 | ✅ | 阅读工具栏、`set_reader_zoom` |
| 选区动作 | ✅ | `selection_bar`：复制、公式识别、Agent 解释、知识查找、清除 |

**未做**：拖拽导入、EPUB/Markdown 解析、标注与笔记、缩放持久化。
详见 `docs/refactor-plan.md` §16.2。

### UI-4-A 文档级标签 ✅ 已完成

| 项 | 状态 | 证据 |
|---|---|---|
| 概念 / 材料 / 计划各自成标签 | ✅ | `TabKind`、`open_concept` / `open_material` / `open_plan` |
| 每标签保留页码与子页 | ✅ | `DocTab.page_index` / `sub`；`material_tab_keeps_its_page_across_documents` |
| 每标签保留未保存草稿 | ✅ | `sync_active_tab` / `apply_tab`；`document_tabs_keep_their_own_draft` |
| 拖拽重排 | ✅ | `tabs.rs` 的 `on_drag` / `on_drop`；`tabs_can_be_reordered_without_losing_selection` |
| 标签持久化 | ✅ | `prefs::TabPref`；`ui_prefs_survive_a_new_window` |
| 脏标签拒绝关闭 | ✅ | `close_tab_at` 的状态与测试 |

**未做**：滚动位置 / 选区 / 命中列表随标签保存、概念改名刷新标签标题、
新窗口标签拖回主窗口。详见 `docs/refactor-plan.md` §17.4。

**已补**：`⋯` 菜单的「关闭其他 / 关闭全部」；拖到正文区域拆成新窗口。

### UI-5-A PDF 阅读器优化 ✅ 已完成

| 项 | 状态 | 证据 |
|---|---|---|
| 页面 PNG 磁盘缓存（源文件变化即失效） | ✅ | `reader::page_cache`；`source_change_invalidates_the_whole_cache` |
| 同一材料只打开一次 PDF | ✅ | `reader::PdfCache`；`document_is_opened_once_per_material` |
| 翻页复用已渲染相邻页 | ✅ | `load_current_page` 的 existing 复用 |
| 每材料记忆阅读页码 | ✅ | `ui.json` 的 `positions` |
| 渲染/显示比例拆分 | ✅ | `render_scale_for`；`wide_pages_are_downsampled_but_never_below_1x` |
| 文字层几何缓存 | ✅ | `page_cache::load_chars`；`chars_roundtrip` |
| PDF 书签回退目录 | ✅ | `OutlineEntry` + `doc.bookmarks()` |
| 连续滚动阅读 | ✅ | 全书占位 + 可视范围加载；`on_reader_scroll` / `load_page_range` |
| 页面尺寸缓存 | ✅ | `pages.json`；`metrics_roundtrip` |
| 缩放页内锚点 | ✅ | `pending_zoom_anchor` / `reader_offset_for`；`zoom_offset_accounts_for_gaps_and_page_fraction` |
| 目录折叠 | ✅ | `outline_rows` / `outline_collapsed` |
| 页面虚拟列表 | ✅ | `v_virtual_list` + `reader_page_slot` |
| 解码图片缓存 | ✅ | `reader::ImageCache`（16 页上限） |
| 目录折叠持久化 | ✅ | `ui.json` 的 `outline_collapsed` |
| 扫描页 OCR | ✅ | `crates/page_ocr` + `reader::ocr_page`；`scanned_page_can_be_recognized_when_a_model_is_installed` |
| OCR 字符级位置（CTC 时序） | ✅ | `ctc_decode_spans` / `DetBox::crop_span_to_page`；`char_boxes_are_ink_aware_not_an_even_split` |
| 扫描页可检索/可引用（OCR 回填页块） | ✅ | `Store::replace_block_content` / `MaterialService::fill_page_text_from_ocr`；`ocr_of_a_scanned_page_becomes_searchable_and_citable` |
| 页文本统一入口（文字层 → OCR） | ✅ | `MaterialService::page_text` + `OcrPageProvider`；`page_text_falls_back_to_ocr_and_backfills_the_block` |
| 扫描页字符盒在回填后仍可用 | ✅ | `reader::ocr_page_chars`（缓存优先，不经 `page_text`）；`cached_ocr_geometry_comes_back_without_a_model` |
| 字符框自证不合理时退回均分 | ✅ | `chars_are_plausible`；`implausible_char_boxes_are_rejected` |
| 长目录默认折叠 | ✅ | `default_collapsed`；`long_outlines_only_expand_the_current_branch_by_default` |

**未做**：OCR 文字准确率（置信度过滤/去噪）、设置页的模型选择入口、
适宽模式下的锚点、OCR 行内的词级框与竖排。文字层「有但不可用」的判定**不做**：
本机 12 本出版商 PDF 实测 `U+FFFD` 占比 0.000%（见 `refactor-plan.md` §18.3），
没有证据支撑的阈值只会变成负债。
详见 `docs/refactor-plan.md` §18.4。

### UI-6-A 学习计划工作区（Phase 4）✅ 已完成

| 项 | 状态 | 证据 |
|---|---|---|
| 学习页迁出为独立页面模块 | ✅ | `app/pages/learning.rs::render` |
| 三栏：计划列表 / 任务主线 / 上下文栏 | ✅ | `plan_pane` / `mainline` / `context_rail` |
| 「下一步」置顶（依赖已满足的任务） | ✅ | `next_up` + `Store::actionable_tasks`；`next_tasks_track_plan_progress` |
| 阶段与任务主线 | ✅ | `stage_block` / `task_row` |
| 会话绑定具体任务 | ✅ | `start_session_on`、`task_title`；`session_records_the_task_it_started_from` |
| 计划启动 / 暂停 / 继续 / 归档 / 删除 | ✅ | `status_actions`、`set_plan_status`、`confirm_plan_delete`；`plan_can_be_paused_archived_and_deleted` |
| 计划子页签 + 上下文栏状态持久化 | ✅ | `PlanSub`、`DocTab.plan_sub`、`UiPrefs.plan_context`；`plan_sub_tab_survives_a_new_window` |
| 旧 monolith 渲染删除 | ✅ | `learning_view` / `learning_list` / `learning_detail` 及四段 section 已移除 |

**未做**：依赖门禁与任务三态（`InProgress` / `Skipped`）、阶段与任务的手工增删改、
按任务汇总用时、「下一步」跨计划汇总。详见 `docs/refactor-plan.md` §19.3。

### UI-7-A 提案中心（Phase 5）✅ 已完成

| 项 | 状态 | 证据 |
|---|---|---|
| 提案页迁出为独立页面模块 | ✅ | `app/pages/proposals.rs::render` |
| 三栏：提案列表 / 改动与验证 / 依据栏 | ✅ | `list_pane` / `detail` / `evidence_rail` |
| 状态筛选（待审 · 已应用 · 已拒绝 · 冲突·回退） | ✅ | `ProposalSub`；`proposal_center_lists_every_status_with_counts` |
| 冲突提案显示原因且不可应用 | ✅ | `action_bar` + `Store::apply_proposal` 写入的 `conflict` |
| 原文依据可跳到阅读器那一页 | ✅ | `payload.evidence` → `open_evidence`；`evidence_in_a_proposal_opens_the_material_page` |
| 推导步骤级验证结论 | ✅ | `derivations` / `step_row`；`derivation_steps_expand_to_step_level_verdicts` |
| 误区 / 分歧 / 待确认问题列出条目 | ✅ | `notes_section`、`string_list` |
| 筛选与依据栏状态持久化 | ✅ | `DocTab.proposal_sub`、`TabPref.sub`、`UiPrefs.proposal_context`；`proposal_filter_survives_a_new_window` |
| 旧 monolith 渲染删除 | ✅ | `proposals_view` / `proposal_diff_view` 约 400 行已移除 |

**未做**：暂缓（Defer，需要新状态 + migration）、批量接受 / 拒绝、候选知识与关系审核合并、
提案对比 / 合并 / 评论、提案全文搜索、`Approved` 状态（没有写入方）。
详见 `docs/refactor-plan.md` §20.4。

---

## 七、本文档不覆盖的内容

- 视觉设计（配色、字体、动效）——见 `docs/personal-knowledge-os-ui-prototype.html`
- Prompt 工程细节
- 向量检索选型（Phase 8）
- 多设备同步（非目标）

---

## 八、文档核对记录（2026-11-11）

按 `AGENTS.md` §0「给 ✅ 之前先用 grep/测试证明」逐条核对，发现文档与代码的偏差分三类：

| 偏差 | 项 | 处置 |
|---|---|---|
| 文档落后于代码 | §3-A 章节树 / FTS5 / 搜索面板三条早已落地却仍列在待办 | 已改标 ✅ 并附证据（见 §3-A 表） |
| 文档超出代码 | 「点击跳页**并高亮**」只做到跳页 | 已改为 🟡，写明 `active_hit` 只高亮列表行 |
| 代码超出文档 | 跨页选区、多栏重排、公式识别（Phase 5-B/5-C）早已完成，§一 表里仍写「无真选区」 | 已改为 ✅ |

**核对中发现、但本表原先没有记录的两个缺口**：

1. **Markdown 只剩纯文本编辑**：`apps/desktop` 里 Wiki 页面就是 `Textarea`（`app.rs` `is_wiki` 分支），
   没有任何渲染路径。Phase 0 的 spike 里 `TextView` 是渲染过的，后来换编辑器时丢掉了。
   → 连带地，LaTeX 公式渲染没有意义：正文根本没有经过渲染器。
   **已修**：见 §六 2-A（`feat(desktop): Wiki 正文可在阅读与编辑之间切换`）。
2. **`learning_events` 是空表**：`migrations/0001_init.sql` 建了表，`crates/` 与 `apps/` 里**零引用**。
   掌握状态变更目前只体现为 `learner_states.updated_at`，没有时间线。`（仍未做）`
