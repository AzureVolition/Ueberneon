# UeberNeon 重构计划（Personal Knowledge OS 方向）

> 版本：v1（含三个架构决策 + GPUI Kit 调研 + Progressive Ingestion）
> 定位：本地优先、用户与 Agent 协作维护双 Wiki、知识随使用生长的个人知识系统。

---

## 1. 项目定位

**UeberNeon**：由用户与 AI Agent 共同构建、维护和使用的个人知识操作系统。

> 产品名保持 **UeberNeon**；Personal Knowledge OS 只是定位描述，不要当成应用名。

- **Knowledge Wiki 描述世界**，**Learner Wiki 描述用户**，**Agent 负责让两者不断对齐**。
- 系统不只在用户提问时工作，还主动发现空白、冲突、可推导内容与值得学的新知识。
- **产品原则：不要把 Wiki 的完整程度作为用户学习的前置条件。** 用户可以只导入一本书就直接阅读、提问、学习；知识体系随学习逐渐形成，而不是先完成庞大的整理工程。

### 三个已确认的架构决策

| 决策 | 选择 |
|---|---|
| 数据归属 | 完全本地优先 |
| Agent 协作 | 协作模式（提案 + 审批，默认不可直接写正式 Wiki） |
| Wiki 组织单位 | 文档与概念混合模式（文档保留原结构，概念独立建模） |

### UI 技术栈决策

| 项 | 决策 |
|---|---|
| UI | **GPUI Kit**（直接上，不保留 Dioxus 作为主 UI） |
| UI 组件 | gpui-component（Dock / Markdown / Diff / Tree / 虚拟列表 / Table / Command） |
| 旧代码 | **保留** `src/`（llm / pdf / ocr / permission / books / db 等），新 UI 不暴露，作为 Legacy |
| 组织方式 | 新领域层作为**独立 crate**，与旧 `src/` 并存 |

---

## 2. GPUI Kit 调研结论（PDF / 组件）

- **gpui-kit / gpui-component 没有 PDF 专用组件**（无 PDFium 绑定、无 PDF 页面渲染器）。
- 有 `gpui-webview`（Wry 内核）：可内嵌 WebView 用 pdf.js 渲染 PDF —— 但会退回 WebView 路线，浪费现有 PDFium 代码。
- 有原生 **Markdown / HTML 渲染、Dock 布局、Diff、Tree、虚拟列表、数据表格、Command palette**。

**PDF 方案（自研）**：继续用现有 `src/pdf/pdfium.rs`（已封装 `render_page_png`，输出位图）+ GPUI `img`/`canvas` 显示位图 + 把现有 `toc / overlay / quote_locator / calibration` 选区逻辑重写为 GPUI 元素。

**已知 gap**：数学公式**显示**（LaTeX 渲染）无现成组件。MVP 先用 Markdown 内 LaTeX 原文兜底，后续选型（KaTeX via webview / 转图 / 纯 Rust）。

---

## 3. 核心架构

```
┌──────────────────────────────────────────────────────────────┐
│  GPUI Kit Desktop（四空间工作台）                              │
│  知识工作区 · 学习者工作区 · 材料阅读器 · Agent 面板            │
└─────────────────────────────┬────────────────────────────────┘
                              │ Application Commands
┌─────────────────────────────▼────────────────────────────────┐
│  domain   knowledge   learner   material   agent   storage     │
│  （全部 UI/模型无关；复用旧 src 的 llm/pdf/ocr/permission）     │
└──────────────────────────────────────────────────────────────┘
```

### 三层次知识模型（Progressive Knowledge）

| 层次 | 名称 | 主导 | 内容 |
|---|---|---|---|
| L1 | Raw Material | 自动 | 原始文件、文字/图片/公式提取、目录章节、全文检索 |
| L2 | Provisional Knowledge | Agent 为主 | 候选概念、定义/定理/证明识别、初步关系、置信度标记 |
| L3 | Curated Knowledge | 人机协作 | 正式 Knowledge Wiki + Learner Wiki |

**核心原则**：导入 ≠ 建 Wiki。导入尽量自动化；真正的人机协作发生在用户阅读、学习、使用知识时。

### 渐进式管线（6 阶段）

```
Import → Discover → Explore → Deepen → Curate → Learn
 导入     发现候选     使用材料     按需深化     沉淀 Wiki   更新 Learner
```

### 按需深化（三级深度）

| Level | 名称 | 触发 | 产出 |
|---|---|---|---|
| L1 | 全书扫描 | 默认自动 | 目录、章节标题、关键词、基础概念、全文索引 |
| L2 | 章节分析 | 学习某章时按需 | 定义、定理、公式、证明结构、前置知识、与 Wiki 关系 |
| L3 | 深度整理 | 重点知识 | 严谨推导、证明检查、跨教材对照、完整 Wiki 页、能力评估 |

---

## 4. Knowledge Candidate（候选知识）

**作用**：Agent 从材料中发现的「潜在知识」，可被查询、检索使用，但**不是**正式 Wiki。避免 Agent 初次解析产生的大量重复/错误/不完整内容直接污染正式知识体系。

### 状态机

| 状态 | 含义 | 需用户介入 |
|---|---|---|
| extracted | 从材料提取 | 否 |
| matched | 匹配到已有 Concept | 否 |
| proposed | Agent 提出新知识 | 暂不需要 |
| uncertain | 歧义/低置信度 | 视使用情况 |
| accepted | 确认进入正式知识体系 | 已处理 |
| rejected | 确认无效，退出检索 | 已处理 |

> 置信度只是 Agent 对抽取/匹配结果的估计，**不代表数学内容已被证明**。

### 与正式知识的区别

| 实体 | 含义 |
|---|---|
| knowledge_candidates | 待整理/未确认的知识 |
| concepts | 正式知识体系中的概念 |
| wiki_pages | 正式知识的文档表达 |

候选可匹配已有 Concept、成为新 Concept、或被拒绝；**不必为每个候选生成 Markdown 页面**。

### 两套"待处理"实体（重要区分）

| 实体 | 成本 | 写入规则 |
|---|---|---|
| knowledge_candidates | 低，自动生成 | Agent 可直接创建，无需逐条审批 |
| change_proposals | 高，影响正式 Wiki | 必须审批后才应用 |

**晋升流程**：candidate 需要沉淀时 → 生成 `promote_candidate` 提案 → 审批 → 创建 Concept + WikiPage + 关系 + 证据 → candidate 标记 `accepted`。

---

## 5. 数据模型（SQLite，rusqlite）

### A. Knowledge Wiki（Curated）

- `concepts`：id, title, description, domain, created_at, updated_at
- `wiki_pages`：id, title, path(UNIQUE), page_type, status, version, created_at, updated_at
- `page_concepts`：page_id, concept_id, relation_type（多对多）
- `knowledge_relations`：id, source_id, target_id, relation_type, confidence, created_at（CHECK source≠target）
- `material_references`：page_id, material_id, locator

### B. Learner Wiki

- `learner_states`：id, concept_id(UNIQUE), status, confidence, updated_at
- `learner_abilities`：id, learner_state_id, ability, score（NULL=无证据，CHECK 0≤score≤1，UNIQUE(state,ability)）
- `learning_evidence`：id, concept_id, evidence_type, content, source_id, created_at
- `learning_events`：id, type, started_at, completed_at

能力维度：`recognize / explain / derive / apply / transfer`

### C. Material

- `materials`：id, title, material_type, created_at, updated_at
- `material_versions`：id, material_id, version_number, original_path, file_name, mime_type, file_size, sha256, created_at（UNIQUE(material_id, version_number)）
- `processing_runs`：id, material_version_id, parser_name, parser_version, status, config_json, error_message, started_at, completed_at
- `document_sections`：id, processing_run_id, parent_id, title, section_order
- `document_blocks`：id, processing_run_id, section_id, parent_id, block_type, content, locator_json, block_order
- `material_assets`：id, processing_run_id, asset_type, file_path, locator_json, description
- `material_concepts`：material_id, concept_id, confidence, evidence_block_id

### D. Progressive Ingestion（新增）

