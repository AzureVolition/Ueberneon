# 对话里的「过程与上下文」——可展开、默认关闭

日期：2026-11-24
分支：`agent/ui-chat-tabs`（叠在同一分支）
worktree：`.worktrees/ui-chat-tabs`
来源：用户反馈「输入你好，Agent 回答成材料里只有一页扫描…我想要一个测试模式可以看对话里的所有上下文」

## 0. 一句话

**每条回答下面一行可点的「过程与上下文」，点开才看得见：思考内容、每次工具调用的参数与返回、真正发给模型的那份输入（system + 来源 + 历史 + 问题）。默认关闭，不落库。**

## 1. 为什么会问出这个问题（现状，逐条核过）

| # | 事实 | 位置 |
|---|---|---|
| S1 | 每轮都先做本地检索，再把结果拼进 prompt：`【来源】\n…\n\n【问题】\n…` | `crates/agent/src/chat.rs:348`（`build_chat_request`）、`:375` |
| S2 | 检索有两条：概念（按关键词）+ **全库**块级全文检索 | `chat.rs:156`（概念）、`chat.rs:191`（`search_block_hits(question, …)`） |
| S3 | 系统提示要求"优先使用给定的【来源】、每条结论标引用" | `chat.rs:308`（`CHAT_SYSTEM` 第 1、2 条） |
| S4 | 对话页签也会带上材料 focus（`current_material` 启动时被设成 `Some(0)`） | `apps/desktop/src/app/mod.rs:1656`；`mod.rs` 的 `ask()` 里构造 `Focus` |
| S5 | 老循环跑完之后，`AgentCore.messages` 里就是全部往返（assistant 的 content/reasoning/tool_calls + tool 结果） | `crates/agent-loop/src/agent/running.rs:351-370` |

所以「你好」被回答成材料内容，不是幻觉，是**检索 + 系统提示把它引过去了**：库里的样例材料确实含中文，`FTS` 用问题原文去查就命中了那一页。

## 2. 拍板（Q1–Q3）

| # | 问题 | 拍板 |
|---|---|---|
| Q1 | 上下文入口放哪 | ~~每条回答下方可展开~~ → **用户改口（2026-11-24 晚）：切换视图**。页签头部两个按钮「对话 / 上下文」，切到上下文时**对话不再显示**，看的是某一轮的完整过程；顶部可翻上一轮/下一轮、一键回到对话 |
| Q1' | 展开后显示什么 | 思考内容（reasoning）、每次工具调用的名称/参数/返回、发给模型的输入（system + 来源 + 历史 + 问题） |
| Q2 | 存不存 | **只在内存**，不落库，关掉 App 就没了 |
| Q3 | 「你好」要不要顺手修 | 修两处：① 对话页签不再带材料 focus；② 系统提示补一句"问候/寒暄直接回答，不要描述来源"。**不做**寒暄词表检测 |

## 3. 范围

**做**：

1. `ChatTrace { input: Vec<llm::Message>, process: Vec<llm::Message> }`：
   跑之前记住发出去的消息，跑完把 `core.messages` 的增量当作过程
2. `RenderedTurn.trace: Option<Arc<ChatTrace>>` + `expanded: bool`；历史消息（从库读回的）没有 trace
3. 对话框里：assistant 轮下方一行 `▸ 过程与上下文（N 次工具调用 · M 条来源）`，点开渲染两块
4. 材料 focus 只在 `center == Material` 时注入
5. `CHAT_SYSTEM` 补第八条：问候/寒暄直接回答，不要描述来源

**不做**：

- 落库、搜索上下文、导出
- 寒暄检测（词表一定会误伤真问题）
- 把 trace 塞进 `messages` 表（那会让库变成 prompt 存档）

## 4. 计划步骤

| 步 | commit | 内容 | 验证 |
|---|---|---|---|
| 1 | `docs(scope)` | 本文件 | — |
| 2 | `feat(desktop): 对话保留过程与上下文` | `ChatTrace` + agent_loop 返回 + `RenderedTurn.trace` + 展开 UI | `cargo test -p ueberneon-desktop` |
| 3 | `fix(agent): 对话页签不再带材料 focus + 问候不被引向来源` | `ask()` 的 Focus 构造；`CHAT_SYSTEM` 第 8 条 | 同上 + `cargo test -p ueberneon-agent` |

