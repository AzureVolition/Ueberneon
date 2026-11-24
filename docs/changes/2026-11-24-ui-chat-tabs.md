# 左侧「新建对话」+ 默认落在对话 + 对话多页签

日期：2026-11-24
分支：`agent/ui-chat-tabs` ｜ worktree：`.worktrees/ui-chat-tabs`
来源：用户口述需求（2026-11-24）

## 0. 一句话

**打开就在对话里；左边一个「新建对话」，点一次开一个新对话页签，各自独立。**

## 1. 目标与验收

| # | 验收 | 怎么验 |
|---|---|---|
| V1 | 启动后直接停在对话界面（不再先到概览） | 打开 App 第一眼是对话框 |
| V2 | 左侧边栏有「新建对话」按钮，位置在导航分组之上 | 截图/人工 |
| V3 | 点「新建对话」→ 新增一个对话页签并切过去，输入框清空、上下文是新的 | 连开两个，来回切，各自的问答互不串 |
| V4 | 切走再切回，该页签的问答记录还在；关掉再开一个新对话，是空的 | 页签切换 |
| V5 | 关闭对话页签不删会话记录（重开 App 还能在侧栏会话列表里找到） | 关页签 → 重启 → 会话列表 |

## 2. 现状（每句都 `rg` 核过）

| # | 事实 | 位置 |
|---|---|---|
| S1 | 对话状态是**工作区级单例**，不属于任何页签：`chat_messages` / `chat_session` / `chat_input` / `asking` | `apps/desktop/src/app/mod.rs:837`、`:838`、`:839`、`:840` |
| S2 | 页签类型里有 `TabKind::Agent`，是「工作区级页面，各只有一个」 | `apps/desktop/src/app/mod.rs:98`（枚举）、`:104`（注释）、`:120`（`Agent` 单例语义） |
| S3 | 切到 Agent 页签时只是把 `center` 设成 `Chat` 并 `reload_chat` | `apps/desktop/src/app/shell/mod.rs:794`（`TabKind::Agent` 分支） |
| S4 | 启动默认页是概览 | `apps/desktop/src/app/mod.rs:1216`（`page: WorkspacePage::Overview`） |
| S5 | 左侧导航只有分组条目，没有动作按钮 | `apps/desktop/src/app/shell/navigation.rs:61`（`fn nav_tree`） |
| S6 | 会话 id 来自 `store.get_or_create_session(...)`，存进 `chat_session` | `apps/desktop/src/app/mod.rs:2958`（`self.chat_session = session`） |
| S7 | 页签会持久化并在下次启动恢复（`prefs` 里按 kind+id 存） | `apps/desktop/src/app/shell/mod.rs:272`（`restore_tabs`）、`apps/desktop/src/app/mod.rs:160`（`DocTab::pref`） |
| S8 | 对话渲染在 Agent 页的中间区 | `apps/desktop/src/app/pages/agent.rs:95`（`view.chat_view(cx)`） |

**结论**：现在的 `TabKind::Agent` 是一个「工作区单例」，而对话状态（消息、会话 id、输入框）
挂在工作区上而不是页签上。要「一个页签一个对话」，就必须把这块状态搬进页签。

## 3. 范围

**做**：

1. `TabKind::Agent` → `TabKind::Chat { session_id: String }`（一个对话页签一个会话）
2. 对话状态从工作区搬到「按会话 id 索引的表」：`chat_tabs: BTreeMap<String, ChatState>`，
   `ChatState { messages, input, asking, task, draft_prompt }`
3. 左侧导航顶部加「＋ 新建对话」，点它 = 建会话 + 开页签 + 切过去
4. 启动落点改成对话（见决策 D1）
5. 页签标题：`新对话` → 第一句提问的前 N 字（见决策 D2）
6. 旧偏好兼容：读到的 `agent` 页签转成 `chat`（带它原来的 `chat_session`）

**不做**（这一批）：

- 左侧会话列表（复开旧对话）——现在只有「新建」，重开靠页签恢复
- 对话内搜索、对话重命名、删除会话
- 把侧栏已有的精简对话（Agent 面板）合并进来

## 4. 数据与接口

**不需要迁移**：会话本身已经在 `chat_sessions` / `messages` 表里（S6），
这次只是把「哪个页签对应哪个会话」记在 UI 侧并持久化。

`prefs::TabPref` 需要能存 `chat` 这种页签：`kind: "chat"`、`id: Some(session_id)`。
旧值 `kind: "agent"` 在 `restore_tabs` 里映射成 `chat`（沿用保存的会话 id，没有就新建）。

## 5. 计划步骤（一步一个 commit）

| 步 | commit | 内容 | 验证 |
|---|---|---|---|
| 1 | `refactor(desktop): 对话状态按会话拆开` | 新增 `ChatState` + `chat_tabs`，把 `chat_messages`/`chat_session`/`chat_input`/`asking`/`ask_task` 迁进去；现有 Agent 页签改用默认会话 | `cargo test -p ueberneon-desktop` |
| 2 | `feat(desktop): 对话页签（TabKind::Chat）` | 枚举换掉、`apply_tab` 分支、`DocTab::pref`、`restore_tabs` 兼容 `agent` | 同上 |
| 3 | `feat(desktop): 左侧「新建对话」` | 导航顶部按钮 + `new_chat_tab()`（建会话、开页签、切过去、清输入） | 一条 UI 测试：连开两个 → 两个会话 id 不同 |
| 4 | `feat(desktop): 启动落在对话` | 默认 `page` / `center` / 首次恢复时激活 chat 页签 | 一条 UI 测试：新建视图后 `page == Agent`、`center == Chat` |
| 5 | `docs: 收口` | `capabilities.md` 对应行 + 本文件进度 | 文档校验 |