```sql
CREATE TABLE knowledge_candidates (
    id TEXT PRIMARY KEY,
    material_id TEXT NOT NULL REFERENCES materials(id),
    processing_run_id TEXT NOT NULL REFERENCES processing_runs(id),
    candidate_type TEXT NOT NULL,          -- concept / proposition / relation / derivation
    title TEXT NOT NULL,
    description TEXT,
    confidence REAL,
    status TEXT NOT NULL DEFAULT 'extracted',
    matched_concept_id TEXT REFERENCES concepts(id),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE candidate_relations (
    id TEXT PRIMARY KEY,
    source_candidate_id TEXT NOT NULL REFERENCES knowledge_candidates(id),
    target_candidate_id TEXT NOT NULL REFERENCES knowledge_candidates(id),
    relation_type TEXT NOT NULL,
    confidence REAL,
    created_at TEXT NOT NULL,
    CHECK (source_candidate_id <> target_candidate_id)
);

CREATE TABLE candidate_evidence (
    id TEXT PRIMARY KEY,
    candidate_id TEXT NOT NULL REFERENCES knowledge_candidates(id),
    block_id TEXT NOT NULL REFERENCES document_blocks(id),
    evidence_type TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE TABLE analysis_jobs (
    id TEXT PRIMARY KEY,
    material_id TEXT NOT NULL REFERENCES materials(id),
    job_type TEXT NOT NULL,                -- scan_book / analyze_chapter / deepen_concept
    depth_level INTEGER NOT NULL DEFAULT 1, -- 1/2/3
    target_section_id TEXT,
    status TEXT NOT NULL DEFAULT 'pending',
    progress REAL,
    result_json TEXT,
    started_at TEXT,
    completed_at TEXT
);

CREATE TABLE analysis_profiles (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    depth_level INTEGER NOT NULL,
    auto_extract INTEGER NOT NULL DEFAULT 1,
    auto_match INTEGER NOT NULL DEFAULT 1,
    intervention_policy TEXT NOT NULL DEFAULT 'deferred', -- none / deferred / immediate
    created_at TEXT NOT NULL
);
```

### E. Agent 与审批

- `agent_runs`：id, task_type, status, input_json, output_json, started_at, completed_at
- `change_proposals`：id, proposal_type, status, payload_json, base_version, created_at, reviewed_at
- `proposal_operations`：proposal_id, target_type, operation
- `audit_logs`：operation, target_id, created_at

### 存储原则

- Markdown 是 Wiki **正文**真相；SQLite 是结构/状态/索引真相；向量索引可重建。
- 原始文件与解析结果分开版本管理（重新 OCR ≠ 原文件变化）。
- 删除 Concept 不级联删证据，走归档 + 引用检查。

---

## 6. Agent 架构

### Agent Runtime（统一 Runtime + 多 Workflow）

初期一个 Runtime，通过任务类型 / 工具权限 / Prompt 区分能力，不拆多 Agent。

### 工具权限边界

| 能力 | Agent 可否直接调用 |
|---|---|
| 搜索知识 / 查询前置 / 读取材料 / 分析用户状态 / 生成建议 | ✅ 可以 |
| 创建 knowledge_candidates（低置信度标记） | ✅ 可以（低摩擦） |
| 创建 change_proposals | ✅ 可以 |
| 修改正式 Wiki / 正式 Learner State | ❌ 不可（走 Proposal Service） |

### Curation Policy（三级人工介入）

| 级别 | 场景 | 行为 |
|---|---|---|
| 无需介入 | 章节标题、高确定性概念、与现有 Concept 高匹配 | 自动记录/生成/关联候选 |
| 延迟介入 | 可能重复的概念、低置信度关系、新知识 | 存候选，使用时再审核 |
| 立即介入 | 重大歧义、知识冲突、修改正式 Wiki | 提交用户审核 |

### Workflows（按渐进管线组织）

1. **Import**（L1 自动）：保存原文件 → 解析 → 目录/章节 → document_blocks → FTS5。
2. **Discover**（自动）：抽取候选概念/定义/定理/关系 → 写 candidates + evidence，标置信度。
3. **Explore / Deepen**（按需，L2/L3）：章节分析、前置知识、推导路径、与 Wiki 关系。
4. **Curate**（审批）：promote_candidate → change_proposal → diff → 审批 → 写正式 Wiki + 审计。
5. **Learn**（证据驱动）：验证理解 → learning_evidence → 更新 LearnerState（经 AssessmentProposal）。

---

## 7. 交互设计（阅读中协作，而非独立整理后台）

- **主界面**：四空间工作台（GPUI Kit Dock 布局）：左侧知识树/材料目录，中间阅读器/编辑器，右侧 Agent 面板，底部任务/来源/日志。
- **阅读中协作**：阅读器侧边栏显示「已匹配 / 已有知识 / 待检查」；Agent 建议按需展开或跳过。
- **选中即处理**：用户选中一段文字 → Agent 局部处理（解释 / 提取概念 / 关联已有知识 / 检查前置 / 建 Wiki 页 / 记学习证据）。用户判断是否沉淀，无需决定整本书如何拆分。

---

## 8. 分阶段计划

| Phase | 目标 | 关键任务 | 验收标准 |
|---|---|---|---|
| **0 GPUI 工作台基线** | 新壳跑通 | `apps/desktop` + `crates/*` 骨架；GPUI Kit 三栏 Dock；Markdown 渲染 spike；PDFium 位图显示 spike；migration + Workspace 目录 | 三栏可拖拽、Markdown 可渲染、PDFium 位图显示、重启数据仍在 |
| **1 Knowledge Wiki** | 手动建知识库 | Concept/WikiPage/Markdown 读写；page_concepts；knowledge_relations；FTS5；前置查询；知识树 | 建"线性映射"+前置关系+反向查询 |
| **2 Learner Wiki** | 理解用户 | learner_states/abilities/evidence；手动自评；状态历史 | 区分已掌握/待验证/未知，记录证据 |
| **3 Material + Raw 层** | 自动导入 | books→materials 迁移；PDF 视图组件（位图+选区重写）；document_blocks；L1 全书扫描；材料全文搜索 | 导入 PDF 自动出目录+全文检索，**不产生正式 Wiki** |
| **4 Progressive Knowledge** | 核心价值 | knowledge_candidates + candidate_evidence；Discover 抽取；Curation Policy；L2 章节分析；阅读中协作 | 导入后生成带置信度的候选，学习时按需深化 |
| **5 Curate + 协作审批** | 共同维护 | promote_candidate 提案；diff 展示；接受/拒绝/应用；版本+审计+撤销；Learner 更新 | 候选→审批→正式 Wiki 写入+留痕 |

### MVP 0.1（垂直切片）

用户可：建概念 → 建 Markdown 页面 → 建前置关系 → 记录掌握情况 → 重启数据仍在。
不包含：LLM、PDF、OCR、向量库、多 Agent、云同步。

---

## 9. 风险与对策

| 风险 | 对策 |
|---|---|
| UI 重写（GPUI Kit） | 领域层 UI 无关；Phase 0 先做 Dock+Markdown+PDFium 位图两个 spike |
| PDF 无现成组件 | 自研：PDFium 位图 + GPUI img/canvas；选区交互重写 |
| 数据迁移破坏旧库 | 新表与旧 data.db 并排；一次性映射脚本；可回滚 |
| Agent 幻觉污染 Wiki | Candidate 隔离 + 置信度 + 提案审批 + 来源可追溯 + base_version 冲突检测 |
| 范围蔓延 | PDF 阅读器/OCR 不在第一版做全；先打通双 Wiki + 渐进吸收 |

---

## 10. 下一步

1. 本计划作为存档（`docs/refactor-plan.md`）。
2. 开始 **Phase 0**：`apps/desktop`（GPUI Kit）+ `crates/*` 骨架 + 最小窗口。
3. 两个 spike：Dock+Markdown、PDFium 位图显示。
4. `migrations/` 新表 + Workspace 目录。

---

## 11. Phase 0 执行记录（已完成）

### 11.1 调研补充结论

| 项 | 结论 |
|---|---|
| gpui-kit 依赖的 GPUI | **`gpui-pre 0.3.12`**（Zed 快照 crate），**不是** crates.io 的 `gpui 0.2.2` |
| 所需 Rust 版本 | **1.99.1**。`gpui-pre-macos 0.3.12` 用了 `Option::map_or_default`，1.96 stable 上会 E0658 |
| PDF 组件 | 确认没有。`gpui-webview` 存在但会把 PDF 退回 WebView 路线 |
| 公式渲染 | gpui-kit 无内置渲染器，但官方 markdown 示例给出了 **MathJax → SVG → `img()`** 的插件实现，可直接借鉴 |

