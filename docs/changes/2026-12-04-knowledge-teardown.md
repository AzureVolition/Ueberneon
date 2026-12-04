# 拆掉自动抽取管线：候选知识、扫描、深度整理

- 分支：`agent/ui-refactor`
- 日期：2026-12-04
- 状态：**计划，待用户确认**
- 上游决定：`docs/decisions/0009-knowledge-grows-in-conversation.md`

## 0. 一句话

知识只从被问过的地方长出来。把"自动扫描出一批候选概念"这条管线整条拆掉，
概念状态收成 `修改中` / `已保存` 两值。

## 1. 目标与验收标准

| 验收项 | 判定 | 证法 |
|---|---|---|
| 候选整个概念消失 | `rg "Candidate\|candidate" crates apps` 只剩"候选材料"（检索上下文）与迁移历史 | `rg` 检查 + 下面 §5 的白名单 |
| 概念状态两值 | `ConceptStatus` 只有 `Editing` / `Saved`;`Deprecated` 不存在 | 枚举定义 + `rg Deprecated` 零命中 |
| 依据不再是闸门 | `promote` / `set_concept_status` 不再因"依据为 0"拒绝 | `concept_starts_editing_and_is_never_gated_by_evidence` |
| 界面没有扫描入口 | 材料页与知识页没有「扫描概念」按钮,导航没有「候选知识」 | 走查 + `rg 扫描概念` 零命中 |
| 旧数据不迁移 | 新 migration drop `knowledge_candidates` 及两张候选关系表 | `migrations_drop_the_candidate_tables` |
| 导入后知识库是空的 | 导入一本 PDF,知识列表为 0 条,直到有人创建 | 走查（用户） |

## 2. 范围 / 非目标

**范围内**(删除类改动,不新增功能):

- `crates/agent/src/scan.rs`(846 行)、`deepen.rs`(946 行)、`deep.rs`(1068 行)
- `crates/domain/src/lib.rs`:`CandidateStatus`(`:339`)、`CandidateType`(`:350`)、
  `KnowledgeCandidate`(`:360`)、`ConceptStatus` 三值改两值(`:23`)
- `crates/storage/src/store.rs`:12 个候选方法(见 §4.2)
- `crates/knowledge/src/lib.rs`、`crates/agent/src/lib.rs` 里的候选入口
- `apps/desktop`:扫描按钮(`knowledge.rs:306`)、候选子页(`CenterPane::Candidates`)、
  导航条目(`navigation.rs:44`)、`start_scan`
- 新 migration:drop 三张表 + 归一化 `concepts.status`
- 文档:`GLOSSARY.md`(已改)、`AGENTS.md §2.1 / §2.4`、`docs/capabilities.md` 三行

**非目标**:

- **不做知识页的布局重构。** 这次只删到能编译、把状态词换成「修改中 / 已保存」。
- **不动提案体系。** `change_proposals` 与它的审批流程原样保留——它管的是"改已保存的知识"。
- **不保留"深度整理"。** `deep_curate` / `deepen_concept` 一起删；要回来另开票
  （`0009` §未决）。
- **不回填历史。** 扫描成果按用户决定直接丢(`R3 = b`)。
- 不改阅读窗口、不改材料库布局、不动外壳(外壳是下一张票)。

## 3. 现状(`rg` 核过,行号为 `eeb5b6c`)

1. 候选表:`migrations/0001_init.sql:162`(`knowledge_candidates`)、
   同文件 `:178-179`(候选关系表两列外键)、`migrations/0007_learning_space.sql:82`
   (学习计划里还引用了 `candidate_id`)。
2. 领域类型:`crates/domain/src/lib.rs:339`(`CandidateStatus`,三值)、
   `:350`(`CandidateType`)、`:360`(`KnowledgeCandidate`)。
3. 概念状态:`crates/domain/src/lib.rs:23`(`Provisional / Active / Deprecated`),
   界面取色在 `apps/desktop/src/app/knowledge.rs:48-52`(暂定用 `warning` 琥珀,
   正式用 `accent`;注意 `warning` 与学习者的琥珀同族)。
