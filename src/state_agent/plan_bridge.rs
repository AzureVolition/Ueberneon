//! 计划审批：内存里的计划树 → `plans` / `tasks` 表。
//!
//! 这段原来长在 `AgentHandler::approve_plan` 里。抽 crate 时留在根 crate ——
//! 循环不该知道旧库的表长什么样，而 `AgentHandler` 已经搬进 `crates/agent-loop`。
//! 所以改成自由函数：`approve_plan(&handler, project_id, conversation_id)`。

use ueberneon_agent_loop::AgentHandler;
use ueberneon_agent_loop::agent::ActionMode;
use ueberneon_agent_loop::model::{PlanNode, PlanStatus, QueueItem, QueueItemStatus, StepStatus};

/// 审批通过当前计划：写入 DB（plan + tasks），构建 completion_queue，
/// 第一个 Pending batch → Current，action_mode → Regular。
pub fn approve_plan(
    handler: &AgentHandler,
    project_id: &str,
    conversation_id: &str,
) -> Result<(), String> {
    let plan_clone;
    {
        let mut guard = handler
            .current_plan
            .lock()
            .expect("current_plan lock poisoned");
        let plan = match guard.as_mut() {
            Some(p) => p,
            None => return Err("no active plan to approve".to_string()),
        };

        if plan.status != PlanStatus::NeedApproval {
            return Err("plan is not in NeedApproval status".to_string());
        }

        plan.status = PlanStatus::InProgress;
        plan.started_at = Some(chrono::Utc::now());

        plan_clone = plan.clone();

        handler.set_action_mode(ActionMode::Regular);
    }

    // ── 写入数据库 ──
    use crate::db::metadata::plan::{self as plan_db, PlanStatus as DbPlanStatus};

    let (plan_id, mut queue) = crate::db::with_db_result(|conn| {
        let pid = plan_db::create(
            conn,
            project_id,
            conversation_id,
            &plan_clone.goal,
            &plan_clone.description,
            DbPlanStatus::InProgress,
        )
        .map_err(|e| format!("db error: {e}"))?;

        plan_db::mark_started(conn, &pid).map_err(|e| format!("db error: {e}"))?;

        let mut queue: Vec<QueueItem> = Vec::new();
        flatten_and_write(
            &plan_clone.children,
            conn,
            &pid,
            project_id,
            None,
            None,
            &mut queue,
            0,
        )
        .map_err(|e| format!("db error: {e}"))?;

        Ok::<_, String>((pid, queue))
    })?;

    if let Some(first) = queue.first_mut() {
        first.status = QueueItemStatus::Current;
        if let Some(entity) = first.batch.first_mut() {
            entity.step_status = StepStatus::InProgress;
        }
    }

    {
        let mut guard = handler
            .current_plan
            .lock()
            .expect("current_plan lock poisoned");
        if let Some(ref mut p) = guard.as_mut() {
            p.db_plan_id = Some(plan_id);
            p.completion_queue = queue;
            p.children.clear(); // 树已转为队列，清空暂存
        }
    }

    Ok(())
}

/// 拒绝当前计划：清除内存中的 current_plan（不入库）。
pub fn reject_plan(handler: &AgentHandler) -> Result<(), String> {
    let guard = handler
        .current_plan
        .lock()
        .expect("current_plan lock poisoned");
    if guard.is_none() {
        return Err("no active plan to reject".to_string());
    }
    Ok(())
}

/// 递归展平 PlanNode 树写入 tasks 表，同时构建 completion_queue
fn flatten_and_write(
    nodes: &[PlanNode],
    conn: &rusqlite::Connection,
    plan_id: &str,
    project_id: &str,
    parent_db_id: Option<i64>,
    parent_node_idx: Option<u8>,
    queue: &mut Vec<QueueItem>,
    depth: u8,
) -> Result<(), String> {
    use crate::db::metadata::task::{self as task_db, TaskStatus as DbTaskStatus};
    use crate::model::Entity;

    let mut sorted = nodes.to_vec();
    sorted.sort_by_key(|n| n.idx);

    for node in &sorted {
        // 写入当前节点到 DB
        let store_idx: i32 = if depth == 0 && !node.children.is_empty() {
            -1 // phase 节点存 -1
        } else {
            node.idx as i32
        };
        let task_id = task_db::create(
            conn,
            plan_id,
            project_id,
            parent_db_id,
            store_idx,
            &node.description,
            DbTaskStatus::Pending,
            None,
        )
        .map_err(|e| format!("{}", e))?;

        if node.children.is_empty() {
            // 叶子节点 → 创建队列批次
            let entity = Entity {
                db_id: Some(task_id),
                idx: node.idx,
                parent_idx: parent_node_idx,
                description: node.description.clone(),
                step_status: StepStatus::Pending,
            };
            queue.push(QueueItem {
                status: QueueItemStatus::Pending,
                batch: vec![entity],
            });
        } else {
            // 非叶子节点 → 递归子节点
            flatten_and_write(
                &node.children,
                conn,
                plan_id,
                project_id,
                Some(task_id),
                Some(node.idx),
                queue,
                depth + 1,
            )?;

            // 最后一个子节点的 batch 追加父节点
            if let Some(last_qi) = queue.last_mut() {
                last_qi.batch.push(Entity {
                    db_id: Some(task_id),
                    idx: node.idx,
                    parent_idx: None,
                    description: node.description.clone(),
                    step_status: StepStatus::Pending,
                });
            }
        }
    }

    Ok(())
}
