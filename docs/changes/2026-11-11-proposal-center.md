# 变更文档：提案中心（UI 重构 Phase 5）

- 分支：`agent/proposal-center`
- worktree：`.worktrees/proposal-center`
- 状态：**已确认（2026-11-11）并实现完毕**，决策见 §8，偏差见 §9

---

## 1. 目标与验收标准

### 1.1 目标

把「提案审核」从 monolith 里的一列卡片，重做成与前四个阶段同构的三栏工作区，
并且**把 `change_proposals` 里已经存下、UI 从未呈现的字段真正用起来**。

一句话：**提案是 Agent 与用户之间唯一的一道闸门，而现在这道闸门只显示了四分之一的信息。**

- 现在看得到：待审提案的标题、字数、推导条数、待确认条数、逐行 diff；已应用提案的页面名。
- 现在看不到：它依据哪几段原文（`payload.evidence`）、每段推导的**逐步骤**验证结论
  （`derivations[].steps[].verdict`）、具体是哪几条误区/冲突/待确认问题（只显示条数）、
  被拒绝与冲突的提案（`proposals(false)` 早就把全量读进内存了，渲染只过滤 `Pending`）、
  处理时间（`reviewed_at`）、冲突原因（`error`）。

### 1.2 验收标准

| # | 标准 | 证据形式 |
|---|---|---|
| A1 | 提案页由 `apps/desktop/src/app/pages/proposals.rs` 渲染，`shell/mod.rs:1036` 不再调用 monolith | 代码路径 + `grep` |
| A2 | 三栏：左 264px 提案列表（含状态页签）· 中间选中提案详情（逐行 diff + 推导 + 误区）· 右侧 300px 证据栏（可收起） | 渲染测试 + 手动启动 |
| A3 | 状态页签覆盖 `Pending / Applied / Rejected / Conflict+Reverted`，计数来自同一份 `proposals` | 单测：`proposal_center_lists_every_status_with_counts` |
| A4 | 被拒绝 / 冲突的提案可查看；冲突提案显示 `error` 原因且应用按钮禁用 | 单测：`conflict_proposal_shows_its_reason_and_cannot_be_applied` |
| A5 | 右侧证据栏列出 `payload.evidence`（材料标题 + 页码 + 章节），点击走 `open_evidence` 跳到阅读器该页 | 单测：`evidence_in_a_proposal_opens_the_material_page` |
| A6 | 每段推导可展开到步骤级（`statement / rule / verdict / verdict_detail`） | 渲染测试 |
| A7 | 应用 / 拒绝 / 撤销后，列表与详情同步；当前筛选下若还有待审，自动选中下一条 | 单测：`apply_selects_the_next_pending_proposal` |
| A8 | 状态页签写在 `TabPref.sub`，右侧栏展开状态写在 `UiPrefs.proposal_context`，重启恢复 | 单测：`proposal_filter_survives_a_new_window` |
| A9 | 删除 legacy `proposals_view` / `proposal_diff_view` 后 `cargo test -p ueberneon-desktop` 全绿，且现有测试 `proposals_show_a_diff_and_can_be_undone` 不减 | 测试输出 |

---

## 2. 现状（证据）

### 2.1 路由仍走 monolith

`apps/desktop/src/app/shell/mod.rs:1029`

```rust
WorkspacePage::Proposals => self.proposals_view(cx),
```

`apps/desktop/src/app/pages/mod.rs` 的模块注释写着「提案审核仍复用旧工作区视图，等它稳定后再迁」。

### 2.2 待迁移代码清单（`apps/desktop/src/app/mod.rs`）

| 行 | 函数 | 说明 |
|---|---|---|
| 3982–4317 | `proposals_view` | 页头（待审计数 / 深度整理 / 刷新）+ 待审卡片列表 + 已应用行 |
| 4323–4385 | `proposal_diff_view` | 逐行 diff，`collapsed(.., 3)` + 120 行上限 |

合计约 **400 行**，全是渲染。对应 handler 全部**保留在 `mod.rs`**（与 Phase 2 / Phase 4 一致）：

