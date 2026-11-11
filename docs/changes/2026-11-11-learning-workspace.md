# 变更文档：学习计划工作区（UI 重构 Phase 4）

- 分支：`agent/learning-workspace`
- worktree：`.worktrees/learning-workspace`
- 状态：**待确认**（用户确认前不写实现代码）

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
| A3 | 「下一步」区展示 `actionable_tasks`（依赖已满足的未完成任务），置顶且可一键开始 | 渲染测试 |
| A4 | 任务有依赖未完成时，UI 拒绝标记完成并给出原因（storage 的 `set_task_status` 不做门禁，门禁在 UI） | 单测：`completing_a_blocked_task_is_refused` |
| A5 | 任务行点击「开始」调用 `start_session(plan_id, Some(task_id))`，会话历史显示任务名 | 单测 + 手动 |
| A6 | 计划的子页签（任务/知识/材料/笔记/会话）写入 `.app/ui.json` 的 `TabPref.sub`，重启恢复 | 单测：重启后子页签一致 |
| A7 | 页头提供目标输入 + 生成计划 + 统计（进行中 / 草稿 / 已完成 / 任务总数），空态有明确引导 | 渲染测试 |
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
2. **任务主线**：`下一步`（actionable）置顶 + 按阶段分组；依赖显示为任务标题；
   任务状态 Click-through：`Pending/Available → InProgress → Completed`，`Skipped` 走右键或菜单。
3. **依赖门禁**：依赖未完成时拒绝 `Completed`，状态栏给出「先完成『XX』」。
4. **会话绑定任务**：任务行「开始」→ `start_session(plan_id, Some(task_id))`；
   会话历史显示对应任务标题。
5. **子页签持久化**：新增 `PlanSub { Tasks, Knowledge, Materials, Notes, Sessions }`，
   存到 `DocTab.plan_sub` 与 `TabPref.sub`（复用同一字段，值域加 `tasks/knowledge/…`）。
6. **页头统计与状态操作**：草稿 / 进行中 / 已完成 / 任务总数；计划状态可暂停与归档，
   删除计划带二次确认（不影响已策展知识，storage 已有测试
   `deleting_a_plan_leaves_curated_knowledge_alone`）。
7. **删除 legacy 渲染函数**（2.2 表中的 7 个），handler 保留。
8. 文档：`docs/refactor-plan.md` 新增 §19 Phase 4 执行记录；§17.4 的
   「学习计划子页签未持久化」改为已做。

### 3.2 非目标（本次不做，明确留在原地）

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
| 2 | 新增 `pages/learning.rs` 骨架：页头 + 左列表 + 空态，路由切过去，legacy 视图暂留但不再被调用 | `feat(desktop): 学习计划页迁出为独立页面模块` |
| 3 | 迁入 `plan_knowledge/notes/materials/sessions` 四段为上下文栏子页签 | `feat(desktop): 计划上下文改为右侧子页签` |
| 4 | 任务主线：`下一步` + 依赖标题 + 三态切换 + 依赖门禁 | `feat(desktop): 计划任务主线与依赖门禁` |
| 5 | 会话绑定任务 | `feat(desktop): 学习会话绑定具体任务` |
| 6 | 子页签持久化（`PlanSub` + `TabPref.sub`） | `feat(desktop): 计划子页签跨重启保留` |
| 7 | 计划状态（暂停/归档/删除确认） | `feat(desktop): 计划状态与删除入口` |
| 8 | 删除 legacy 渲染函数 | `refactor(desktop): 删除旧学习视图渲染代码` |
| 9 | 文档收尾（§19 + §17.4 + prd 对照表） | `docs(desktop): 记录学习计划工作区 Phase 4` |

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
✓ completing_a_blocked_task_is_refused
✓ next_tasks_track_plan_progress
✓ session_records_the_task_it_started_from
```

---

## 8. 需要用户拍板的决策点

1. **「下一步」是否置顶整页最前**（在阶段树之上），还是只做任务行的高亮？
   建议：**置顶一个最多 3 条的「下一步」区**，因为这是当前最大的可用性缺口。
2. **右侧上下文栏默认展开还是收起？** 知识空间的做法是默认收起（`knowledge_inspector = false`）。
   建议：**默认收起**，与知识空间一致；打开过就写进偏好。
3. **计划状态要不要做暂停/归档/删除**（步骤 7）？可以砍掉只留「启动」。
   建议：**保留**，`delete_plan` 与 `set_plan_status` 已存在且没有入口，成本很低。
4. **子页签切分**：`任务 / 知识 / 材料 / 笔记 / 会话` 五页，还是把「材料 + 笔记」合成「资料」？
   建议：**五页**，与现有 storage 概念一一对应。
5. **任务状态**：只做 `未完成 → 进行中 → 完成`（+ 跳过），还是把 `Pending`（依赖未满足）
   也显式展示为「被阻塞」？建议：**展示为「被阻塞」并附前置任务名**，用户不用猜。

---

## 9. 待办：确认后

用户确认本文档后，从步骤 2 开始实现，每步一个 commit，并在本文档末尾追加
「实际改动 / 测试结果 / 偏差 / 未做项」。
