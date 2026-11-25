# 新建对话不落库 · 复用空对话 · 会话列表即时刷新 · 发送后清空输入框

日期：2026-11-25
分支：`agent/ui-chat-tabs`（继续叠）
worktree：`.worktrees/ui-chat-tabs`
来源：用户「新建对话和对话列表出现这个对话有几秒的时延；点击新建对话如果有空对话应该跳转到这个空对话而不是创建新对话；只是新建对话不应该存库，而是真正发起对话的时候；发送对话后，发送内容还留在对话框里」

## 0. 一句话

**「新建对话」只是开一块草稿纸，点第一下发送才真正建会话；所以列表不再有"晚几秒才冒出来"的条目，也不会被一串空会话塞满；发出去的问题从输入框里消失。**

## 1. 现状（逐条 `rg` 核过）

| # | 事实 | 位置 |
|---|---|---|
| S1 | 「新建对话」立刻写库：`get_or_create_session(None, "新对话")` 插一行 | `apps/desktop/src/app/mod.rs:3349`、`:3350`；`crates/storage/src/store.rs:3806` |
| S2 | 列表只在三处重读：启动、回答落地、删除对话之后。新建时不读 → 新会话要等第一轮答完才出现在导航里（这就是"几秒"） | `apps/desktop/src/app/mod.rs:1442`、`:3500`、`:3288`；列表渲染 `apps/desktop/src/app/shell/navigation.rs:105` |
| S3 | `ChatState` 没有"这份对话还没落库"的概念，页签 id 一律当真实会话 id 用 | `apps/desktop/src/app/mod.rs:507` |
| S4 | `agent_messages.session_id` 有外键指向 `agent_sessions(id)` → **消息写进去之前会话行必须存在**，所以"懒建"的落点只能在真正发问那一刻（不能在后台循环里） | `migrations/0004_agent_workspace.sql:23`、`crates/storage/src/sqlite.rs:12` |
| S5 | `ask()` 读完输入框的值就往下走，**从不回写清空** | `apps/desktop/src/app/mod.rs:3372`（`chat.input.read(cx).value()` 之后无 `set_value`） |
| S6 | `go_to(对话)` 每次都会 `new_chat_tab`；旧偏好里的 `agent` 页签恢复时也会 `get_or_create_session` | `apps/desktop/src/app/shell/mod.rs:152`、`:342` |
| S7 | 已有先例：输入框清空是 `state.set_value("", window, cx)`，需要 `Window` | `apps/desktop/src/app/mod.rs:1616`、`:1672` |

## 2. 拍板

| # | 问题 | 决定 | 理由 |
|---|---|---|---|
| D1 | 草稿怎么表示 | 页签 id 用**客户端生成的**会话 id（`Store::next_id("session")`），`ChatState` 加 `persisted: bool`；库里没有对应行 | 保持"页签 → 会话 id"这套现有寻址不变，偏好持久化、fork、删对话都不用改形状；换成 `Option<id>` 会波及全部调用点 |
| D2 | 什么时候落库 | 第一次真正提问时，**在起后台任务之前**插入会话行 | S4：循环一开跑就写消息，行必须先有；放到后台里就晚了 |
| D3 | 新建对话遇到空对话 | 依次找：① 已经开着的空对话页签（草稿或 0 消息）→ 切过去；② 库里的 0 消息会话 → 打开它；③ 都没有才开新草稿 | 用户明确要求；顺带把 S6 那两条"一导航就多一个会话"的副作用一起收掉 |
| D4 | 列表怎么及时 | 落库那一刻立刻 `reload_chat_sessions()`，不等回答 | 回答要好几秒，条目不该跟着回答走 |
| D5 | 会话标题 | 落库时用 `新对话`；第一句提问同时写进页签标题与库里的标题 | 列表里立刻能认出是哪段对话，不必等回答回来再改名 |
| D6 | 发送后输入框 | `ask` 拆出 `take_question(window, cx)`：读值、判空、清空一次做完 | 清空要 `Window`（S7），而"读值+清空"必须成对，拆开迟早有一次只读不清 |
| D7 | 清空放哪一步 | 放在**模型配置检查之后** | 配置缺失时提前返回，这时清空等于把用户的问题吞掉 |
| D8 | 恢复的草稿页签 | 重启后照旧恢复成草稿（id 在偏好里），第一次提问时用同一个 id 落库 | 少一条"草稿恢复后 id 变了"的分支 |

