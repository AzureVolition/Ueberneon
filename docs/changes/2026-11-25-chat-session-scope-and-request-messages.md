# 会话不挂材料；message 表是真相，request 由 message 构建

日期：2026-11-25
分支：`agent/ui-chat-tabs`（继续叠）
worktree：`.worktrees/ui-chat-tabs`
来源：用户「material_id 删除。你没有明白我的意思，上下文就是 message 表的内容，
而 request 每次是由 message 的内容构建的」

## 0. 一句话

**消息表是唯一真相：一条 message 一行（system 也在里面）。request 不再是落库的东西，
而是每次从这些 message 现拼出来；「上下文」面板显示的就是这张表的内容。**

## 1. 现状（`sqlite3 .schema` + `rg` 核过）

| # | 事实 | 位置 |
|---|---|---|
| S1 | `agent_sessions.material_id` + 唯一索引 → 一份材料只能有一个会话 | `migrations/0004_agent_workspace.sql:9`–`:19`；真库 `.schema` |
| S2 | `get_or_create_session(material_id, title)` 是这份关联唯一读点，生产代码全传 `None` | `crates/storage/src/store.rs:3935`；`agent_loop.rs:385` 等 |
| S3 | 请求被**整份 JSON 落库**（`role="request"`），system 因此没有自己的行 | `apps/desktop/src/app/agent_loop.rs:190`–`:198` |
| S4 | 请求的拼装：`system(CHAT_SYSTEM+UNTRUSTED_RULE)` → 最近 6 轮历史 → `【来源】…【问题】…` 的 user | `crates/agent/src/chat.rs:351`–`:391` |
| S5 | 落库的 user 行是**你敲的原话**，不是 S4 里那条组装好的 user | `apps/desktop/src/app/agent_loop.rs:199` |
| S6 | 循环的 sink 对 system 直接跳过 | `apps/desktop/src/app/agent_loop.rs:78` |
| S7 | `messages(session)` 被对话、分叉、上下文、引用归属共用 | `crates/storage/src/store.rs:4160` |
| S8 | 本机 sqlite3 3.51、仓库 bundled 3.45 都支持 `DROP COLUMN`（真库副本上实测通过） | `Cargo.lock:5146` |

## 2. 拍板

| # | 问题 | 决定 | 理由 |
|---|---|---|---|
| D1 | 会话与材料 | **删掉关联**：`DROP INDEX idx_agent_sessions_material` + `ALTER TABLE agent_sessions DROP COLUMN material_id` | 用户明确；材料是组请求时引入的上下文，可能多个，不绑死一段对话 |
| D2 | 真相在哪 | **message 表**。一行一条 message，含 `system`；`request` 不再写新行 | 用户：上下文就是 message 表的内容，request 由它构建 |
| D3 | 组装后的输入怎么存 | user 行的 `content` 存**模型真正收到的那段**（含 `【来源】`），新增 `raw_content` 存你敲的原话 | "request 由 message 构建"要求 message 里就是发出去的东西；而聊天气泡要显示原话，所以两个都留 |
| D4 | system 怎么落 | 会话里**第一条**请求写一行 `system`；之后只有文本变了才再写 | 每次请求重复写同一段提示词只是噪音；"变过"这件事仍然可查 |
| D5 | 老 request 行 | 不迁移、不删除，视图里忽略（`role="request"` 不进任何列表） | 老会话的 user 行没有 `raw_content`，回退读 `content` 即可；编造迁移会假装我们知道当时发了什么 |
| D6 | 上下文视图 | 就是 `messages(session)` 逐条：`system` / `你` / `Agent` / `工具返回`，一行一块、默认收起、露 ≤60 字预览 | 用户上一轮已经定过的形状；现在 system 终于有行可显示 |
| D7 | 聊天气泡 | user 用 `raw_content`（老行回退 `content`） | 气泡里不该出现一大段 `【来源】` |
| D8 | 检索结果（【来源】） | 属于 message 内容，跟着 user 行落库；**不再有第二份 JSON** | 这是"重启后能重建同一个 request"的前提 |
| D9 | 工具续跑的请求 | 不再单独记录任何"请求"——续跑产生的 assistant/tool 行本来就是 message | 用户要的粒度是 message，不是 payload |

## 3. 范围

**做**：

1. migration `0013_session_scope_and_message_raw_content.sql`：去列/去索引 + `raw_content` 列
2. `ask`：删掉 request JSON 落库；写 `system` 行（首次/变化时）；user 行存组装后的 `content` + 原话 `raw_content`
3. storage：删 `get_or_create_session`（改 `new_session(title)`）；`ChatMessageRecord` 加 `raw_content`；`messages()` 不变（全量，含 system，跳过 `request`）
4. 对话视图：user 气泡读 `raw_content`
5. 上下文视图：`context_entries` 处理 `system`（老 `request` 行忽略）
6. 测试：见 §7

**不做**：

- 老 request 行迁移成 message 行
- 分叉/删除逻辑的大改（它们只按 user 行切轮，system 行跟着相邻轮次走）
- 检索结果的"当时快照 vs 现在重查"对比工具

## 4. 计划步骤

