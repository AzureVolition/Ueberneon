//! 知识页的动作：重载概念树、跳证据、打开阅读窗口的那一页。
//!
//! 子模块能访问 `WorkspaceView` 的私有字段（可见性范围是定义模块及其后代），
//! 所以这里只换文件、不换数据归属。

use super::*;

impl WorkspaceView {
    pub(in crate::app) fn open_evidence(
        &mut self,
        material_id: &str,
        page: u32,
        cx: &mut Context<Self>,
    ) {
        // 阅读在主窗口之外：这里只负责把阅读窗口带到那一页。
        self.open_material_at(material_id, page, cx);
        if self.reader_window.is_some() || self.in_reader_window() {
            self.status = format!("跳转到第 {page} 页");
        }
        cx.notify();
    }

    pub(in crate::app) fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value().to_string();
        // 项目视图只列这个项目的概念。用全局列表会把别的项目（以及项目之前
        // 那些没有归属的老概念）一起端上来——新建一个空项目却看见一堆别人的概念。
        let project = self.current_project.clone();
        // 分组从磁盘读：空分组也要出现在树里（先建分类再填概念是正常用法）。
        self.group_rows = match project.as_deref() {
            Some(project_id) => self
                .knowledge
                .groups_in_project(project_id)
                .unwrap_or_default(),
            None => Vec::new(),
        };
        let concepts = match project.as_deref() {
            Some(project_id) if query.trim().is_empty() => {
                self.knowledge.list_concepts_in_project(project_id)
            }
            Some(project_id) => self
                .knowledge
                .search_concepts_in_project(project_id, &query),
            None => {
                if query.trim().is_empty() {
                    self.knowledge.list_concepts()
                } else {
                    self.knowledge.search_concepts(&query)
                }
            }
        };

