# 2026-12-09 · 一条 assistant 消息里的正文与工具调用不能二选一

## 症状（用户原话 + 实机证据）

用户：「过程把 agent 中间的一段返回给一起折叠了」「最新对话就有」。

最新那条对话在库里的形状（`~/.ueberneon/knowledge-os/.app/database.sqlite`，
`session-13e529b7-614c-48b4-ac15-ff0fab793327`）：

```
user      材料库里有本生物书,它第一章讲的是啥
assistant reasoning=36   content=0     tool_calls=[ListMaterials]
tool      ListMaterials
...
assistant reasoning=177  content=925   tool_calls=[CiteMaterial]   ← 答案正文在这里
tool      CiteMaterial ×3
assistant reasoning=0    content=42    tool_calls=[]               ← 只剩收尾那句
```

**925 字的答案正文与 `CiteMaterial` 调用落在同一条 assistant 消息里**。这段正文在刷回来
之后完全不见了：界面上只剩提问、一个收起的「过程」块、和那句 42 字的收尾。流式时它是
看得见的（下方 H4），跑完重读库就消失——所以读起来像「被过程折叠了」。

## 现状核对（`path:line` 全部 `rg` 过）

- 历史视图的拼装：`apps/desktop/src/app/chat.rs:294` `reload_chat` → `:107` `chat_history`。
- 出错的那一处：`apps/desktop/src/app/chat.rs:141-149`。`if calls.is_empty()` 才把
  `m.content` 变成 `RenderedTurn.content`；`else` 分支只把 reasoning 与工具行压进
  `process`，**`m.content` 没有任何归宿**。
- 另一条渲染路径保留着这段文本：`crates/agent-loop/src/agent/mod.rs:566-586` 构建
  segments 时是 reasoning → text → tool calls，三者都在。
- 每轮的「过程块」来自累加的 `process`：`apps/desktop/src/app/chat.rs:150-160`。

## 反馈回路（已跑，红）

```
cargo test -p ueberneon-desktop --bin ueberneon-desktop chat_history_keeps
```

输出（0.5 秒，确定性）：

```
panicked at apps/desktop/src/app/ui_tests.rs:2893:
正文跟 CiteMaterial 同一条消息时就丢了——流式时看得见、刷回来就没了。
实际渲染出来的正文："材料库里有本生物书，它第一章讲的是啥\n第一章内容取自目录页。"
```

这条测试 `chat_history_keeps_the_answer_that_shared_a_message_with_a_tool_call`
按实机的消息序列造 fixture（列材料 → 搜 → **正文+Cite** → 收尾），断言渲染出来的正文里
必须还有答案。它走的是真实调用点（`reload_chat` → `chat_history`），不是替身。
最小性：把中间那条消息的 `content` 改成空串，测试立刻绿——**只有「正文与工具调用同一条
消息」这一个元素是承重的**。

## 假设与排除

| # | 假设 | 结论 |
|---|---|---|
| H1 | `chat_history` 的 `else` 分支丢掉 `m.content`（`chat.rs:141-149`） | **成立**，代码与断言直接对上 |
| H2 | 渲染层过滤了它，数据还在 | 排除：断言看的是 `messages`（渲染前的数据），里面根本没有这段文本 |
| H3 | 落库时就丢了 | 排除：库里 `content` 925 字就在 |
| H4 | 流式路径也丢，用户从没看见过 | 排除：`agent/mod.rs:566-586` 会把 text 做成 segment，所以是「跑完才消失」 |

## 修复方案

**推荐（A）：正文单独成一条，过程照旧累加。**

`chat_history` 里当 `content` 非空时，先落一条 `RenderedTurn`（带上此刻的 `process` 与这条
消息自己的 citations），再把它的工具调用压进 `process` 继续累加。

- 结果与流式看到的一致：`[过程(收起)] [925 字正文] [过程(收起)] [42 字收尾]`。
- 引用 chip 不受影响：这条消息的 `citations_json` 是 `[]`，chip 在最后那条收尾消息上
  （`citations_json` 7897 字节）——照搬即可，不搬错。
- 现有契约「工具回合不单独成条」不破：工具调用本身仍然只是过程里的一行。