4. 存储层 12 个候选方法:`store.rs:3917`(`upsert_candidate`)、`:4024`(`get_candidate`)、
   `:4038`(`set_candidate_status`)、`:4058`(`candidate_count`)、`:4069`(`list_candidates`)、
   `:4114`(`add_candidate_evidence`)、`:4129`(`candidate_evidence_pages`)、
   `:4285`(`add_candidate_relation`)、`:4317`(`candidate_relations`)、
   `:4345`(`find_candidate_by_title`)、`:5352`(`propose_concept_from_candidate`)、
   `:368`(`copy_candidate_evidence`)。
5. Agent 侧:`scan.rs`(Level 1)、`deepen.rs`(Level 2)、`deep.rs`(`deep_curate`,
   `:535`);三级介入策略 `crates/agent/src/lib.rs:95`(`InterventionLevel`)、
   `:119`(`decide`)。
6. UI 入口:`apps/desktop/src/app/knowledge.rs:306-313`(扫描按钮)、
   `apps/desktop/src/app/shell/navigation.rs:44`(`"候选知识"`)、
   `apps/desktop/src/app/mod.rs:29`(`use ueberneon_agent::scan`)。
7. 文档:`AGENTS.md:256-261`(权限表与"候选与提案是两套东西")、
   `AGENTS.md:287`(§2.4 六阶段与"导入阶段只做自动抽取…候选知识")、
   `docs/capabilities.md:112`(候选知识低摩擦生成)、`:134`(Agent 只写候选与提案)。

## 4. 计划步骤(每步一个 commit)

### 4.1 先改模型,再删代码

| # | 步骤 | 提交信息 |
|---|---|---|
| 1 | 本文件 + `GLOSSARY.md` + ADR 0009 | `docs(domain): 知识在对话里生长` |
| 2 | `ConceptStatus` 三值 → 两值(`Editing` / `Saved`),去掉依据闸门 | `refactor(domain): 概念状态收成两值` |
| 3 | 迁移:drop 三张候选表 + `concepts.status` 归一(`active`→`saved`、`provisional`→`editing`、`deprecated`→删行或归 `saved`) | `schema: 删除候选表` |
| 4 | 删 store 的 12 个候选方法 | `refactor(storage): 删候选仓储` |
| 5 | 删 `scan.rs` / `deepen.rs` / `deep.rs` / `InterventionLevel` | `refactor(agent): 删抽取管线` |
| 6 | 删 UI:扫描按钮、候选子页、导航条目、`start_scan` | `refactor(desktop): 删候选入口` |
| 7 | 文档:`AGENTS.md §2.1/§2.4`、`capabilities.md` 三行 | `docs: 候选下线` |

### 4.2 顺序上的硬约束

- 步骤 2 必须在 3 之前:迁移要写「provisional → editing」,枚举得先有这个名字。
- 步骤 4、5、6 必须在 3 之后:表没了之后,编译期就会把所有调用点顶出来。
- 步骤 6 之后 `apps/desktop/src/app/ui_tests.rs` 里 62 处涉及候选/页面的断言要一并改
  (不是放宽,是把契约改成"没有候选这回事")。

## 5. `Candidate` 一词的白名单

删完之后 `rg -i candidate` 仍应出现的只有三类,写下来免得下一个人以为删漏了:

1. **候选材料**(`ContextEntry` 里的检索命中)——这和知识候选是两回事,它是一次检索的
   上下文片段。改名留给以后的术语清理,本次不动。
2. **迁移历史**(`migrations/0001_init.sql` 等)——迁移只追加,历史文件不回头改。
3. **`docs/archive/`、`docs/changes/`、`docs/reviews/`** 里的历史文档。

## 6. 风险与回滚

| 风险 | 处理 |
|---|---|
| drop 三张表不可逆 | 迁移文件里先 `CREATE TABLE ..._backup AS SELECT`,再 drop;留一代备份表,下个版本再删 |
| `concepts.status` 归一化写错导致丢了"暂定"信息 | 归一前用一条 SELECT 数一遍三种状态各多少行,写进迁移注释 |
| `deprecated` 概念归到哪里 | 归 `saved`(它曾经是正式知识),不删行——删行等于替用户删知识 |
| 学习计划引用了 `candidate_id` | `0007` 的列在 `plan_*` 表里;若真有行引用,置 NULL 而不是删计划行 |
| 删 2860 行 agent 代码后有孤儿 helper | `cargo check --workspace` + `rg` 死代码检查,编译期会报 |

