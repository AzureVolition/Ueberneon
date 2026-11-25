# 会话不挂材料；请求内容以 message 为单位落库（两个表，不加表）

日期：2026-11-25
分支：`agent/ui-chat-tabs`（继续叠）
worktree：`.worktrees/ui-chat-tabs`
来源：用户「不应该有材料和会话一一对应……我可以在对话里引入材料（可能多个），让它进入上下文，没必要在库里关联。还是对话、消息两个表吧」＋ 之前「所有 request 的内容都要以 message 为单位落库，这样可以重新构成相同的 request」

## 0. 一句话

**会话回归纯粹的"一段对话"：不再挂材料；材料只在组请求时作为上下文进去。
每次请求的每条 message 都落一行（两个表，不加第三张），所以同一个 request 能被逐字重建。**

## 1. 现状（`sqlite3 .schema` + `rg` 核过）

| # | 事实 | 位置 |
|---|---|---|
| S1 | `agent_sessions` 有 `material_id TEXT REFERENCES materials(id)` 和**唯一索引** `idx_agent_sessions_material`（非空时唯一）→ 一份材料只能有一个会话 | `migrations/0004_agent_workspace.sql:9`–`:19`；真库 `.schema` 一致 |
| S2 | `get_or_create_session(material_id, title)` 是这份关联的唯一读点；生产代码**全部传 `None`**，只有测试在用 | `crates/storage/src/store.rs:3935`；`apps/desktop/src/app/agent_loop.rs:385` 等 |
| S3 | 请求只留一整行 JSON，不能按条查 | `apps/desktop/src/app/agent_loop.rs:190`–`:198`；真库里 `request` 行 697/753 字节 |
| S4 | 消息表已有轨迹列（reasoning / tool_calls / tool_call_id / tool_name） | `migrations/0012_message_trace.sql` |
| S5 | `messages(session)` 被对话、分叉的轮次判定、上下文、引用归属共用 | `crates/storage/src/store.rs:4160`；`attach_citations`、`fork_session_at`、`chat_history`、`context_entries` |
| S6 | `attach_citations` 取"最近一条 assistant 行"，不认来源 | `crates/storage/src/store.rs`（`UPDATE ... WHERE id = (SELECT id ... role='assistant' ORDER BY created_at DESC LIMIT 1)`） |
| S7 | 本机 `sqlite3` 3.51、仓库 `libsqlite3-sys 0.28`（SQLite 3.45）都支持 `ALTER TABLE ... DROP COLUMN`（在真库副本上跑通过） | `Cargo.lock:5146`；/tmp 实测 |

## 2. 拍板

| # | 问题 | 决定 | 理由 |
|---|---|---|---|
| D1 | 会话与材料 | **去掉关联**：migration `0013` 先 `DROP INDEX idx_agent_sessions_material`，再 `ALTER TABLE agent_sessions DROP COLUMN material_id` | 用户明确：材料是"组请求时引入的上下文"，可能多个，不该在库里绑死一段对话 |
| D2 | 表结构 | **仍然两张表**，不加第三张。请求快照以 message 行落进 `agent_messages`，加 `request_id`（指向 `role="request"` 那行）+ `seq`（请求内顺序） | 用户："还是对话、消息两个表吧"；一张消息表就是"message 为单位" |
| D3 | 读路径 | `Store::messages(session)` 收窄为**只返回对话行**（`request_id IS NULL`）；新增 `Store::request_messages(request_id)` 读某次请求的逐条 message；新增 `Store::session_system_messages(session)` 给上下文用 | 一个过滤点集中在 storage，对话/分叉/计数就不必各自记得加条件 |
| D4 | 引用归属 | `attach_citations` 加 `AND request_id IS NULL` | 否则引用可能挂到快照行（重复的 assistant 行）上 |
| D5 | 会话消息数 | `list_agent_sessions` 的 COUNT 只数对话行 | 否则导航里的"空/几条"会把快照算进去 |
| D6 | 分叉 | 只复制对话行；快照不跟着走 | 快照的 `request_id` 指原会话的行，跟着复制会指向不存在的锚点；重建需求先在原会话里满足，分支从当前对话行继续（记入未做） |
| D7 | request JSON 行 | **保留**，作为快照组的锚点与逐字兜底 | 重建函数与 JSON 各写一份，测试比对等价；先双写，稳了再议 |
| D8 | 上下文视图显示什么 | 对话行 + **每次请求里那条 system message**（按时间排进列表，相同文本相邻去重），**不显示**快照里的历史副本 | 历史副本每次请求都重复，列出来就是成片噪音；system 才是对话行里确实没有的那一条 |
| D9 | 对话气泡 | 仍显示你敲的原话；组装后的【来源】版本只在快照里 | 对话给人看，上下文给"模型到底收到了什么"看 |

## 3. 范围

**做**：

