# A1 概念的依据与状态闸门

日期：2026-11-13
分支：`agent/we-a1`
ticket：`docs/wayfinder/tickets/WE-A1-concept-evidence.md`
来源决策：`docs/decisions/0001-need-review.md` §2.1（依据链）、`0002-refactor.md` §1-A

## 0. 现状（每句都带 `path:line`，写入前已 `rg` 核过）

| 事实 | 证据 |
|---|---|
| 新建概念写死正式态 | `crates/storage/src/store.rs:221` → `create_concept_full(..., ConceptStatus::Active)` |
| 概念状态三值已存在（暂定 / 正式 / 废弃） | `crates/domain/src/lib.rs:23-27` |
| **概念没有依据表**；依据只挂在候选与关系上 | `migrations/0001_init.sql:186`（`candidate_evidence`）、`migrations/0002_prd_alignment.sql:19`（`knowledge_relation_evidence`） |
| 转正式的服务接口**已有**，但没有依据检查 | `crates/knowledge/src/lib.rs:63`、`:233`（`set_concept_status`） |
| 候选晋升时直接写 `'active'`，且**不复制**候选证据 | `crates/storage/src/store.rs:4442` |
| 概念状态在界面上**完全不可见** | `apps/desktop/src/app/pages/knowledge.rs`、`pages/learner.rs` 里 `ConceptStatus`/`provisional` 零命中 |
| 迁移靠数组登记，新文件必须加进去 | `crates/storage/src/lib.rs:26` 起的 `include_str!` 列表 |
| 库里存量概念已清空（上次删掉了测试留下那条） | `concepts` 表 0 行，无需回填 |

## 1. 目标与验收

**目标**：让"正式概念必须有依据"从一句话变成可点的路径，且**不联网**（网页获取在 A2）。

验收（可点）：

```
建概念 → 状态显示「暂定 · 0 条依据」→ 转正式按钮不可点并说明原因
      → （晋升一个带证据的候选后）依据变成 1 条 → 可以转正式 → 变成「正式」
```

验收（可测）：

- [x] 新库迁移后存在 `concept_evidence` 表且外键指向 `concepts` / `document_blocks`
      （`migrations_apply_on_fresh_db` 的表清单已加；`deleting_a_concept_takes_its_evidence_with_it` 守 CASCADE）
- [x] `create_concept` 默认 `provisional`；`create_concept_full` 显式传状态的行为不变（`new_concepts_start_provisional`）
- [x] `promote_concept` 在 0 条依据时报错且状态不变；有 ≥1 条时转 `active`
      （`promoting_without_evidence_is_refused` / `promoting_with_evidence_switches_to_active`）
- [x] 晋升候选时 `candidate_evidence` 被复制成 `concept_evidence`
      （`promoting_a_candidate_copies_evidence_and_stays_provisional`）
- [x] `concept_evidence.block_id` 指向不存在的 block 时被外键拒绝（`concept_evidence_rejects_an_unknown_block`）

## 2. 范围 / 非目标

**做**：迁移、默认状态、依据写入与读取、转正式闸门、晋升时复制证据、状态与依据数在界面可见。

**不做**（各有归属）：

- 网页获取（A2）、正文 `[n]` 渲染（A3）、逃生口与解析器收口点（A4）
- 提案模型（B）、对话层（C）、布局与权限（D）
- **不做"手动从材料里挑一段挂到概念"的完整界面**：A1 只提供 service API
  `add_concept_evidence`，让晋升路径与测试能用；挑段落的交互放到 A2（那时才有"按需取依据"的入口，
  两个入口应当一起做）

## 3. 计划步骤

1. `migrations/0011_concept_evidence.sql`：

   ```sql
   CREATE TABLE IF NOT EXISTS concept_evidence (
       concept_id TEXT NOT NULL REFERENCES concepts(id) ON DELETE CASCADE,
       block_id   TEXT NOT NULL REFERENCES document_blocks(id),
       created_at TEXT NOT NULL,
       PRIMARY KEY (concept_id, block_id)
   );
   CREATE INDEX IF NOT EXISTS idx_concept_evidence_block ON concept_evidence(block_id);
   ```

   登记进 `crates/storage/src/lib.rs` 的迁移数组（`0001` 起的那份列表）。

2. `Store::create_concept` 默认状态改 `Provisional`（`store.rs:215-222`）；
   其余显式传状态的调用点不动。

3. `Store` 增三个方法：`add_concept_evidence(concept_id, block_id)`、
   `concept_evidence(concept_id) -> Vec<KnowledgeBlockRef>`（带材料与页码，供界面用）、
   `promote_concept_if_evidenced(concept_id)`（**一个事务里**先数依据再改状态）。

4. `KnowledgeService` 暴露 `add_concept_evidence` / `promote_concept`；
   `promote_concept` 的文档注释写明"人工动作，不供 Agent 调用"。

5. 晋升路径（`store.rs:4365` 的 `apply_create_concept_proposal`）：概念新建成 `provisional`，
   并把该候选的 `candidate_evidence` 复制进 `concept_evidence`。

6. 界面：
   - 概念列表每行：状态徽标（暂定 / 正式 / 废弃）+ 「N 条依据」
   - 行级菜单浮层（右键与「⋯」两个触发器同一份菜单）：含「转正式」，0 条依据时置灰并说明原因
   - 概念详情：依据列表（材料标题 + 页码 + 原文片段），点击跳材料（复用 `jump_to_page`）

## 4. 涉及文件