## 7. 验证命令

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-refactor

cargo fmt -p ueberneon-domain -p ueberneon-storage -p ueberneon-agent -p ueberneon-desktop
cargo check --workspace
cargo test  --workspace
cargo test  -p ueberneon-desktop --test capabilities_evidence
cargo test  -p ueberneon-desktop --test docs_hygiene

# 候选清零(期望:只剩白名单三类)
rg -i "candidate" crates apps --type rust | wc -l
rg -n "Deprecated" crates apps --type rust
```

人工验收(只有用户能做):

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-refactor
scripts/dev-desktop.sh
```

看两处:①导入一本 PDF 之后知识列表是空的、没有「扫描概念」按钮;②概念只有「修改中 /
已保存」两种字。

## 8. 需要用户拍板

1. **`deprecated` 概念归到 `saved` 还是删行？** 我建议归 `saved`——库里可能真有用户标过
   "废弃"的概念，删行等于替人删知识。
2. **`候选材料`（检索上下文）要不要一起改名？** 它和知识候选同名但不同物。我建议本次
   不动，等外壳定稿后做一次术语清理。

## 9. 进度与偏差（实现后回写）

### 9.1 commit 列表

| commit | 内容 |
|---|---|
| `296d941` | `docs(domain)`：GLOSSARY + ADR 0009 + 本文件 |
| `1e34bcf` | `refactor(domain)`：ConceptStatus 两值，去掉依据闸门（计划步骤 2） |
| `8a3c2fd` | `refactor`：拆掉自动抽取管线（计划步骤 3–7 合并） |

### 9.2 偏离计划的五处

1. **步骤 3–7 合成一个 commit。** 删 `scan.rs` 会同时打断 store、knowledge、desktop
   三处调用点；迁移 drop 表又会打断所有候选测试。任何中间态都编译不过，
   而「HEAD 必须可编译」优先于「一步一个 commit」。
2. **`plan_knowledge` 要重建，不只是置 NULL。** 原计划写的是"把 candidate_id 置 NULL"，
   实际上外键指向被删的表之后，任何对 `plan_knowledge` 的 INSERT/DELETE 都报
   `no such table: main.knowledge_candidates`。迁移里改成建新表、复制、改名，
   列本身也去掉（`concepts(id)` 变成 NOT NULL）。
3. **`apply_create_concept_proposal` 重写了**，不再依赖候选：标题、描述、正文都从
   提案 payload 取，同名概念复用，页面没有就新写一份。原实现要读候选行。
4. **`verify_flow.rs` 整个删除。** 它测的是"深度整理产出的推导能被 SymPy 验"，
   生产者删掉后没有端到端路径；verifier 本身仍由 `crates/verify` 的测试守着。
   `capabilities.md` 的推导验证那行从 `半通` 改成 `偏移`，写清"没有生产者"。
5. **`CodeStatus` 的 `deprecated` 归 `saved`**（用户 R3=b 指数据删除，但概念行不删）。
   迁移里用一条 SELECT 之外的 UPDATE 一次性归一，旧库里三种值都能读。

### 9.3 验证结果

- `cargo test --workspace`：**658 passed / 0 failed / 3 ignored**
- `cargo check --workspace`：零 warning
- `capabilities_evidence`：12 行改完通过（4 行改成 `不存在` 并写明是被有意删掉的）
- 删除 5420 行、新增 125 行

### 9.4 仍未做

- 知识页的布局重构（本次只删到能编译 + 状态词换掉）。
- 对话里"创建 / 一起编辑概念"的工具链：`AGENTS.md §2.1` 已经允许 Agent 创建修改中的
  概念，但**还没有对应的 Agent 工具**。这是下一张票（知识在对话里生长的实现部分）。
- `Candidate` 一词在「候选材料」（检索上下文）里仍然存在，按用户决定本次不动。