### 11.2 已落地

```
ueberneon/
├── rust-toolchain.toml        # pin 1.99.1（gpui-pre 需要；旧代码同样通过）
├── migrations/0001_init.sql   # 双 Wiki + Material + Progressive Ingestion + 提案/审计
├── apps/desktop/              # GPUI Kit 三栏工作台
├── crates/pdf/                # PDFium FFI（从 src/pdf/pdfium.rs 抽出，可复用）
├── crates/domain/             # Concept/WikiPage/Relation/LearnerState/Evidence/Candidate/Proposal/Derivation
├── crates/knowledge/          # KnowledgeService trait
├── crates/learner/            # LearnerService trait
├── crates/material/           # DocumentBlock + SourceLocator + DocumentParser + MaterialService
├── crates/agent/              # KnowledgeTools/LearnerTools/ProposalService + CurationPolicy
└── crates/storage/            # Workspace 布局 + migration runner + Markdown 原子写 + SQLite
```

### 11.3 Spike 结果

| Spike | 状态 | 证据 |
|---|---|---|
| GPUI Kit 三栏布局 + Markdown 渲染 | ✅ | `resizable_panel` 三栏可拖拽；`TextView` 原生渲染中文 + LaTeX 源文 |
| PDFium 位图 → GPUI `img` | ✅ | `pdfium_renders_sample_page_to_bitmap` 测试通过（真实 PDF 渲染） |
| 旧代码不受影响 | ✅ | `cargo check -p ueberneon` 仍通过 |

### 11.4 已知技术债

1. **PDFium 代码重复**：`src/pdf/pdfium.rs` 与 `crates/pdf/src/lib.rs` 暂时并存。Phase 3 让旧 crate 依赖 `ueberneon-pdf` 后删除副本。
2. **Dock 尚未使用**：Phase 0 用 `h_resizable` 三栏（更简单）。多面板/可存布局在需要 tab 时切到 `DockArea`。
3. **公式渲染未接入**：当前 Markdown 里的 LaTeX 只是原文。接入 MathJax 插件（参考官方 markdown 示例）留给 Phase 1。
4. **Selection 未实现**：PDF 文本层选区/高亮需重写为 GPUI hitbox + overlay，属 Phase 3。

### 11.5 验收命令

```bash
cargo run  -p ueberneon-desktop     # 启动三栏工作台
cargo test -p ueberneon-desktop     # PDFium 渲染 + migration 应用
cargo test -p ueberneon-storage     # schema/约束/Markdown/Workspace（6 个）
cargo check -p ueberneon            # 旧代码回归
```

---

## 12. Phase 1 执行记录（已完成）

### 12.1 一个重要的架构修订：服务接口改为同步

Phase 0 把 `KnowledgeService` / `LearnerService` 写成了 `async_trait`。Phase 1 改成**同步**，原因：

- 本地 SQLite 读写是**亚毫秒级**，`async` 在这里没有吞吐收益；
- `rusqlite::Connection` 是 `Send` 但不是 `Sync`，跨 `async` 边界会在 `MutexGuard` 与 `Send` future 之间反复打转；
- LLM/Agent 层仍保持 async（真正需要异步的是网络），它直接调用同步的 store。

这是「本地优先」的直接推论：**本地存储不该伪装成远程服务**。

### 12.2 已落地

| 层 | 内容 |
|---|---|
| `storage::Store` | concepts / pages / relations / learner / evidence 全部 CRUD；`Mutex<Connection>` + WAL |
| Markdown 权威 | `create_page` 写文件并建行（失败则回滚文件）；`save_page_body` 原子写 + 升版本，frontmatter 保留稳定 id |
| 前置知识 | `direct_prerequisites`（1 跳）+ `transitive_prerequisites`（递归 CTE，`UNION` 去重 + depth 上限，成环不死循环） |
| `knowledge` | `SqliteKnowledgeService`：去重创建、`ensure_concept`、概念页模板、前置链、页面读写 |
| `learner` | `SqliteLearnerService`：状态、五项能力（`None` = 无证据）、证据追加 |
| `agent` | `AgentTools`（只读）+ `ProposalService` + **CurationPolicy**（`decide()` 三级介入，带测试） |
| UI | 左：搜索 + 新建概念 + 概念树（带版本/掌握徽标）；中：Markdown 编辑器（`Textarea`）+ 保存；右：直接前置 / 传递前置链 / 学习证据 |

### 12.3 关键设计取舍

**概念搜索用 `LIKE` 而不是 FTS5。**
FTS5 的 `trigram` 分词器有最小查询长度限制，`unicode61` 对中日韩分词很差。中文两字查询（如「空间」）在 trigram 下直接失效。当前数据量下 `LIKE` 既更简单也更**正确**。FTS5 留给 `document_blocks`——那里文本量才真正需要倒排索引。已用测试固定这个行为（含 `%` 转义）。

**概念标题唯一。**
`create_concept` 遇到同名（大小写不敏感）直接报错，因为它会破坏「一个 Concept = 一个稳定身份」。需要幂等时用 `ensure_concept`。

### 12.4 验收证据

```
apps/desktop/tests/phase1_acceptance.rs
  ✓ builds_a_linear_algebra_wiki_and_survives_restart
      建 6 个概念 + 6 个页面 + 5 条前置关系
      反向查询：线性无关 ← 线性相关 ← 向量空间
      编辑页面 v1 → v2，Markdown 正文落盘
      重新打开 workspace：概念/关系/版本/正文/掌握状态全部还在
  ✓ search_and_ensure_concept_behave_for_cjk

crates/storage（12 个）：schema、约束、前置链成环保护、NULL vs 0、CJK 搜索、原子写
crates/agent（3 个）：CurationPolicy 三级介入
apps/desktop（2 个）：PDFium 渲染、越界不 panic
```

命令：

```bash
cargo run  -p ueberneon-desktop            # 三栏工作台
cargo run  -p ueberneon-desktop -- <pdf>   # 指定材料 PDF（默认用 fixture）
cargo test -p ueberneon-desktop -p ueberneon-storage
```

### 12.5 已知遗留

1. 公式仍是 LaTeX 原文，未接 MathJax 渲染（现在正文终于有渲染器了，这一项不再是空中楼阁）。
2. ~~`TextView` 预览与 `Textarea` 编辑尚未做成同一面板的双模式。~~ ✅ 已做，见 §12.6。
3. 概念只能建、不能改名/归档（删除需先做引用检查，属 Phase 5）。
4. 前置关系只能增，不能删。

### 12.6 补回 Markdown 阅读模式（2026-11-11）

Phase 0 的 `TextView` spike 在换编辑器时丢了，Wiki 正文只能看到源码。现已补回：

| 项 | 实现 |
|---|---|
| 双模式 | `PageMode { Read, Edit }`；阅读默认，新建概念直进编辑 |
| 渲染 | `gpui_kit::component::text::TextView::markdown` + `selectable` + `scrollable` |
| 预览来源 | 取**编辑器**当前文本，不是磁盘文件——避免切模式时默默回退未保存改动 |
| frontmatter | `renderable_body` 再用 `split_frontmatter` 剔一次，粘贴进来的头不会当正文渲染 |
| 未保存 | 阅读模式下 dirty 仍显示「未保存」+ 保存按钮 |

测试：`read_and_edit_views_both_paint`（真画一帧，缺 `TextViewDefaults` 会在这里炸）、
`rendered_page_never_contains_its_frontmatter`、
`page_opens_in_read_mode_and_previews_unsaved_edits`。

**仍未做**：阅读模式无目录/锚点跳转。

### 12.7 公式渲染（2026-11-11）

| 项 | 实现 |
|---|---|
| 排版 | `crates/math`：长驻 `node` 跑 MathJax（与 `crates/verify` 跑 SymPy 同一套 sidecar 取舍） |
| 扫描 | `latex::split` 保守：代码围栏 / 行内代码 / `\$` 逃逸不算公式，`$5 到 $10` 不是公式 |
| 进渲染器 | 公式 → `![](math://<id>)` → `image_source` → `ImageFormat::Svg`，GPUI 用自己的 resvg 栅格化 |
| 尺寸/颜色 | 按字号把 viewBox 换算成 px；`currentColor` 换成主题前景色 |
| 失败 | 保留 `$tex$` 原文 + 顶部「N 个公式未渲染（原因）」 |
| 测试 | `crates/math` 11 个（含真 MathJax 渲染）；`formulas_become_images_and_failures_keep_their_source` 断言 SVG 能被 GPUI 栅格化 |