`reload_proposals` 2389、`undo_proposal` 2423、`deep_curate` 2457、`apply_proposal` 2533、
`reject_proposal` 2576。

状态字段：`proposals: Vec<ProposalRow>` 636、`deepening` 639、`open_proposal: Option<String>` 641、
`proposal_diffs: HashMap<Id, Vec<DiffLine>>` 644。

### 2.3 `change_proposals` 已有数据 vs UI 呈现

| 数据 | 存储位置 | 现在呈现 | 用户实际需要 |
|---|---|---|---|
| `payload.evidence[]`（`material_id/page/section`，`deep.rs:679`） | payload | ❌ 从没渲染 | 「这条提案凭什么」——应能跳到原文页 |
| `derivations[].steps[]`（`statement/rule/check/verdict/verdict_detail`） | payload | ❌ 只显示段级状态 | 哪一步没验证过 |
| `payload.misconceptions` / `conflicts` / `open_questions` | payload | ⚠️ 只显示条数 | 具体是哪几条 |
| `reviewed_at` | 列 | ❌ | 什么时候处理的 |
| `error` | 列（`apply_proposal` 写 `status='conflict'` + 原因，`store.rs:4142`） | ❌ | 为什么应用不了 |
| `status = rejected / conflict / reverted` | 列 | ❌ 渲染只过滤 `Pending` 与 `Applied` | 被拒的提案去哪了 |
| `base_version → current_version` | 列 | ⚠️ 只在已应用行显示「应用前是 vN」 | 冲突要看两个版本 |
| `ProposalStatus::Approved` | 列 | — | **没有任何代码写这个状态**（`grep` 只有序列化两支），所以原型里的 "Approved" 页签在这份实现里永远是空的 |

### 2.4 四个入口的状态不一致

| 入口 | 行为 |
|---|---|
| 导航徽标 `shell/navigation.rs:23` | 显示待审数量，点进提案页 |
| Agent 面板提案页签 `shell/agent_panel.rs:256` | 340px 面板里列出待审提案，点击 `go_to(Proposals)` |
| 概览 `pages/overview.rs:183` | 「N 条提案待审核」 |
| 深度整理结束 `mod.rs:2524` | `this.center = CenterPane::Proposals;` —— 但提案页**根本不读 `center`**，这行是死写入 |

迁到独立页面时顺手把这四条统一到同一份 `proposals` 上。

### 2.5 与「候选知识 / 关系审核」的关系

UI 原型把 Create Relationship 也放在 Proposals 页，但当前实现把它们放在**知识空间**的子页
（`CenterPane::Candidates` / `CenterPane::Relations`，`pages/knowledge.rs:22-35`），
数据源分别是 `knowledge_candidates` 与 `knowledge_relations`，与 `change_proposals` 是两套东西
（`AGENTS.md` §2.1）。**本次不合并**。

---

## 3. 范围

### 3.1 本次做

1. **新增 `apps/desktop/src/app/pages/proposals.rs`**
   - 左 264px：状态页签（见 D1）+ 提案行（标题 / 类型徽标 / 冲突或回退标记 / 处理时间 /
     「N 字 · N 段推导」）。
   - 中间：选中提案详情——页头（标题、类型、`v{base} → v{current}`、状态徽标）；
     改动摘要 + 逐行 diff（沿用 `collapsed(.., 3)` 与 120 行上限）；推导块（段级结论 +
     可展开的步骤级 verdict）；误区 / 冲突 / 待确认问题的**具体条目**；
     底部操作条（应用 / 拒绝 / 撤销；`create_concept` 类型文案为「创建概念」）。
   - 右侧 300px 证据栏（默认收起）：来源依据（`open_evidence` 跳页）、页面版本、
     处理时间、冲突原因、关联概念入口。
2. **筛选与持久化**：新增 `ProposalSub`（取值见 D1 结论），写 `DocTab.proposal_sub` 与
   `TabPref.sub`；右侧栏展开状态写 `UiPrefs.proposal_context`（`serde(default)`，旧
   `ui.json` 照常解析）。