## 6. 风险 / 回滚

| 风险 | 应对 |
|---|---|
| 对话状态搬家会碰到 `ask_question` / `reload_chat` / `apply_reply` 三处，漏一处就串话 | 每步都跑 `cargo test -p ueberneon-desktop`；第 3 步补「两个对话不串」的测试 |
| 旧偏好里的 `agent` 页签读不出来 → 用户上次的对话消失 | `restore_tabs` 里显式兼容，测试覆盖 |
| 启动强制落对话，可能让想直接看材料的人多一次点击 | 见 D1：只改首次启动 or 每次都这样 |

回滚：`git revert` 整批；没有迁移，不涉及数据。

## 7. 需要你拍板

| # | 问题 | 我的建议 |
|---|---|---|
| **D1** | 「默认进对话」是**每次都这样**，还是只在**首次启动 / 没有页签可恢复时**？ | 每次都落在对话（你说的「默认进入的就是对话界面」），恢复的其它页签仍然在标签栏里 |
| **D2** | 对话页签的标题 | 「新对话」，发出第一句后变成该句前 14 字 |
| **D3** | 关闭对话页签时，会话记录 | 保留（不删库），以后左侧会话列表能找回 |
| **D4** | 「新建对话」放哪 | 左侧导航**最上面**（分组之上），一个整行按钮 `＋ 新建对话` |

## 8. 验证命令

```bash
cargo test -p ueberneon-desktop
cargo test -p ueberneon-desktop --test capabilities_evidence --test docs_hygiene
```

手动（两行）：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-chat-tabs
scripts/dev-desktop.sh
```

## 9. 进度（收尾回填）

| 计划步骤 | 实际 | 备注 |
|---|---|---|
| 1 对话状态按会话拆开 | `ChatState` + `chat_tabs: BTreeMap<session_id, ChatState>` + `active_chat` | 与第 2 步同一次提交：两者互相依赖，拆开中间态编不过 |
| 2 `TabKind::Chat` | 换掉 `TabKind::Agent`；`pref` 存 `("chat", Some(session_id))`；`restore_tabs` 兼容旧 `"agent"` | — |
| 3 左侧「新建对话」 | `navigation.rs` 分组之上一个整行按钮 → `WorkspaceView::new_chat_tab` | — |
| 4 启动落对话 | `page: Agent`、`center: Chat`；`restore_tabs` 之后 `ensure_chat_tab` | — |
| 5 文档 | 本文件 + `capabilities.md` 新增一行 | — |

### 偏差 / 过程中发现的两件事

1. **切回页签不能重读库**。第一版 `open_chat` 在「状态已存在」时也 `reload_chat`，
   而库里只有**回答已落地**的轮次——切走再切回来，正在提问的那一轮就没了。
   改成：状态已存在时不碰历史；只有新建状态时才从库读一次。
2. **`ensure_chat_tab` 必须走 `activate_tab`**。只设 `center` 不设 `page`，
   会出现「中间区是对话、页面还是知识」的错位（`ui_prefs_survive_a_new_window`
   当场抓到）。走 `activate_tab → apply_tab → open_chat` 三者一起对上。

### 决策落地（§7）

| # | 拍板 | 落地 |
|---|---|---|
| D1 | 每次都落在对话 | `new()` 默认 `page: Agent` + `restore_tabs` 后 `ensure_chat_tab` |
| D2 | 页签标题「新对话」→ 首句摘要 | 新页签叫「新对话」；发出第一句后改成该句前 14 字（测试 `the_chat_tab_is_renamed_by_the_first_question`） |
| D3 | 关页签不删会话 | 只丢 `ChatState`（含进行中的请求）；`agent_sessions` 行不动 |
| D4 | 按钮在导航最上面 | `navigation.rs` 分组之前整行 `＋ 新建对话` |

### 顺带修掉的一个老 bug（用户追问才发现的）

用户问「为什么会有 当前: 园林设计」。查下来是状态栏的问题，不是数据的问题：

- 状态栏的「当前：」按 plan → material → concept **跨页兜底**；
- 而 `current_material` 在 `reload_materials` 里被设成 `Some(0)`（列表第一份材料）；
- 于是站在对话页也会显示「当前：园林设计」——库里排第一的那份材料的标题。

修法：`WorkspaceView::status_context()` 只按**当前页面**说话（计划页说计划、
材料页说材料、知识页说概念，其它页不显示）。测试 `the_status_bar_only_names_what_you_are_actually_looking_at`
在 bug 形状下会红（默认视图在对话页 → 必须是 `None`）。

那份「园林设计」本身是一份 `web_snapshot` 材料，2026-11-24 11:12 由**已撤掉的
「找依据」面板**抓回来的测试残留，不是这批改动产生的。

### 未做（这次不碰）

- 左侧会话列表（复开旧对话）
- 关闭页签时若正在请求，界面上没有提示「这次回答被取消了」
