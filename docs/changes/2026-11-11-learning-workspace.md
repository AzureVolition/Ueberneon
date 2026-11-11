# 变更文档：学习计划工作区（UI 重构 Phase 4）

- 分支：`agent/learning-workspace`
- worktree：`.worktrees/learning-workspace`
- 状态：**已确认（2026-11-11）**，按 §8 的决策实现

---

## 1. 目标与验收标准

### 1.1 目标

把「学习计划」从 legacy 单列滚动视图，重做成与知识空间（§15）/ 材料阅读器（§16）
同构的三栏工作区，并把 storage 层**已经存在但 UI 没接**的计划能力真正用起来。

一句话：**当前计划的主对象（阶段 / 任务）被埋在页面最底部，用户打开计划先看到四块
上下文卡片，看不到「我现在该做什么」。**

### 1.2 验收标准

| # | 标准 | 证据形式 |
|---|---|---|
| A1 | 学习页由 `apps/desktop/src/app/pages/learning.rs` 渲染，`shell/mod.rs` 不再调用 monolith 的 `learning_view` | `gn` 断言 + 代码路径 |
| A2 | 布局为三栏：左 264px 计划列表 · 中间阶段/任务主线 · 右侧上下文（知识范围/材料/笔记/会话，可收起） | 渲染测试 + 手动启动 |
| A3 | 「下一步」区展示 `actionable_tasks`（依赖已满足的未完成任务），置顶在阶段树之上，可一键开始 | 渲染测试 |
| A4 | 任务行点击「开始」调用 `start_session(plan_id, Some(task_id))`，会话历史显示任务名 | 单测 + 手动 |
| A5 | 计划的子页签写入 `.app/ui.json` 的 `TabPref.sub`，重启恢复 | 单测：重启后子页签一致 |
| A6 | 左栏提供目标输入 + 生成计划与统计（进行中 / 草稿 / 已完成 / 任务总数），空态有明确引导 | 渲染测试 |
| A7 | 计划可启动 / 暂停 / 继续 / 归档 / 删除（删除需二次确认），删除不动已策展知识 | 单测 + 手动 |
| A8 | 旧代码删除后 `cargo test -p ueberneon-desktop` 全绿，且总测试数不减 | 测试输出 |

---

## 2. 现状（证据）

### 2.1 路由仍是 monolith

`apps/desktop/src/app/shell/mod.rs:1028`

```rust
WorkspacePage::Learning => self.learning_view(cx),
```

其余页面早已迁到 `pages/*`：`overview` / `knowledge` / `materials` / `learner` / `settings`。
`pages/mod.rs` 的注释也写明了这一点：「学习 / 提案暂时复用已有的工作区视图，等外壳稳定后再逐个迁移」。

### 2.2 待迁移代码清单（`apps/desktop/src/app/mod.rs`）

| 行 | 函数 | 说明 |
|---|---|---|
| 4208 | `learning_view` | 页头（目标输入 / 生成计划 / 返回列表）+ 列表或详情 |
| 4270 | `learning_list` | 计划卡片列表 |
| 4828 | `learning_detail` | 计划头 + 单列滚动：成果 → 知识范围 → 笔记 → 材料 → 会话 → **阶段/任务** |
| 4368 | `plan_materials_section` | 已引用材料 + 开放来源检索 + 下载/加入清单 |
| 4506 | `plan_knowledge_section` | 目标/前置/支撑概念、状态推进、晋升为概念 |
| 4624 | `plan_notes_section` | 临时笔记增删改 |
| 4742 | `plan_sessions_section` | 会话开始/结束 + 历史 |

合计约 **700 行**，全部是渲染；对应的副作用 handler（`reload_plans` 1712、
`reload_plan_detail` 1735、`toggle_task` 1772、`activate_plan` 1865、`generate_plan` 1792、
`search_plan_materials` 1888、`download_plan_candidate` 1934、`recommend_plan_candidate` 2004、
`add_selected_concept_to_plan` 2035、`advance_plan_knowledge` 2061、`remove_plan_knowledge` 2083、
`promote_plan_candidate` 2094、笔记 CRUD 2123+、会话 2203/2219）**保留在 `mod.rs`**，
与 Phase 2 的 learner 迁移方式一致（`pages/learner.rs` 仍调用 `view.learner_view`）。