## 3. 范围

**做**：

1. `Store::create_session(id, title)`：用调用方给的 id 建会话（已存在就什么都不做）
2. `Store::session_exists(id)`
3. `new_chat_tab`：按 D3 复用空对话；不再写库，开草稿
4. `open_chat`：`persisted` 由 `session_exists` 决定（重启恢复的草稿仍认得出自己没落库）
5. `ask`：拆 `take_question`；配置检查后落库 → `reload_chat_sessions()` → 写标题
6. 旧偏好 `agent` 页签分支改成开草稿（不再顺手建会话）
7. 测试：新增 4 条，改 5 条（见 §7）

**不做**：

- 草稿自动清理（关掉草稿页签就够；库里本来就没有行）
- 会话切换时的自动命名、置顶、搜索
- 改 `chat_tabs` 的键形状（D1）

## 4. 计划步骤（一步一个 commit）

| 步 | commit | 内容 | 验证 |
|---|---|---|---|
| 1 | `docs(scope)` | 本文件 | — |
| 2 | `feat(storage): 指定 id 建会话 + 查询会话是否存在` | `create_session`、`session_exists` | `cargo test -p ueberneon-storage` |
| 3 | `refactor(desktop): 新建对话不落库，复用空对话` | `ChatState.persisted`、`open_chat` 派生、`new_chat_tab` 三步复用、`agent` 旧偏好改草稿 | 桌面测试 |
| 4 | `feat(desktop): 首问才落库，列表立刻刷新` | `persist_chat` + `ask` 里落库 → 重读列表 → 写标题 | 桌面测试 |
| 5 | `fix(desktop): 发送后清空输入框` | `take_question(window, cx)`，`ask` 改签名，三个调用点 | 桌面测试 |
| 6 | `docs: 能力表与变更文档收尾` | `capabilities.md` | `capabilities_evidence` + `docs_hygiene` |

## 5. 涉及的文件

| 文件 | 改动 |
|---|---|
| `crates/storage/src/store.rs` | +`create_session` +`session_exists` +2 测试 |
| `apps/desktop/src/app/mod.rs` | `ChatState.persisted`；`open_chat` / `new_chat_tab` / `ask` / 新 `take_question` + `persist_chat`；4 条新测试、5 条旧测试改造 |
| `apps/desktop/src/app/shell/mod.rs` | `agent` 旧偏好分支改草稿；`chat_view` 的发送按钮把 `window` 传进去 |
| `docs/capabilities.md` | 「多对话页签」「会话操作」两行证据 / 偏移补一句 |

**无 migration**、**无新依赖**。

## 6. 风险与回滚

| 风险 | 处理 |
|---|---|
| 落库时机挪动后，外键把消息写丢 | 落库在 `cx.spawn` 之前同步完成；失败就直接回状态栏并**不**发请求 |
| 复用空对话把用户想保留的一段空白对话抢走 | 复用的判定是"0 消息"，本来就没有内容可丢；不想要它的人删掉即可 |
| 重启恢复的草稿页签 id 与后来的会话撞车 | id 由 `next_id` 生成（uuid），撞车不可能；`create_session` 用 `ON CONFLICT DO NOTHING` 兜底 |
| 清空输入框把用户的问题吞掉 | D7：清空排在配置检查之后；`take_question` 的返回值就是发出去的那句话 |
| 5 条旧测试会红（它们在启动会话上直接 `append_message`） | 这正是要补的行为：先 `persist_chat` 再造数据；等价的断言只增不减 |