**限制**：行内公式的基线由 TextView 的图片布局决定；显示级公式无编号。

### 12.8 提案 diff 与撤销（2026-11-11）

| 项 | 实现 |
|---|---|
| 记录被替换的正文 | `migrations/0010_proposal_undo.sql`（`change_proposals.previous_body`），`apply_proposal` 写盘前读一次 |
| 撤销 | `Store::undo_proposal`：恢复成 **新版本**、状态置 `reverted`、写 `audit_logs` |
| 拒绝条件 | 非 `applied` 状态；页面在应用后被改过（版本号不等于 `applied_version`） |
| 「谁先认领」 | `UPDATE ... WHERE status='applied'` 的 `changes()` 决定胜负，与应用路径同款 |
| 逐行 diff | `ueberneon_knowledge::diff`：LCS over lines，`MAX_LCS_CELLS` 兜底，`collapsed(context=3)` |
| UI | 展开卡片显示 +/− 行；列表分「待审 / 已应用」；页签徽标只数待审 |

**测试**：storage 3 个（恢复成新版本 / 页面改过则拒绝 / 未应用则拒绝）、knowledge 7 个（diff）、
desktop 1 个（`proposals_show_a_diff_and_can_be_undone`，两端各 paint 一帧）。

### 12.9 搜索命中高亮（2026-11-11）

| 项 | 实现 |
|---|---|
| 位置随索引一起存 | `PdfParser` 每页跑一次 `page_text_chars`，按行合并成 `LineBox { rect, text }` 写进 `SourceLocator::Pdf.lines`（points、原点左上） |
| 为什么存行不存字形 | 一页约 50 行 vs 约 4000 字形；高亮本来是一条行带，存字形等于把正文再复制一份进库 |
| 兼容 | `lines` 带 `serde(default)`，locator 是 JSON 列 —— 旧行反序列化成空 vec，**不需要迁移** |
| 匹配 | `matching_lines` 忽略空白与大小写（PDFium 切 run，页面上是「线性 无关」）；短语跨行时相邻两行拼起来再试 |
| 绘制 | `page_element` 用 `page.scale` 把 points 换成 px，画半透明行带，**在选区之下** |
| 不掩饰 | 无位置信息 → 状态栏「该材料没有行级位置信息（重新扫描后可高亮命中）」；页面上找不到字面原文 → 「本页没有找到原文（可能由别名命中）」 |

**明确不做**：不在绘制时回头搜索渲染出的字形（旧数据不做兜底），也不做自动滚动到命中位置。

---

## 13. 当前下一步（2026-11-11 修订）

> **历史，仅供追溯，状态不再更新。** 下一步看 `docs/wayfinder/` 下的 map（一个努力一个文件），
> 进度看 `docs/capabilities.md`。本节保留以说明当时的排序理由。

原计划把 Phase 2 Learner Wiki 当下一步，实际早已落地（见 `docs/prd-v1-alignment.md` §六 7-A）。按「读得到 → 改得对 → 记得住」重排：

| 顺序 | 事项 | 状态 |
|---|---|---|
| 1 | 提案逐行 diff + 撤销 | ✅ 已完成（0010 + `ueberneon_knowledge::diff`） |
| 2 | 搜索命中在 PDF 页面上高亮 | ✅ 已完成（§12.9） |
| 3 | `learning_events` 时间线 | 表建了但零引用，掌握状态没有历史 |
| 4 | 公式渲染 | ✅ 已完成（`crates/math`，§12.7） |
| 5 | 概念改名/归档、前置关系删除 | 引用检查是前置条件，不能直接删 |
| 6 | UI 重构 Phase 1：应用外壳 | ✅ 已完成（§14） |
| 7 | UI 重构 Phase 5：提案中心 | ✅ 已完成（§20）


---

## 14. UI 重构 Phase 1 执行记录（应用外壳）

依据 Personal Knowledge OS UI Design Specification v1.0 与
`docs/personal-knowledge-os-ui-prototype.html`。目标不是换皮，而是把
「文档 / 知识 / 学习 / Agent」放进同一个可长期工作的三栏外壳。

### 14.1 已落地

| 层 | 内容 | 证据 |
|---|---|---|
| 设计令牌 | 规范 §3.2 调色板投影到 gpui-kit `ThemeColor`；补 `surface-secondary` / `surface-hover` / `text-muted` / `accent-soft` | `apps/desktop/src/app/theme.rs`：`color_theme`、`DesignTokens`；测试 `palettes_match_the_specified_tokens`、`every_token_is_projected_onto_the_component_theme` |
| 顶栏 | 品牌、工作区名、全局搜索、后台任务、主题/导航/Agent/专注/设置 | `app/shell/app_bar.rs` |
| 左导航 | 六组：工作区 / 知识 / 资源 / 学习 / 智能体 / 系统；知识与学习者同级；提案待审数量徽标 | `app/shell/navigation.rs` |
| 工作区标签 | 可开关、可回落；概览常驻 | `app/shell/tabs.rs`、`WorkspaceView::go_to` / `close_tab` |
| 三栏布局 | 232px 导航 · 主工作区 · 340px Agent；`h_resizable` 可拖拽；导航 / Agent / 专注模式可折叠 | `app/shell/mod.rs`：`render_shell` |
| Agent 面板 | 上下文可见（计划 / 阶段 / 任务 / 材料 / 概念）+ 对话 / 分析 / 提案 / 活动 | `app/shell/agent_panel.rs` |
| 状态栏 | 页面、后台任务、当前上下文 | `app/shell/status_bar.rs` |
| 页面路由 | 概览 / 知识 / 学习者 / 材料 / 学习 / Agent / 提案 / 设置 | `app/shell/mod.rs`：`page_content` |
| 概览 | 继续学习、最近活动、需要处理、最近打开；全部来自真实状态 | `app/pages/overview.rs` |
| 设置 | 主题、布局、默认阅读模式、工作区位置、模型配置（多 provider + 按用途 + 拉模型列表 + 测试连接） | `app/pages/settings.rs`；模型逻辑在 `app/model.rs` |
| 知识 / 材料页 | 左列表 + 正文 / 阅读器；知识页带候选、关系审核子页与可折叠属性检查器 | `app/pages/knowledge.rs`、`app/pages/materials.rs` |
| Agent 工作区 | 任务状态、能力分组、对话 | `app/pages/agent.rs` |
| 布局持久化 | 主题 / 导航与 Agent 显示 / 默认阅读模式写入 `<workspace>/.app/ui.json` | `app/prefs.rs`；测试 `prefs_roundtrip_survive_reload`、`ui_prefs_survive_a_new_window` |
| 失败态 | 后台失败保留最近 20 条，顶栏 / 状态栏 / 活动页签 / 概览可见，可清除 | `JobFailure`、`record_failure`；测试 `failures_are_recorded_newest_first_and_clearable` |
| 命令面板 | ⌘K / Ctrl+K，过滤 + 回车执行；命令都落到真实动作 | `app/shell/command_palette.rs`；测试 `cmd_k_opens_and_closes_the_command_palette`、`palette_commands_are_real_actions` |

### 14.2 明确未做

- **命令面板的键盘上下选择 / Esc 关闭**：目前是输入过滤 + 回车执行第一项 + 点击执行；Esc 未绑定，⌘K 可关闭。
- **栏宽持久化**：折叠状态与主题已经落盘，但拖拽后的具体像素宽度还没有读回。
- **全局跨类型搜索**：全局搜索目前把关键词交给概念搜索并跳转知识空间，材料 / 计划 / 学习证据尚未合并进结果。

### 14.3 边界

- UI 不直接碰 SQLite：页面只读 `WorkspaceView` 已加载的状态，写操作走原有服务方法。
- Agent 仍是提案者：面板与提案页都只展示、不自动应用。
- `NULL ≠ 0`：学习者页仍用现有 `learner_view`，未评估不画成 0。

### 14.4 验收证据

