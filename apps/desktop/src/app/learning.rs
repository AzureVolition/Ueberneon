//! 学习者与学习计划页：能力打分、证据、计划生成与阶段任务。
//!
//! 子模块能访问 `WorkspaceView` 的私有字段（可见性范围是定义模块及其后代），
//! 所以这里只换文件、不换数据归属。

use super::*;

impl WorkspaceView {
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
}
