//! Agent 运行时 —— 本体已搬进 `crates/agent-loop`。
//!
//! 搬走的理由：新桌面端的对话要用同一套循环。留在这里的只有旧 App 特有的三件事：
//!
//! - [`manager`]：多 Agent 管理器（读 `data.db` 的会话 / 项目 / provider 配置）
//! - [`history`]：[`SqliteHistorySink`] —— 把循环的历史写进旧库
//! - [`plan_bridge`]：计划审批（内存计划树 → `plans` / `tasks` 表）
//!
//! 其余全部重导出，旧 App 里 `crate::agent::*` 的写法照旧可用。

pub mod history;
pub mod manager;
pub mod plan_bridge;

pub use plan_bridge::{approve_plan, reject_plan};
pub use ueberneon_agent_loop::agent::*;
pub use ueberneon_agent_loop::{HistorySink, TokenUsageRecord};

/// 旧 App 启动时调一次：把「书内引用补书名」这条钩子挂回循环。
///
/// 循环只认函数指针（`register_record_hook`），不知道书库长什么样。
pub fn init() {
    ueberneon_agent_loop::agent::register_record_hook(
        crate::tools::internal::read_book::prime_citation_book,
    );
}