```
apps/desktop/src/app/mod.rs
  ✓ shell_navigation_tabs_and_layout_toggles
  ✓ read_and_edit_views_both_paint
  ✓ importing_is_guarded_and_completes_into_the_material_list
```

`cargo test -p ueberneon-desktop`：35 个 bin 测试 + 集成测试全部通过。


---

## 15. UI 重构 Phase 2 执行记录（知识与学习者详情）

Phase 1 的外壳暴露了一个导航 bug：学习者页依赖知识页的选中状态，但新布局里
知识页的列表并不在学习者页上。Phase 2 先把这条链路接回去，再补概念详情的
关系与来源。

### 15.1 已落地

| 项 | 内容 | 证据 |
|---|---|---|
| 学习者页 | 独立左栏概念列表 + 概览统计 + 选中概念详情 | `app/pages/learner.rs` |
| 知识引用 | 学习详情「打开知识概念 →」跳回知识空间，保留选中 | `learner-open-knowledge` |
| 五项能力 | 沿用现有 `learner_view`：Recognize / Explain / Derive / Apply / Transfer 独立评分，`None` 显示「未评估」 | `learner_view`、`set_ability` |
| 证据历史 | 类型、内容、时间；证据录入与复习标记保留 | `learner_view`、`record_evidence` |
| 衍生概念 | 反向前置关系（只走 accepted） | `Store::direct_dependents`、`KnowledgeService::get_dependents` |
| 来源 | 已接受前置关系指向的原文块 → `(material, title, page)`，点击跳页 | `Store::prerequisite_sources`、`KnowledgeService::prerequisite_sources`、`attributes_pane` |

### 15.2 明确未做

- **概念详情分节**：规范里的 Overview / Formal Definition / Properties / Proofs / Examples 仍是 Markdown 正文内的自然分节，没有做结构化目录。
- **关系来源的全量视图**：目前只展示「前置关系」的来源；`related_to` / `supported_by` 等边还没有独立检查器。
- **证据的原始会话回放**：证据能看内容与时间，但还没有跳回产生它的学习会话。

### 15.3 验收证据

```
crates/storage/src/store.rs
  ✓ relation_evidence_is_recorded_and_read_back（含 prerequisite_sources）
crates/knowledge/src/lib.rs
  ✓ dependents_are_the_reverse_of_prerequisites
apps/desktop/src/app/mod.rs
  ✓ shell_navigation_tabs_and_layout_toggles
  ✓ ui_prefs_survive_a_new_window
  ✓ failures_are_recorded_newest_first_and_clearable
```

`cargo test -p ueberneon-storage` 71 通过；`-p ueberneon-knowledge` 20 通过；
`-p ueberneon-desktop` 41 + 2 + 7 + 3 通过。


---

## 16. UI 重构 Phase 3 执行记录（材料与阅读器）

### 16.1 已落地

| 项 | 内容 | 证据 |
|---|---|---|
| 材料库 | 列表、搜索、导入入口、选择材料 | `app/pages/materials.rs`、`materials_pane` |
| 导入对话框 | 路径输入 / 文件选择 / 开始导入；说明只支持 PDF 与自动流水线 | `app/shell/import_dialog.rs` |
| 阅读器三栏 | 左：章节大纲；中：PDF；右：材料详情或知识上下文 | `materials.rs`：`outline_panel` / `detail_panel` / `context_panel` |
| 阅读工具栏 | 页码显示与跳转、上一页/下一页、100%–250% 缩放、面板开关 | `toolbar`、`set_reader_zoom` |
| 材料详情 | 类型 / 页数 / 块数 / 导入时间、处理状态、目录、候选知识 | `detail_panel` |
| 知识上下文 | 选中概念、学习状态、前置知识、材料相关 Agent 动作 | `context_panel` |
| 选区动作 | 复制、识别公式、让 Agent 解释（真正填入输入框）、在知识中查找、清除 | `selection_bar`、`explain_selection`、`lookup_selection_in_knowledge` |

### 16.2 明确未做

- **拖拽文件导入**：只能走文件选择器或路径输入。
- **EPUB / Markdown 解析**：当前只有 PDF 解析器，对话框里已注明。
- **阅读器内标注 / 笔记**：选区动作没有「创建笔记」。
- **缩放档位持久化**：缩放是会话状态，不写 `ui.json`。
- **命中高亮与大纲联动**：搜索命中会跳页并高亮行，但不会自动展开/滚动大纲。

### 16.3 验收证据

```
apps/desktop/src/app/mod.rs
  ✓ cmd_k_opens_and_closes_the_command_palette
  ✓ palette_commands_are_real_actions
  ✓ shell_navigation_tabs_and_layout_toggles（含大纲/详情/上下文/导入/面板绘制）
  ✓ panel_widths_follow_visible_columns
```

`cargo test -p ueberneon-desktop`：43 + 2 + 7 + 3 通过；实际启动窗口正常。


---

## 17. 文档级标签与拖拽重排（收尾）

### 17.1 标签的粒度

标签从「工作区」改成「文档」：

| 标签 | 独立状态 |
|---|---|
| 概览 / 学习者 / Agent / 提案 / 设置 | 工作区级，各只有一个 |
| 概念 | 概念 id、子页（页面 / 候选 / 关系）、未保存草稿 |
| 材料 | 材料 id、页码、缩放由阅读器共享 |
| 学习计划 | 计划 id、阶段与任务由计划详情重载 |

- 打开同一个概念 / 材料 / 计划会聚焦已有标签，不再开第二个。
- 当前是空的知识 / 材料 / 计划标签时，选中对象会就地替换，不留下空壳。
- 关闭激活标签回落到相邻标签；概览固定在最左，不能关闭。
- **有未保存草稿的标签拒绝关闭**，先保存再关，草稿不会静默消失。

### 17.2 拖拽重排

- 标签支持拖动互换顺序；概览始终在索引 0，拖到它左边会被夹到 1。
- 激活标签跟着自己走，而不是跟着旧索引。
- 顺序、激活项、每个标签的页码与子页写入 `<workspace>/.app/ui.json`，重启恢复；
  对象已删除的标签直接丢弃。

### 17.3 证据

```
apps/desktop/src/app/shell/tabs.rs         标签渲染 / 拖拽 payload / drop
apps/desktop/src/app/shell/mod.rs          open_concept / open_material / open_plan
                                           activate_tab / sync_active_tab / apply_tab
                                           close_tab_at / move_tab / restore_tabs
apps/desktop/src/app/prefs.rs              TabPref { kind, id, page, sub }
```

测试：

```
✓ document_tabs_keep_their_own_draft
✓ material_tab_keeps_its_page_across_documents
✓ tabs_can_be_reordered_without_losing_selection
✓ ui_prefs_survive_a_new_window（标签与激活项恢复）
✓ shell_navigation_tabs_and_layout_toggles
```

### 17.4 明确未做

- 标签内的滚动位置、PDF 选区、搜索命中列表不随标签保存（页码会保存）。
- 概念改名后，已打开标签的标题不会自动刷新（重新打开即可）。
- ~~学习计划的子页签状态未持久化（计划详情当前是单页滚动）~~ —— **已修**，见 §19。
- 拖出只会拆成新窗口，不能把新窗口的标签再拖回主窗口。

**收尾（2026-11-11）：** 标签栏 `⋯` 菜单提供「关闭其他 / 关闭全部」（概览固定保留，
有未保存修改时拒绝关闭）；把标签拖到正文区域会拆成独立窗口，副窗口共享同一
工作区服务且不覆盖主窗口的标签偏好。测试：
`close_other_and_close_all_keep_pinned_overview`、`tearing_off_a_tab_opens_a_second_window`。


---

## 18. PDF 阅读器优化（参考旧 Dioxus 实现）

旧 Dioxus 阅读器（`src/pdf/` + `src/ui/components/reader_panel.rs`）的几个设计值得
保留，本次先落地其中三个最直接影响体验的。

### 18.1 从旧实现吸收的设计

