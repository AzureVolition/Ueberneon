# 对话内阅读器（chat reader dock）

日期：2026-12-04
分支：`agent/chat-reader-dock`（worktree：`.worktrees/chat-reader-dock`）
状态：**待用户确认，未开始实现**

---

## 1. 目标与验收标准

用户原话（2026-12-04）：

> 我希望在对话中可以打开阅读器，可以引用阅读器中的内容，pdf 的话可以选中右键。
> 然后这里的阅读器不是新窗口，可以最小化。在对话的输入上方，显示现在本对话中打开的阅读器的页签。

拆成六条可验收项：

| 编号 | 验收标准 |
|---|---|
| A1 | 对话页签里能打开材料。阅读区与消息列表**互斥地占同一块面积**（不是分栏、不是浮层）。页签条常驻在输入框上方。 |
| A2 | 发送消息时阅读区**自动收起**；点页签或右端 `▾` 重新展开。收起时消息列表回满高。 |
| A3 | 页签是**会话级**：切到另一个对话，看到的是那个对话自己开着的书；重启后每个对话的页签、激活项、收起态各自恢复。 |
| A4 | 选中文字右键 → 「引用到对话」→ 输入框上方出现引用卡片 → 发送时引用作为**一条独立的上下文条目**随请求送出（材料 + 页 + 行区间）。回答里的 citation chip 点回来落在原页并高亮。 |
| A5 | 独立阅读窗口**保留**，与对话内阅读器共用同一份阅读渲染代码与同一条页签栏，不写第二份。 |
| A6 | 既有右键四项（复制 / 识别公式 / 翻译 / 按选区搜概念）在对话内阅读器里同样可用。 |

A5/A6 是"复用"的验收，不是"没做坏"。

## 2. 范围 / 非目标

做：

- 把阅读状态从 `WorkspaceView` 抽成 `ReaderState`，阅读窗口与对话内阅读器共用
- `ChatState` 增加 `reader`、`quotes`、`reader_collapsed`
- 右键菜单与常驻选区条跟着阅读面板走，补一项「引用到对话」
- 引用 → `ContextSource` → 请求里的【材料片段】独立 message
- 页签栏改成"收一份页签列表"，两边共用同一条
- 页签 / 激活项 / 收起态持久化到 `ui.json`，按会话分键
- citation chip 在对话内**就地**打开，不再弹窗

非目标（明确不做）：

| 不做 | 原因 |
|---|---|
| 左右分栏、可拖拽分隔条 | 用户 2026-12-04 定的是"占据消息列表"，不是分栏 |
| 「引用并提问」按钮 | 用户 2026-12-04 明确"只要引用到对话" |
| 跨窗口事件广播 | 沿用 `docs/decisions/0007-reading-window.md` 的代价条：两窗口各持状态，靠重读库一致 |
| 页签存 SQLite | 页签是界面状态，不是领域状态（0007） |
| 改材料领域结构 / 加 migration | 本任务不碰 schema |
| 对话内阅读器的大纲 / 材料详情侧栏 | 那两个是"大屏读长书"的工具，留在独立窗口（见 §9 D6） |

## 3. 现状核对（每句都核过 `rg`，带 `path:line`）

1. 阅读在独立单例窗口：句柄 `reader_window`（`apps/desktop/src/app/mod.rs:1173`），打开入口
   `open_in_reader_window`（`apps/desktop/src/app/shell/mod.rs:565`），已开着就 `handle.update`
   往里加页签（`apps/desktop/src/app/shell/mod.rs:590`）。
2. 阅读渲染直接读窗口字段：`render_reader(view, cx)` 第一句就是
   `view.current_material`（`apps/desktop/src/app/pages/materials.rs:119-120`）。
3. 阅读状态二十余字段挂在 `WorkspaceView`：`apps/desktop/src/app/mod.rs:843-947`
   （`materials` / `current_material` / `page_index` / `reader_pages` / `reader_metrics` /
   `reader_page_images` / `reader_scroll` / `selection` / `selection_menu` / `pdf_cache` …）。
   这解释了为什么"每个对话一套阅读器"必须先搬家——不是可见性问题，是归属问题。
4. 材料页签借的是窗口文档页签：`reader_tab_ids` 从 `self.tabs` 里 `filter` 出
   `TabKind::Material`（`apps/desktop/src/app/reading/tabs.rs:41-50`）。
5. 页签栏渲染的是 `view.tabs`（`apps/desktop/src/app/shell/tabs.rs:93` 的
   `.children(view.tabs.iter()...)`），主窗口与阅读窗口共用一条（`:65`）。
   **对话内页签条如果自己画一条，就是第三份实现**，直接违反
   `docs/product/capabilities-spec.md:198-199`（"页签栏只有一条实现"）。
