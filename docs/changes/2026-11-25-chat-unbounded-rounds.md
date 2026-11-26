# 桌面对话去掉工具往返的轮数上限

worktree：`.worktrees/chat-unbounded-rounds`　分支：`agent/chat-unbounded-rounds`

日期：2026-11-25

## 目标与验收标准

**目标**：一轮提问里，工具往返不再被「最多 6 次模型请求」截断；循环只在三种情况下结束——
模型不再要工具（`StreamResult::Done`）、用户点停止（取消）、或出错。

验收标准：

1. `apps/desktop/src/app/agent_loop.rs` 里不再有轮数上限常量与对应分支。
2. 模型连续要 10 次工具也能跑完，中途不返回「工具往返超过 N 轮」。
3. `cargo test -p ueberneon-desktop` 全绿；`cargo check -p ueberneon` 通过。

## 范围 / 非目标

**范围内**：`drive()` 的轮数上限。

**非目标**（这一轮不动）：

- `AgentCore::new(...)` 的 `context_window: 64_000` 与 `max_tokens: Some(2000)`——那是模型侧
  的窗口与输出上限，不是循环的轮数，属于另一件事。
- 工具自身的条数/字数上限（`SearchMaterial` 的 `max_results` / `max_chars`）。
- 成本护栏（按 token 或工具次数告警）——见「待拍板」。

## 现状核对

| # | 现状 | 证据 |
|---|---|---|
| V1 | 一轮对话最多 6 次模型请求（首轮 + 工具续跑） | `apps/desktop/src/app/agent_loop.rs:53-55`（`MAX_ROUNDS: u32 = 6`） |
| V2 | `drive()` 在模型还要工具时检查这个上限，到顶就把已有正文交出去、没有正文就报错 | `apps/desktop/src/app/agent_loop.rs:283-301` |
| V3 | 循环本身不会自己停：模型一直要工具就一直执行 | 同文件 `:53-54` 的注释 |
| V4 | 用户能中途停：`LiveHandles.cancel` 是 `CancellationToken` | `apps/desktop/src/app/agent_loop.rs:63-65` |
| V5 | 取消/出错走 `interrupt_message`，不会静默 | `apps/desktop/src/app/agent_loop.rs:314-320` |
| V6 | 没有测试依赖这个上限 | `rg MAX_ROUNDS apps/desktop` 只命中上述三处 |

## 计划步骤

| 步 | 做什么 |
|---|---|
| S1 | 删 `MAX_ROUNDS` 常量与 `rounds` 计数；`StreamResult::Continue` 分支直接 `execute()` 续跑 |
| S2 | 注释改写：说清「没有轮数上限；停止靠 Done / 取消 / 出错」，并写明代价（失控循环只能靠用户停） |
| S3 | 若 `docs/capabilities.md` 有行提到轮数上限，同步；`docs/agent-loop` 相关文档若有同样表述一并改（实现时用 `rg 上限` 核） |

## 风险 / 回滚

| 风险 | 处理 |
|---|---|
| 模型陷入工具循环 → 烧 token 不停 | 这是**有意接受**的代价：上限 6 曾经把正常的多步检索掐断（新提示词要求「先搜再答、一次没命中换词再搜」，很容易超过 6 次）。停止手段是用户点停止（V4） |
| 无人值守时失控 | 若将来要护栏，按「告警不截断」加（见待拍板），不恢复硬上限 |
| 回滚 | 单 commit，`git revert` 即可 |

## 验证命令与测试

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/chat-unbounded-rounds
cargo fmt -p ueberneon-desktop
cargo check -p ueberneon-desktop
cargo test  -p ueberneon-desktop
cargo check -p ueberneon
```

**人工验证（只能由用户做）**：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/chat-unbounded-rounds
scripts/dev-desktop.sh
```

问一个需要多次检索的问题（例：「把这本书里讲中心法则的几页都找出来，并比较说法」），
确认工具调用超过 6 次时不再出现「工具往返超过 6 轮」。

## 待拍板的决策点

1. **「上限」= `MAX_ROUNDS`（6 次模型请求），不是 `64_000` 上下文窗口 / `2000` 输出 token。**
   如果你的意思不是这个，先别实现，告诉我。
2. **去掉后不要任何替代护栏**（纯无上限，靠用户停）——推荐。若要成本护栏，做成**告警不截断**
   （例如第 10 轮写一条日志/状态行），这样既不掐断正常多步检索，也能看出失控。
3. 到顶时「交出已有正文」的那段容错逻辑随之消失——正常路径不会再有「半途交卷」。

## 进度与偏差（实现后回填）

| 步 | 状态 | 说明 |
|---|---|---|
| S1 | 已落地 | `MAX_ROUNDS` 常量与 `rounds` 计数删除；`Continue` 分支直接 `execute()` 续跑 |
| S2 | 已落地 | 模块头与 `drive()` 的注释改写：没有上限，停止靠 Done / 取消 / 出错，并写明代价 |
| S3 | 已落地 | `docs/capabilities.md` 里没有提到轮数上限，无需同步（`rg 上限` 核过） |

### 测试

新增 `a_run_is_not_cut_off_by_a_round_cap`（`apps/desktop/src/app/agent_loop.rs`）：
剧本 provider 连要 9 次 `SearchMaterial` 再给答案。**把上限 6 临时改回去，这条就红**
（实测报 `工具往返超过 6 轮，模型仍未给出回答`），还原后绿——不是恒真断言。

### 偏差

- 到顶时「交出已有正文」的容错分支一并消失：不再有「半途交卷」这种状态。
  代价是模型一直要工具却永远不给答案时，只能由用户点停止。

### 验证结果（本地实跑）

| 命令 | 结果 |
|---|---|
| `cargo test -p ueberneon-desktop` | 186 passed（含新测试），集成测试各二进制全绿 |
| `cargo check -p ueberneon` | 通过（遗留代码未动） |

**未验证**：实机上长时间工具循环的手感（以及「停止」是否够用）。只能由用户点。