1. migration `0013_session_scope_and_request_messages.sql`：去列/去索引 + 加 `request_id`/`seq` + 部分索引
2. storage：`messages()` 过滤、`request_messages()`、`session_system_messages()`、`attach_citations` / `list_agent_sessions` 补过滤；删 `get_or_create_session`，加 `new_session(title)`
3. `agent_loop::ask`：写完 request 锚点行后，把这份请求的每条 message 写一行（`request_id` = 锚点 id，`seq` = 下标）
4. 上下文视图：合并对话行与 system 快照行
5. 测试：快照逐条、messages 不串、去材料关联、system 出现在上下文

**不做**：

- 老会话回填快照（老数据只有 JSON 行，重建能力从新会话开始）
- 分叉复制快照（D6）
- 快照的清理/压缩策略（先如实存着；量级问题见 §6）
- 上下文里显示历史副本（D8）

## 4. 计划步骤

| 步 | commit | 内容 | 验证 |
|---|---|---|---|
| 1 | `docs(scope)` | 本文件 | — |
| 2 | `schema(storage): 0013 去掉会话的材料关联、消息表加请求快照列` | migration + `messages()` 过滤 + `request_messages()`/`session_system_messages()` + `new_session` | `cargo test -p ueberneon-storage` |
| 3 | `feat(agent): 请求的每条 message 都落库` | `ask` 写快照行 + 更新落库断言 | 桌面测试 |
| 4 | `feat(desktop): 上下文里显示每次请求的系统提示` | `context_entries` 合并 system | 桌面测试 |
| 5 | `docs: 能力表与变更文档收尾` | `capabilities.md` | `capabilities_evidence` + `docs_hygiene` |

## 5. 涉及的文件

| 文件 | 改动 |
|---|---|
| `migrations/0013_session_scope_and_request_messages.sql` | 新增 |
| `crates/storage/src/store.rs` | `messages` 过滤、`request_messages`、`session_system_messages`、`attach_citations`、`list_agent_sessions`、`new_session`（删 `get_or_create_session`）、测试 |
| `apps/desktop/src/app/agent_loop.rs` | 写快照行 + 断言 |
| `apps/desktop/src/app/mod.rs` | `context_entries` 合并 system |
| `docs/capabilities.md` | 「会话删除/分叉」「上下文」行；新增「请求以 message 落库」 |

**有 migration（只追加）。**

## 6. 风险与回滚

| 风险 | 处理 |
|---|---|
| 快照让消息表膨胀（每次请求复制整段历史） | 这是"逐字重建"的必要代价，如实记录；§"未做"里写明后续可做压缩策略（例如只保留最近 N 次快照） |
| 忘了过滤 `request_id` 导致快照混进对话 | 过滤只发生在 storage 的 `messages()` / `list_agent_sessions` / `attach_citations` 三处；测试 `messages_never_returns_request_snapshots` 守住 |
| `DROP COLUMN` 在旧 SQLite 上失败 | 仓库用 bundled（3.45+），且已在真库副本上实测通过；迁移失败会直接报错，不会静默改坏 |
| 旧库里 `agent_sessions` 的列注释残留（`-- 为空表示跨材料…`） | `DROP COLUMN` 不动注释行，只删列；这是 SQLite 的行为，记在文档里，不影响语义 |
| 分叉里看不到原会话的请求快照 | D6 明确不做，写进"未做" |

## 7. 验证

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-chat-tabs
cargo fmt -p ueberneon-storage -p ueberneon-desktop
cargo test -p ueberneon-storage
cargo test -p ueberneon-desktop
```

新测试：

| 测试 | 断言（bug 形状下会红） |
|---|---|
| `migrations_drop_the_material_link` | `pragma_table_info('agent_sessions')` 里没有 `material_id` |
| `two_sessions_may_coexist_for_the_same_question` | 连开两个会话都成功（旧唯一索引下第二行会被拒） |
| `request_snapshots_are_messages_of_that_request` | 一次请求写 3 条快照 → `request_messages(anchor)` 按 `seq` 原样返回（system 在前） |
| `messages_never_returns_request_snapshots` | 有快照时 `messages(session)` 仍只返回对话行；`list_agent_sessions` 的消息数不含快照 |
| `citations_never_land_on_a_snapshot` | 快照里也有 assistant 行时，引用仍挂在对话行上 |
| `context_entries_include_the_system_prompt` | 快照里的 system 出现在上下文条目里，历史副本不出现 |

手动验证：开两个对话都问同一本书（不再被"一份材料一个会话"合并）；问一句后看上下文里有「系统提示」。

## 8. 需要你拍板的点

1. **D1 的删列**：`material_id` 在旧库里存着历史（谁会挂材料？）——确认可以**直接删**而不是留成"历史列不再使用"。
2. **D8**：上下文里只补「每次请求的 system 提示」，**不显示**每次请求里重发的历史副本（否则列表成片重复）。重建能力靠 `request_messages()` 提供，不在界面上罗列。