| 旧实现 | 为什么值得参考 | 本次是否落地 |
|---|---|---|
| `cached_page_png` / `save_page_png`：PNG 按页 + 缩放落盘，manifest 记录源文件 size/mtime，变化即整份作废；写入临时文件 + rename；上限 200 页 | 重开、翻回已读页、缩放后切回都不再重新渲染 PDF | ✅ 改为每材料目录、上限 120 页、按最久未用清理；`reader::page_cache` |
| 一个会话只打开一次 PDFium 文档 | 打开 800 页的书不便宜，新实现原先每翻一页都 `open()` 一次 | ✅ `reader::PdfCache`，同一材料复用 |
| `render_scale_for_page`：按页宽把渲染比例压到 `MAX_RENDER_WIDTH_PX` 以内 | 超大页面渲染 3x 位图没有收益，只吃内存 | ✅ `render_scale_for`：显示比例与渲染比例已拆分 |
| 连续滚动 + 页前缀高度、`scroll_to_page` / anchor 恢复 | 长文阅读更自然，缩放时保住阅读位置 | ✅ 连续滚动 + 缩放页内锚点 + 虚拟列表 |
| `reading_position::load`：每本书记住上次页 | 重开书直接回到上次位置 | ✅ 用 `ui.json` 的 `positions` 实现 |
| TOC：PDF 书签 + 标题检测 + 折叠状态 | 比只靠导入器章节更全 | 🟡 已加 PDF 书签回退；折叠状态未做 |
| 文字层 overlay / 分栏校准 / 扫描页 OCR 兜底 | 选中与公式识别的精度 | ✅ 自绘选区/分栏、文字层缓存已有；扫描页接 PaddleOCR（行级框 + 按行均分字符） |

### 18.2 本次落地的实现

- `reader::page_cache`：`<workspace>/.app/page-cache/<material>/p0007@s15.png`，
  `source.json` 记录 size/mtime；缓存命中直接解码 PNG，不再调用 PDFium 渲染。
- `reader::PdfCache`：`Arc<PdfDocument>` 按材料缓存；切换材料才重新打开。
- 翻页复用：同一材料、同一缩放下，窗口内已渲染的相邻页直接复用，只渲染新进入
  窗口的那一页（原先每翻一页重渲染 3 页）。
- `reading_positions`：翻页时写入 `ui.json`，重新从材料库打开该材料会回到上次页。
- **渲染/显示比例拆分**：`render_scale_for(page_width_pt, display_scale)` 把位图压到
  2400px 内（不低于 1x），页面尺寸与字形坐标仍按用户缩放计算，超大页不再生成巨图。
- **文字层几何缓存**：`p0007.chars.json` 缓存 PDF 点坐标（与缩放无关），命中时不再
  调 `page_text_chars`。
- **目录回退 PDF 书签**：`sections` 为空时用 `doc.bookmarks()` 生成大纲；层级缩进。
- **当前页对齐**：跳转/缩放/切标签后把滚动对齐到目标页；此前打开第 50 页会从第
  49 页顶部开始。
- **连续滚动**：整本书按 `pages.json` 的页面尺寸占位，滚动条从一开始就是真实长度；
  滚动时按可视范围 ±1 加载页面。当前页取视口中心所在页，目录高亮、页码、标签
  恢复位置都跟着它走。未加载页只保留尺寸与底色。
- **缩放页内锚点**：缩放前记录顶部页 + 页内比例，按页面高度前缀恢复视口。
- **目录折叠**：有子节点的条目可折叠；折叠只影响显示，点击标题仍然跳页。
- **虚拟列表**：阅读器只为可视范围创建页面 item，未加载页不再是普通占位 div。
  item 宽度取阅读区实测宽度，页面水平居中；页码索引与 item 索引一致，
  `scroll_to_item` 仍能直接跳页。
- **解码图片缓存**：最多 16 页已解码位图，磁盘缓存命中后不再重复 PNG 解码。
- **目录折叠持久化**：折叠节点按材料写入 `ui.json`。
- **扫描页 OCR**：当前页没有文字层时在加载线程跑 PaddleOCR（det/cls/rec），
  按归一化坐标缓存 `p0007.ocr.json`。只为当前页跑，相邻页等成为当前页再处理。
- **字符级位置（CTC 时序）**：rec 输出是 `T×C` logits，第 `t` 个 timestep 对应
  输入宽度的第 `t/T` 段，于是每个字符都带自己的 timestep 区间 → 映射回行裁剪图
  → 经 `DetBox` 姿态回到页面坐标，就是字符的真实横区间。零额外推理。
  两处实测坑：行裁剪图坐标在 cls 判 180°/行框有旋角时与阅读方向相反，空隙中点
  必须在**页面坐标**里补齐（否则框被压成零宽）；rec 单个 timestep 只有约 14px、
  比字形窄一半，不补空隙就得到「居中但只有半宽」的框。拿不到字符级对齐时
  `normalized_chars` 仍回退到按字数均分。
- **OCR 行几何与页块回填**：`page_line_boxes()` 输出页面 pt 坐标的行框（与
  `material::LineBox` 同构），阅读器首次 OCR 完就把该页文本写进 `document_blocks`、
  行几何写进 `SourceLocator::Pdf.lines`。扫描页从此可全文检索、命中能高亮、
  Agent 能读到并引用。只写 `content` 为空的页块，文字层绝不被覆盖；
  `document_blocks_fts_au` 触发器负责重建索引，Agent 侧零改动。
- **长目录默认折叠**：超过 12 项的目录首次打开只展开包含当前页的一级分支。
- **字符几何归渲染侧**（见 `docs/changes/2026-11-11-page-chars-cache.md`）：
  上一轮把字符盒塞进 `material::PageText`，于是它只在 OCR 分支有值；页块一旦被回填，
  `page_text` 走文字层分支返回空 chars，**扫描页重新打开就丢字符盒**（且
  `pNNNN.chars.json` 会被写入空数组并长期命中，所以是每次打开都发生）。
  修法是删而不是加：`PageText` 只描述「文本 + 行几何」，字符级几何回到页面缓存，
  由 `reader::ocr_page_chars`（缓存优先）提供给选区。一个数据一个拥有者。
- **OCR 加固**（三个独立小步，见 `docs/changes/2026-11-11-ocr-hardening.md`）：
  ① `chars_are_plausible` —— 字符框先自证合理（数量/单调/覆盖度/在行框内），
  不通过就丢弃、下游退回均分，把「映射错了」从静默变成可见；
  ② `replace_block_content(.., only_if_empty)` —— 「能不能覆盖已有文本」这条策略
  从 SQL 收口到调用方，storage 不再知道 OCR 这回事；
  ③ `MaterialService::page_text` —— 一页文本的**唯一**入口（文字层 → OCR → 空），
  OCR 以 `OcrPageProvider` 契约注入，material 不依赖模型运行时。阅读器与 Agent
  从此走同一条路，扫描页不再依赖「用户先打开过这一页」。

### 18.3 证据

扫描页 OCR 已用一个真实的扫描 fixture 验证（模型 `pp-ocr-v6-ch`）：

```
apps/desktop/tests/page_ocr_smoke.rs
  ✓ scanned_page_can_be_recognized_when_a_model_is_installed
    OCR: scanned fixture | Hello OCR 你好 123
```

首次识别约 18 秒（模型加载 + 推理），之后命中 `p0007.ocr.json` 直接复用。
应用内也验证过：导入 `tests/fixtures/sample-scanned.pdf` 后会生成
`.app/page-cache/<material>/p0001.ocr.json`。

```
apps/desktop/src/reader.rs
  ✓ png_roundtrips_and_scales_do_not_collide
  ✓ source_change_invalidates_the_whole_cache
  ✓ document_is_opened_once_per_material
  ✓ ocr_cache_roundtrips_chars_and_lines
  ✓ ocr_cache_with_old_layout_is_ignored
  ✓ ocr_cache_version_mismatch_is_ignored
  ✓ ocr_line_boxes_become_citable_line_boxes
apps/desktop/src/app/prefs.rs
  ✓ prefs_roundtrip_survive_reload（含 positions）
```

字符框精度与引用链路的证据（有模型时跑，无模型 skip）：

