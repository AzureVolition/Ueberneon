//! 核心数据模型 —— 本体已搬进 `crates/agent-loop/src/model.rs`
//! （它是「独立于 UI 层」的纯数据，新旧两个 App 都要用）。
//!
//! 这里只剩旧 App 特有的一件事：与 `db` 层枚举名的互转。

pub use ueberneon_agent_loop::model::*;

use crate::db::metadata::plan::PlanStatus as DbPlanStatus;
use crate::db::metadata::task::TaskStatus as DbTaskStatus;

impl From<PlanStatus> for DbPlanStatus {
    fn from(s: PlanStatus) -> Self {
        match s {
            PlanStatus::NeedApproval => DbPlanStatus::NeedApproval,
            PlanStatus::InProgress => DbPlanStatus::InProgress,
            PlanStatus::Completed => DbPlanStatus::Completed,
        }
    }
}

impl From<DbPlanStatus> for PlanStatus {
    fn from(s: DbPlanStatus) -> Self {
        match s {
            DbPlanStatus::NeedApproval => PlanStatus::NeedApproval,
            DbPlanStatus::InProgress => PlanStatus::InProgress,
            DbPlanStatus::Completed => PlanStatus::Completed,
            // 历史数据兼容：Canceled 视为可重新执行
            DbPlanStatus::Canceled => PlanStatus::InProgress,
        }
    }
}

impl From<StepStatus> for DbTaskStatus {
    fn from(s: StepStatus) -> Self {
        match s {
            StepStatus::Pending => DbTaskStatus::Pending,
            StepStatus::InProgress => DbTaskStatus::InProgress,
            StepStatus::Completed => DbTaskStatus::Completed,
            StepStatus::Bolcked => DbTaskStatus::Blocked,
            StepStatus::Failed => DbTaskStatus::Failed,
        }
    }
}

impl From<DbTaskStatus> for StepStatus {
    fn from(s: DbTaskStatus) -> Self {
        match s {
            DbTaskStatus::Pending => StepStatus::Pending,
            DbTaskStatus::InProgress => StepStatus::InProgress,
            DbTaskStatus::Completed => StepStatus::Completed,
            DbTaskStatus::Blocked => StepStatus::Bolcked,
            DbTaskStatus::Failed => StepStatus::Failed,
        }
    }
}
