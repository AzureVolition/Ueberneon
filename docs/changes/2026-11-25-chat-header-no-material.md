# 对话头部不再声称材料

日期：2026-11-25
worktree：`.worktrees/chat-header-no-material`
分支：`agent/chat-header-no-material`
来源：用户报「我现在新建对话会出现 `对话 园林设计`」，三轮 grill 后拍板

## 0. 一句话

对话页顶部那行**只写会话标题**；启动不再替用户选材料。阅读状态照旧进请求
（Agent 仍然知道你在读哪一页），但界面上与对话都不是「属于某份材料」的东西。

## 1. 目标与验收标准

- [ ] 站在对话页（含刚点「＋ 新建对话」的草稿）顶部**看不到任何材料标题**。
- [ ] 顶部标题与会话同源：草稿是 `新对话`，问出第一句后是该句前 14 字（与页签一致）。
- [ ] 启动后 `current_material == None`：不再自动打开库里最新的那份。
- [ ] 材料页空态分两句：库里有材料但没打开 / 库里真没有。
- [ ] 候选页头部只说数量（`N 个候选（M 待处理）`），不再声称「当前材料」。
- [ ] `chat_focus()` 一行不改，阅读状态仍是第 1 条来源。

## 2. 非目标

- **不做**上下文 chip（用户 2026-11-25 明确否决：「对话和材料没有关系」）。
- **不做**累积式上下文（拍板取「现算」，不记录历史）。
- **不动**右侧分析面板（`apps/desktop/src/app/shell/agent_panel.rs:195`）：它真的按材料
  报页数/块数，删掉材料名那块就空了；且它当前是隐藏的（`ui.json` 里 `agent_visible: false`）。
  那套「按材料说话」的重新设计留给以后。
- **不动** `docs/wayfinder/`，不写 ADR。

## 3. 现状（写入前逐条 `rg` 核过）

| 现在是 | 位置 |
|---|---|
| 对话头部读 `current_material` 拼出 `对话 · {材料名}` | `apps/desktop/src/app/mod.rs:6561-6565`、`apps/desktop/src/app/mod.rs:6580` |
| 启动时把第 0 份设为「当前材料」 | `apps/desktop/src/app/mod.rs:1812-1813` |
| 材料列表 `ORDER BY created_at DESC`，最新一份排第 0 | `crates/storage/src/store.rs:2002` |
| 页签标题就是头部要的那个标题（首句前 14 字） | `apps/desktop/src/app/mod.rs:3752-3754` |
| 阅读状态已经进请求：焦点页是第 1 条来源 | `crates/agent/src/chat.rs:122-157` |
| 来源落成一条 `role="context"` 消息 | `apps/desktop/src/app/agent_loop.rs:214-216` |
| 上下文视图把它读成「检索结果」条目 | `apps/desktop/src/app/mod.rs:8290-8298` |
| 材料页空态只有「库里没材料」这一句 | `apps/desktop/src/app/mod.rs:7360-7369` |
| 域口径：对话不属于任何材料或概念 | `GLOSSARY.md:49` |
| 有测试依赖「启动自动选中第 0 份」 | `apps/desktop/src/app/mod.rs:10352-10372` |
| 候选页头部也拼 `当前材料`（本次删） | `apps/desktop/src/app/mod.rs:7039-7043`、`apps/desktop/src/app/mod.rs:7055-7060` |

用户库里第 0 份是 `园林设计`（`web_snapshot`，`created_at 2026-11-24T03:12:28`），
所以对话页一直显示 `对话 · 园林设计`——它不是被打开的材料，只是排第一。

## 4. 决策（用户拍板）

| # | 决定 |
|---|---|
| D1 | 头部显示**会话标题**，不显示材料名 |
| D2 | 不做上下文标记/chip：状态只在「上下文」视图里（已经在那儿） |
| D3 | 上下文语义取**现算**（`chat_focus()` 不动），不做历史累积 |
| D4 | 删掉 `current_material = Some(0)` 这个启动默认值 |
| D5 | 候选页的「当前材料」**删掉**（那套按材料说话的功能还没做，就不考虑）；
右侧分析面板留着（真的按材料报数字，且当前隐藏） |
| D6 | 不写 ADR（可逆、无真正的备选权衡） |

## 5. 计划步骤（一个 commit 一件事）

### 第 1 步 `feat(desktop): 对话头部只显示会话标题`

- 新增 `WorkspaceView::chat_header_title(&self) -> String`：按 `active_chat` 找
  `TabKind::Chat` 页签的 `title`，找不到退回 `"对话"`。
- `chat_view` 删掉 `material_name` 与 `format!("对话 · {material_name}")`，改用上面这个标题。
- 测试 `the_chat_header_ignores_the_current_material`：同一视图里
  `current_material = None` 与 `= Some(0)` 两种状态下 `chat_header_title()` 相同，
  且等于页签标题；草稿态是 `新对话`。**把材料名拼回头部，这条必红。**

### 第 2 步 `fix(desktop): 启动不再替用户选材料`

- 删 `apps/desktop/src/app/mod.rs:1812-1813`（自动选第 0 份）。
- 材料页空态抽一个纯函数 `materials_hint(has_materials: bool) -> &'static str`：
  - `true` → 「左侧选一份材料开始读」
  - `false` → 「还没有材料。左侧「选择文件…」导入 PDF。」
- 测试 `the_materials_page_tells_the_two_empty_states_apart`（两句文案不同、各自对应 `has_materials`）。
- 实测导入后仍会自动打开新书：`import_file` 自己设 `current_material`
  （`apps/desktop/src/app/mod.rs:1880`），不依赖那个默认值。