```
crates/page_ocr/src/lib.rs                 # 纯单元，不需要模型
  ✓ ctc_spans_record_timestep_ranges        # 字符 ↔ timestep 区间
  ✓ crop_span_to_page_inverts_crop_rotated  # 行裁剪图 ↔ 页面互逆
  ✓ char_boxes_stay_inside_a_level_line     # 窄字必须比宽字窄
  ✓ exact_char_boxes_replace_the_even_split
  ✓ line_boxes_carry_pt_geometry_in_reading_order
apps/desktop/tests/page_ocr_smoke.rs
  ✓ char_boxes_are_ink_aware_not_an_even_split   # 行内 max/min 宽度 > 1.5
  ✓ line_geometry_is_usable_for_citation
apps/desktop/tests/page_ocr_citation.rs
  ✓ ocr_of_a_scanned_page_becomes_searchable_and_citable
crates/storage/src/store.rs
  ✓ ocr_fills_only_empty_blocks_and_reindexes_search
crates/material/src/tests.rs
  ✓ ocr_backfill_makes_a_scanned_page_searchable_and_citable
  ✓ ocr_backfill_never_overwrites_a_text_layer
  ✓ page_text_prefers_the_text_layer_without_calling_ocr
  ✓ page_text_falls_back_to_ocr_and_backfills_the_block
crates/page_ocr/src/lib.rs
  ✓ implausible_char_boxes_are_rejected
apps/desktop/src/reader.rs
  ✓ cached_ocr_geometry_comes_back_without_a_model（回归：回填后字符盒仍在）
crates/storage/src/store.rs
  ✓ replace_block_content_honours_the_only_if_empty_flag
apps/desktop/src/reader.rs
  ✓ reader_provider_turns_a_scanned_page_into_page_text
```

**文字层健康度实测**（`apps/desktop/tests/text_layer_probe.rs`，手动跑）：本机
12 本出版商 PDF（Springer / Morgan Kaufmann / Prentice Hall 等，共 ~5000 页）
`U+FFFD` 占比 **0.000%**、私用区 0.000–0.004%；中文《线性代数与几何》412 页
**100% 无文字层**（整本扫描），现有「字符为空才 OCR」的触发条件正好覆盖它。
也就是说：**「文字层看起来有、其实没法用」这个假设在样本里没出现**，所以不做
文字层可用性判定——没有证据支撑的阈值只会是负债。

实测（`sample-scanned.pdf` 第 1 页，`pp-ocr-v6-ch`）：标题行字符框宽度
0.0167–0.0333（均分算法下恒等），相邻框连续、行内 x 单调、全部含于行框；
单页耗时与改动前同一量级（推理次数不变，只多一趟 argmax 里顺手记录区间）。

### 18.4 下一步（按收益排序）

1. **OCR 文字准确率**：字符级**位置**已落地（CTC 时序），但识别文字本身还没做
   置信度过滤——CTC 每步的最大概率没有保留，低置信度的垃圾行会原样写进页块。
   下一步：算逐字符/整行置信度、按阈值丢弃垃圾行、全角半角与空白归一化。
   词级框、竖排也未做（当前按行处理）。
2. **OCR 配置入口**：模型目录仍靠约定路径；设置页没有「选择页面 OCR 模型」。
3. **宽度变化时的滚动锚点**：纵向位置只依赖页高与缩放，宽度变化不影响页码；
   但若未来加入「适宽」模式，需要重新处理。

---

## 19. UI 重构 Phase 4 执行记录（学习计划工作区）

前三个阶段说的是「读得到（材料）→ 改得对（知识）→ 记得住（学习者）」；这一个
阶段补的是**「知道下一步做什么」**。

### 19.1 为什么不是简单搬家

旧视图把「知识范围 / 临时笔记 / 材料 / 会话」四张卡片堆在阶段树之前，打开计划
先读一屏参考资料，才看到任务。而 storage 早就提供了「现在能做哪些」的答案
（`Store::actionable_tasks`），UI 从没用过。

### 19.2 已落地

| 项 | 内容 | 证据 |
|---|---|---|
| 页面迁出 | 学习页由 `pages/learning.rs` 渲染，`shell/mod.rs` 不再调 monolith | `pages::learning::render` |
| 三栏布局 | 左 264px 计划列表 + 目标输入/生成；中间任务主线；右侧 300px 上下文栏 | `plan_pane` / `mainline` / `context_rail` |
| 「下一步」置顶 | 最多 3 条 `actionable_tasks`，可直接开始会话 | `next_up`；`plan_next` 字段 |
| 任务主线 | 阶段分组 + 任务行（类型、预估、前置数）+ 二值勾选 | `stage_block` / `task_row` |
| 上下文子页 | 知识 / 材料 / 笔记 / 会话，默认收起 | `knowledge_panel` / `materials_panel` / `notes_panel` / `sessions_panel` |
| 会话绑定任务 | 任务行「开始」→ `start_session(plan_id, Some(task_id))`；历史显示任务名 | `start_session_on`、`task_title` |
| 计划状态 | 启动 / 暂停 / 继续 / 归档 / 删除（两次点击） | `status_actions`、`set_plan_status`、`confirm_plan_delete` |
| 子页签持久化 | `PlanSub` + `DocTab.plan_sub` + `TabPref.sub`；上下文栏展开状态进 `UiPrefs.plan_context` | `shell/mod.rs` 的 `sync_active_tab` / `apply_tab` / `restore_tabs` |
| 旧渲染删除 | `learning_view` / `learning_list` / `learning_detail` + 四段 section 共约 800 行移除，handler 保留 | — |

### 19.3 明确未做

- **依赖门禁与任务三态**（`InProgress` / `Skipped` / `Pending`）：`set_task_status` 仍不做门禁，
  UI 保持二值勾选；被阻塞的任务只显示「前置 N 项」，不显示是哪几项。
- **阶段/任务手工增删改**：仍只由 Agent 计划生成写入（`Store::add_stage` / `add_task`）。
- **任务级时间统计**：会话已带 `task_id`，但没有按任务汇总用时。
- **「下一步」跨计划**：只覆盖打开的计划，概览页另有自己的推荐。

### 19.4 验收证据

```
apps/desktop/src/app/mod.rs
  ✓ learning_page_renders_three_columns_and_headers
  ✓ next_tasks_track_plan_progress
  ✓ session_records_the_task_it_started_from
  ✓ plan_can_be_paused_archived_and_deleted
  ✓ plan_sub_tab_survives_a_new_window
apps/desktop/src/app/prefs.rs
  ✓ prefs_roundtrip_survive_reload（含 plan_context）
```

`cargo test -p ueberneon-desktop`：62 单元 + 13 集成全通过。

---

## 20. UI 重构 Phase 5 执行记录（提案中心）

前四个阶段覆盖了「读得到（材料）→ 改得对（知识）→ 记得住（学习者）→ 知道下一步
做什么（计划）」。这一阶段补的是**「凭什么同意」**。

### 20.1 为什么不是简单搬家

提案是 Agent 与用户之间唯一的一道闸门，而旧视图只呈现了四分之一的信息：

| 已有数据 | 旧 UI |
|---|---|
| `payload.evidence`（材料 + 页码 + 章节） | 从不渲染 |
| `derivations[].steps[].verdict / verdict_detail` | 只有段级状态 |
| `payload.misconceptions / conflicts / open_questions` | 只有条数 |
| `reviewed_at`、`error`（冲突原因） | 从不渲染 |
| `status = rejected / conflict / reverted` | 渲染只过滤 `pending` 与 `applied` |

`reload_proposals` 一直读的是**全量** `proposals(false)`，三种状态就在内存里，
只是没画出来。`ProposalStatus::Approved` 没有任何代码写入（`apply_proposal` 直接
pending → applied），所以原型里的 "Approved" 页签在这份实现里永远是空的 —— 不设。

### 20.2 已落地

| 项 | 内容 | 证据 |
|---|---|---|
| 页面迁出 | 提案页由 `pages/proposals.rs` 渲染，`shell/mod.rs` 不再调 monolith | `pages::proposals::render` |
| 三栏布局 | 左 264px 提案列表 + 状态页签；中间改动与验证；右侧 300px 依据栏（可收起） | `list_pane` / `detail` / `evidence_rail` |
| 状态筛选 | 待审 / 已应用 / 已拒绝 / 冲突·回退，计数与列表同源 | `ProposalSub`、`filter_tab`；`proposal_center_lists_every_status_with_counts` |
| 冲突不可应用 | 说明原因，不给应用按钮 | `action_bar`；`conflict` 由 `Store::apply_proposal` 的 `is_stale` 写入 |
| 依据可跳转 | `payload.evidence` → `p.N` + 章节，点击走 `open_evidence` 跳原文页 | `evidence_rail`、`EvidenceItem`；`evidence_in_a_proposal_opens_the_material_page` |
| 推导步骤级 | 每段推导可展开到步骤：断言 / 规则 / verdict / 证伪理由 | `derivations`、`step_row`；`derivation_steps_expand_to_step_level_verdicts` |
| 明细条目化 | 误区 / 材料间分歧 / 待确认问题列出具体条目 | `notes_section`、`string_list` |
| 已处理可回看 | 非待审提案显示它当时建议的正文（不再与当前页面比对） | `content` |
| 持久化 | `ProposalSub` → `DocTab.proposal_sub` / `TabPref.sub`；依据栏 → `UiPrefs.proposal_context` | `sync_active_tab` / `apply_tab` / `restore_tabs`；`proposal_filter_survives_a_new_window` |
| 选中项跟随筛选 | 应用/拒绝/切页签后回退到当前筛选的第一条 | `ensure_proposal_selection` |
| 旧渲染删除 | `proposals_view` / `proposal_diff_view` 约 400 行移除，handler 保留 | — |