### 2.3 storage 已有、UI 没用的能力

`crates/storage/src/learning.rs`

| API | 行 | UI 现状 |
|---|---|---|
| `actionable_tasks(plan_id)` | 377 | 未使用 —— 用户看不到「现在能做哪些」 |
| `task_dependencies(task_id)` | 315 | 只显示「前置 N 项」，不显示是哪几项 |
| `start_session(plan_id, task_id)` | 774 | UI 传 `None`，会话与任务无关联 |
| `set_plan_status` | 125 | 只有 Draft → Active（`activate_plan`）；没有暂停 / 归档 |
| `delete_plan` | 148 | 完全没有入口 |
| `session_events` | 868 | 未使用 |

`TaskStatus` 有 5 态（`Pending / Available / InProgress / Completed / Skipped`），
UI 只用了二值勾选（`Completed` ↔ `Available`）。

### 2.4 子页签未持久化

`shell/mod.rs:343-350` 只在 `tab.kind.page() == WorkspacePage::Knowledge` 时把
`TabPref.sub` 还原成 `CenterPane`；`DocTab.sub` 的类型就是 `CenterPane`，
没有学习计划可用的子页枚举。`refactor-plan.md` §17.4 已把这条列为「明确未做」。

---

## 3. 范围

### 3.1 本次做

1. **新增 `pages/learning.rs`**：页头 + 左计划列表 + 中间任务主线 + 右侧上下栏。
   sections 从 `mod.rs` 迁出成 `pages/learning.rs` 的 `pub(in crate::app) fn`，
   与 `pages/materials.rs` 的 `detail_panel` / `context_panel` 同风格。
2. **任务主线**：`下一步`（actionable，最多 3 条）置顶 + 按阶段分组的任务树；
   任务仍是二值勾选（`Completed ↔ Available`），依赖仍显示为「前置 N 项」。
3. **会话绑定任务**：任务行「开始」→ `start_session(plan_id, Some(task_id))`；
   会话历史显示对应任务标题，进行中的会话在任务行上标出。
4. **子页签持久化**：新增 `PlanSub { Knowledge, Materials, Notes, Sessions }`，
   存到 `DocTab.plan_sub` 与 `TabPref.sub`（复用同一字段，值域加 `knowledge/materials/…`）。
   任务不占用子页签——它是中间主线，常驻可见。
5. **计划状态操作**：启动 / 暂停 / 继续 / 归档 / 删除（二次确认，不影响已策展知识，
   storage 已有测试 `deleting_a_plan_leaves_curated_knowledge_alone`）。
6. **删除 legacy 渲染函数**（2.2 表中的 7 个），handler 保留。
7. 文档：`docs/refactor-plan.md` 新增 §19 Phase 4 执行记录；§17.4 的
   「学习计划子页签未持久化」改为已做。

### 3.2 非目标（本次不做，明确留在原地）

- 不做**依赖门禁与任务三态**（用户 2026-11-11 未选）：`set_task_status` 仍不做门禁，
  UI 保持二值勾选，`InProgress / Skipped / Pending` 不在本次暴露。
- 不做阶段/任务的**手工增删改**（`add_stage` / `add_task` 仍只由 Agent 计划生成调用）。
- 不做 `learning_events` 时间线（`refactor-plan.md` §13 第 3 项，独立任务）。
- 不改 schema，不加 migration。
- 不改 Agent 计划生成流程（`crates/agent/src/plan.rs`）。
- 不做拖拽重排阶段或任务。
- 不做计划编辑的撤销（与提案系统的撤销无关）。

---

## 4. 计划步骤（每步一个 commit）

| # | 步骤 | commit |
|---|---|---|
| 1 | 建 worktree + 本变更文档 | `docs(scope): 学习计划工作区（Phase 4）变更文档` |
| 2 | 新增 `pages/learning.rs`（左计划栏 + 中间主线 + 右上下文栏 + `下一步`），路由切过去，删 legacy 渲染函数 | `feat(desktop): 学习计划页迁出为独立页面模块` |
| 3 | 会话绑定任务 | `feat(desktop): 学习会话绑定具体任务` |
| 4 | 计划状态（启动/暂停/继续/归档/删除确认） | `feat(desktop): 计划状态与删除入口` |
| 5 | 子页签持久化（`PlanSub` + `TabPref.sub`） | `feat(desktop): 计划子页签跨重启保留` |
| 6 | 文档收尾（§19 + §17.4 + prd 对照表） | `docs(desktop): 记录学习计划工作区 Phase 4` |