6. 右键菜单挂在**窗口壳**上，不在阅读面板里：`selection_menu` 定义在
   `apps/desktop/src/app/shell/reader.rs:222`，由窗口壳 render 调用
   （`apps/desktop/src/app/shell/reader.rs:91`）。所以它今天只可能出现在独立窗口里。
7. 菜单四项：复制 / 识别公式 / 翻译 / 按选区搜概念（`apps/desktop/src/app/shell/reader.rs:258-261`）。
8. 对话输入区是一行（`apps/desktop/src/app/chat.rs:951` 的
   `h_flex().p_2().gap_2().border_t_1()`），页签条就插在它上面。
9. `ChatState.preset` 是死字段：定义在 `apps/desktop/src/app/mod.rs:590`，全仓库只有一处
   **清空**（`apps/desktop/src/app/chat.rs:379`），没有一处赋值。
10. 提问焦点现在取 `current_material`：`chat_focus`（`apps/desktop/src/app/chat_tabs.rs:31-56`）。
11. 引用送到模型的形状已经存在：`ContextSource`（`crates/agent/src/chat.rs:52-66`）、
    `MaterialSpan`（`crates/agent/src/chat.rs:75-80`）、请求里的独立一条
    【材料片段】（`crates/agent/src/chat.rs:353-370`，`build_chat_request` 在 `:338`）。
12. citation chip 点击走 `open_evidence`（`apps/desktop/src/app/chat.rs:899` →
    `apps/desktop/src/app/knowledge_actions.rs:9-17`），那里直接开阅读窗口。
13. 页签偏好全局一份：`reader_tabs` / `reader_active`（`apps/desktop/src/app/prefs.rs:59-60`）。
14. 0007 的「未决」第一条正是本任务要做的事：选区 → 对话的投递没接
    （`docs/decisions/0007-reading-window.md:36`）。

## 4. 计划步骤（每步一个 commit，S1 是纯搬家）

| 步 | commit | 内容 | 行为变化 |
|---|---|---|---|
| S1 | `refactor(desktop): 抽出 ReaderState` | 新建 `apps/desktop/src/app/reader_state.rs`：`ReaderState { tabs: Vec<ReaderTab>, active, page_index, zoom, outline, panel, selection, selection_menu, page_bounds, pages 缓存, scroll }`；`render_reader` 改成收 `&mut ReaderState`；`reading/*` 五个模块的接线换成 `state` | 无。ui_tests 只改接线，不改断言 |
| S2 | `refactor(desktop): 页签栏收一份列表` | `workspace_tabs` 不再读 `view.tabs`，改成收 `TabSource`（窗口页签 / 阅读页签）；`TabStripMode::READER` 保留 | 无 |
| S3 | `refactor(desktop): 右键菜单与选区条跟着阅读面板` | `selection_menu` 从 `shell/reader.rs` 搬到阅读面板内渲染（这样任何宿主都自动有） | 无（独立窗口里位置不变） |
| S4 | `feat(desktop): 对话内阅读器占消息区` | `ChatState.reader` / `reader_collapsed`；`chat_view` 里阅读区与消息列表互斥；页签条常驻输入框上方；`ask()` 里 `reader_collapsed = true` | 新界面 |
| S5 | `feat(desktop): 引用到对话` | `Quote` 类型与引用条；菜单加「引用到对话」；`chat_focus` 改读 `chat.reader` | 新动作 |
| S6 | `feat(agent): 引用作为一条独立上下文` | 引用 → `ContextSource`（带 `MaterialSpan`）→ 请求里的【材料片段】；超长截断并标注 | 请求形状 +1 条 |
| S7 | `feat(desktop): 三处入口` | citation chip 就地打开；页签条 `⊕` 打开材料；材料库双击保持开独立窗口 | 跳转不再跨窗口 |
| S8 | `feat(desktop): 会话级持久化` | `ui.json` 增 `chat_readers` / `chat_reader_active` / `chat_reader_collapsed` | 重启可恢复 |
| S9 | `docs: 0010 与能力表` | ADR 0010；`capabilities.md` 两行；`capabilities-spec.md` §2 一条；`GLOSSARY.md` 三个词 | 无 |

每一步都要 `cargo check -p ueberneon-desktop` 可编译、`cargo test -p ueberneon-desktop` 绿。

## 5. 涉及文件

