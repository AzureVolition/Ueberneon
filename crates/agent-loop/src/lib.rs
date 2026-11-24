//! Agent loop：工具集 + 流式/执行状态机 + 审批。
//!
//! 这一层原本长在旧 App 里（`src/state_agent/`），2026-11-13 抽成 crate：
//! 新桌面端的对话要用**同一套循环**，而不是各自写一份。
//!
//! 模块路径刻意与旧 App 保持同形（`agent` / `model` / `permission` / `tools`），
//! 所以搬过来的文件里 `crate::agent::…` 这类引用一行都不用改。
//!
//! 不在这里的东西：
//!
//! - **数据库**。旧 App 的历史落库走 [`HistorySink`]，由旧 App 实现；
//!   新桌面端传 `None`，对话只在内存里。
//! - 具体工具（bash / 文件编辑 / 计划…）。工具在各自的 App 里，注册进 [`tools::Registry`]。
//! - UI。

pub mod agent;
pub mod model;
pub mod permission;
pub mod tools;

use std::sync::Arc;

use llm::Message;

pub use agent::{Agent, AgentCore, AgentHandler, InterruptState};
pub use model::TokenUsageRecord;

/// 对话历史的落盘出口。
///
/// 旧 App 用它写 `~/.ueberneon/data.db`；新桌面端不实现它（各有一套库，
/// 不该互相写）。抽出来的原因：这套循环既要有落库的用法，也要有不落库的用法。
pub trait HistorySink: Send + Sync {
    /// 保存一条消息。
    fn save_message(&self, conversation_id: &str, message: &Message) -> anyhow::Result<()>;

    /// 触碰会话的 `updated_at`。
    fn touch_conversation(&self, conversation_id: &str) -> anyhow::Result<()>;

    /// 累加 token 用量。默认不做——不是每个实现都记这个。
    fn save_usage(&self, _conversation_id: &str, _usage: &TokenUsageRecord) -> anyhow::Result<()> {
        Ok(())
    }

    /// 上下文压缩之后，把被摘要掉的旧消息标记一下。默认不做。
    fn mark_compressed_before(&self, _conversation_id: &str, _cutoff: &str) -> anyhow::Result<()> {
        Ok(())
    }
}

/// 把 `Arc<dyn HistorySink>` 收进 `AgentCore` 的便捷包装。
pub fn history_sink(sink: Arc<dyn HistorySink>) -> Arc<dyn HistorySink> {
    sink
}