3. **`open_proposal` 语义调整**：从「卡片展开」改为「当前选中提案 id」；`reload_proposals`
   后若选中的提案已不在筛选结果里，自动落到第一条。
4. **应用 / 拒绝 / 撤销后**：保持当前筛选，按 D5 的结论决定选中项。
5. **空态按筛选分别给文案**：待审为空时引导去知识空间选中概念做深度整理（当前文案把
   「选中概念」写死在一句里，且带着旧视图的格式残渣）。
6. **删除 legacy 渲染函数** `proposals_view` / `proposal_diff_view`，handler 保留。
7. **文档同步**：`docs/refactor-plan.md` 新增 §20 Phase 5 执行记录；
   `docs/prd-v1-alignment.md` §一 Phase 相关的证据行同步。

### 3.2 非目标（明确留在原地）

- **不加 migration、不改 schema。** 原型里的「Defer / 暂缓」需要新状态，本次不做，
  四个可用动作是 应用 / 拒绝 / 撤销（已应用）/ 刷新。
- **不做 `Approved` 状态。** 没有代码写它，加了也永远是空页签（§2.3）。
- **不合并候选知识与关系审核**（§2.5）。
- **不做批量接受 / 拒绝**：一次误点会一次性写入多条正式知识，风险不对称。
- **不改提案生成流程**（`crates/agent/src/deep.rs`、`deepen.rs`）与 `apply_*` 的存储逻辑。
- **不做提案对比 / 合并**（同一页面的多条待审提案各自独立）。
- **不做提案评论、@ 提醒、邮件通知**。
- **不做提案全文搜索**（列表量级是几十条）。
- **不动 `crates/desktop` 之外的 crate**，除测试外不改 storage / knowledge 接口。

---

## 4. 计划步骤（每步一个 commit）

| # | 步骤 | commit |
|---|---|---|
| 1 | 建 worktree + 本变更文档 | `docs(scope): 提案中心（Phase 5）变更文档` |
| 2 | 新增 `pages/proposals.rs`（三栏骨架 + 列表 + 详情 + diff 迁移），路由切过去，删 legacy 渲染函数 | `feat(desktop): 提案页迁出为独立页面模块` |
| 3 | 状态页签与全状态呈现（含 rejected / conflict / reverted，冲突原因与按钮禁用） | `feat(desktop): 提案中心按状态筛选并呈现历史` |
| 4 | 证据栏：`payload.evidence` → `open_evidence` 跳原文页 | `feat(desktop): 提案依据可跳转到原文页` |
| 5 | 推导步骤级展开 + 误区/冲突/待确认条目 | `feat(desktop): 展开推导步骤与误区明细` |
| 6 | 子页签与右侧栏状态持久化 | `feat(desktop): 提案筛选与证据栏跨重启保留` |
| 7 | 文档收尾（§20 + prd 证据行 + 本文件进度与偏差） | `docs(desktop): 记录提案中心 Phase 5` |

---

## 5. 涉及文件

| 文件 | 改动 |
|---|---|
| `apps/desktop/src/app/pages/proposals.rs` | **新增**，预计 500–650 行 |
| `apps/desktop/src/app/pages/mod.rs` | 加 `pub mod proposals;`，更新模块注释 |
| `apps/desktop/src/app/shell/mod.rs` | 1036 行路由改为 `pages::proposals::render`；`sync_active_tab` / `apply_tab` / `restore_tabs` 支持 `ProposalSub` |
| `apps/desktop/src/app/mod.rs` | 删 2 个 legacy 渲染函数；新增 `ProposalSub`、`proposal_sub`、`proposal_context` 字段与 `open_proposal` 语义调整；`reload_proposals` 的选中校正 |
| `apps/desktop/src/app/prefs.rs` | `UiPrefs` 加 `proposal_context`（`serde(default)`） |
| `docs/refactor-plan.md`、`docs/prd-v1-alignment.md` | 执行记录与证据同步 |
| `docs/changes/2026-11-11-proposal-center.md` | 本文件，逐阶段更新 |

数据 / 迁移：**无**。`crates/*` 不改。

---

## 6. 风险与回滚