---

## 5. 涉及文件

| 文件 | 改动 |
|---|---|
| `apps/desktop/src/app/pages/learning.rs` | **新增**，约 600–700 行 |
| `apps/desktop/src/app/pages/mod.rs` | 加 `pub mod learning;` 并更新注释 |
| `apps/desktop/src/app/shell/mod.rs` | 1028 行路由改为 `pages::learning::render`；`apply_tab` / 持久化处支持 `PlanSub` |
| `apps/desktop/src/app/mod.rs` | 删 7 个 legacy 渲染函数；新增 `plan_sub` 状态、`plan_next_tasks`、`complete_task_with_gate`；`start_session` 接受 task |
| `apps/desktop/src/app/prefs.rs` | `TabPref.sub` 值域扩展（结构不变，向后兼容） |
| `docs/refactor-plan.md`、`docs/prd-v1-alignment.md` | 状态与证据同步 |

数据 / 迁移：**无**。`crates/*` 的 storage / domain 不改。

---

## 6. 风险与回滚

| 风险 | 处理 |
|---|---|
| `apply_tab` 是标签恢复的唯一入口，改 `sub` 映射可能让旧 `ui.json` 报错 | 未知取值一律回落 `Tasks`；`TabPref` 结构不变，旧文件照常解析 |
| 删 legacy 函数时漏删 `mod.rs` 里的交叉引用（`ability_label`、`plan_status_badge`、`stage_status_label` 三个 helper 被 legacy 与其他页面共用） | 删除前 `grep` 每个 helper 的引用；helpers 保留在 `mod.rs` |
| 依赖门禁过严，用户被卡住 | 门禁只挡 `Completed`，不挡 `InProgress`；状态栏给出可操作的原因 |
| 会话绑定任务后，已有 `task_id IS NULL` 的历史会话显示 | 历史为空任务时显示「（未绑定任务）」 |
| GPUI 渲染测试只能在 `#[cfg(test)]` 的 `ui()` harness 里跑 | 沿用现有 `ui("...")` helper，不引入新测试框架 |

回滚：单个 commit 可单独 revert；第 8 步（删 legacy）之前，所有改动都可回退到旧视图，
因为路由切换是第 2 步的独立 commit。

---

## 7. 验证命令与测试

```bash
cd .worktrees/learning-workspace

cargo fmt -p ueberneon-desktop
cargo check -p ueberneon-desktop
cargo test  -p ueberneon-desktop
cargo test  -p ueberneon-storage      # 确认没有回归（本次不改 storage）

scripts/dev-desktop.sh                 # 手动验收：建计划 → 看下一步 → 勾任务 → 会话 → 重启
```

新增测试（`apps/desktop/src/app/mod.rs` 的 `#[cfg(test)]`）：

```
✓ learning_page_renders_three_columns_and_headers
✓ plan_sub_tab_switch_keeps_the_open_plan
✓ plan_sub_tab_survives_a_new_window
✓ next_tasks_track_plan_progress
✓ session_records_the_task_it_started_from
✓ plan_can_be_paused_archived_and_deleted
```

---

## 8. 决策（用户 2026-11-11 已确认）

| # | 决策点 | 结论 |
|---|---|---|
| 1 | Phase 4 口径 | **UI 重构 Phase 4**（承接 §14/§15/§16），不是 PRD 的渐进式吸收 |
| 2 | 「现在该做什么」 | **置顶「下一步」区**（最多 3 条 actionable 任务），阶段树之上 |
| 3 | 右侧上下文栏 | **默认收起**，与知识空间 `knowledge_inspector` 一致；展开状态写进偏好 |
| 4 | 增量范围 | 做**会话绑定任务 + 子页签持久化 + 计划状态（暂停/归档/删除确认）**；
不进依赖门禁、不进任务三态 |
| 5 | 子页签切分 | 用户未指定，按实现取舍定为 **知识 / 材料 / 笔记 / 会话** 四页；任务常驻中间，不占子页签 |