        match concepts {
            Ok(concepts) => {
                let mut rows = Vec::with_capacity(concepts.len());
                for concept in concepts {
                    let scope = project.as_slice();
                    let page = self
                        .knowledge
                        .page_in_scope(&concept.id, scope)
                        .ok()
                        .flatten();
                    let status = self
                        .knowledge
                        .learner_state(&concept.id)
                        .ok()
                        .flatten()
                        .map(|s| s.status)
                        .unwrap_or(LearnerStatus::Unknown);
                    rows.push(ConceptRow {
                        concept,
                        page,
                        status,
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

// ── 项目（知识页第一级） ───────────────────────────────────────────────────

impl WorkspaceView {
    /// 重读项目列表。项目是磁盘上的真实目录，列表来自库。
    pub(in crate::app) fn reload_projects(&mut self) {
        let projects = self.material.store().list_projects().unwrap_or_default();
        if !self
            .projects
            .iter()
            .map(|p| (&p.id, &p.root_path))
            .eq(projects.iter().map(|p| (&p.id, &p.root_path)))
        {
            self.project_watch = None;
            for project in &projects {
                if let Err(error) =
                    ueberneon_storage::watch::reconcile_project(self.material.store(), project)
                {
                    self.status = format!("同步项目失败 {error}");
                }
            }
            if !projects.is_empty() {
                let tx = self.project_updates.clone();
                match ueberneon_storage::watch::ProjectWatch::start_with_listener(
                    self.material.store_arc(),
                    projects.clone(),
                    move |id| {
                        let _ = tx.unbounded_send(id.to_owned());
                    },
                ) {
                    Ok(watch) => self.project_watch = Some(watch),
                    Err(error) => self.status = format!("无法监听项目变动 {error}"),
                }
            }
        }
        self.projects = projects;
        // 记住的项目可能已经被删掉了：退回列表，别停在一个不存在的项目里。
        if let Some(id) = self.current_project.clone()
            && !self.projects.iter().any(|project| project.id == id)
        {
            self.current_project = None;
            self.knowledge_tabs.clear();
            self.knowledge_active = None;
        }
    }

    pub(in crate::app) fn refresh_project_files(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.current_project.as_deref() == Some(id) {
            self.wiki_comparison = None;
        }
        if self.current_project.as_deref() == Some(id)
            && !self.page_dirty(cx)
            && self.knowledge_dialog.is_none()
        {
            self.reload(window, cx);
            self.page_render = None;
        }
        for chat in self.chat_tabs.values() {
            chat.reader_pane
                .update(cx, |pane, cx| pane.refresh_external_concept(id, cx));
        }
        cx.notify();
    }

    pub(in crate::app) fn current_project_row(&self) -> Option<&ueberneon_domain::Project> {
        let id = self.current_project.as_deref()?;
        self.projects.iter().find(|project| project.id == id)
    }

    /// 进入一个项目：左栏与页签都换成这个项目的。
    pub(in crate::app) fn enter_project(
        &mut self,
        project_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 项目列表要先读进来：`current_project_row()` 查的就是它，
        // 空列表会让页面退回项目列表。
        self.reload_projects();
        self.current_project = Some(project_id.to_string());
        self.knowledge_tabs.clear();
        self.wiki_back.clear();
        self.wiki_comparison = None;
        self.knowledge_active = None;
        // 进来先扫一遍：外部目录可能在应用关着的时候被改过。
        if let Some(project) = self.current_project_row()
            && let Err(error) =
                ueberneon_storage::watch::reconcile_project(self.material.store(), project)
        {
            self.status = format!("同步项目失败 {error}");
        }
        self.reload(window, cx);
        self.persist_ui(cx);
        cx.notify();
    }

    /// 回到项目列表。
    pub(in crate::app) fn leave_project(&mut self, cx: &mut Context<Self>) {
        self.current_project = None;
        self.group_rows.clear();
        self.knowledge_tabs.clear();
        self.wiki_back.clear();
        self.wiki_comparison = None;
        self.knowledge_active = None;
        self.reload_projects();
        self.persist_ui(cx);
        cx.notify();
    }

    /// 打开「新建概念」弹框：位置默认落在左栏选中的分组。
    pub(in crate::app) fn open_new_concept_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.wiki_kind = Default::default();
        // 只要名字：落点就是左栏选中的分组（用户 2026-12-10）。
        self.new_concept
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.knowledge_dialog = Some(super::KnowledgeDialog::NewConcept);
        self.knowledge_error = None;
        // 打开就把光标放进名称框：不聚焦的话用户敲字没人接，
        // 点「创建」时标题是空的，看起来就是"按钮没反应"（2026-12-10）。
        window.focus(&self.new_concept.read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    /// 确认「新建概念」：在项目里的指定分组建概念 + 一页正文。
    pub(in crate::app) fn create_concept_in_project(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(KnowledgeDialog::RelatedWiki { source }) = self.knowledge_dialog.clone() {
            if let Err(e) = self.create_related_wiki(&source, window, cx) {
                self.knowledge_error = Some(e.to_string());
                cx.notify();
            }
            return;
        }
        let Some(project_id) = self.current_project.clone() else {
            return;
        };
        let title = self.new_concept.read(cx).value().trim().to_string();
        if title.is_empty() {
            self.knowledge_error = Some("名称不能为空".into());
            cx.notify();
            return;
        }
        // 地址由选中的父分组决定，对话框里不再手填。
        let rel_dir = self.current_group.clone().unwrap_or_default();
        match self
            .knowledge
            .create_wiki_in(&project_id, &rel_dir, &title, self.wiki_kind)
        {
            Ok(concept) => {
                self.knowledge_dialog = None;
                self.status = format!("已创建「{}」", concept.title);
                self.reload(window, cx);
                if let Some(ix) = self
                    .rows
                    .iter()
                    .position(|row| row.concept.id == concept.id)
                {
                    self.open_concept(ix, window, cx);
                }
            }
            Err(error) => {
                self.knowledge_error = Some(format!("创建失败: {error}"));
                self.status = format!("创建失败: {error}");
            }
        }
        cx.notify();
    }

    /// 确认「新建项目」：目录不存在就建；存在就把里面的 `.md` 收进来。
    pub(in crate::app) fn create_project_from_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self.project_name.read(cx).value().trim().to_string();
        let mut root = self.project_root.read(cx).value().trim().to_string();
        if name.is_empty() || root.is_empty() {
            self.knowledge_error = Some("名称与目录都要填".into());
            cx.notify();
            return;
        }
        root = super::shellexpand_home(&root)
            .trim_end_matches('/')
            .to_string();
        if !root.starts_with('/') {
            self.status = "项目目录要写绝对路径".into();
            cx.notify();
            return;
        }
        if !std::path::Path::new(&root).exists()
            && let Err(error) = std::fs::create_dir_all(&root)
        {
            self.status = format!("建目录失败: {error}");
            cx.notify();
            return;
        }
        match self.knowledge.import_project(&name, &root) {
            Ok((project, imported)) => {
                self.knowledge_dialog = None;
                self.status = format!("已登记项目「{}」，收进 {imported} 个概念", project.name);
                self.reload_projects();
                self.enter_project(&project.id, window, cx);
            }
            Err(error) => {
                self.knowledge_error = Some(format!("建项目失败: {error}"));
                self.status = format!("建项目失败: {error}");
            }
        }
        cx.notify();
    }
}

impl WorkspaceView {
    /// 确认「改地址」：把概念的正文文件搬到新目录。
    pub(in crate::app) fn move_concept_from_dialog(
        &mut self,
        concept_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rel_dir = self
            .concept_path
            .read(cx)
            .value()
            .trim()
            .trim_matches('/')
            .to_string();
        match self.knowledge.move_concept(concept_id, &rel_dir) {
            Ok(page) => {
                self.knowledge_dialog = None;
                self.status = format!("已移动到 {}", page.path);
                self.reload(window, cx);
            }
            Err(error) => {
                self.knowledge_error = Some(format!("移动失败: {error}"));
                self.status = format!("移动失败: {error}");
            }
        }
        cx.notify();
    }
}

impl WorkspaceView {
    /// 打开「新建分组」弹框：复用位置输入框。
    /// 打开「新建项目」弹框：先把光标放进名称框。
    pub(in crate::app) fn open_new_project_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.project_name
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.project_root
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.knowledge_dialog = Some(super::KnowledgeDialog::NewProject);
        self.knowledge_error = None;
        window.focus(&self.project_name.read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    pub(in crate::app) fn open_new_group_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 只要名字：父分组就是左栏选中的那个。
        self.new_group
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.knowledge_dialog = Some(super::KnowledgeDialog::NewGroup);
        self.knowledge_error = None;
        window.focus(&self.new_group.read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    /// 确认「新建分组」：在项目根下建目录，树里立刻能看到（哪怕里面还没有概念）。
    pub(in crate::app) fn create_group_from_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(project_id) = self.current_project.clone() else {
            return;
        };
        let name = self
            .new_group
            .read(cx)
            .value()
            .trim()
            .trim_matches('/')
            .to_string();
        if name.is_empty() {
            self.knowledge_error = Some("分组名不能为空".into());
            cx.notify();
            return;
        }
        let rel_dir = match self.current_group.as_deref() {
            Some(parent) => format!("{parent}/{name}"),
            None => name.clone(),
        };
        match self.knowledge.create_group(&project_id, &rel_dir) {
            Ok(group) => {
                self.knowledge_dialog = None;
                self.status = format!("已建分组「{group}」");
                // 刚建完就选中它：接着点 ＋ 就是往这里放东西。
                self.current_group = Some(group.clone());
                self.reload(window, cx);
            }
            Err(error) => {
                self.knowledge_error = Some(format!("建分组失败: {error}"));
                self.status = format!("建分组失败: {error}");
            }
        }
        cx.notify();
    }
}