| 风险 | 处理 |
|---|---|
| `open_proposal` 语义变化会影响现有测试 `proposals_show_a_diff_and_can_be_undone`（它按下标取提案、直接 set `center`） | 测试里同步改成按 id 选中；断言仍然覆盖「diff 可见 + 应用 + 撤销」三件事，不放宽 |
| `proposal_diffs` 只对 `Pending` 计算（`mod.rs:2395`），详情若对 `Applied/Rejected` 求 diff 会显示「无法计算」 | 详情按状态分支：非 `Pending` 不显示 diff 区块，改显示「应用前 v{base} → 应用后 v{base+1}」与处理时间 |
| 删 legacy 函数时带到共用 helper（`theme.green/yellow/red` 之外还引用了 `stat_chip` 之外的本地 helper） | 删除前对每个 helper `grep` 引用；只删两个函数体，不动 helper |
| 导航徽标 / Agent 面板 / 概览三处计数与新页面不同步 | 三者都读同一个 `view.proposals`；新增单测断言四处计数一致（A3） |
| 证据栏跳转会切走当前标签页，用户回来后提案选中丢失 | 选中项本身是字段，不随页面切换重置；`open_evidence` 只改 `current_material` / `page_index` |
| 提案列表很长时每帧重算 diff | 沿用「reload 时算、渲染只读 `proposal_diffs`」，不在渲染路径调用 `diff::lines` |
| GPUI 只能在 `#[cfg(test)]` 的 `ui()` harness 里渲染 | 沿用现有 `ui(label)` / `paint(handle, cx)` helper，不引入新测试框架 |

回滚：步骤 2 的路由切换是独立 commit，可单独 revert 回到旧视图；后续步骤都是 `pages/proposals.rs`
内部改动，revert 只影响自己。无 schema 变化，不需要数据回滚。

---

## 7. 验证命令与测试

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/proposal-center

cargo fmt -p ueberneon-desktop
cargo check -p ueberneon-desktop
cargo test  -p ueberneon-desktop
cargo test  -p ueberneon-storage      # 确认没回归（本次不改 storage）
scripts/dev-desktop.sh                # 手动：生成提案 → 筛选 → 看证据跳页 → 应用 → 撤销
```

新增测试（`apps/desktop/src/app/mod.rs` 的 `#[cfg(test)]`）：

```
✓ proposal_center_renders_three_columns_and_headers
✓ proposal_center_lists_every_status_with_counts
✓ proposal_selection_falls_back_when_the_proposal_leaves_the_filter
✓ conflict_proposal_shows_its_reason_and_cannot_be_applied
✓ evidence_in_a_proposal_opens_the_material_page
✓ derivation_steps_expand_to_step_level_verdicts
✓ apply_selects_the_next_pending_proposal
✓ proposal_filter_survives_a_new_window
```

必须保持通过：`proposals_show_a_diff_and_can_be_undone`、`every_token_is_projected_onto_the_component_theme`、
以及 §19.4 列出的 Phase 4 五条。

---

## 8. 需要用户拍板的决策点

| # | 决策点 | 我的建议 | 备选 |
|---|---|---|---|
| D1 | 状态页签怎么分组 | **待审 / 已应用 / 已拒绝 / 冲突·回退**（4 个）。`Approved` 无写入方，不设页签 | 3 个（待审 / 已处理 / 全部）；「全部」一条时间线 |
| D2 | 详情在哪儿 | **列表选中 → 中间常驻详情**（与知识空间/材料/学习同构） | 保留卡片就地展开（改动最小，但 diff 与证据挤在 264px 宽的列里） |
| D3 | 筛选与右侧栏持久化 | **按 Phase 4 惯例**：页签进 `TabPref.sub`，右侧栏展开状态进 `UiPrefs.proposal_context`，默认收起 | 不持久化，每次回到「待审」 |
| D4 | 「深度整理当前概念」按钮放哪 | **留在提案中心页头**（最小改动，本次不碰知识空间页） | 移到知识空间概念页头（语义更对，但要多改一个页面 + 一处空态文案） |
| D5 | 应用 / 拒绝后的选中项 | **自动选中下一条待审**（连续审核不回头） | 停留在刚处理的那条（便于确认结果） |