| 文件 | 改什么 | 风险 |
|---|---|---|
| `apps/desktop/src/app/reader_state.rs`（新） | `ReaderState` / `ReaderTab` / `quote_selection` | 新文件，风险集中在调用方 |
| `apps/desktop/src/app/mod.rs` | `WorkspaceView` 瘦身；`ChatState` 加 `reader`/`quotes`/`reader_collapsed`；`preset` 删掉 | 高：字段被 6 个模块读 |
| `apps/desktop/src/app/reading/{view,geometry,load,selection,search,tabs}.rs` | 接线从 `view.*` 换成 `state.*` | 中：纯机械 |
| `apps/desktop/src/app/pages/materials.rs` | `render_reader(state, library, cx)` | 中 |
| `apps/desktop/src/app/shell/tabs.rs` | `TabSource` 参数化 | 中：页签栏是两份窗口共用 |
| `apps/desktop/src/app/shell/reader.rs` | 去掉菜单渲染，只留窗口外壳 | 低 |
| `apps/desktop/src/app/shell/mod.rs` | 阅读窗口造一份 `ReaderState` | 中 |
| `apps/desktop/src/app/chat.rs` | 布局、发送自动收起、引用条、chip 就地打开 | 高：1312 行的核心视图 |
| `apps/desktop/src/app/chat_tabs.rs` | `chat_focus` 读 `chat.reader` | 低 |
| `apps/desktop/src/app/prefs.rs` | 三个可选字段（`#[serde(default)]`） | 低：旧文件照读 |
| `crates/agent/src/chat.rs` | 引用拼进【材料片段】 | 中：动的是请求形状 |
| `apps/desktop/src/app/ui_tests.rs` | 新契约的断言 | 高：5917 行，别放宽断言 |

## 6. 数据与迁移

无 migration。`ui.json` 只增带 `#[serde(default)]` 的字段：

```json
"chat_readers": { "<session_id>": ["m1", "m2"] },
"chat_reader_active": { "<session_id>": 1 },
"chat_reader_collapsed": { "<session_id>": false }
```

页码权威仍在 `material_progress`（`apps/desktop/src/app/prefs.rs` 顶部注释即此规矩），
不新增位置表。

## 7. 风险与回滚

| 风险 | 说明 | 处理 |
|---|---|---|
| R1 搬家面积大 | `mod.rs:843-947` 二十余字段被 `reading/*` 六个模块读 | S1 单独成 commit 且**行为不变**；出问题只 revert S1 |
| R2 测试改断言 | `ui_tests.rs` 里阅读相关断言很多 | S1 只改接线；真要改断言的，commit message 写明"契约改动，不是放宽" |
| R3 页码双写 | 对话内阅读器与独立窗口都会写 `material_progress` | 最后写者胜。同一本书两处看，以最近一次为准；不建第二张表 |
| R4 引用体积 | 三击整栏会选一大段 | 引用超过 2000 字截断，请求里标注「已截断」（§9 D1） |
| R5 第三份页签栏 | 对话内页签条最容易顺手自己画 | S2 先参数化，S4 才允许用；测试守"两边同一组件" |

回滚：任一步都是独立 commit，`git revert <step>` 即可；S4 之后要整体回退就按 S8→S4 逆序。

## 8. 验证命令与测试

新契约的测试名（先定名，实现时补）：

- `a_docked_reader_takes_the_message_area`
- `sending_a_message_collapses_the_docked_reader`
- `each_conversation_keeps_its_own_reader_tabs`
- `reopening_the_app_restores_each_conversations_tabs`
- `quoting_a_selection_puts_a_chip_above_the_input`
- `a_quote_travels_as_its_own_context_message`
- `a_citation_chip_opens_in_the_conversation`
- `the_reader_window_and_the_dock_render_the_same_panel`
- `the_tab_strip_is_one_component_for_both_hosts`

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/chat-reader-dock
cargo fmt -p ueberneon-desktop
cargo check -p ueberneon-desktop
cargo test  -p ueberneon-desktop
cargo test  -p ueberneon-agent
cargo check --workspace
scripts/dev-desktop.sh
```

## 9. 待你拍板的决策点

| # | 决策 | 我的建议 |
|---|---|---|
| D1 | 一次引用的字数上限 | 2000 字截断，并在请求里标「已截断」 |
| D2 | 流式回答期间保持收起？ | 保持收起（回答一出现就能看见）；你手动展开后不再自动收起，直到下一次发送 |
| D3 | 一个对话能开几本 | 不设上限，页签条横向滚动 + 溢出 `⋯`（现成能力） |
| D4 | 页签条 `⊕` 的选择器 | 小列表（本对话已开的在上，其余按最近阅读），不做整页选择器 |
| D5 | 0007 怎么处理 | 新写 ADR `0010-reader-in-conversation.md`，0007 上加一行"第 2 条已由 0010 部分修正"；不 `git mv`（0007 关于"材料库双击开窗口"的判断仍然有效） |
| D6 | 对话内阅读器要不要大纲 / 材料详情 / 页级搜索 | 都不要：那三样是大屏读长书的工具，留在独立窗口。**这条会带来"两处阅读能力不等"**，你认不认？ |

## 10. 进度

- [x] 需求澄清（Q1–Q6 已答）
- [x] 原型（对话内阅读器：占消息区 / 发送收起 / 引用到对话 / 页签条）
- [x] 现状核对（§3，14 条全部 `rg` 核过）
- [ ] **用户确认本文档**
- [ ] S1 起开始实现
