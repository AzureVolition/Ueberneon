//! 提案与候选：候选知识、待确认关系、提案审批与撤销、三种 Agent 扫描入口。
//!
//! 子模块能访问 `WorkspaceView` 的私有字段（可见性范围是定义模块及其后代），
//! 所以这里只换文件、不换数据归属。

use super::*;

impl WorkspaceView {
    /// Load pending *and* applied proposals: the applied ones are what undo acts
    /// on, and a list that only ever shows pending work has no way back.
    pub(in crate::app) fn reload_proposals(&mut self, cx: &mut Context<Self>) {
        match self.material.store().proposals(false) {
            Ok(rows) => {
                self.proposals = rows;
                self.proposal_diffs.clear();
                for row in &self.proposals {
                    if row.status != ProposalStatus::Pending {
                        continue;
                    }
                    // A create_concept proposal has no page to diff against yet.
                    let Some(page_id) = row.page_id.clone() else {
                        continue;
                    };
                    let Ok(current) = self.knowledge.get_page_content(&page_id) else {
                        continue;
                    };
                    let proposed = row
                        .payload
                        .get("body")
                        .and_then(|b| b.as_str())
                        .unwrap_or("");
                    self.proposal_diffs.insert(
                        row.id.clone(),
                        ueberneon_knowledge::diff::lines(&current, proposed),
                    );
                }
                // 应用/拒绝/切换筛选后，旧选中项可能已经不在当前列表里。
                self.ensure_proposal_selection();
            }
            Err(e) => self.status = format!("读取提案失败: {e}"),
        }
        cx.notify();
    }

    /// 选中项必须落在当前筛选里。
    ///
    /// 应用或拒绝一条提案后它就从「待审」里消失了，详情区不能继续显示一条
    /// 已经处理完的提案 —— 那会让用户以为还有东西等着决定。回退到当前筛选
    /// 的第一条（列表按生成时间倒序）。
    pub(in crate::app) fn ensure_proposal_selection(&mut self) {
        let sub = self.proposal_sub;
        let still_visible = self.open_proposal.as_deref().is_some_and(|id| {
            self.proposals
                .iter()
                .any(|row| row.id == id && sub.matches(row.status))
        });
        if still_visible {
            return;
        }
        self.open_proposal = self
            .proposals
            .iter()
            .find(|row| sub.matches(row.status))
            .map(|row| row.id.clone());
    }

    /// Undo an applied proposal: the page goes back to the body it replaced,
    /// as a new version. Refused when the user edited the page afterwards.
    pub(in crate::app) fn undo_proposal(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.proposals.get(index) else {
            return;
        };
        let id = row.id.clone();
        let title = row.page_title.clone().unwrap_or_else(|| "页面".into());
        let page_id = row.page_id.clone();
        match self.material.store().undo_proposal(&id) {
            Ok(report) => {
                self.status = format!("已撤销「{}」：正文恢复为 v{}", title, report.new_version);
                self.reload_proposals(cx);
                self.reload(window, cx);
                // If the undone page is the one on screen, show what it is now.
                if let (Some(page_id), Some(ix)) = (page_id, self.selected)
                    && self.rows[ix].page.as_ref().map(|p| &p.id) == Some(&page_id)
                {
                    self.load_into_editor(ix, window, cx);
                }
            }
            Err(e) => self.status = format!("撤销失败: {e}"),
        }
        cx.notify();
    }

    pub(in crate::app) fn apply_proposal(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.proposals.get(index) else {
            return;
        };
        let id = row.id.clone();
        let is_create_concept = row.proposal_type == "create_concept";
        if is_create_concept {
            let title = row
                .payload
                .get("title")
                .and_then(|t| t.as_str())
                .unwrap_or("新概念")
                .to_string();
            match self.material.store().apply_create_concept_proposal(&id) {
                Ok(report) => {
                    self.status = format!("已创建正式概念「{title}」并写入 Wiki");
                    let _ = report;
                    self.reload_proposals(cx);
                    self.reload(window, cx);
                    if let Some(ix) = self.open_plan {
                        self.reload_plan_detail(ix, cx);
                    }
                }
                Err(e) => self.status = format!("应用失败: {e}"),
            }
            cx.notify();
            return;
        }
        let title = row.page_title.clone().unwrap_or_else(|| "页面".into());
        match self.material.store().apply_proposal(&id) {
            Ok(report) => {
                self.status = format!(
                    "已应用提案「{title}」→ v{}（保存 {} 段推导，状态为待验证）",
                    report.new_version, report.derivations_saved
                );
                self.reload_proposals(cx);
                self.reload(window, cx);
            }
            Err(e) => self.status = format!("应用失败: {e}"),
        }
        cx.notify();
    }

    pub(in crate::app) fn reject_proposal(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(row) = self.proposals.get(index) else {
            return;
        };
        let id = row.id.clone();
        match self.material.store().reject_proposal(&id) {
            Ok(()) => {
                self.status = "已拒绝该提案".into();
                self.reload_proposals(cx);
            }
            Err(e) => self.status = format!("拒绝失败: {e}"),
        }
        cx.notify();
    }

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

    /// 从提案跳回它改的那一页 Wiki。
    ///
    /// 走 `go_to(Knowledge)`：它按 `selected` 打开对应概念标签，所以必须先
    /// 把选中项对准那个页面，否则会打开一个不相关的概念。
    pub(in crate::app) fn open_proposal_page(
        &mut self,
        page_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let found = self
            .rows
            .iter()
            .position(|row| row.page.as_ref().map(|p| p.id.as_str()) == Some(page_id));
        match found {
            Some(ix) => {
                self.selected = Some(ix);
                self.go_to(WorkspacePage::Knowledge, window, cx);
            }
            None => {
                self.status = "这条提案对应的页面已经不在知识空间里".into();
                cx.notify();
            }
        }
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