另请确认：**Phase 5 口径 = UI 重构 Phase 5（承接 §14/§15/§16/§19），不是 PRD 的 Phase 5
（Agent Workspace，早已完成）**。

---

## 9. 进度与偏差（2026-11-11 收尾）

### 9.1 决策结论（用户已确认）

D1 四个页签（待审 / 已应用 / 已拒绝 / 冲突·回退）· D2 列表选中 → 中间常驻详情 ·
D3 页签进 `TabPref.sub`、依据栏进 `UiPrefs.proposal_context` 且默认收起 ·
D4「深度整理当前概念」留在提案中心页头 · D5 应用/拒绝后自动选中下一条待审（同筛选内）。
口径确认为 **UI 重构 Phase 5**。

### 9.2 commit 列表

| commit | 内容 |
|---|---|
| `beece1c` | `docs(scope)` 本变更文档 |
| `02c23c1` | `feat(desktop)` 提案页迁出为独立页面模块（三栏 + 路由 + 删 legacy 渲染） |
| `b819971` | `feat(desktop)` 状态筛选与历史呈现（`ProposalSub` + 冲突不可应用） |
| `fb318a2` | `feat(desktop)` 依据可跳转到原文页（`payload.evidence` → `open_evidence`） |
| `742017e` | `feat(desktop)` 推导步骤级展开 + 误区/分歧/待确认条目 |
| `5abfcd1` | `feat(desktop)` 筛选与依据栏跨重启保留（顺带修启动不读提案） |
| 文档收尾 | `docs(desktop)` §20 + prd UI-7-A + 本文件 |

### 9.3 与原计划的偏差

1. **默认选中第一条待审**（原计划是「读到哪儿选到哪儿」，没说初始态）。
   走 master-detail 时详情区空白等于让用户多点一次，所以 `reload_proposals`
   现在会调 `ensure_proposal_selection`。已有测试的断言随之调整。
2. **顺手修了启动缺口**（原计划没写）：`WorkspaceView::new` 从不读提案，
   重启后导航徽标恒为 0、提案页空列表。现在构造时调 `reload_proposals`。
3. **已处理提案也显示提案正文**（原计划只说「非 pending 不显示 diff」）。
   只显示「无法计算改动」等于让用户没法回顾自己拒了什么，改为显示
   「提案建议的正文」并注明不再与当前页面比对。
4. **`derivations` / `string_list` 提成可测试的纯函数**（计划里是渲染内联）。
   payload 是模型与旧版本写下的 JSON，解析逻辑需要能单独断言。
5. **没有新增 storage / knowledge 接口**，符合 §3.2。

### 9.4 验证结果

```bash
cargo fmt   -p ueberneon-desktop      # 只格式化改动的包
cargo check -p ueberneon-desktop      # 0 warning
cargo test  -p ueberneon-desktop      # 72 单元 + 16 集成（另有 2 个 ignored：手动诊断用例）全通过
```

新增测试 5 条（见 §7），原有 `proposals_show_a_diff_and_can_be_undone` 改为按 id
选中并真正渲染提案页（旧版从未画过这个页面），断言未放宽。

### 9.5 rebase 记录（合并前）

合并时 `main` 已前进到 `2a733b2`（OCR 加固 / `page_text` 统一入口），分支基线
`6c74848` 无法快进。按约定 `git rebase main` 重放到 `main` 顶端：8 个 commit
文本层面无冲突（对方改 `reader.rs` / `crates/material` / OCR 路径，本次改提案页），
重放后 `cargo check` / `cargo test -p ueberneon-desktop` 仍全通过；
单元测试数因对方新增 `reader::tests::reader_provider_turns_a_scanned_page_into_page_text`
从 71 变为 72。

### 9.6 后续建议

- 暂缓（Defer）需要 `pending → deferred` 的状态与 migration，值得单独一轮。
- 批量操作只有在提案数量上到几十条时才有意义，先不做。
- 若将来引入 `Approved` 语义（先批准、后应用两段式），页签需要再补一个。
