# 检索结果单独成一条 message；彻底删掉 request 行与 raw_content

日期：2026-11-25
分支：`agent/ui-chat-tabs`（继续叠）
worktree：`.worktrees/ui-chat-tabs`
来源：用户「raw_content 是啥……表里的另一个字段是不是只是包了一层……role="context" 有必要加，这个是枚举吗。
老库的 request 彻底舍弃，这种设计不合理，然后看下 fork 那边的复制是否受影响」

## 0. 三个回答

1. **`raw_content` 是我上一轮自己加的列**：`content` 存"发出去的那段"（`【来源】…【问题】你`），
   `raw_content` 存你敲的原话（气泡用它）。它就是**一层包装的副本**——原话是 content 的子串。
2. **`role` 不是枚举**：SQLite 里是 `TEXT`，Rust 侧是 `String`（`ChatMessageRecord.role`），
   取值靠约定（现有 `user` / `assistant` / `tool` / `system` / `input` / `request`）。
   加 `context` 不需要改表结构，只需要各读取点认识它——本轮顺手把取值收进常量。
3. **fork 确实受影响**，两处（见 §2 D5）。

## 1. 现状（`rg` 核过）

| # | 事实 | 位置 |
|---|---|---|
| S1 | `raw_content` 是 0013 加的列，只有 `append_user_message` 写它 | `migrations/0013_…sql`、`crates/storage/src/store.rs`（`append_user_message`） |
| S2 | 请求拼装：system → 最近 6 轮历史 → `【来源】…【问题】…` 的 user | `crates/agent/src/chat.rs:351`–`:391` |
| S3 | 历史来自 UI 传的内存副本（`RunInput.history` 由 `ChatState.messages` 造） | `apps/desktop/src/app/mod.rs`（`ask`）、`apps/desktop/src/app/agent_loop.rs`（`RunInput.history`） |
| S4 | `round_bounds` 用 `user` / `request` 切轮，三处 `request` 分支 | `crates/storage/src/store.rs:4433`–`:4462` |
| S5 | 老库里仍有 `request` 行（整份 JSON，每次请求一份，含重复的 system 与整段历史） | 真库 `.schema` / 数据抽样 |
| S6 | `messages()` 现在靠 `role <> 'request'` 过滤挡着这些老行 | `crates/storage/src/store.rs` |

## 2. 拍板

| # | 问题 | 决定 | 理由 |
|---|---|---|---|
| D1 | `raw_content` | **删掉这一列**（migration `0014`）。user 行的 `content` 就是你敲的原话 | 用户：不要副本。原话是"一条 message"，不是"另一条消息的包装" |
| D2 | 检索结果 | **单独落一条 `role="context"` 的 message**，`content` 是 `【来源】…` 与它的不可信围栏 | 它是"这次请求带进来的上下文"，本来就不是用户说的话；拆开后 user 行干净，上下文视图也能看见 |
| D3 | 老 `request` 行 | **彻底删掉**（migration `0014` 里 `DELETE FROM agent_messages WHERE role='request'`） | 用户明确："这种设计不合理"。代价：老会话当时检索到哪几段材料无从查证——**不可恢复，已确认** |
| D4 | `role` 的表示 | 仍是 `TEXT`/`String`（SQLite 没有枚举），但在 storage 里加一组 `role::*` 常量，新代码只用常量 | 不改表结构、不动既有行；把"允许的取值"收在一处 |
| D5 | fork 受影响的两处 | ① `round_bounds` 的 `request` 分支换成 `context`：`context` 也算"下一轮的起点"，否则 fork 会把**下一轮**的检索结果复制进上一轮的分支；② 紧邻的 `system`/`context` 行跟随它下面那一轮（`start` 往前吃） | 不这么改，复制出来的分支会带着不属于它的来源 |
| D6 | 历史从哪来 | `ask` 改为**从库里读**历史（`store.messages`），删掉 `RunInput.history`（内存副本） | 用户："messages 作为唯一真相" |
| D7 | 请求拼装 | system → context（本次来源）→ 历史（最近 6 轮）→ user（原话） | 原话终于就是 user 行本身；检索结果以 message 形态出现，可回放 |
| D8 | 老会话的显示 | 老 request 行没了，`messages()` 不再需要过滤；老 user 行本来就存原话，气泡/上下文照常 | 不编造历史 |

## 3. 范围

**做**：

1. migration `0014_drop_request_rows_and_raw_content.sql`：删 request 行 + 删 `raw_content` 列
2. storage：删 `raw_content` 字段与 `append_user_message`；`role::*` 常量；`messages()` 去掉 `request` 过滤；`round_bounds` 换成 `context` 语义
3. `crates/agent/src/chat.rs`：`build_chat_request` 插入 context message，签名里的 `history` 由调用方从库里读
4. `apps/desktop`：`ask` 落 `system` / `context` / `user` 三类行，删 `RunInput.history`；`chat_history` 直接用 `content`；`context_entries` 认 `context`
5. 测试：见 §7（含 fork 的归属测试）

**不做**：老 request 行的任何回填/转换、`role` 改成 SQL 枚举或 CHECK 约束（老行仍有 `input`）、检索结果的去重。

## 4. 计划步骤

