# 系统提示也落成 message 行；上下文里显示它

日期：2026-11-25
分支：`agent/ui-chat-tabs`（继续叠）
worktree：`.worktrees/ui-chat-tabs`
来源：用户「我理解是把所有 message 包括提示词落库，重启的时候才可以回放 request 啊」

## 0. 先纠正一个前提

**重启回放 request 现在就能**：`request` 行存的是那次调用发给模型的**完整 payload**
（system + 历史 + 拼好【来源】的输入），整段 JSON 在库里（`apps/desktop/src/app/agent_loop.rs:186`–`:198`）。
回放是"读这一行再渲染"，不需要 message 行反推。

真正缺的是另一件事：**system 没有独立的 message 行**。sink 见到 system 直接 `return`
（`apps/desktop/src/app/agent_loop.rs:78`），所以它只活在 request 的 JSON 里；
上一轮把 `request` 从上下文列表去掉之后，它就没有任何入口可见了。

## 1. 现状（`rg` 核过）

| # | 事实 | 位置 |
|---|---|---|
| S1 | `ask` 跑之前写一行 `role="request"`，内容是整份请求 JSON | `apps/desktop/src/app/agent_loop.rs:190`–`:198` |
| S2 | 循环的 `HistorySink` 对 `Role::System` 直接跳过（"system 由 request 行承载"） | `apps/desktop/src/app/agent_loop.rs:76`–`:79` |
| S3 | 提问与回答是**另写**的：`user` 行存你敲的原话，`assistant` 逐条写 | `apps/desktop/src/app/agent_loop.rs:199`、`:62`–`:100` |
| S4 | 上下文视图现在只列 `user` / `assistant` / `tool` / `input`，`request`、`system` 都跳过 | `apps/desktop/src/app/mod.rs`（`context_entries`） |
| S5 | 现有测试断言一次问答落库是 `["request","user","assistant"]`，且请求里第 0 条是 system | `apps/desktop/src/app/agent_loop.rs:458`–`:470` |

## 2. 拍板

| # | 问题 | 决定 | 理由 |
|---|---|---|---|
| D1 | system 谁来写 | `ask` 写完 request 行之后，把这份请求里的**每条 system message** 各写一行 `role="system"` | sink 见不到 system（它写的是循环**新产生**的消息，而请求里的 system 是 `core.messages` 直接塞进去的），改 sink 不会生效；在 `ask` 里显式写最直白 |
| D2 | sink 还改吗 | 不改，继续跳过 system | 两处都写就会重复；sink 那条注释仍然对（system 的权威来源是显式写的那行） |
| D3 | 粒度 | 每次提问一行 system（工具续跑的几轮共用同一份，续跑本来也没有单独的 request 行） | 与 request 行一一对应，读起来一条请求一份提示 |
| D4 | request 行还留吗 | **留**。它是"拼好【来源】的输入 + 完整消息顺序"的唯一精确记录 | system 行是"这条 message 本身"，request 行是"这次调用到底发了什么"，两者不能互相替代 |
| D5 | 去重 | 不做。同文本会按请求重复出现 | 系统提示会随焦点/材料变化，"这次用的是哪份"是信息；去重反而藏事实 |
| D6 | 老会话 | 不回填。老对话没有 system 行，上下文里就没有这一条 | 它们的历史仍在 request 行里，没有丢失；补写等于编造时间线 |
| D7 | 对话视图 | 不动（`chat_history` 仍不显示 system） | 对话里是"你问 / 他答"，提示词不是对话内容 |

## 3. 范围

**做**：

1. `ask`：写完 request 行后逐条写 system 行
2. `context_entries`：`system` → 「系统提示」，正文围栏、不跑公式
3. 更新 `agent_loop` 那条落库断言（roles 变成 `request, system, user, assistant`）
4. 新增 `context_entries` 对 system 的断言

**不做**：老会话回填、去重、对话视图显示 system、模型切换时记录 system 的历史版本。

## 4. 计划步骤

| 步 | commit | 内容 | 验证 |
|---|---|---|---|
| 1 | `docs(scope)` | 本文件 | — |
| 2 | `feat(desktop): 系统提示落成 message 行，上下文里可见` | 上述 1–4 | 桌面测试 |
| 3 | `docs: 能力表与变更文档收尾` | `capabilities.md` | `capabilities_evidence` + `docs_hygiene` |

## 5. 涉及的文件

| 文件 | 改动 |
|---|---|
| `apps/desktop/src/app/agent_loop.rs` | 写 system 行 + 断言更新 |
| `apps/desktop/src/app/mod.rs` | `context_entries` 处理 `system` |
| `docs/capabilities.md` | 上下文行补「系统提示」证据 |

**无 migration、无新依赖。**

## 6. 风险与回滚

| 风险 | 处理 |
|---|---|
| 每问一次多存一份系统提示（约 1–3 KB） | 可接受的冗余；比"看不见模型收到什么"划算 |
| 续跑时 system 与 request 里的不一致 | 续跑用的是同一份 `core.messages` 的 system，不会不一致；真出现也在 request 行里可查 |
| 老会话突然多不出一行 | D6：不回填，如实 |

## 7. 验证

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-chat-tabs
cargo fmt -p ueberneon-desktop
cargo test -p ueberneon-desktop
cargo check -p ueberneon-desktop
```

新/改测试：

| 测试 | 断言（bug 形状下会红） |
|---|---|
| `a_round_saves_request_and_messages`（改） | roles = `request, system, user, assistant`；system 行内容等于请求里那条 system |
| `context_entries_show_the_system_prompt`（新） | 一条 `system` 记录 → 标签「系统提示」、正文围栏、`with_math = false` |

手动验证：问一句后切到「上下文」，第一条是「系统提示」，点开能看全文、能选中复制。

## 8. 需要你拍板的点

无——按你这句话的意图（提示词也要落库、也要能看见）落地；若你其实想要「上下文里只显示最近一份系统提示，不要每个请求一份」，说一声我改 D5。