**备选（B）：把中间正文并进这一轮最终的正文里（前面接上），保持一题一答一气泡。**

- 好处：气泡数与现在一样。
- 代价：与流式不一致（流式是两块，重读变成一块）；两段文本之间的工具过程会被放到底部，
  顺序对不上。所以不推荐。

## 范围 / 非目标

- 只改历史拼装：`apps/desktop/src/app/chat.rs`。
- 不动 `live_blocks`（`apps/desktop/src/app/mod.rs:2160`）——流式侧本来就对。
- 不动 agent-loop 的 segments 构建（`crates/agent-loop/src/agent/mod.rs:566`），它也本来就对。
- 不改库结构、不改 `append_traced_message`。
- 不重跑「模型为什么把答案和 Cite 放同一条消息」——那是提示词的自然结果，不是 bug。

## 风险与回滚

- 风险：中间正文可能是模型的一句预告（「我先查一下」），单独成条后对话里会多出小气泡。
  这是流式时已经发生的事，历史只是不再骗人。
- 风险：某些轮会从 2 条变成 3+ 条，若未来有依赖条数的逻辑（分叉锚点按「轮」算，不按条）
  需注意；`last_round_anchor` 只看 `role == "user"`，不受影响。
- 回滚：单文件改动，`git revert` 即可；无数据形状变化。

## 验证

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/chat-history-midtext
cargo test -p ueberneon-desktop --bin ueberneon-desktop chat_history
cargo test -p ueberneon-desktop --bin ueberneon-desktop app::agent_loop
cargo fmt -p ueberneon-desktop && cargo check --workspace
```

新增/受影响测试：

- 新：`chat_history_keeps_the_answer_that_shared_a_message_with_a_tool_call`（现在红）
- 既有：`chat_history_groups_a_round_into_one_process`（工具回合 content 为空，必须仍绿）

## 实际改动与结果

**修法：A（正文单独成条）。** 改动只有一处：`apps/desktop/src/app/chat.rs:141-170`
`chat_history` 的 assistant 分支。

原来的二分（`if calls.is_empty()` / `else`）换成：

1. `has_text || calls.is_empty()` 时落一条 `RenderedTurn`（正文 + 此刻累积的过程 +
   这条消息自己的 citations）——原因有两层：正文不能因为工具调用而消失；只有思考的回合
   （被取消）也仍然要有地方挂过程，这是旧行为，不能回退。
2. 然后无条件把工具调用压进 `process` 继续累加。

顺序与流式一致：reasoning → text → tool calls（对照
`crates/agent-loop/src/agent/mod.rs:566-586`）。

**测试结果**

```
cargo test -p ueberneon-desktop --bin ueberneon-desktop                 305 passed, 2 ignored
cargo test -p ueberneon-desktop --bin ueberneon-desktop chat_history        2 passed
cargo test -p ueberneon-desktop --test capabilities_evidence              1 passed
```

- 新测试由红转绿：`chat_history_keeps_the_answer_that_shared_a_message_with_a_tool_call`
- 既有契约仍绿：`chat_history_groups_a_round_into_one_process`（工具回合 content 为空，
  仍然「一条提问 + 一条回答」，没有多条气泡）

**偏差**：无。计划里的 A 就是实际做的。

**未做**

- 第 2 个待拍板项（要不要写进 `docs/decisions/`）用户 2026-12-09 答「写进去」，
  已落成 `docs/decisions/0011-chat-message-text-and-tool-calls.md`（同一分支的另一个 commit）。
- 实机验证未做（属于用户）：拿真实会话「材料库里有本生物书，它第一章讲的是啥」重开一次，
  925 字那段应该作为一条正文出现。启动：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/chat-history-midtext
scripts/dev-desktop.sh
```

## 需要拍板

1. 修法选 **（A）正文单独成条**，还是 **（B）并进这一轮最终正文**？
2. 这条 bug 的形状要不要顺手写进 `docs/decisions/`：**「一条 assistant 消息里的正文与
   工具调用是两件事，渲染不许二选一」**——它已经咬过一次，且容易再被写成 `if content.is_empty()`。
