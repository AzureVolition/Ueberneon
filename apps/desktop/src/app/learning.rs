//! 学习者与学习计划页：能力打分、证据、计划生成与阶段任务。
//!
//! 子模块能访问 `WorkspaceView` 的私有字段（可见性范围是定义模块及其后代），
//! 所以这里只换文件、不换数据归属。

use super::*;

impl WorkspaceView {
    pub(in crate::app) fn reload_learner(&mut self, cx: &mut Context<Self>) {
        match self.learner.overview() {
            Ok(overview) => self.learner_overview = Some(overview),
            Err(e) => self.status = format!("读取学习者数据失败: {e}"),
        }
        cx.notify();
    }

    /// Set one ability to a preset score, or clear it back to "no evidence".
    pub(in crate::app) fn set_ability(
        &mut self,
        ability: ueberneon_domain::Ability,
        score: Option<f64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ix) = self.selected else {
            self.status = "请先在左栏选择一个概念".into();
            cx.notify();
            return;
        };
        let concept_id = self.rows[ix].concept.id.clone();
        let title = self.rows[ix].concept.title.clone();
        let result = if score.is_some() {
            self.learner.set_ability(&concept_id, ability, score)
        } else {
            self.learner.clear_ability(&concept_id, ability)
        };
        match result {
            Ok(()) => {
                self.status = match score {
                    Some(s) => format!("「{title}」{} = {:.0}%", ability.as_str(), s * 100.0),
                    None => format!("「{title}」{} 已标记为未评估", ability.as_str()),
                };
            }
            Err(e) => self.status = format!("保存能力失败: {e}"),
        }
        self.reload_learner(cx);
        self.reload(window, cx);
        cx.notify();
    }

    /// Record the drafted evidence against the selected concept.
    pub(in crate::app) fn record_evidence(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.selected else {
            self.status = "请先在左栏选择一个概念".into();
            cx.notify();
            return;
        };
        let content = self.evidence_input.read(cx).value().trim().to_string();
        if content.is_empty() {
            self.status = "证据内容不能为空".into();
            cx.notify();
            return;
        }
        let concept_id = self.rows[ix].concept.id.clone();
        let title = self.rows[ix].concept.title.clone();
        let kind = self.evidence_kind;
        let material_id = self
            .current_material
            .and_then(|m| self.materials.get(m))
            .map(|m| m.material.id.clone());

        let result = self.learner.record_evidence(
            &concept_id,
            kind,
            &content,
            None,
            None,
            material_id.as_deref(),
        );
        match result {
            Ok(_) => {
                self.evidence_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.status = format!("已记录「{}」的{}证据", title, kind.label());
                self.reload_learner(cx);
            }
            Err(e) => self.status = format!("记录证据失败: {e}"),
        }
        cx.notify();
    }

    pub(in crate::app) fn reload_plans(&mut self, cx: &mut Context<Self>) {
        match self.material.store().list_plans() {
            Ok(plans) => {
                self.plans = plans
                    .into_iter()
                    .map(|plan| {
                        let progress = self
                            .material
                            .store()
                            .plan_progress(&plan.id)
                            .unwrap_or_default();
                        PlanRow { plan, progress }
                    })
                    .collect();
            }
            Err(e) => self.status = format!("读取学习计划失败: {e}"),
        }
        if let Some(ix) = self.open_plan {
            self.reload_plan_detail(ix, cx);
        }
        cx.notify();
    }

    pub(in crate::app) fn reload_plan_detail(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(row) = self.plans.get(index) else {
            self.plan_stages.clear();
            self.plan_next.clear();
            self.plan_resources.clear();
            self.plan_knowledge.clear();
            self.working_notes.clear();
            self.sessions.clear();
            self.active_session = None;
            return;
        };
        let store = self.material.store();
        let tasks = store.tasks(&row.plan.id).unwrap_or_default();
        let stages = store.stages(&row.plan.id).unwrap_or_default();
        self.plan_next = store.actionable_tasks(&row.plan.id).unwrap_or_default();
        self.plan_resources = store.plan_resources(&row.plan.id).unwrap_or_default();
        self.plan_knowledge = store.plan_knowledge(&row.plan.id).unwrap_or_default();
        self.working_notes = store.working_notes(&row.plan.id).unwrap_or_default();
        self.sessions = store.list_sessions(&row.plan.id).unwrap_or_default();
        self.active_session = store.active_session(&row.plan.id).unwrap_or_default();
        self.plan_stages = stages
            .into_iter()
            .map(|stage| {
                let stage_tasks: Vec<_> = tasks
                    .iter()
                    .filter(|t| t.stage_id.as_deref() == Some(stage.id.as_str()))
                    .cloned()
                    .collect();
                let progress = store.stage_progress(&stage.id).unwrap_or_default();
                StageBlock {
                    stage,
                    tasks: stage_tasks,
                    progress,
                }
            })
            .collect();
        cx.notify();
    }

    pub(in crate::app) fn toggle_task(
        &mut self,
        task_id: &str,
        done: bool,
        cx: &mut Context<Self>,
    ) {
        use ueberneon_domain::TaskStatus;
        let status = if done {
            TaskStatus::Completed
        } else {
            TaskStatus::Available
        };
        match self.material.store().set_task_status(task_id, status) {
            Ok(()) => {
                if let Some(ix) = self.open_plan {
                    self.reload_plans(cx);
                    self.reload_plan_detail(ix, cx);
                }
            }
            Err(e) => self.status = format!("更新任务失败: {e}"),
        }
        cx.notify();
    }

    /// Ask the Agent to turn the typed goal into a plan draft.
    pub(in crate::app) fn generate_plan(&mut self, cx: &mut Context<Self>) {
        if self.planning {
            return;
        }
        let goal_text = self.plan_goal_input.read(cx).value().trim().to_string();
        if goal_text.is_empty() {
            self.status = "先写一句学习目标".into();
            cx.notify();
            return;
        }
        let config = match self.llm_config(model::level_for(model::LlmAction::Plan), cx) {
            Some(c) => c,
            None => return,
        };
        self.planning = true;
        self.status = format!("正在为「{goal_text}」规划学习路径…");
        cx.notify();

        let store = self.material.store_arc();
        let knowledge = self.knowledge.clone();
        let goal = ueberneon_domain::LearningGoal {
            topic: goal_text.clone(),
            description: None,
            outcomes: Vec::new(),
            constraints: ueberneon_domain::GoalConstraints::default(),
        };

        self.plan_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    run_with_llm(config, |provider| async move {
                        plan_gen::generate_plan(
                            store,
                            knowledge,
                            provider,
                            &goal,
                            PlanOptions::default(),
                        )
                        .await
                    })
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.planning = false;
                match result {
                    Ok((outcome, _draft)) => {
                        this.status = outcome.summary(&goal_text);
                        // Cannot clear the input here (no `Window` in this
                        // callback); the field is cleared by the user or reused
                        // as-is, which is harmless — the plan is already made.
                        this.reload_plans(cx);
                        if let Some(ix) =
                            this.plans.iter().position(|r| r.plan.id == outcome.plan_id)
                        {
                            this.open_plan = Some(ix);
                            this.reload_plan_detail(ix, cx);
                        }
                        this.center = CenterPane::Learning;
                    }
                    Err(e) => this.record_failure("学习计划生成", e.to_string()),
                }
                cx.notify();
            });
        }));
    }

    /// Activate a draft so it can be studied.
    pub(in crate::app) fn activate_plan(&mut self, cx: &mut Context<Self>) {
        let Some(ix) = self.open_plan else { return };
        let Some(row) = self.plans.get(ix) else {
            return;
        };
        let id = row.plan.id.clone();
        match self
            .material
            .store()
            .set_plan_status(&id, ueberneon_domain::PlanStatus::Active)
        {
            Ok(()) => {
                self.status = "计划已启动".into();
                self.reload_plans(cx);
            }
            Err(e) => self.status = format!("启动失败: {e}"),
        }
        cx.notify();
    }

    /// 暂停 / 继续 / 归档都走这里。
    ///
    /// 归档会让计划从列表里消失（`list_plans` 过滤 archived），所以顺手收起
    /// 详情，而不是留一个指向不存在计划的页面。
    pub(in crate::app) fn set_plan_status(
        &mut self,
        status: ueberneon_domain::PlanStatus,
        cx: &mut Context<Self>,
    ) {
        use ueberneon_domain::PlanStatus;
        let Some(ix) = self.open_plan else { return };
        let Some(id) = self.plans.get(ix).map(|r| r.plan.id.clone()) else {
            return;
        };
        match self.material.store().set_plan_status(&id, status) {
            Ok(()) => {
                self.status = format!("计划状态改为「{}」", plan_status_badge(status, cx).0);
                self.plan_delete_armed = false;
                if status == PlanStatus::Archived {
                    self.open_plan = None;
                    self.plan_stages.clear();
                    self.plan_next.clear();
                }
                self.reload_plans(cx);
            }
            Err(e) => self.status = format!("更新计划状态失败: {e}"),
        }
        cx.notify();
    }

    /// 删除计划的第一次点击：只上膛，不动数据库。
    pub(in crate::app) fn request_plan_delete(&mut self, cx: &mut Context<Self>) {
        self.plan_delete_armed = true;
        self.status = "再点一次确认删除。已策展的知识与材料不会受影响".into();
        cx.notify();
    }

    pub(in crate::app) fn cancel_plan_delete(&mut self, cx: &mut Context<Self>) {
        self.plan_delete_armed = false;
        cx.notify();
    }

    /// 第二次点击才真的删。计划引用概念，不拥有概念——删计划不删知识。
    pub(in crate::app) fn confirm_plan_delete(&mut self, cx: &mut Context<Self>) {
        if !self.plan_delete_armed {
            return;
        }
        let Some(ix) = self.open_plan else { return };
        let Some(id) = self.plans.get(ix).map(|r| r.plan.id.clone()) else {
            return;
        };
        match self.material.store().delete_plan(&id) {
            Ok(()) => {
                self.status = "计划已删除（已策展的知识保留）".into();
                self.plan_delete_armed = false;
                self.open_plan = None;
                self.plan_stages.clear();
                self.plan_next.clear();
                self.plan_resources.clear();
                self.plan_knowledge.clear();
                self.working_notes.clear();
                self.sessions.clear();
                self.active_session = None;
                self.reload_plans(cx);
            }
            Err(e) => self.status = format!("删除计划失败: {e}"),
        }
        cx.notify();
    }

    /// Search the legal-source providers for materials matching the query.
    ///
    /// Discovery is unrestricted; downloading is gated inside the providers.
    pub(in crate::app) fn search_plan_materials(&mut self, cx: &mut Context<Self>) {
        if self.plan_material_searching {
            return;
        }
        let query = self.plan_material_query.read(cx).value().trim().to_string();
        if query.is_empty() {
            self.plan_material_results.clear();
            self.status = "输入材料关键词再搜索".into();
            cx.notify();
            return;
        }
        self.plan_material_searching = true;
        self.plan_material_results.clear();
        self.status = format!("正在 OpenStax / Gutenberg 搜索「{query}」…");
        cx.notify();

        self.plan_search_task = Some(cx.spawn(async move |this, cx| {
            let q = query.clone();
            let result = cx
                .background_spawn(async move {
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()?;
                    let hits =
                        runtime.block_on(ueberneon_agent::materials::search_materials(&q, 12));
                    Ok::<_, anyhow::Error>(hits)
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.plan_material_searching = false;
                match result {
                    Ok(found) => {
                        this.status = found.summary(&query);
                        this.plan_material_results = found.candidates;
                    }
                    Err(e) => this.status = format!("搜索材料失败: {e}"),
                }
                cx.notify();
            });
        }));
    }

    /// Download a candidate and import it into Material Space, then link it to
    /// the open plan. Runs on the background executor; the import funnel
    /// (`MaterialService::import`) is synchronous, so it lives inside the task.
    pub(in crate::app) fn download_plan_candidate(&mut self, key: String, cx: &mut Context<Self>) {
        if self.plan_material_downloading.is_some() {
            return;
        }
        let Some(ix) = self.open_plan else { return };
        let Some(plan_id) = self.plans.get(ix).map(|r| r.plan.id.clone()) else {
            return;
        };
        let Some(candidate) = self
            .plan_material_results
            .iter()
            .find(|c| format!("{}:{}", c.provider, c.id) == key)
            .cloned()
        else {
            return;
        };

        self.plan_material_downloading = Some(key.clone());
        self.status = format!("正在下载并导入《{}》…", candidate.title);
        cx.notify();

        let service = self.material.clone();
        let store = self.material.store_arc();
        let page_url = candidate.page_url.clone();

        self.plan_download_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()?;
                    let imported = runtime.block_on(
                        ueberneon_agent::materials::download_and_import(&service, &candidate),
                    )?;
                    store.link_plan_material(
                        &plan_id,
                        &imported.material_id,
                        &imported.title,
                        "book",
                        page_url.as_deref(),
                        Some("开放材料"),
                    )?;
                    Ok::<_, anyhow::Error>(imported)
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.plan_material_downloading = None;
                match result {
                    Ok(imported) => {
                        let verb = if imported.reused {
                            "已存在，直接关联"
                        } else {
                            "已导入"
                        };
                        this.status = format!("《{}》{verb}", imported.title);
                        if let Some(ix) = this.open_plan {
                            this.reload_plan_detail(ix, cx);
                        }
                        this.reload_materials(cx);
                    }
                    Err(e) => this.record_failure("计划材料下载", e.to_string()),
                }
                cx.notify();
            });
        }));
    }

    /// Add a candidate to the plan as a *discovered* resource without
    /// downloading it — the "recommendation is unrestricted" half.
    pub(in crate::app) fn recommend_plan_candidate(&mut self, key: String, cx: &mut Context<Self>) {
        let Some(ix) = self.open_plan else { return };
        let Some(plan_id) = self.plans.get(ix).map(|r| r.plan.id.clone()) else {
            return;
        };
        let Some(candidate) = self
            .plan_material_results
            .iter()
            .find(|c| format!("{}:{}", c.provider, c.id) == key)
            .cloned()
        else {
            return;
        };
        match self.material.store().add_plan_resource(
            &plan_id,
            &candidate.title,
            "book",
            candidate.page_url.as_deref(),
            Some("推荐材料"),
        ) {
            Ok(_) => {
                self.status = format!("已把《{}》加入计划材料清单", candidate.title);
                self.reload_plan_detail(ix, cx);
            }
            Err(e) => self.status = format!("加入失败: {e}"),
        }
        cx.notify();
    }

    /// Link the concept selected in the left sidebar into the open plan as a
    /// target. The plan references the global concept, never copies it.
    pub(in crate::app) fn add_selected_concept_to_plan(&mut self, cx: &mut Context<Self>) {
        let Some(ix) = self.open_plan else { return };
        let Some(plan_id) = self.plans.get(ix).map(|r| r.plan.id.clone()) else {
            return;
        };
        let Some(concept) = self.selected_row().map(|r| r.concept.clone()) else {
            self.status = "先在左栏选择一个概念".into();
            cx.notify();
            return;
        };
        match self.material.store().add_plan_concept(
            &plan_id,
            &concept.id,
            ueberneon_domain::PlanKnowledgeRole::Target,
            0,
        ) {
            Ok(_) => {
                self.status = format!("已把「{}」加入计划知识范围", concept.title);
                self.reload_plan_detail(ix, cx);
            }
            Err(e) => self.status = format!("加入失败: {e}"),
        }
        cx.notify();
    }

    /// One-click advance through 未开始 → 学习中 → 已理解 → 已验证.
    pub(in crate::app) fn advance_plan_knowledge(&mut self, pk_id: String, cx: &mut Context<Self>) {
        let Some(ix) = self.open_plan else { return };
        let Some(current) = self
            .plan_knowledge
            .iter()
            .find(|r| r.id == pk_id)
            .map(|r| r.status)
        else {
            return;
        };
        let next = current.next();
        match self
            .material
            .store()
            .set_plan_knowledge_status(&pk_id, next)
        {
            Ok(()) => self.reload_plan_detail(ix, cx),
            Err(e) => self.status = format!("更新失败: {e}"),
        }
        cx.notify();
    }

    pub(in crate::app) fn remove_plan_knowledge(&mut self, pk_id: String, cx: &mut Context<Self>) {
        let Some(ix) = self.open_plan else { return };
        match self.material.store().remove_plan_knowledge(&pk_id) {
            Ok(()) => self.reload_plan_detail(ix, cx),
            Err(e) => self.status = format!("移除失败: {e}"),
        }
        cx.notify();
    }

    /// Turn a candidate in the plan's knowledge scope into a formal concept via
    /// a proposal. The Agent proposes; the user approves in the 提案 tab.
    pub(in crate::app) fn promote_plan_candidate(&mut self, pk_id: String, cx: &mut Context<Self>) {
        let Some(ix) = self.open_plan else { return };
        let Some(plan_id) = self.plans.get(ix).map(|r| r.plan.id.clone()) else {
            return;
        };
        let Some(candidate_id) = self
            .plan_knowledge
            .iter()
            .find(|r| r.id == pk_id)
            .and_then(|r| r.candidate_id.clone())
        else {
            return;
        };
        match self.material.store().propose_concept_from_candidate(
            &candidate_id,
            Some(&plan_id),
            "从学习计划知识范围晋升为正式概念",
        ) {
            Ok(_) => {
                self.status = "已生成晋升提案，去「提案」页签审核".into();
                self.reload_plan_detail(ix, cx);
                self.reload_proposals(cx);
            }
            Err(e) => self.status = format!("生成提案失败: {e}"),
        }
        cx.notify();
    }

    /// Create a new note, or update the note being edited.
    pub(in crate::app) fn save_working_note(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ix) = self.open_plan else { return };
        let Some(plan_id) = self.plans.get(ix).map(|r| r.plan.id.clone()) else {
            return;
        };
        let title = self.note_title_input.read(cx).value().trim().to_string();
        let content = self.note_content_input.read(cx).value().to_string();
        let title = if title.is_empty() { None } else { Some(title) };

        let result = match self.editing_note_id.as_deref() {
            Some(id) => self
                .material
                .store()
                .update_working_note(id, title.as_deref(), &content),
            None => self
                .material
                .store()
                .add_working_note(&plan_id, title.as_deref(), &content)
                .map(|_| ()),
        };
        match result {
            Ok(()) => {
                self.status = "笔记已保存".into();
                self.editing_note_id = None;
                self.note_title_input.update(cx, |s, cx| {
                    s.set_value("", window, cx);
                });
                self.note_content_input.update(cx, |s, cx| {
                    s.set_value("", window, cx);
                });
                self.reload_plan_detail(ix, cx);
            }
            Err(e) => self.status = format!("保存笔记失败: {e}"),
        }
        cx.notify();
    }

    /// Load an existing note into the form for editing.
    pub(in crate::app) fn start_edit_note(
        &mut self,
        note_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(note) = self.working_notes.iter().find(|n| n.id == note_id) else {
            return;
        };
        let title = note.title.clone().unwrap_or_default();
        let content = note.content.clone();
        self.editing_note_id = Some(note_id);
        self.note_title_input.update(cx, |s, cx| {
            s.set_value(title, window, cx);
        });
        self.note_content_input.update(cx, |s, cx| {
            s.set_value(content, window, cx);
        });
        cx.notify();
    }

    pub(in crate::app) fn cancel_edit_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing_note_id = None;
        self.note_title_input.update(cx, |s, cx| {
            s.set_value("", window, cx);
        });
        self.note_content_input.update(cx, |s, cx| {
            s.set_value("", window, cx);
        });
        cx.notify();
    }

    pub(in crate::app) fn delete_working_note(&mut self, note_id: String, cx: &mut Context<Self>) {
        let Some(ix) = self.open_plan else { return };
        match self.material.store().delete_working_note(&note_id) {
            Ok(()) => {
                if self.editing_note_id.as_deref() == Some(note_id.as_str()) {
                    self.editing_note_id = None;
                }
                self.reload_plan_detail(ix, cx);
            }
            Err(e) => self.status = format!("删除笔记失败: {e}"),
        }
        cx.notify();
    }

    /// Learner Wiki: dashboard counts + self-assessment + evidence entry.
    ///
    /// This half of the product is what makes answers personal, so the panel is
    /// explicit about the difference between "未评估" (no evidence) and "weak"
    /// (evidence of a low score).
    pub(in crate::app) fn learner_view(&self, cx: &mut Context<Self>) -> AnyElement {
        use ueberneon_domain::{Ability, LearnerStatus};

        let theme = cx.theme().clone();
        let overview = self.learner_overview.clone().unwrap_or_default();
        let selected = self.selected_row().map(|r| r.concept.clone());
        let selected_state = selected.as_ref().and_then(|concept| {
            overview
                .rows
                .iter()
                .find(|r| r.concept_id == concept.id)
                .cloned()
        });

        v_flex()
            .size_full()
            .child(
                v_flex()
                    .id("learner-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .p_3()
                    .gap_3()
                    .when(selected.is_none(), |this| {
                        this.child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child("先在左栏选择一个概念，即可自评与记录证据。"),
                        )
                    })
                    .when_some(selected.clone(), |this, concept| {
                        let state = selected_state.clone();
                        let status = state
                            .as_ref()
                            .map(|s| s.status)
                            .unwrap_or(LearnerStatus::Unknown);
                        this.child(
                            v_flex()
                                .gap_2()
                                .p_3()
                                .rounded(px(6.))
                                .border_1()
                                .border_color(theme.border)
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_base()
                                                .font_semibold()
                                                .child(concept.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .px_1p5()
                                                .rounded(px(4.))
                                                .bg(theme.muted)
                                                .child(learner_status_label(status)),
                                        )
                                        .child(
                                            Button::new("learner-open-knowledge")
                                                .xsmall()
                                                .label("打开知识概念 →")
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.go_to(
                                                        WorkspacePage::Knowledge,
                                                        window,
                                                        cx,
                                                    );
                                                })),
                                        )
                                        .child(
                                            div()
                                                .ml_auto()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .child(
                                                    match state
                                                        .as_ref()
                                                        .and_then(|s| s.last_reviewed_at)
                                                    {
                                                        Some(at) => format!(
                                                            "上次评估 {}",
                                                            at.with_timezone(&chrono::Local)
                                                                .format("%Y-%m-%d %H:%M")
                                                        ),
                                                        None => "尚未评估".to_string(),
                                                    },
                                                ),
                                        ),
                                )
                                // ── five abilities ──
                                .children(Ability::ALL.into_iter().map(|ability| {
                                    let current = state.as_ref().and_then(|s| {
                                        s.abilities
                                            .iter()
                                            .find(|a| a.ability == ability)
                                            .and_then(|a| a.score)
                                    });
                                    let concept_id = concept.id.clone();
                                    v_flex()
                                        .gap_1()
                                        .child(
                                            h_flex()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .w(px(72.))
                                                        .text_sm()
                                                        .child(ability_label(ability)),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(theme.muted_foreground)
                                                        .child(match current {
                                                            Some(score) => {
                                                                format!("{:.0}%", score * 100.0)
                                                            }
                                                            None => "未评估".to_string(),
                                                        }),
                                                ),
                                        )
                                        .child(
                                            h_flex()
                                                .gap_1()
                                                .children(
                                                    [0.0f64, 0.25, 0.5, 0.75, 1.0].into_iter().map(
                                                        |preset| {
                                                            let active = current
                                                                .map(|c| (c - preset).abs() < 0.01)
                                                                .unwrap_or(false);
                                                            Button::new(format!(
                                                                "score-{}-{concept_id}-{}",
                                                                ability.as_str(),
                                                                (preset * 100.0) as i64
                                                            ))
                                                            .xsmall()
                                                            .label(format!(
                                                                "{:.0}%",
                                                                preset * 100.0
                                                            ))
                                                            .when(active, |b| {
                                                                b.bg(theme.learner())
                                                                    .text_color(theme.canvas())
                                                            })
                                                            .on_click(cx.listener(
                                                                move |this, _, window, cx| {
                                                                    this.set_ability(
                                                                        ability,
                                                                        Some(preset),
                                                                        window,
                                                                        cx,
                                                                    );
                                                                },
                                                            ))
                                                        },
                                                    ),
                                                )
                                                .child(
                                                    Button::new(format!(
                                                        "clear-{}-{concept_id}",
                                                        ability.as_str()
                                                    ))
                                                    .xsmall()
                                                    .label("未评估")
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.set_ability(
                                                                ability, None, window, cx,
                                                            );
                                                        },
                                                    )),
                                                ),
                                        )
                                }))
                                .child(
                                    h_flex()
                                        .gap_1()
                                        .pt_1()
                                        .child(
                                            Button::new("mark-reviewed")
                                                .xsmall()
                                                .label("标记已复习")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    if let Some(ix) = this.selected {
                                                        let id = this.rows[ix].concept.id.clone();
                                                        match this.learner.mark_reviewed(&id, 7) {
                                                            Ok(()) => {
                                                                this.status =
                                                                    "已记录本次复习".into();
                                                                this.reload_learner(cx);
                                                            }
                                                            Err(e) => {
                                                                this.status =
                                                                    format!("记录失败: {e}")
                                                            }
                                                        }
                                                        cx.notify();
                                                    }
                                                })),
                                        )
                                        .child(
                                            Button::new("set-understanding")
                                                .xsmall()
                                                .label("标记为基本理解")
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    if let Some(ix) = this.selected {
                                                        let id = this.rows[ix].concept.id.clone();
                                                        match this.learner.set_status(
                                                            &id,
                                                            LearnerStatus::Understanding,
                                                            Some(0.5),
                                                        ) {
                                                            Ok(()) => {
                                                                this.status =
                                                                    "已标记为基本理解".into();
                                                                this.reload_learner(cx);
                                                                this.reload(window, cx);
                                                            }
                                                            Err(e) => {
                                                                this.status =
                                                                    format!("设置失败: {e}")
                                                            }
                                                        }
                                                        cx.notify();
                                                    }
                                                })),
                                        ),
                                ),
                        )
                    })
                    // ── evidence entry ──
                    .when_some(selected.clone(), |this, concept| {
                        this.child(
                            v_flex()
                                .gap_2()
                                .p_3()
                                .rounded(px(6.))
                                .border_1()
                                .border_color(theme.border)
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child("记录学习证据（阅读 < 练习 < 推导 < 迁移）"),
                                )
                                .child(h_flex().flex_wrap().gap_1().children(
                                    ueberneon_domain::EvidenceType::ALL.into_iter().map(|kind| {
                                        let active = self.evidence_kind == kind;
                                        Button::new(format!("evkind-{}", kind.as_str()))
                                            .xsmall()
                                            .label(kind.label())
                                            .when(active, |b| {
                                                b.bg(theme.learner()).text_color(theme.canvas())
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.evidence_kind = kind;
                                                cx.notify();
                                            }))
                                    }),
                                ))
                                .child(Input::new(&self.evidence_input).small())
                                .child(
                                    Button::new("record-evidence")
                                        .small()
                                        .label(format!("记录到「{}」", concept.title))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.record_evidence(window, cx);
                                        })),
                                ),
                        )
                    })
                    // ── history ──
                    .when_some(selected, |this, concept| {
                        let evidence = self.learner.get_evidence(&concept.id).unwrap_or_default();
                        this.child(self.section_title("证据历史", cx)).child(
                            self.list_block(
                                evidence
                                    .iter()
                                    .map(|e| {
                                        format!(
                                            "[{}] {} · {}",
                                            e.evidence_type.label(),
                                            e.content,
                                            e.created_at
                                                .with_timezone(&chrono::Local)
                                                .format("%m-%d %H:%M")
                                        )
                                    })
                                    .collect(),
                                "还没有证据",
                                cx,
                            ),
                        )
                    }),
            )
            .into_any_element()
    }
}
