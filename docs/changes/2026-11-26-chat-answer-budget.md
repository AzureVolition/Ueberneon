# 「模型没有给出回答」的真相 + 过程块内滚动

worktree：`.worktrees/chat-answer-budget`　分支：`agent/chat-answer-budget`

日期：2026-11-26

## 现象（用户实机，2026-11-26 14:37）

1. 提问后界面上出现「模型没有给出回答」。
2. 展开「过程」后，滚动滚轮时过程和外面的对话列表一起滚。

## 现象 1：思考把输出预算吃完了

**证据**（`~/.ueberneon/knowledge-os/.app/database.sqlite`，会话
`session-105af4ac-b217-4ba3-ae2f-cc04e76274fa` 的最后一条消息）：

```
msg-6dd2164a…  role=assistant  content 长度 0   reasoning 长度 4378   没有 tool_calls
```

也就是说：模型这一轮**只输出了思考**（4378 字），正文一个字都没有，也没有再要工具。
`agent_loop::ask` 的判断是：

```rust
let answer = core.last_assistant_output();      // apps/desktop/src/app/agent_loop.rs
if answer.trim().is_empty() { return Err(anyhow!("模型没有给出回答")); }
```

`last_assistant_output`（`crates/agent-loop/src/agent/main_agent.rs:40`）取的是最后一条
「没有 tool_calls 的 assistant 正文」——空，于是这一轮被判死，用户只看到那句没有任何信息量的话。

**为什么正文是空的**：桌面对话的 `max_tokens` 被写死成 `Some(2000)`
（`apps/desktop/src/app/agent_loop.rs:190-203` 的 `AgentCore::new` 参数）。推理模型的思考
token 计入 completion 预算，4378 字思考 ≈ 2000 token 上下——预算在思考阶段就用完了，
一直没轮到正文。同一份库里前一轮的正常回答（703 字 / 844 字）说明这不是模型不能用，
而是这一轮预算不够。

### 改什么

| # | 决定 |
|---|---|
| D1 | 桌面对话的 `max_tokens` 从 `2000` 提到 `8192`。2000 对带思考的模型太紧，而思考长度不可控 |
| D2 | 正文为空时报**能查的证据**，不报「模型没有给出回答」：思考字数 + 提示输出上限被思考吃完。措辞与 `model.rs` 里 `probe_text` 的「推理」一致 |

**不做的**：不加「空正文就再问一次」的重试（会让一轮变两轮、成本翻倍且掩盖真实原因）；
不改 `last_assistant_output` 的语义（跳过 tool_calls 的规则是对的）。

## 现象 2：嵌套滚动容器一起滚

**根因**（读 `gpui-pre-0.3.12`）：滚动监听在 `div.rs:3385 paint_scroll_listener` 里注册，
判断条件是 `hitbox.should_handle_scroll(window)`，而它是**纯命中测试**

```rust
// gpui-pre window.rs:822
pub fn should_handle_scroll(self, window: &Window) -> bool {
    window.mouse_hit_test.ids.contains(&self)
}
```

指针同时落在「过程块」和「对话列表」里，两个监听器都满足条件，于是都滚。过程块的
`overflow_y_scroll()`（`apps/desktop/src/app/mod.rs:6728`）本身是好的，缺的是**拦住祖先**。

**改什么**：过程块加 `.on_scroll(|_, _, cx| cx.stop_propagation())`。框架在
`div.rs:390` 明确给了这个口子（`on_scroll` 在 `should_handle_scroll` 为真时于 Bubble 触发），
而同一个元素的 `paint_mouse_listeners`（`div.rs:2640`）先于 `paint_scroll_listener`（`:2649`）
注册，Bubble 阶段按注册逆序派发（`window.rs:6241` 起）：**自己的滚动监听先跑（内容滚动），
外层监听后跑但已被 stop_propagation 截断**。

**为什么不能靠测试守住**：gpui-pre 没有 `simulate_scroll` 之类的注入接口，仓库里也没有
UI 事件模拟设施。这一条只能人工验：把鼠标放在过程块上滚，只有过程动。

## 范围 / 非目标

**范围内**：`apps/desktop` 的两处（输出预算 + 过程块滚动拦截）。

**非目标**：不改 agent-loop 的状态机、不改 `last_assistant_output`、不动其他滚动容器、
不做「思考长度」的提示词约束（那是模型侧的事）。

## 计划步骤

| 步 | 做什么 |
|---|---|
| S1 | `agent_loop.rs`：`Some(2000)` → `Some(8192)`，注释写清为什么（思考吃预算） |
| S2 | `agent_loop.rs`：正文为空时，报「只输出了思考 N 字」+ 提示提高输出上限；无思考时保留原话 |
| S3 | `app/mod.rs`：过程块加 `.on_scroll(stop_propagation)`，注释写清框架行为 |
| S4 | 测试：脚本 provider 只吐 Reasoning → 报错文案含「思考」（改之前是「模型没有给出回答」） |

## 测试

| 测试 | 断言 | 改之前 |
|---|---|---|
| `a_reasoning_only_reply_says_the_thinking_ate_the_budget` | 只吐 `Chunk::Reasoning` 的脚本 → `Err` 文案含「只输出了思考」与字数 | 只有「模型没有给出回答」 |

## 验证命令

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/chat-answer-budget
cargo fmt -p ueberneon-desktop
cargo test  -p ueberneon-desktop
cargo check -p ueberneon
```

**人工验证（只能由用户做）**：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/chat-answer-budget
scripts/dev-desktop.sh
```

① 问一个会让模型想很久的问题（比如上次那条），看是否还出「没有回答」；
② 展开「过程」，鼠标停在过程里滚轮：只有过程动，外层列表不动；鼠标移出过程再滚：外层动。

## 风险 / 回滚

| 风险 | 处理 |
|---|---|
| 8192 让单轮成本上升 | 只在需要时用满；比「一轮白跑 + 重问一次」便宜。真嫌贵可以按模型配（那是另一件事） |
| stop_propagation 连自己的滚动也拦掉 | 注册顺序决定「自己的监听先跑」，注释里写了依据；人工验证时专门看这一条 |
| 死循环式长思考 | 不在本次范围；真要管，是在思考长度上加约束，不是把预算调回去 |