- `migrations/0011_concept_evidence.sql`（新）
- `crates/storage/src/lib.rs`（迁移数组）、`crates/storage/src/store.rs`（默认状态、三个方法、晋升复制）
- `crates/knowledge/src/lib.rs`（服务接口）
- `apps/desktop/src/app/pages/knowledge.rs`（状态徽标、依据数、转正式按钮、依据列表）
- 测试：`crates/storage/src/lib.rs`（迁移与外键）、`crates/storage/src/store.rs` 或
  `crates/knowledge/src/lib.rs`（默认状态与闸门）、`apps/desktop/src/app/mod.rs` 的 ui_tests（点击路径）

## 5. 风险 / 回滚

| 风险 | 应对 |
|---|---|
| 默认状态改动打破既有测试（有测试断言新建即 `active`） | 已定位：`crates/knowledge/src/lib.rs:491` 断言晋升后为 `Active`（那是晋升路径，A1 里晋升仍应产出**暂定**，该断言需改成 `Provisional`）；`knowledge/lib.rs:293` 是显式设 Active，不受影响；`apps/desktop/tests/phase3_import.rs:535` 只是引用枚举，不受影响 |
| 晋升路径改状态后，既有"导入即可用"的流程变慢（多一步人工转正式） | 这是本次要的行为，但要在两个既有测试里同步语义：`promote_creates_concept_page_and_records_source_pages` 与 `promote_matched_candidate_reuses_existing_concept` |
| 依据列表的"原文片段"需要 `document_blocks.content`，扫描件为 NULL | 已定（`docs/decisions/0001` D10b）：`content` 为空时显示「页级依据（原文未解析）」，不装作有原文 |
| 迁移不可回退 | 表是纯追加（新表 + 索引），回滚只需 revert 代码；库里多一张空表不碍事 |

## 6. 验证命令

```bash
cargo test -p ueberneon-storage
cargo test -p ueberneon-knowledge
cargo test -p ueberneon-desktop
```

手动（两行，别写成一整行——终端会折行）：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/we-a1
scripts/dev-desktop.sh
```

## 7. 已拍板（2026-11-13）

1. **「转正式」从行级菜单进入**：概念列表每一行有状态徽标；右键或行尾「⋯」打开同一份菜单，
   菜单里含「转正式」。这是 spec §5「界面通用能力」的落地：右键不可发现，按钮可发现
2. **晋升后的概念是暂定**：依据已从候选复制过来，但"这个候选值得成为正式知识"仍需人点一次
3. **点依据跳材料对应页**：复用 `jump_to_page`

## 8. 实现顺序（小步提交）

1. `test(storage): 概念依据表与状态闸门的失败测试`（先看它红）
2. `feat(storage): 0011 迁移 + 依据读写 + 转正式闸门 + 独立晋升默认暂定`
3. `feat(knowledge): 服务层暴露依据与转正式（人工动作）`
4. `feat(desktop): 状态徽标、依据数、行级菜单与转正式`
5. `test(desktop): 点击路径`（能测的部分；菜单交互留给手动验证）

## 9. 收尾（2026-11-13）

### 实际改动

- `migrations/0011_concept_evidence.sql` + `crates/storage/src/lib.rs`（迁移数组）
- `crates/storage/src/store.rs`：两条默认状态路径改暂定、`add_concept_evidence` /
  `concept_evidence` / `concept_evidence_counts` / `promote_concept_if_evidenced` /
  `copy_candidate_evidence`、晋升复制依据
- `crates/knowledge/src/lib.rs`：服务层四个方法 + `set_concept_status` 的用途注释
- `apps/desktop/src/app/mod.rs`：行内状态徽标与「依据 N」、行级菜单（`open_row_menu` /
  `promote_concept_at`）、详情依据列表的数据加载
- `apps/desktop/src/app/pages/knowledge.rs`：详情头状态徽标 + 依据列表（点一条跳材料）

### 测试结果

`cargo test -p ueberneon-storage`（80）、`-p ueberneon-knowledge`（20）、
`-p ueberneon-desktop`（128 + 集成测试）全绿。新增 8 条测试，其中 3 条做过反向验证
（去掉依据计数检查 / 用 `selected` 代替行索引 / 菜单不切选中 → 各自变红）。

### 偏差（回写）

| # | 偏差 | 原因 |
|---|---|---|
| E1 | `find_or_create_concept` 也从 `Active` 改成 `Provisional` | `ensure_concept` → 晋升路径都走它；不改就是留了一个零依据的正式入口 |
| E2 | 返回类型叫 `ConceptEvidenceRow` 而不是计划里写的 `KnowledgeBlockRef` | 它带材料标题、页码、原文片段，不只是 block 引用 |
| E3 | 菜单挂在**顶层浮层**（`render_shell` 的 relative 根上），不是行内 | 行内绝对定位会被 `overflow_y_scroll` 裁剪、被后面的行盖住（用户实测："在暂定下面、被遮盖了"）。顶层 + 全窗捕获层顺带实现了"点菜单外关闭"与靠边翻转；**Esc 关闭仍未做**，留给 A5 |
| E4 | 概念详情依据为空时不渲染依据区 | 0 条依据时"依据 0"已显示在头部，空区块反而占地方 |

### 未做 / 后续

- 网页获取（A2）、正文 `[n]` 引用（A3）、逃生口与解析器收口点（A4）、树面板（A5）
- **手动挑一条段落挂到概念** 的界面：本轮只有 service API，等 A2 的"找依据"入口一起做
- `set_concept_status` 仍是另一个可写正式态的入口（UI 已不再调用）；保留是给"废弃"用的，
  已加注释说明，若日后要收严可让它转发到闸门
- 菜单的 Esc / 点外关闭 / 边缘翻转（E3）
- 手动验证：两个概念，A 有依据 B 无依据；选中 A → 点 B 行「⋯」→ 应只开 B 的菜单，
  点「转正式」时 B 报"缺依据"、A 不变