| 步 | commit | 内容 | 验证 |
|---|---|---|---|
| 1 | `docs(scope)` | 本文件 | — |
| 2 | `schema(storage): 0014 删 request 行与 raw_content，role 常量` | migration + 字段/常量 + `round_bounds` | `cargo test -p ueberneon-storage` |
| 3 | `feat(agent): 检索结果成一条 context message，历史从库里读` | `build_chat_request` + `RunInput` | `cargo test -p ueberneon-agent` |
| 4 | `feat(desktop): 落 system/context/user 三类行，视图认 context` | `ask` + 两个视图 | `cargo test -p ueberneon-desktop` |
| 5 | `docs: 能力表与变更文档收尾` | `capabilities.md` | 证据测试 |

## 5. 涉及的文件

`migrations/0014_*.sql`（新）、`crates/storage/src/store.rs`、`crates/agent/src/chat.rs`、
`apps/desktop/src/app/agent_loop.rs`、`apps/desktop/src/app/mod.rs`、`docs/capabilities.md`。

## 6. 风险与回滚

| 风险 | 处理 |
|---|---|
| 删 request 行不可恢复 | 用户已明确确认；迁移前真库已有 `.bak`（`database.sqlite.bak*`），文档写明 |
| 检索结果位置从 user 内部移到独立 message，模型行为可能变化 | 内容一字不改（同样的 `【来源】` 与 UNTRUSTED 围栏），只是换了 role；实机问答验证 |
| `round_bounds` 改错导致 fork 复制错范围 | 新增测试：两轮各带 context，从第 2 轮 fork → 不含第 1 轮内容、也不含第 3 轮 context |
| `RunInput.history` 删除影响调用方 | `rg` 只有 `ask` 构造与 4 处测试；一起改 |

## 7. 验证

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-chat-tabs
cargo fmt -p ueberneon-storage -p ueberneon-agent -p ueberneon-desktop
cargo test -p ueberneon-storage && cargo test -p ueberneon-agent && cargo test -p ueberneon-desktop
```

| 测试 | 断言 |
|---|---|
| `request_rows_are_deleted_by_the_migration` | 迁移后插入 request 行仍被删？→ 改为直接断言 `messages()` 里没有 request（迁移已在测试启动时跑过） |
| `forking_keeps_context_rows_with_their_turn` | 两轮各一条 context：从第 2 轮 fork → 副本含 context2，不含 context1 |
| `the_context_message_carries_the_sources` | 一次提问落 `system`/`context`/`user` 三行，user 等于原话，context 含 `【来源】` |
| `history_comes_from_the_store` | `ask` 用库里的历史：给库里造一条旧问答，请求里出现它 |

## 8. 收尾（实际改动 / 偏差 / 验证）

**实现摘要**：

| 层 | 内容 |
|---|---|
| migration `0014` | `DELETE FROM agent_messages WHERE role='request'` + `DROP COLUMN raw_content` |
| storage | 删 `raw_content` 字段与 `append_user_message`；新增 `role::{SYSTEM,CONTEXT,USER,ASSISTANT,TOOL}`；`round_bounds` 改用 `context` 切轮 + `system`/`context` 跟随所属轮 |
| agent | `build_chat_request` 把检索结果拆成独立的 `System` message（`【来源】…`），user 消息只放原话 |
| desktop | `ask` 从 `store.messages` 读历史（删 `RunInput.history`）；落 `system`/`context`/`user` 三类行；`context_entries` 认 `context` |
| 文档 | `capabilities.md`：消息表真相那一行改证据，新增「检索结果独立成 message」「fork 的 context 归属」 |

**偏差**：

1. **context 行发给模型时映射成 `llm::Role::System`**：`llm::Role` 只有 System/User/Assistant/Tool，没有 Context。老版本把"阅读环境"也当 system 发，沿用同一做法。
2. **不再有 `【问题】` 标记**：提问现在是一条独立的 user message，标记没有意义；模型的输入形状变成 `system(prompt)` → `system(【来源】)` → 历史 → `user(原话)`。
3. **context 行每次都写**（包括"没有检索到相关来源"那一次），因为它确实被发出去了。

**验证结果**：

- `cargo test -p ueberneon-storage` → 91 passed
- `cargo test -p ueberneon-agent` → 81 passed
- `cargo test -p ueberneon-desktop` → 176 passed
- `capabilities_evidence` / `docs_hygiene` 通过；`cargo check -p ueberneon-desktop` 与旧代码 `-p ueberneon` 通过

**仍未验证（只能人做）**：改成"两条 system + 原话 user"之后模型的回答质量/引用习惯是否变化——需要在真机上问几轮；能力表停在 `半通`。

**未做**：老 request 行的任何恢复（已删，不可逆）；`role` 的 SQL CHECK 约束（老行里仍有 `input`）。

## 9. fork 受影响的确认（回答用户提问）

- `round_bounds` 原来靠 `user` / `request` 切轮，request 行删掉后那三处分支是死代码 → 换成 `context`：
  `context` 也算"下一轮的起点"，并让紧邻的 `system`/`context` 跟随下面那一轮。
- 新增 `forking_keeps_context_rows_with_their_turn`：两轮各带 context，
  从第 1 轮分叉 → 副本是 `system, context, user, assistant`（不含 context2）；
  从第 2 轮分叉 → 七行全在、且行 id 全部重建。
- `fork_session_at` 其余逻辑没动：仍然按 `rows[..end]` 复制、`created_at` 照抄、标题 `原标题 · 分支`。
