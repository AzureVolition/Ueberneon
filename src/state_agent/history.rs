//! 旧 App 的历史落盘：把 `HistorySink` 实现在 `data.db` 上。
//!
//! 循环本身不碰数据库（`crates/agent-loop` 里没有一行 `crate::db`），
//! 旧 App 通过这个实现把对话、用量、压缩标记写进旧库；新桌面端不接它。

use ueberneon_agent_loop::HistorySink;
use ueberneon_agent_loop::model::TokenUsageRecord;

use crate::db;

/// 写 `~/.ueberneon/data.db` 的 sink。
pub struct SqliteHistorySink;

impl HistorySink for SqliteHistorySink {
    fn save_message(&self, conversation_id: &str, message: &llm::Message) -> anyhow::Result<()> {
        let row = crate::db::metadata::message::MessageRow::from_llm(message, conversation_id);
        db::with_db_result(|conn| {
            crate::db::metadata::message::create(conn, conversation_id, &row)
                .map_err(|e| format!("{e}"))
        })
        .map_err(anyhow::Error::msg)?;
        Ok(())
    }

    fn touch_conversation(&self, conversation_id: &str) -> anyhow::Result<()> {
        db::with_db_result(|conn| -> Result<(), String> {
            conn.execute(
                "UPDATE conversations SET updated_at = ?1 WHERE id = ?2",
                rusqlite::params![chrono::Local::now().to_rfc3339(), conversation_id],
            )
            .map_err(|e| format!("{e}"))?;
            Ok(())
        })
        .map_err(anyhow::Error::msg)
    }

    fn save_usage(&self, conversation_id: &str, usage: &TokenUsageRecord) -> anyhow::Result<()> {
        db::with_db_result(|conn| {
            crate::db::metadata::conversation::accumulate_usage(conn, conversation_id, usage)
                .map_err(|e| format!("{e}"))
        })
        .map_err(anyhow::Error::msg)?;
        Ok(())
    }

    fn mark_compressed_before(&self, conversation_id: &str, cutoff: &str) -> anyhow::Result<()> {
        db::with_db_result(|conn| {
            crate::db::metadata::message::mark_compressed_before(conn, conversation_id, cutoff)
                .map_err(|e| format!("{e}"))
        })
        .map_err(anyhow::Error::msg)?;
        Ok(())
    }
}
