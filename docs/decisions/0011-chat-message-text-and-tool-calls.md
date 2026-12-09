# 0011 · 一条 assistant 消息里的正文与工具调用是两件事

日期：2026-12-09
状态：**已拍板**（用户：这条约束写进 decisions，别让它只活在注释里）

## 决定

**一条 assistant 消息可以同时有 `content` 与 `tool_calls`，渲染不许二选一。**

- 正文归正文：`content` 非空就一定要出现在某个 `RenderedTurn.content` 里。
- 工具调用归过程：`tool_calls` 一律变成 `ProcessStep::Tool` 压进这一轮的过程块。
- 顺序就是消息内的顺序：**reasoning → text → tool calls**，与流式一致
  （`crates/agent-loop/src/agent/mod.rs:566-586` 构建 segments 时就是这个次序）。

反面写法（已经咬过一次）：`if calls.is_empty() { 收 content } else { 只收工具 }`。

## 为什么

- 模型经常**先写完整答案、再调 `CiteMaterial`**。2026-12-09 实机会话
  （`session-13e529b7…`「材料库里有本生物书,它第一章讲的是啥」）里，925 字的答案与
  3 次 `CiteMaterial` 落在同一条 assistant 消息上。旧的 `chat_history` 把这条消息当成
  「工具回合」处理，正文没有归宿，刷回来整段消失——用户看到的是「过程把中间一段折叠了」。
- 同一条会话的另一条 42 字收尾消息才是纯正文回合，于是界面只剩「提问 + 收起的 过程 + 一句收尾」，
  看上去像折叠，实际是丢失。**丢失比折叠更坏**：折叠还能展开，丢失没有任何入口。
- 流式视图本来就对（`apps/desktop/src/app/mod.rs:2160` `live_blocks` 把 Text 与
  Process 分开）。历史视图与流式视图对同一轮给出不同结果，本身就是 bug 的判据：
  **回到历史 = 重新播放一遍流式看到的**。

## 代价

- **一轮可能不止一个气泡**：模型先说一句、调工具、再答，历史里就是两条 `RenderedTurn`
  （各自带更早的过程）。这与流式时看到的完全一致，但「一条提问 + 一条回答」不再是
  恒等式——依赖条数的逻辑不能按条数推理，要按 `role == "user"` 找轮边界
  （`last_round_anchor` 已经是这么写的）。
- **过程块会分裂成两块**（正文前后的工具各归各的块）。这是顺序正确的代价：
  把正文之后的 `CiteMaterial` 画在正文上面，比分裂更糟。
- 只有思考、没有正文也没有工具调用的消息（被取消的回合）仍要落一条，否则过程没有地方挂。

## 守着它的测试

- `chat_history_keeps_the_answer_that_shared_a_message_with_a_tool_call`
  （`apps/desktop/src/app/ui_tests.rs`）——正文与 `CiteMaterial` 同条消息时必须还在。
- `chat_history_groups_a_round_into_one_process`——工具回合 `content` 为空时，
  仍然「一条提问 + 一条回答」，工具不单独成条。

## 未决

- **中间正文的样式与流式对齐到什么程度**：目前它和最终回答同样是正文样式。若将来要在
  视觉上区分「过程中的一段说明」（比如弱化颜色），那是设计决定，另开一条。
- **`citations_json` 挂在哪条**：现在引用 chip 挂在最后那条消息上（实机就是如此）。
  若模型把正文与 `CiteMaterial` 放同一条，chip 与正文会分在两条气泡里。
  要不要把 chip 跟着正文走，等有真实场景再说。
