//! 提案与候选：候选知识、待确认关系、提案审批与撤销、三种 Agent 扫描入口。
//!
//! 子模块能访问 `WorkspaceView` 的私有字段（可见性范围是定义模块及其后代），
//! 所以这里只换文件、不换数据归属。

use super::*;

impl WorkspaceView {
    pub(in crate::app) fn reload_pending_relations(&mut self, cx: &mut Context<Self>) {
        match self.knowledge.proposed_relations() {
            Ok(rows) => self.pending_relations = rows,
            Err(e) => {
                self.pending_relations.clear();
                self.status = format!("读取待审核关系失败: {e}");
            }
        }
        cx.notify();
    }

    pub(in crate::app) fn review_relation(
        &mut self,
        index: usize,
        accept: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.pending_relations.get(index) else {
            return;
        };
        let id = row.id.clone();
        let label = format!("{} → {}", row.source_title, row.target_title);
        let result = if accept {
            self.knowledge.accept_relation(&id)
        } else {
            self.knowledge.reject_relation(&id)
        };
        match result {
            Ok(()) => {
                self.status = if accept {
                    format!("已接受「{label}」，现在可以从前置链看到它")
                } else {
                    format!("已拒绝「{label}」")
                };
            }
            Err(e) => self.status = format!("审核失败: {e}"),
        }
        self.reload_pending_relations(cx);
        cx.notify();
    }

    /// Jump to the material page backing a proposed relation.
    pub(in crate::app) fn open_evidence(
        &mut self,
        material_id: &str,
        page: u32,
        cx: &mut Context<Self>,
    ) {
        // 阅读在主窗口之外：这里只负责把阅读窗口带到那一页。
        self.open_material_at(material_id, page, cx);
        if self.reader_window.is_some() || self.chrome == ViewChrome::Reader {
            self.status = format!("跳转到第 {page} 页");
        }
        cx.notify();
    }

    pub(in crate::app) fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value().to_string();
        let concepts = if query.trim().is_empty() {
            self.knowledge.list_concepts()
        } else {
            self.knowledge.search_concepts(&query)
        };

        match concepts {
            Ok(concepts) => {
                // 一次问完所有概念的依据条数：逐概念查会变成 N+1，而 reload 挂在
                // 搜索框的每次输入上（评审 P1）。
                let counts = self.knowledge.concept_evidence_counts().unwrap_or_default();
                let mut rows = Vec::with_capacity(concepts.len());
                for concept in concepts {
                    let page =
                        self.knowledge
                            .pages_for_concept(&concept.id)
                            .ok()
                            .and_then(|mut p| {
                                if p.is_empty() {
                                    None
                                } else {
                                    Some(p.remove(0))
                                }
                            });
                    let status = self
                        .knowledge
                        .learner_state(&concept.id)
                        .ok()
                        .flatten()
                        .map(|s| s.status)
                        .unwrap_or(LearnerStatus::Unknown);
                    let evidence_count = counts.get(&concept.id).copied().unwrap_or(0);
                    rows.push(ConceptRow {
                        concept,
                        page,
                        status,
                        evidence_count,
                    });
                }
                let previous = self.selected_id();
                self.rows = rows;
                self.selected = previous
                    .and_then(|id| self.rows.iter().position(|r| r.concept.id == id))
                    .or(if self.rows.is_empty() { None } else { Some(0) });
            }
            Err(e) => self.status = format!("加载概念失败: {e}"),
        }

        if let Some(ix) = self.selected {
            self.load_into_editor(ix, window, cx);
        }
    }
}