| 步 | commit | 内容 | 验证 |
|---|---|---|---|
| 1 | `docs(scope)` | 本文件 | — |
| 2 | `schema(storage): 0013 会话去材料关联、消息加 raw_content` | migration + `new_session` + 记录字段 | `cargo test -p ueberneon-storage` |
| 3 | `feat(agent): 消息表成为真相（system 落行、组装输入进 content）` | `ask` 改写 + 断言 | 桌面测试 |
| 4 | `feat(desktop): 上下文显示 system，气泡显示原话` | `context_entries` + `chat_history` | 桌面测试 |
| 5 | `docs: 能力表与变更文档收尾` | `capabilities.md` | `capabilities_evidence` + `docs_hygiene` |

## 5. 涉及的文件

| 文件 | 改动 |
|---|---|
| `migrations/0013_session_scope_and_message_raw_content.sql` | 新增 |
| `crates/storage/src/store.rs` | `ChatMessageRecord.raw_content`、`new_session`、`append_*` 支持 raw_content、测试 |
| `apps/desktop/src/app/agent_loop.rs` | 写 system 行、user 行双字段、删 request 落库、断言 |
| `apps/desktop/src/app/mod.rs` | `chat_history`（原话）、`context_entries`（system） |
| `docs/capabilities.md` | 相关行 |

**有 migration（只追加）。**

## 6. 风险与回滚

| 风险 | 处理 |
|---|---|
| `raw_content` 与 `content` 双写不一致 | 只有 user 行同时有两者，写入点只有 `ask` 一处；测试断言两者分别为原话与组装文本 |
| system 行让"一轮"的边界判定变复杂 | `round_bounds` 只在 `user`/`request` 上切轮，system 行跟着前一轮走；fork 复制时一并带走 |
| 老对话没有 raw_content | `chat_history` 回退 `content`（老行 content 本来就是原话） |
| 上下文列表变长（system + 全部对话行） | 默认收起一行一个；system 只有一两行 |
| 删列后旧代码不兼容 | 全仓 `rg material_id` 已确认只有 `get_or_create_session` 一处读；一并删掉 |

## 7. 验证

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-chat-tabs
cargo fmt -p ueberneon-storage -p ueberneon-desktop
cargo test -p ueberneon-storage
cargo test -p ueberneon-desktop
```

| 测试 | 断言（bug 形状下会红） |
|---|---|
| `migrations_drop_the_material_link` | `pragma_table_info('agent_sessions')` 里没有 `material_id` |
| `the_user_message_keeps_both_the_question_and_what_was_sent` | 一次提问后：user 行 `content` 含 `【来源】`，`raw_content` 是原话 |
| `the_system_prompt_is_a_message_row_once` | 两次提问只多出一行 system（文本没变不重复写） |
| `the_request_is_rebuilt_from_messages` | 用 `messages()` 走 `build_chat_request` 能得到与 `sent` 相同的 role 序列 |
| `context_entries_show_the_system_prompt` | system 行 → 「系统提示」条目，正文围栏 |
| `chat_bubble_shows_the_original_question` | `chat_history` 的 user turn 是原话，不是 `【来源】` 版 |

手动验证：问两次 → 上下文里只有一行「系统提示」；气泡里只有你的原话；重启后上下文仍能看到当时的 system 与组装输入。

## 8. 与上一版计划的差异

上一版（`request_messages` 新表 + `request_id`/`seq`）作废：用户指出 request 是由 message
构建出来的派生结果，不该有"请求快照"这层存储。现在改为**只有 message 表**，`raw_content`
一列换掉整张快照表。

## 9. 收尾（实际改动 / 偏差 / 验证）

**实现摘要**：

| 层 | 内容 |
|---|---|
| migration `0013` | `DROP INDEX idx_agent_sessions_material` → `DROP COLUMN material_id` → `ADD COLUMN raw_content` |
| storage | `ChatMessageRecord.raw_content`；`append_user_message`（content = 发出去的那段，raw = 原话）；`ensure_system_message`（文本没变不重复写）；`messages()` 过滤历史 `request` 行；`get_or_create_session` → `new_session` |
| agent | `ask` 删掉 request JSON 落库，改写成 system 行 + user 行（双字段） |
| desktop | 气泡读 `raw_content`；`context_entries` 增 `system`（围栏、不跑公式） |
| 文档 | `capabilities.md` 新增两行、上下文行补证据 |

**偏差**：

1. 计划的 "User 行双字段" 用**先 append 再 UPDATE** 实现（`append_user_message`），而不是给 `append_message` 加参数——后者有 30 多个测试调用点，加参数纯属噪音。
2. `messages()` 顺手过滤了 `role='request'`（计划里只写了"视图忽略"）。放在 storage 一处过滤，分叉/上下文/对话就不用各记一次。副作用：分叉不再复制历史 legacy request 行（本来也是日志）。
3. 旧的 storage 分叉测试用 `request` 行当骨架，filter 上线后行数从 8 变 6，断言一并更新。

**验证结果**：

- `cargo test -p ueberneon-storage` → 91 passed（+4）
- `cargo test -p ueberneon-desktop` → 175 passed（+2）
- `capabilities_evidence` / `docs_hygiene` 通过；`cargo check` 无 warning

**仍未验证（只能人做）**：真库迁移后重启的观感、上下文里「系统提示」的排版；能力表停在 `半通`。

**未做**：

- 老 `request` 行迁移成 message 行（历史数据只有 JSON，编造迁移等于假装知道当时发了什么）
- 分叉复制历史请求行（现在 request 行不进 `messages()`）
- 每次 LLM 调用（工具续跑那几跳）的 system 变化留痕——续跑用的仍是同一份 system