### 20.3 顺手修掉的启动缺口

构造函数只调了 `reload` / `reload_materials` / `reload_pending_relations` / `reload_plans`，
**没有读提案**。于是重启后导航徽标的待审数量恒为 0、提案页列表为空，直到手动点「刷新」。
现在 `WorkspaceView::new` 会调 `reload_proposals`。

### 20.4 明确未做

- **暂缓（Defer）**：原型里有，需要新状态 + migration，本次不动 schema。
- **批量接受 / 拒绝**：一次误点会一次性写入多条正式知识，风险不对称。
- **合并候选知识与关系审核**：两者数据源是 `knowledge_candidates` / `knowledge_relations`，
  与 `change_proposals` 是两套东西（`AGENTS.md` §2.1），仍留在知识空间子页。
- **提案对比 / 合并 / 评论**、提案全文搜索。
- **`Approved` 状态**：没有写入方，不设页签。

### 20.5 验收证据

```
apps/desktop/src/app/mod.rs
  ✓ proposal_center_renders_three_columns_and_headers
  ✓ proposal_center_lists_every_status_with_counts
  ✓ evidence_in_a_proposal_opens_the_material_page
  ✓ derivation_steps_expand_to_step_level_verdicts
  ✓ proposal_filter_survives_a_new_window
  ✓ proposals_show_a_diff_and_can_be_undone（原有，改为按 id 选中 + 真渲染）
apps/desktop/src/app/prefs.rs
  ✓ prefs_roundtrip_survive_reload（含 proposal_context）
```

`cargo test -p ueberneon-desktop`：72 单元 + 16 集成全通过（另有 2 个 ignored：手动诊断用例）。

---

## 21. 模型配置（2026-11-12）

最初只有环境变量 `UEBERNEON_LLM_API_KEY`，而 `LlmConfig` 住在 `crates/agent/src/scan.rs`——
那个 crate 却从未用过它。三轮演化：

1. **v1**：一套 `base_url/model/api_key` 落到 `~/.ueberneon/llm.json`，设置页可填可测；
2. **v2**：多 provider + 两档用途（chat/extract）；
3. **v3（当前）**：**provider → model → 任务路由** 三层。模型成为独立实体；
   任务路由是**三档**（对话 / 后台抽取 / 翻译），各自下拉选一个模型，阅读器选区翻译用第三档。
   设置页没有「保存」按钮——每次改动立刻落盘。
   测试连接改成先 `GET /models`（**不生成 token**），只有网关不支持它时才退到 1 token 探测。

### 21.1 已落地

| 层 | 内容 | 证据 |
|---|---|---|
| 三层数据模型 | `providers[]` + `models[]`（能力标签）+ `tasks{fast,advanced}` | `model.rs::{Provider,Model,TaskRoute,ModelSettings}` |
| 迁移 | v1 扁平 / v2 `providers+routes` 读盘时迁成 v3；**读不改文件** | `migrate_v1` / `migrate_v2`；`v1_migrates_*`、`v2_migrates_*` |
| 形状判别 | 先认 `models`/`tasks`，再认 `providers`/`routes`，最后扁平三键 | `read_settings`；`saved_v3_file_is_not_read_as_v2` |
| 解析 | 按档解析；主模型要 `chat`、翻译要 `translation`；协议未实现/停用/缺 key 各有具体原因 | `resolve_task`、`resolve_translation`；`capability_mismatch_is_reported`、`disabled_task_is_reported_not_routed` |
| 动作分流 | `level_for(LlmAction)`：ask→Fast，scan/deepen/plan/deep_curate→Advanced | `level_for_action_maps_each_workflow` |
| 校验与级联 | 至少一个可用 provider、至少一档 enabled 且有主模型；删 provider 连带模型与任务引用 | `validate`、`Draft::{remove_provider,remove_model}` |
| 0 token 测试连接 | 先 `GET /models`；404/405/501 才退化到 1 token；401/403 直接报鉴权失败 | `verify` / `verify_step`；三条单测 |
| 模型列表 | `GET /models`（协议细节在 `src/llm`），最多显示 50 个 | `llm::list_models`、`parse_models`、`cap_models` |
| 设置页 | 三个页签 + 卡片 + 覆盖层编辑（遮罩 + 居中卡片） | `pages/settings.rs::{providers_tab,models_tab,routing_tab,editor_overlay}` |
| 选区翻译 | 用任务路由的翻译模型（Fast 优先），结果就地显示；没配就如实报 | `translate_selection`；`translation_without_a_translation_model_reports_it` |
| 密钥 | 手写 `Debug` 打码、文件 0600、只在新建目录时 0700、输入框不回填明文 | `debug_redacts_the_key`、`saving_draft_writes_v3_and_stays_0600` |

### 21.2 明确未做

- embedding / reranking 的消费者（标签可标，但没有检索/重排会用到）。
- 按问题复杂度在 Fast/Advanced 之间自动分流。
- provider 级自定义模型列表端点；Keychain；文件监听与跨窗口广播。
- page-OCR / 公式 OCR 的模型目录入口（`prd-v1-alignment.md` UI-5-A 的未做项）。

### 21.3 验收证据

```
apps/desktop/src/app/model.rs（40 条）
  ✓ env_only_matches_today / unset_environment_is_unconfigured_not_an_error
  ✓ v1_migrates_to_provider_model_and_both_tasks / v2_migrates_routes_to_models_and_tasks
  ✓ saved_v3_file_is_not_read_as_v2 / empty_v2_file_falls_back_to_environment
  ✓ incomplete_v1_file_reports_all_missing_fields_and_keeps_a_draft
  ✓ corrupt_file_is_reported_and_does_not_fall_back_to_env
  ✓ tasks_resolve_independently / level_for_action_maps_each_workflow
  ✓ disabled_task_is_reported_not_routed / missing_primary_is_not_filled_from_the_other_task
  ✓ unknown_model_or_provider_is_reported / provider_without_key_or_with_unimplemented_protocol_is_unusable
  ✓ capability_mismatch_is_reported / translation_prefers_fast_then_falls_back_to_advanced
  ✓ validate_rejects_empty_providers_and_unrouted_tasks / validate_allows_a_single_task_level
  ✓ deleting_a_provider_cascades_models_and_task_refs / deleting_a_model_clears_task_refs
  ✓ ignored_env_vars_listed_for_every_task_when_the_file_wins / saved_notice_names_the_task_that_lost_its_env
  ✓ saving_draft_writes_v3_and_stays_0600 / save_failure_leaves_the_original_intact_*
  ✓ verify_step_returns_models_count_on_success / verify_step_falls_back_only_for_404_405_501
  ✓ verify_step_reports_auth_failure_without_fallback / probe_text_*
apps/desktop/src/app/mod.rs（ui_tests）
  ✓ provider_editor_round_trips / task_switch_persists_and_survives_reload
  ✓ entering_settings_refills_both_purposes / saving_persists_the_draft_as_v3
  ✓ provider_crud_and_task_switch_keep_the_draft_consistent
  ✓ translation_without_a_translation_model_reports_it
src/llm/src/openai/mod.rs
  ✓ parse_models_reads_standard_shape / parse_models_accepts_an_empty_list / parse_models_rejects_non_list
```

`cargo test -p ueberneon-desktop`：120 单元 + 16 集成通过；`cargo test -p llm`：11 通过。
真实连通性（401 / 超时 / 拉列表 / 两档分开 / 翻译观感）仍需按变更文档 §10 手动跑一遍。
