# 会话列表 · 删除一轮 · 实时流式渲染

日期：2026-11-25
分支：`agent/ui-chat-tabs`（继续叠，外壳与对话都在这一支）
worktree：`.worktrees/ui-chat-tabs`
来源：用户「做：会话列表、消息删除、实时流式渲染」

## 0. 一句话

**对话不再是"开了就找不回来"的：左边列得出旧会话、说得清删哪一轮、答的时候能看见字往外冒。**

## 1. 现状（逐条 `rg` 核过）

| # | 事实 | 位置 |
|---|---|---|
| S1 | 会话已有表与更新时间，但没有"列出来"的查询 | `migrations/0004_agent_workspace.sql:21`（`agent_messages`）、`agent_sessions` |
| S2 | 消息只能追加：新库没有任何删除/软删 | `crates/storage/src/store.rs`（`rg "fn delete"` → 0） |
| S3 | 老库有软删（`messages.active='deleted'`）与 `delete_by_conversation` | `src/db/metadata/message.rs:236`、`:245` |
| S4 | 循环把流式增量写进 `segments`（`Arc<Mutex<Vec<StreamSegment>>>`），`AgentEvent::StreamDelta` 只带 kind 不带文本 | `crates/agent-loop/src/agent/running.rs:83`、`crates/agent-loop/src/agent/hook.rs:21` |
| S5 | 桌面驱动把事件通道和 segments 都丢了（`let (running, _events)`），所以只有"正在思考…" | `apps/desktop/src/app/agent_loop.rs:219` |
| S6 | 取消令牌在驱动内部建，外面拿不到 → 没有「停止」 | `agent_loop.rs:221`（`CancellationToken::new()`） |
| S7 | 一轮的行形状：`request` → `user` → `assistant`/`tool`… | `chat::save_exchange` 删除后由 `StoreHistorySink` 逐条写（`agent_loop.rs`） |

## 2. 拍板（我定的，可否掉）

| # | 问题 | 决定 | 理由 |
|---|---|---|---|
| D1 | 会话列表放哪 | 左侧导航「＋新建对话」下方，一组最近会话（按 `updated_at` 倒序，最多 50 条） | 导航是"去哪儿"的地方；开一个面板还要先想到去点它 |
| D2 | 删除粒度 | **删一整轮**（该轮 `request`/`user` 到下一个 `user` 之前） | 删单条会毁掉 tool 配对（assistant 的 tool_calls 没了对应的 tool 结果），历史直接变成 provider 会拒的形状 |
| D3 | 软删还是硬删 | **硬删**（`DELETE`），带二次确认 | 新库没有 `active` 列；"删了就是删了"比"藏起来但还在"更符合直觉。代价：不可撤销 |
| D4 | 流式怎么进 UI | 驱动把 `segments` 句柄与取消令牌交给视图；`asking` 期间每 50ms 读一次并重绘 | `AgentEvent` 只带 kind，文本在 `segments` 里；轮询比"每个 delta 一次 notify"更省 |
| D5 | 流式期间能不能停 | 能：气泡区出现「停止」，点它 `cancel_token.cancel()`；循环会把已收内容落库 | 老循环本来就有这条路径（`running.rs` abort） |

## 3. 范围

**做**：

1. `Store::list_sessions(limit)`：id / title / updated_at / 消息数
2. 左侧导航会话列表；点一条 → 有页签就切、没有就开并读历史
3. `Store::delete_round(session_id, anchor_message_id)`：按轮删（含 `request` 行），返回删了几行
4. 对话里每轮的「删除这一轮」（行级动作 + 二次确认）
5. 流式渲染：`LiveStream { segments, cancel }` 存进 `ChatState`；`asking` 时末尾渲染"正在输出"块（文本 + 思考折叠 + 工具一行）
6. 「停止」按钮

**不做**：

- 会话改名 / 置顶 / 搜索
- 撤销删除（硬删）
- 把流式内容也落库（token 不进库，这是老版本的取舍，保留）
- 会话列表分页（50 条够，超了以后再说）

## 4. 计划步骤（一步一个 commit）

| 步 | commit | 内容 | 验证 |
|---|---|---|---|
| 1 | `docs(scope)` | 本文件 | — |
| 2 | `feat(storage,desktop): 会话列表` | `list_sessions` + 导航列表 + 打开逻辑 | storage/desktop 测试 |
| 3 | `feat(storage,desktop): 删除一轮` | `delete_round` + 行级动作 + 二次确认 | storage 测试（tool 配对整体消失）+ desktop 状态测试 |
| 4 | `feat(desktop): 实时流式渲染与停止` | 句柄下发 + 50ms 刷新 + 停止按钮 | desktop 测试（句柄在 asking 时存在、停止后清空） |

## 5. 风险 / 回滚

| 风险 | 应对 |
|---|---|
| 删轮次时 `request` 行漏删 → 库里留下"发了什么的日志"没有对应对话 | `delete_round` 从 `user` 往前找紧邻的 `request`，一起删 |
| 50ms 轮询在长回答时耗 CPU | 只在 `asking` 期间存在，任务在结束时 drop；读的是内存里的 Vec，不查库 |
| 流式句柄与库里的历史可能短暂不一致 | 结束时代码会 `reload_chat`（库里是真相），流式块只是"正在发生"的显示 |
| 关页签时任务还在跑 | 丢 `ChatState` 即 drop 任务；同时 `cancel_token.cancel()`，循环会把已收内容落库 |

回滚：三个 commit 各自独立，`git revert` 单个即可；无迁移（除若需 `active` 列——本方案不需要）。

## 6. 验证命令

```bash
cargo test -p ueberneon-storage
cargo test -p ueberneon-desktop
cargo test -p ueberneon-desktop --test capabilities_evidence --test docs_hygiene
```

手动（两行）：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-chat-tabs
scripts/dev-desktop.sh
```

## 7. 进度（收尾回填）

| 计划步骤 | 实际 |
|---|---|
| 2 会话列表 | `Store::list_agent_sessions(limit)`；导航「＋新建对话」下方列最近 20 个（空会话标「空」、当前高亮、点击切/开页签） |
| 3 删除一轮 | `Store::delete_round(session, anchor)`（回退到 user、带上紧邻 request、删到下一轮起点）；气泡上「删除这一轮」点两次才删，删完从库重画 + 刷新列表与页签标题 |
| 4 流式渲染与停止 | `LiveHandles { segments, cancel }` 从 `Running::init` 之后取出、存进 `ChatState.live`；asking 时渲染「正在输出」块（正文 / 思考字数 / 工具一行），60ms 重绘；输入栏变「停止」 |

### 偏差

- **两次没匹配上的替换**：`chat_view` 那一大段被前面的包装改了缩进，我的 `str.replace` 静默没命中，
  于是「删除这一轮」和「停止」按钮都没画出来——编译器报的 `field id is never read` /
  `method stop_chat is never used` 就是证据。两处都补上了，以后改长链式表达式要跟着
  dead_code 警告走，而不是相信 replace 成功。
- 删除粒度按轮、硬删（见 §2 D2/D3），没有软删。

### 验证

```
cargo test -p ueberneon-storage    83 passed（会话列表、删一轮含 tool 配对）
cargo test -p ueberneon-desktop    156 passed
cargo build                        零 warning
```

手动：左侧列表点旧会话能回到那一段；问一句时能看到字往外冒、输入栏变「停止」；
点「删除这一轮」两次后，那一轮的消息（含 request 与工具往返）从库里消失。