- 修既有测试：`a_chat_tab_does_not_carry_material_context`
  （`apps/desktop/src/app/mod.rs:10352-10372`）原本假设「切到材料页就自动有当前材料」，
  改为**先显式选一份**再断言 `Focus.material_id.is_some()`。

### 第 3 步 `refactor(desktop): 候选页不再声称当前材料`

- `candidates_view` 删掉 `material_name`，标题改成 `{N} 个候选（{M} 待处理）`
  （`apps/desktop/src/app/mod.rs:7039-7043`、`apps/desktop/src/app/mod.rs:7055-7060`）。
- 候选列表本身不动：它按材料读的查询留在服务层，界面不再说「当前是哪本」。
- 测试：`the_candidates_header_counts_candidates_not_materials`：即便
  `current_material = Some(0)`，头部文本也不含该材料标题，只含两个计数。

## 6. 涉及文件

- `apps/desktop/src/app/mod.rs`（头部、`reload_materials`、`material_view` 空态、`candidates_view` 头部、测试）
- `docs/capabilities.md`（第 114 行「会话不挂材料」补 `chat_header_title` 证据；新增一行「对话头部不声称材料」）
- 本文件

## 7. 风险与回滚

| 风险 | 缓解 |
|---|---|
| 老用户启动后材料页空白（以前自动打开最新） | 空态文案直接说「左侧选一份材料开始读」；`import_file` 仍自动打开新导入的书 |
| 有代码/测试依赖自动选中 | 已核：`import_file:1880` 显式设置；测试只有 `10352-10372` 一处依赖，随第 2 步改 |
| 候选列表仍按材料读（`list_candidates` 需要材料 id） | 本次只改**头部文案**，查询与数据不动；缺口写进 `capabilities.md` 的偏移列 |

回滚：三个 commit 各自独立，`git revert` 任一个都能单独退回。

## 8. 验证

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/chat-header-no-material && scripts/dev-desktop.sh
```

手动清单：
1. 启动 → 对话页顶部是 `新对话`（或上次会话标题），**没有**`园林设计`。
2. 点「＋ 新建对话」→ 同样没有材料名。
3. 切到材料页 → 空态是「左侧选一份材料开始读」；点一份材料能读。
4. 在材料页问一句 → 「上下文」视图里第一条是 `园林设计 第 N 页（当前阅读）`。
5. 打开候选页 → 头部只有 `N 个候选（M 待处理）`，没有书名。

```bash
cargo test  -p ueberneon-desktop
cargo check -p ueberneon
```

## 9. 进度（收尾回填）

| 计划步骤 | 实际 | 备注 |
|---|---|---|
| 1 对话头部只显示会话标题 | `9dba024` | 新增 `chat_header_title()`（`apps/desktop/src/app/mod.rs`）；`chat_view` 删掉 `material_name` |
| 2 启动不再替用户选材 | `3c2a344` | 删 `reload_materials` 里的 `Some(0)`；`materials_hint(has_materials)` 两句空态 |
| 3 候选页只报计数 | `74875ea` | 新增 `candidates_header()`，删掉 `material_name` |
| 文档 | 本文件 + `docs/capabilities.md` 新增一行 | 证据列由 `capabilities_evidence` 机械校验通过 |

### 与计划的偏差

1. **`a_chat_tab_does_not_carry_material_context` 没改，另立了一条测试**。原计划第 2 步要
   「先显式选一份再断言」，实际读代码发现那条测试的 fixture 里根本没有材料，
   `is_some() == !materials.is_empty()` 恒为 `false == false`——它一直是绿的，改它没有信息量。
   改成**新增** `a_material_page_without_an_open_material_carries_nothing`：先导入一份 PDF、
   清掉选中，断言「站在材料页但没打开材料 → 不带」，再显式选中断言「打开了才带」。
   原测试原样保留。
2. **候选页状态标「半通」而不是「可用」**：界面不再声称材料，但候选列表本身仍按材料读
   （`list_candidates` 需要材料 id），那套「按材料说话」的界面还没做。
3. **一次操作事故（未影响提交）**：第 2 步改完、未提交时，为了验证测试在 bug 形状下会红，
   用 `git checkout <file>` 还原改动，把未提交的第 2 步一起清掉了。随后原样重做并提交
   `3c2a344`；红验证改在第 2 步**提交之后**用临时补丁做（临时补回 `Some(0)` →
   `reloading_materials_does_not_pick_one_for_you` 红在 `left: Some(0) / right: None` → 撤销补丁）。

### 验证结果

- `cargo test -p ueberneon-desktop`：185 passed / 0 failed（含 lib + 9 个集成测试文件）
- `cargo test -p ueberneon-desktop --test capabilities_evidence --test docs_hygiene`：全绿
- `cargo check -p ueberneon`：通过（只有 `block` 的 future-incompat 提示，非本次引入）
- `rg -n "对话 · |未选择材料" apps/desktop/src/app/mod.rs`：只剩注释与测试里的 bug 形状描述
- **人工验证：未做**（需要你自己跑，见 §8）

### 未做 / 后续

- 材料页、候选页「按材料说话」的整套界面（用户：「还没有做，就不考虑」）。
- 右侧分析面板（`apps/desktop/src/app/shell/agent_panel.rs:195`）仍按材料报页数/块数，
  当前隐藏（`ui.json` 里 `agent_visible: false`），本次不动。
- 累积式上下文（Agent 看到「这次聊过哪些材料」）——拍板取「现算」，未定是否要做。
- 从材料页直接开一个新对话（带那份材料）——未定。
