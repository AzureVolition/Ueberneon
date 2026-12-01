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

    pub(in crate::app) fn promote_candidate(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.candidates.get(index) else {
            return;
        };
        let candidate = row.candidate.clone();
        let pages = self
            .material
            .store()
            .candidate_evidence_pages(&candidate.id)
            .unwrap_or_default();
        match self.knowledge.promote_candidate(&candidate, &pages) {
            Ok((concept, page)) => {
                self.status = format!("已沉淀「{}」→ Wiki v{}", concept.title, page.version);
                self.reload_candidates(cx);
                // Refresh the concept tree so the new concept shows up at once.
                self.reload(window, cx);
            }
            Err(e) => self.status = format!("沉淀失败: {e}"),
        }
        cx.notify();
    }

    pub(in crate::app) fn reject_candidate(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(row) = self.candidates.get(index) else {
            return;
        };
        let id = row.candidate.id.clone();
        let title = row.candidate.title.clone();
        match scan::reject_candidate(self.material.store(), &id) {
            Ok(()) => {
                self.status = format!("已拒绝「{title}」");
                self.reload_candidates(cx);
            }
            Err(e) => self.status = format!("拒绝失败: {e}"),
        }
        cx.notify();
    }

    /// Level 3: deep-curate the selected concept and file a proposal.
    ///
    /// Deliberately does *not* write the Wiki — the output is a proposal the
    /// user reviews. A model-written derivation must never appear as fact.
    ///
    /// `clippy::await_holding_lock` is allowed on purpose: the verifier guard is
    /// held across the curation `.await` so that no second run can grab the
    /// SymPy sidecar midway. It is the only handle this task takes, so it cannot
    /// deadlock against itself.
    #[allow(clippy::await_holding_lock)]
    pub(in crate::app) fn deep_curate(&mut self, cx: &mut Context<Self>) {
        if self.deepening {
            return;
        }
        let Some(ix) = self.selected else {
            self.status = "先选一个概念".into();
            cx.notify();
            return;
        };
        let concept_id = self.rows[ix].concept.id.clone();
        let concept_title = self.rows[ix].concept.title.clone();

        let config = match self.llm_config(model::level_for(model::LlmAction::DeepCurate), cx) {
            Some(c) => c,
            None => return,
        };
        self.deepening = true;
        self.status = format!(
            "正在深度整理「{concept_title}」…（验证器：{}）",
            self.verifier_label
        );
        cx.notify();

        let store = self.material.store_arc();
        let knowledge = self.knowledge.clone();
        let verifier = self.verifier.clone();

        self.curate_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    run_with_llm(config, |provider| async move {
                        // Verification runs inside the same blocking task: SymPy
                        // checks are fast, and serialising them avoids two
                        // concurrent simplify() calls fighting over one sidecar.
                        //
                        // The guard is deliberately held across the `.await`
                        // below (clippy::await_holding_lock): the whole point is
                        // that no second curation can grab the verifier midway.
                        // Nothing else on this task can deadlock on it, and the
                        // task owns the only handle it takes.
                        let mut guard = verifier
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        deep::deep_curate(
                            store,
                            knowledge,
                            provider,
                            &concept_id,
                            DeepOptions::default(),
                            guard.as_mut(),
                        )
                        .await
                    })
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.deepening = false;
                match result {
                    Ok(outcome) => {
                        this.status = outcome.summary(&concept_title);
                        this.reload_proposals(cx);
                        this.center = CenterPane::Proposals;
                    }
                    Err(e) => this.record_failure("深度整理", e.to_string()),
                }
                cx.notify();
            });
        }));
    }

    /// Level 1 scan. Runs the LLM call on GPUI's background executor so the UI
    /// stays responsive; the tokio runtime is created *inside* that task because
    /// `reqwest` needs a reactor and GPUI's executor is not tokio.
    pub(in crate::app) fn start_scan(&mut self, cx: &mut Context<Self>) {
        if self.scanning {
            return;
        }
        self.attach_knowledge_sub(CenterPane::Candidates, cx);
        let Some(ix) = self.current_material else {
            self.status = "请先选择一份材料".into();
            cx.notify();
            return;
        };
        let config = match self.llm_config(model::level_for(model::LlmAction::Scan), cx) {
            Some(c) => c,
            None => return,
        };
        let Some(row) = self.materials.get(ix) else {
            return;
        };
        self.scanning = true;
        self.status = format!("正在扫描「{}」…", row.material.title);
        cx.notify();

        let material_id = row.material.id.clone();
        let material_title = row.material.title.clone();
        let store = self.material.store_arc();

        self.scan_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    run_with_llm(config, |provider| async move {
                        scan::scan_material(
                            store,
                            provider,
                            &material_id,
                            &material_title,
                            ScanOptions::default(),
                        )
                        .await
                    })
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.scanning = false;
                match result {
                    Ok(outcome) => {
                        let open = this
                            .candidates
                            .iter()
                            .filter(|r| r.candidate.status.is_open())
                            .count();
                        this.status = outcome.summary(open);
                        this.reload_candidates(cx);
                    }
                    Err(e) => this.record_failure("知识扫描", e.to_string()),
                }
                cx.notify();
            });
        }));
    }

    /// Level 2: deepen one chapter, on demand.
    ///
    /// Level 1 sweeps a whole book coarsely; this is what the user actually
    /// needs while reading — analyse *this* chapter properly, including
    /// propositions and prerequisite suggestions.
    pub(in crate::app) fn deepen_chapter(&mut self, section_index: usize, cx: &mut Context<Self>) {
        if self.scanning {
            self.status = "已有分析任务在运行".into();
            cx.notify();
            return;
        }
        let Some(ix) = self.current_material else {
            self.status = "请先选择一份材料".into();
            cx.notify();
            return;
        };
        let Some(section) = self.sections.get(section_index).cloned() else {
            return;
        };
        let config = match self.llm_config(model::level_for(model::LlmAction::Deepen), cx) {
            Some(c) => c,
            None => return,
        };
        let Some(row) = self.materials.get(ix) else {
            return;
        };
        self.scanning = true;

        let chapter = section
            .title
            .clone()
            .unwrap_or_else(|| format!("第 {} 节", section.order + 1));
        self.status = format!("正在深化「{chapter}」…");
        cx.notify();

        let material_id = row.material.id.clone();
        let material_title = row.material.title.clone();
        let section_id = section.id.clone();
        let store = self.material.store_arc();
        let knowledge = self.knowledge.clone();

        self.scan_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    run_with_llm(config, |provider| async move {
                        deepen::deepen_chapter(
                            store,
                            knowledge,
                            provider,
                            &material_id,
                            &material_title,
                            &section_id,
                            DeepenOptions::default(),
                        )
                        .await
                    })
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.scanning = false;
                match result {
                    Ok(outcome) => {
                        this.status = outcome.summary(&chapter);
                        this.reload_candidates(cx);
                        this.reload_pending_relations(cx);
                    }
                    Err(e) => this.record_failure("按章深化", e.to_string()),
                }
                cx.notify();
            });
        }));
    }

    /// 只读计数（导航徽标用）：全库待处理的候选，不加载列表。
    pub(in crate::app) fn reload_candidate_count(&mut self) {
        if let Ok(count) = self.material.store().candidate_count() {
            self.candidate_count = count.max(0) as usize;
        }
    }

    pub(in crate::app) fn reload_candidates(&mut self, cx: &mut Context<Self>) {
        let Some(ix) = self.current_material else {
            self.candidates.clear();
            return;
        };
        let Some(material_id) = self.materials.get(ix).map(|row| row.material.id.clone()) else {
            return;
        };
        self.reload_candidate_count();
        match self.material.store().list_candidates(&material_id) {
            Ok(rows) => self.candidates = rows,
            Err(e) => {
                self.candidates.clear();
                self.status = format!("读取候选失败: {e}");
            }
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