---

## 9. 进度

| 步骤 | 状态 | commit |
|---|---|---|
| 1 变更文档 | ✅ | `8cc1058` / `4078ace` |
| 2 页面迁出（合并了原步骤 3 的会话绑定：会话入口就在任务行上，拆开只能先写一个没人用的入口） | ✅ | `feat(desktop): 学习计划页迁出为独立页面模块` |
| 3 计划状态（启动/暂停/继续/归档/删除确认） | ✅ | `feat(desktop): 计划状态操作与两次点击删除` |
| 4 子页签持久化 + 上下文栏展开状态 | ✅ | `feat(desktop): 计划子页签跨重启保留` |
| 5 文档收尾 | ✅ | `docs(desktop): 记录学习计划工作区 Phase 4` |

收尾时在末尾追加「实际改动 / 测试结果 / 偏差 / 未做项」。

---

## 10. 收尾记录

### 10.1 实际改动

| 文件 | 改动 |
|---|---|
| `apps/desktop/src/app/pages/learning.rs` | 新增，约 1300 行：`render` / `plan_pane` / `plan_row` / `plan_head` / `status_actions` / `mainline` / `next_up` / `stage_block` / `task_row` / `outcomes` / `context_rail` / `context_tab` + 四个面板 |
| `apps/desktop/src/app/pages/mod.rs` | 加 `pub mod learning;`，注释同步 |
| `apps/desktop/src/app/shell/mod.rs` | 路由改 `pages::learning::render`；`sync_active_tab` / `apply_tab` / `restore_tabs` 支持 `PlanSub`；`open_plan` 重置删除上膛 |
| `apps/desktop/src/app/mod.rs` | 删 7 个 legacy 渲染函数（约 800 行）；新增 `PlanSub`、`plan_next` / `plan_context` / `plan_sub` / `plan_delete_armed` 状态；`start_session_on` / `set_plan_status` / `request_plan_delete` / `cancel_plan_delete` / `confirm_plan_delete`；5 个新测试 |
| `apps/desktop/src/app/prefs.rs` | `UiPrefs.plan_context`；`TabPref.sub` 值域扩展到计划子页 |
| `docs/refactor-plan.md` | 新增 §19；§17.4 的「子页签未持久化」改标已修 |
| `docs/prd-v1-alignment.md` | 新增 §六 UI-6-A |

无 schema 变更、无 migration、`crates/*` 未改。

### 10.2 测试结果

```
cargo test -p ueberneon-desktop
  62 passed（原 57 → 62，新增 5）
  + ocr smoke 1 / phase1 2 / phase3 7 / verify 3，全通过
cargo test -p ueberneon-storage   # 未改 storage，确认无回归
```

新增测试：`learning_page_renders_three_columns_and_headers`、
`next_tasks_track_plan_progress`、`session_records_the_task_it_started_from`、
`plan_can_be_paused_archived_and_deleted`、`plan_sub_tab_survives_a_new_window`。

### 10.3 偏差

1. **原步骤 2 与 3 合并**：会话的入口就在任务行上，先写一个「计划级开始」再改成
   任务级，等于故意做两遍。
2. **上下文子页定为 4 页**（知识 / 材料 / 笔记 / 会话），不是决策时提的 5 页：
   任务主线常驻中间，再给「任务」一个子页会制造两个真相。
3. **`plan_context` 存全局而非每标签**：`UiPrefs` 里没有 per-tab 的布局字段，
   而 `knowledge_inspector` 至今不持久化。这里选了「全局记住」，比现状多做一步。
4. **依赖门禁未做**（用户未选）：被阻塞的任务不显示具体前置任务名，仍只有「前置 N 项」。

### 10.4 未做（留给后续）

- 任务三态（`InProgress` / `Skipped`）与依赖门禁。
- 阶段/任务手工增删改。
- 按任务汇总用时（会话已带 `task_id`，但没有聚合视图）。
- 「下一步」跨计划汇总（概览页有独立推荐）。