## 5. 风险 / 回滚

| 风险 | 应对 |
|---|---|
| trace 里是完整材料原文，内存占用随对话增长 | 只保留最近若干轮？先不裁剪，但展开时才渲染（默认一行），并把长文本限高滚动 |
| 展开状态存在 `RenderedTurn` 上，历史消息没有 trace → 老对话点不开 | 符合预期（老对话的请求已经不存在了），UI 只对新回答显示那一行 |
| 改 `CHAT_SYSTEM` 影响所有对话 | 只加一条"问候直接回答"，不动引用规则 |

## 6. 验证命令

```bash
cargo test -p ueberneon-desktop
cargo test -p ueberneon-agent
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
| 2 保留过程与上下文 | `agent_loop::ChatTrace { input, process }` + `RunResult`；`RenderedTurn.trace/expanded`；对话框里一行「▸ 过程与上下文（N 次工具调用 · M 条来源）」，点开三段：思考 / 工具调用（参数+返回）/ 发给模型的输入 |
| 3 不再带材料 focus + 问候不被引向来源 | `WorkspaceView::chat_focus()`：只有 `center == Material` 才带材料；`CHAT_SYSTEM` 补第 7、8 条（问候直接回答、用不上的来源不引用） |

### 偏差

- `trace` 的「来源条数」直接从输入里那行 `[n] (kind) 标题` 数，不另存结构化来源——
  结构化来源已经在 `ChatReply.sources` 里（引用 chip 用那份），trace 只负责"当时发了什么"。

### 验证

```
cargo test -p ueberneon-agent       81 passed（CHAT_SYSTEM 改动不破既有契约）
cargo test -p ueberneon-desktop     150 passed + capabilities_evidence + docs_hygiene
```

### 未做

- 展开痕迹不落库：重启后老对话点不开「过程与上下文」（请求本身已经不在了）
- 没有"总开关"：每条回答各自折叠，互不影响

## 8. 改口记录：从「行内展开」到「切换视图」

第一版按 Q1 做成"每条回答下方一行、点开在对话里展开"。用户看到后：

> 和我想象的不一致，我是希望切换视图，切换之后看上下文内容，不再显示对话。
> 而不是在对话下面看积攒的上下文。

于是改成：

- `ChatState.pane: ChatPane { Conversation | Context }` + `context_turn: Option<usize>`
- 对话区与输入栏只在 `Conversation` 渲染；`Context` 时整块换成上下文视图
- 上下文视图：一行标题（第 N / M 轮 · 工具调用次数 · 来源条数 + 这一轮的提问摘要）、
  `← / →` 翻轮次、「回到对话」，下面滚动显示三段（思考 / 工具调用 / 输入）
- `RenderedTurn.expanded` 删除；`trace` 保留（这是它真正的用途）
- **行内展开整个删掉**，不保留两条路径

教训记在这里：**"看得见"有两种语义**——一种是陪在旁边（行内展开），一种是换一个视角看
（切换视图）。用户要的是后者，而我在 Q1 里把前者当成了唯一选项。

## 9. 第三次改口（用户）：轨迹存消息表，上下文视图读库

用户：

> 如果对话入库的话，轨迹读库就好了啊，我记得老代码里是有库的，用那些代码就可以吧。

查证：老库 `~/.ueberneon/data.db` 的 `messages` 表就是这么干的——
一行一条消息，`reasoning_content` / `tool_calls` / `tool_call_id` / `tool_name` 各占一列
（`src/db/mod.rs:129`、`src/db/metadata/message.rs:56`、`:230`）。**老代码里根本没有单独的
"轨迹表"**：轨迹就是消息本身。

于是照这个做法改：

- 迁移 `0012_message_trace.sql`：给 `agent_messages` 加那四列（只追加）
- `Store::append_traced_message` / `Store::rename_session`
- `chat::save_exchange`：一轮写五行——`user`（原始提问）、`input`（模型真正收到的
  那段，含【来源】）、`assistant`（思考 + 工具调用）、`tool`（返回）、`assistant`（回答）
- 对话视图过滤：`user` 全留、`assistant` 只留**没有工具调用**的那条、`tool`/`input` 不进对话
- 上下文视图改成**读库 + 时间线**：一轮一块，块内按序 输入 → 思考 → 工具调用（参数/返回）
  → 回答；`←` `→` 翻轮次
- 内存里的 `ChatTrace` 只用于落库，界面不再读它（两份会漂）

### 代价 / 取舍

- **不再单独保存**"system 提示"那一段：它每次都是同一份，存它等于把 prompt 存档。
  真正会变的"模型收到的输入"（含检索到的来源）存了。
- 迁移只加列，老行是 NULL，老对话点开上下文会是空的（没有轨迹可回放），符合预期。

### 验证

```
cargo test -p ueberneon-storage    traced_messages_round_trip_and_sessions_can_be_renamed
cargo test -p ueberneon-agent      saving_an_exchange_keeps_the_trajectory（顺序：user→input→assistant→tool→assistant）
cargo test -p ueberneon-desktop    chat_rounds_group_flat_messages_into_turns（平消息分组 + 工具返回配对）
```

## 10. 第四次更正（用户）：库里要存**全部**交互信息

用户：

> 数据库存的不是所有的交互信息吗

对——按第三次的做法**并不是**。那一版只存了"变了才写"的系统提示与拼好的提问，
每轮重发的历史轮次没有留档，等于把"这次请求到底长什么样"交给重建去猜。

改成：**一次 LLM 调用存一整份请求的原文**。

- `save_exchange(store, session, question, reply, process, request)`：
  1. `request` 行：`content` = 这次请求的 `Vec<llm::Message>` JSON
     （system 提示 + 这次带上的历史 + 带【来源】的提问）
  2. `user` 行：原始提问（对话气泡用；请求里那份带来源，不适合当气泡）
  3. 过程行：`assistant`（思考 + 工具调用）/ `tool`（返回）/ `assistant`（回答）
- 上下文视图解析 `request` 行：系统提示 → 历史 · 你 / 历史 · Agent → 提问（含来源）
  → 思考 → 工具调用（参数/返回）→ 回答
- 不再"变了才存"、不再拼装：**存的就是发出去的原文**

代价：每轮请求里的历史会重复存一份（最近 6 轮）。这是"可回放"的价格，接受。

## 11. 接回老版本的落库方式（用户选 a）

之前是"整轮跑完一次性写"，中途崩溃/取消会把**整轮连提问一起丢**。改成老版本的做法：
**循环每产出一条消息就落库一次**。

- `StoreHistorySink`（`apps/desktop/src/app/agent_loop.rs`）：`HistorySink` 的新库实现，
  逐条把 assistant / tool 写进 `agent_messages`（含 reasoning / tool_calls / 配对 id）
- `AgentCore` 用 `.with_history(sink)` 接上；`conversation_id` 直接设为会话 id
- 跑之前先写两行：`request`（整份请求原文）+ `user`（原始提问）→ 崩了也知道问的是什么
- 跑完只补两件事：`attach_citations`（引用挂到最后一条回答）、`rename_session`（标题回写）
- 失败时不再"撤回提问"，而是按库重画：**你会看到问题、看不到回答**——这就是发生的事
- `ChatTrace` / `RunResult` / `chat::save_exchange` 全部删除（内存里不再留第二份）

与老版本一致的一点：流式 token **不落库**，只在内存里拼；库里只有已完成的"条"。
流式中断时循环会把已收内容作为一条 assistant 消息落库（`running.rs` 的 abort 路径）。

### 验证

```
cargo test -p ueberneon-storage    81 passed（含 citations 挂到最后一条回答）
cargo test -p ueberneon-agent      81 passed
cargo test -p ueberneon-desktop    153 passed；真联网 agent_loop 也通过
落库形状（测试 a_run_keeps_what_was_sent_and_what_came_back）：
  request → user → assistant
```
