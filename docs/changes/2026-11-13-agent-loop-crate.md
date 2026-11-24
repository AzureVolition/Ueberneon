# 把 agent 循环抽成 crate（`crates/agent-loop`）

日期：2026-11-13
来源：用户拍板「现在就抽成 crate」
分支：`agent/we-a2`

## 0. 一句话

新旧两个 App 用**同一套 agent 循环**，但它原来长在旧 App 里（`src/state_agent/`），
新桌面端要用就只能依赖整个旧 App（dioxus / ort 全进来）。抽成 crate 之后两边都薄了。

## 1. 目标与验收

| # | 验收 | 怎么验 |
|---|---|---|
| V1 | `apps/desktop` 不依赖根 crate | `cargo tree -p ueberneon-desktop` 里没有 `ueberneon v` / `dioxus` |
| V2 | 循环本体只有一份 | `crates/agent-loop/src/agent/running.rs` 是唯一的状态机实现 |
| V3 | 旧 App 行为不变 | `cargo test -p ueberneon` 全绿（含 `--test approval_wait`） |
| V4 | 循环不碰数据库 | `crates/agent-loop` 里 `rg "crate::db"` 为 0；落库走 `HistorySink` |
| V5 | 新桌面端能真跑 | `cargo test -p ueberneon-desktop -- --ignored` 真联网：搜索 → 回灌 → 回答 |

## 2. 搬了什么

| 从 | 到 |
|---|---|
| `src/model.rs` | `crates/agent-loop/src/model.rs`（旧 App 的 db 枚举互转留在根 `src/model.rs`） |
| `src/state_agent/{mod,running,approval,hook,context,action_plan,main_agent}.rs` + `prompts/` | `crates/agent-loop/src/agent/` |
| `src/tools/registry.rs` | `crates/agent-loop/src/tools/registry.rs` |
| `src/tools/internal/common/checkable_tool.rs` | `crates/agent-loop/src/tools/internal/common/checkable_tool.rs` |
| `src/tools/internal/{web_fetch,web_search}.rs` | `crates/agent-loop/src/tools/` |
| `permission::Decision` | `crates/agent-loop/src/permission/mod.rs` |

**模块路径刻意见与旧 App 同形**（`agent` / `model` / `permission` / `tools`），
所以搬过去的文件里 `crate::agent::…`、`crate::model::…` 一行都没改。

## 3. 留在旧 App 的三件事

| 留在根 crate | 为什么 |
|---|---|
| `src/state_agent/manager.rs` | 多 Agent 管理器：读 `data.db` 的会话 / 项目 / provider 配置 |
| `src/state_agent/history.rs` | `SqliteHistorySink`：把循环的历史写进旧库 |
| `src/state_agent/plan_bridge.rs` | 计划审批（内存计划树 → `plans` / `tasks`），原来在 `AgentHandler::approve_plan` |

## 4. 两处接口变化

1. **历史落盘**：`AgentCore.persist_history: bool` → `history: Option<Arc<dyn HistorySink>>`。
   循环只调 trait；旧 App 在 `manager.rs` 里 `.with_history(Arc::new(SqliteHistorySink))`，
   新桌面端不接（它有自己的库，不该往旧库写）。
2. **记录钩子**：`running.rs` 原先直接调 `crate::tools::internal::read_book::prime_citation_book`
   （循环反过来依赖具体工具）。改成 `register_record_hook(fn)`，旧 App 在 `main.rs`
   里把那条注册回去。

## 5. 过程中发现并修掉的真问题

`#[derive(ToolMetaImpl)]` 的 `inventory::submit!` 带 `#[cfg(not(test))]`：
- 根 crate 测试构建里，它自己的工具**从不进** `tools` 表（历史如此）；
- 但 `agent-loop` 作为依赖是正常构建，它的 2 个网络工具**会进**表；
- 于是 `seed_default_tool_groups` 不再走「表为空就跳过」的早退，插 `tool-ReadFile`
  时撞外键 → 建库失败。

修法：只关联**确实存在**的工具（`SELECT id FROM tools` 先查一遍）。
这不是测试专用补丁——真实场景里工具集也可能与默认分组不同步。

## 6. 风险 / 回滚

- 风险：`crates/agent-loop` 现在依赖 `reqwest` / `ueberneon-providers`（网络工具搬进来了）、
  `ueberneon-macros`（工具的 `ToolMetaImpl` derive）、以及仍在 `src/llm` 里的 `llm`
  （路径依赖，不随老 UI 一起删；将来 `llm` 也该搬成 crate）。
- 回滚：`git revert` 这一串 commit；根 crate 侧只是重导出，退回原文件即可。

## 7. 验证命令

```bash
cargo test -p ueberneon-agent-loop        # 44 passed
cargo test -p ueberneon                   # 574 + approval_wait 5
cargo test -p ueberneon-desktop           # 139 + 文档校验
cargo test -p ueberneon-desktop --bin ueberneon-desktop -- --ignored   # 真联网
cargo tree -p ueberneon-desktop | rg "dioxus"    # 空
```

## 8. 合入前评审修掉的三处

| 级别 | 问题 | 处理 |
|---|---|---|
| P1 | `register_record_hook` 用 `OnceLock` + `get_or_init` 再 `set`，`set` 永远失败 → 钩子静默不生效，CiteBook 书名不再补 | 改成 `LazyLock<Mutex<Vec<_>>>`，加一条「注册过的钩子必须被执行」的测试 |
| P2 | `src/tools/mod.rs::builtin_tool_meta` 文档说合并了 agent-loop 的工具，实际没有，且没有调用方 | 删掉函数，合并逻辑留在 `src/db/mod.rs` 一处 |
| P2 | `grp-network` 只列 `WebFetch`，新工具 `WebSearch` 不属于任何分组 | 加进 `grp-network`；补一条「分组只引用存在的工具」的测试（就是撞外键那个 bug 的形状） |