## 7. 验证

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-chat-tabs
cargo fmt -p ueberneon-storage -p ueberneon-desktop
cargo test -p ueberneon-storage
cargo test -p ueberneon-desktop
cargo check -p ueberneon-desktop
```

新测试：

| 测试 | bug 形状下会红的断言 |
|---|---|
| `a_new_chat_stays_a_draft_until_the_first_question` | 新建两次 → 库里 0 个会话、列表空、页签是同一个（把 `get_or_create_session` 放回去就红） |
| `persisting_a_draft_shows_it_in_the_list_at_once` | 落库后**立刻**在 `chat_sessions` 里（把 `reload_chat_sessions` 删掉就红） |
| `new_chat_jumps_to_the_existing_empty_conversation` | 库里已有一个空会话 → 点新建不开新页签、激活到它 |
| `sending_takes_the_question_and_clears_the_box` | 返回原句且输入框为空；空输入返回 `None` 且不清任何东西 |
| `a_session_can_be_created_with_a_chosen_id_once`（storage） | 同 id 建两次只有一行，标题不变 |

改：

| 测试 | 改法 |
|---|---|
| `deleting_a_conversation_closes_its_tab_and_falls_back` | 造消息前先 `persist_chat` |
| `the_chat_menu_arms_delete_before_deleting` | 同上 |
| `forking_a_chat_opens_a_new_tab_with_the_copy` | 同上 |
| `forking_at_the_second_round_brings_both_rounds` | 同上 |
| `the_session_list_opens_an_existing_conversation` | 两个会话都要先落库才有"列表里两个"可比 |

手动验证（用户）：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-chat-tabs
scripts/dev-desktop.sh
```

看四件事：点「新建对话」两次不该冒出两个条目、左列表不新增；发第一句话时列表**立刻**出现该会话；发完输入框是空的；再点「新建对话」跳回那个空对话。

## 8. 收尾（实际改动 / 偏差 / 未做）

**偏差 1（步骤合并）**：原计划把「不落库 + 复用」和「首问落库」拆成两个 commit，
实际合成一个。拆开时中间那个 commit 必然红：草稿没有落库路径，旧测试往草稿会话里
`append_message` 会直接撞外键（`FOREIGN KEY constraint failed`）。一个 commit 得让
HEAD 可编译可测，所以按"能独立成立的最小单位"合成一步。

**偏差 2（清空的位置）**：D6 原写「`take_question` 把读值、判空、清空一次做完」，
实现改成 `clear_question` 单独一步、排在模型配置检查之后。原因见 D7：配置缺失会提前
返回，若读值时就清空，用户敲的问题就没了。读与清空因此是"检查之前读、确认要发才清"。

**偏差 3（删除对话顺带支持草稿）**：草稿在库里没有行，`delete_session` 给 `None`，
原来的实现会报「没找到要删的对话」并且不关页签。改成：草稿 → 关页签 + 状态栏
「已关闭这个对话（它还没落库）」；关页签那段抽成 `close_chat`，两条路径共用。

**实现摘要**：

| 层 | 内容 |
|---|---|
| storage | `create_session(id, title)`（幂等、不覆盖标题）、`session_exists(id)` |
| desktop 状态 | `ChatState.persisted`（`open_chat` 用 `session_exists` 判定） |
| desktop 动作 | `chat_is_empty`（只问库）、`persist_chat`、`close_chat`、`clear_question`；`new_chat_tab` 三步复用；`ask` 里落库 + 清空 |
| desktop 界面 | 无新控件；发送按钮/回车把 `window` 带进 `ask` |
| 文档 | `capabilities.md` 新增「新建对话是草稿，第一句提问才落库」，另两行补证据 |

**验证结果**：

- `cargo test -p ueberneon-storage` → 87 passed（+2）
- `cargo test -p ueberneon-desktop` → 163 passed（+4，改 6 条）
- `capabilities_evidence` / `docs_hygiene` 通过
- 反向验证（把行为改回去看测试会不会红，两次都红）：
  - 去掉 `persist_chat` 里的 `reload_chat_sessions()` → `persisting_a_draft_shows_it_in_the_list_at_once` 红
  - 把 `new_chat_tab` 换回 `get_or_create_session` → `a_new_chat_stays_a_draft_until_the_first_question` 红

**未做 / 留待以后**：

- 手动验证（点新建对话、发第一句话、看列表与输入框）：只能由用户做，能力表停在 `半通`
- 草稿页签持久化后长期不用的清理：偏好里会留着草稿 id（库里没有行，不占存储），
  没做自动清理
- `go_to(对话)` 在"已有空对话"时跳到它而不是新开——这是 D3 的副作用，符合预期，
  但没给它单独写测试（`a_new_chat_stays_a_draft_until_the_first_question` 覆盖了同一段逻辑）
