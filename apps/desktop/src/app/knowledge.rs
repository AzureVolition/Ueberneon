//! 知识空间页：概念列表与属性、正文编辑器、概念与前置知识操作。
//!
//! 子模块能访问 `WorkspaceView` 的私有字段（可见性范围是定义模块及其后代），
//! 所以这里只换文件、不换数据归属。

use super::*;
use gpui_kit::component::Theme;

/// 左栏最多画到第几层分组（用户 2026-12-10：上限 4 层）。
///
/// 更深的目录不丢：概念挂到第 4 层的那个节点下面，仍然看得见；
/// 新建时用的还是真实路径。
pub(in crate::app) const MAX_GROUP_DEPTH: usize = 4;

/// 项目根在左栏里的名字。
const ROOT_GROUP_LABEL: &str = "未分类";

/// 概念所在的分组（项目内相对目录）。根 = `None`。
pub(in crate::app) fn group_path_of(row: &crate::app::ConceptRow) -> Option<String> {
    row.page
        .as_ref()
        .and_then(|page| std::path::Path::new(&page.path).parent())
        .filter(|dir| !dir.as_os_str().is_empty())
        .map(|dir| dir.to_string_lossy().replace('\\', "/"))
}

/// 概念在树里挂到哪个**画得出来**的节点下。根 = `""`。
pub(in crate::app) fn rendered_group(group: Option<&str>) -> String {
    let Some(group) = group else {
        return String::new();
    };
    group
        .split('/')
        .filter(|part| !part.is_empty())
        .take(MAX_GROUP_DEPTH)
        .collect::<Vec<_>>()
        .join("/")
}

/// `math/algebra` → `math`；`math` 与根都 → `""`。
fn parent_of(path: &str) -> String {
    match path.rsplit_once('/') {
        Some((head, _)) => head.to_string(),
        None => String::new(),
    }
}

impl WorkspaceView {
    /// 左栏要画的分组：磁盘目录 + 概念所在目录，补上所有祖先，截到 4 层。
    ///
    /// 磁盘目录也算——空分组必须能看见（"先建分类再往里填概念"是正常用法）。
    pub(in crate::app) fn group_paths(&self) -> Vec<String> {
        let mut set = std::collections::BTreeSet::new();
        let mut add = |raw: &str| {
            let parts: Vec<&str> = raw.split('/').filter(|part| !part.is_empty()).collect();
            for depth in 1..=parts.len().min(MAX_GROUP_DEPTH) {
                set.insert(parts[..depth].join("/"));
            }
        };
        for group in &self.group_rows {
            add(group);
        }
        for row in &self.rows {
            if let Some(group) = group_path_of(row) {
                add(&group);
            }
        }
        set.into_iter().collect()
    }

    /// 这个节点上面有没有折叠着的祖先（折叠的组连标题都不画）。
    fn ancestor_collapsed(&self, node: &str) -> bool {
        if !node.is_empty() && self.collapsed_groups.contains("") {
            return true;
        }
        let mut path = parent_of(node);
        while !path.is_empty() {
            if self.collapsed_groups.contains(&path) {
                return true;
            }
            path = parent_of(&path);
        }
        false
    }

    /// 点一个分组：它成为「新建落点」并高亮。**不打开正文**——分组没有正文。
    pub(in crate::app) fn select_group(&mut self, group: Option<String>, cx: &mut Context<Self>) {
        self.current_group = group;
        self.new_menu_at = None;
        cx.notify();
    }

    pub(in crate::app) fn toggle_group_collapsed(&mut self, path: &str, cx: &mut Context<Self>) {
        if !self.collapsed_groups.insert(path.to_string()) {
            self.collapsed_groups.remove(path);
        }
        cx.notify();
    }

    /// 左栏「＋」：弹出「新建概念 / 新建分组」两项。
    pub(in crate::app) fn open_new_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.new_menu_at.is_some() {
            self.close_new_menu(cx);
            return;
        }
        self.new_menu_at = Some(window.mouse_position());
        cx.notify();
    }

    pub(in crate::app) fn close_new_menu(&mut self, cx: &mut Context<Self>) {
        if self.new_menu_at.take().is_some() {
            cx.notify();
        }
    }

    /// 一个分组行（也包括根节点）。
    fn group_row(
        &self,
        path: &str,
        label: &str,
        depth: usize,
        has_children: bool,
        theme: &Theme,
        current: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = current == path;
        let collapsed = self.collapsed_groups.contains(path);
        let target = path.to_string();
        let selector = path.to_string();
        let toggle = path.to_string();
        let arrow = if !has_children {
            " "
        } else if collapsed {
            "▸"
        } else {
            "▾"
        };
        h_flex()
            // id 必须唯一：按深度取 id 会让同一层的两个分组撞在一起，
            // 撞了之后第二个分组点不动（2026-12-10 用户报「无法点击分组」）。
            .id(gpui::SharedString::from(format!("group:{path}")))
            .debug_selector(move || format!("group-row:{selector}"))
            .w_full()
            .pl(px(6. + depth as f32 * 12.))
            .pr_2()
            .py_1()
            .gap_1()
            .text_sm()
            .cursor_pointer()
            .when(active, |this| this.bg(theme.muted))
            .child(
                div()
                    .id(gpui::SharedString::from(format!("group-toggle:{path}")))
                    .w(px(12.))
                    .text_xs()
                    .text_color(theme.text_muted())
                    .cursor_pointer()
                    .child(arrow)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_group_collapsed(&toggle, cx);
                    })),
            )
            .child(
                div()
                    .min_w(px(0.))
                    .font_semibold()
                    .text_color(if active {
                        theme.foreground
                    } else {
                        theme.text_muted()
                    })
                    .child(label.to_string()),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let target = if target.is_empty() {
                    None
                } else {
                    Some(target.clone())
                };
                this.select_group(target, cx);
            }))
            .into_any_element()
    }

    /// 一条概念行。缩进跟着它在树里的深度走。
    fn concept_row(
        &self,
        ix: usize,
        depth: usize,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let row = &self.rows[ix];
        let selected = self.selected == Some(ix);
        let badge = status_badge(row.status, cx);
        let vers = row.page.as_ref().map(|p| p.version);
        let concept = row.concept.clone();
        let unsaved = self.knowledge_drafts.contains_key(&concept.id)
            || (self.knowledge_active.as_deref() == Some(concept.id.as_str())
                && self.page_dirty(cx));
        let theme = theme.clone();
        v_flex()
            .relative()
            .child(
                h_flex()
                    .id(("concept", ix))
                    .w_full()
                    .pl(px(6. + depth as f32 * 12. + 14.))
                    .pr_3()
                    .py_1()
                    .gap_2()
                    .justify_between()
                    .text_sm()
                    .cursor_pointer()
                    .when(selected, |this| this.bg(theme.muted))
                    .child(
                        v_flex()
                            .min_w(px(0.))
                            .when_some(concept.english_name.clone(), |el, name| {
                                el.child(
                                    theme::ellipsis_line()
                                        .text_xs()
                                        .text_color(theme.primary)
                                        .child(name),
                                )
                            })
                            .child(theme::ellipsis_line().child(concept.title.clone())),
                    )
                    .when_some(vers, |el, v| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(format!("v{v}")),
                        )
                    })
                    .when(unsaved, |this| {
                        this.child(
                            div()
                                .debug_selector({
                                    let title = concept.title.clone();
                                    move || format!("row-unsaved:{title}")
                                })
                                .text_xs()
                                .px_1p5()
                                .rounded(px(4.))
                                .border_1()
                                .border_color(theme.warning)
                                .text_color(theme.warning)
                                .child("未保存"),
                        )
                    })
                    .when_some(badge, |this, (label, color)| {
                        this.child(
                            div()
                                .text_xs()
                                .px_1p5()
                                .rounded(px(4.))
                                .border_1()
                                .border_color(color)
                                .text_color(color)
                                .child(label),
                        )
                    })
                    .child(
                        Button::new(("concept-menu", ix))
                            .small()
                            .label("⋯")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                // 子元素点击必须阻止冒泡，否则行的 on_click
                                // 会立刻把菜单关掉并跳到概念页。
                                cx.stop_propagation();
                                this.open_row_menu(ix, window, cx);
                            })),
                    )
                    .on_mouse_down(
                        gpui::MouseButton::Right,
                        cx.listener(move |this, _, window, cx| {
                            this.open_row_menu(ix, window, cx);
                        }),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.row_menu = None;
                        this.open_concept(ix, window, cx);
                    })),
            )
            .into_any_element()
    }

    pub(in crate::app) fn knowledge_pane(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let groups = self.group_paths();

        // 概念按「树上画得出来的那个节点」归堆，行顺序沿用 `rows`。
        let mut by_group: std::collections::BTreeMap<String, Vec<usize>> = Default::default();
        for (ix, row) in self.rows.iter().enumerate() {
            by_group
                .entry(rendered_group(group_path_of(row).as_deref()))
                .or_default()
                .push(ix);
        }
        // 哪些节点下面有东西（决定画不画那个折叠箭头）。
        let mut has_child: std::collections::HashSet<String> = Default::default();
        for path in &groups {
            if !path.is_empty() {
                has_child.insert(parent_of(path));
            }
        }
        for (node, rows) in &by_group {
            if !rows.is_empty() {
                has_child.insert(node.clone());
            }
        }

        let current = self.current_group.clone().unwrap_or_default();
        let mut list: Vec<AnyElement> = Vec::new();

        // 根节点：项目根（历史上叫「未分类」）。
        list.push(self.group_row(
            "",
            ROOT_GROUP_LABEL,
            0,
            has_child.contains(""),
            &theme,
            &current,
            cx,
        ));
        if !self.collapsed_groups.contains("") {
            for ix in by_group.get("").cloned().unwrap_or_default() {
                list.push(self.concept_row(ix, 1, &theme, cx));
            }
        }

        for path in groups.iter() {
            if self.ancestor_collapsed(path) {
                continue;
            }
            let depth = path.split('/').filter(|part| !part.is_empty()).count();
            let label = path.rsplit('/').next().unwrap_or(path).to_string();
            list.push(self.group_row(
                path,
                &label,
                depth,
                has_child.contains(path),
                &theme,
                &current,
                cx,
            ));
            if !self.collapsed_groups.contains(path) {
                for ix in by_group.get(path).cloned().unwrap_or_default() {
                    list.push(self.concept_row(ix, depth + 1, &theme, cx));
                }
            }
        }

        v_flex()
            .debug_selector(|| "knowledge-page".to_string())
            .size_full()
            .border_r_1()
            .border_color(theme.border)
            .child(
                v_flex()
                    .p_2()
                    .gap_2()
                    .border_b_1()
                    .border_color(theme.border)
                    // 一行：搜索 + ＋。新建走菜单（概念 / 分组），
                    // 落点是左栏选中的那个分组（用户 2026-12-10）。
                    .child(
                        h_flex()
                            .gap_1()
                            .child(div().flex_1().child(Input::new(&self.search).small()))
                            .child(Button::new("create-concept").small().label("＋").on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.open_new_menu(window, cx);
                                }),
                            )),
                    ),
            )
            .child(
                v_flex()
                    .id("concept-list")
                    .flex_1()
                    .overflow_y_scroll()
                    .py_1()
                    .children(list)
                    .when(self.rows.is_empty(), |this| {
                        this.child(
                            div()
                                .px_3()
                                .py_2()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child("这个分组里还没有概念。点左上的 ＋ 新建一个。"),
                        )
                    }),
            )
    }

    pub(in crate::app) fn select(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ix >= self.rows.len() {
            return;
        }
        // 切页之前先把还没落盘的草稿写下去：去抖还在等的话，那几百毫秒的输入就丢了。
        self.flush_swap(cx);
        self.selected = Some(ix);
        self.dirty = false;
        self.load_into_editor(ix, window, cx);
    }

    pub(in crate::app) fn selected_id(&self) -> Option<String> {
        self.selected
            .and_then(|ix| self.rows.get(ix))
            .map(|r| r.concept.id.clone())
    }

    pub(in crate::app) fn selected_row(&self) -> Option<&ConceptRow> {
        self.selected.and_then(|ix| self.rows.get(ix))
    }

    pub(in crate::app) fn load_into_editor(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.rows.get(ix) else {
            return;
        };
        let text = row
            .page
            .as_ref()
            .and_then(|page| ConceptText::read(self.knowledge.as_ref(), &page.id).ok())
            .unwrap_or_default();
        text.fill(
            &self.editor,
            &self.concept_description,
            &self.concept_english,
            window,
            cx,
        );
        self.dirty = false;
        self.page_base_mtime = row
            .page
            .as_ref()
            .and_then(|p| self.knowledge.page_mtime_ms(&p.id).ok())
            .unwrap_or(0);
        self.page_loaded = text;
        self.pending_swap = None;
        if let Some(page) = row.page.as_ref()
            && !self.knowledge_drafts.contains_key(&row.concept.id)
            && let Ok(Some(draft)) = self.knowledge.page_swap(&page.id)
            && (draft.body != self.page_loaded.body
                || draft.description.as_deref().unwrap_or_default().trim()
                    != self.page_loaded.description
                || draft
                    .english_name
                    .as_deref()
                    .is_some_and(|name| name.trim() != self.page_loaded.english))
        {
            let disk_changed = self.page_base_mtime != 0
                && draft.base_mtime_ms != 0
                && draft.base_mtime_ms != self.page_base_mtime;
            self.pending_swap = Some(PendingSwap {
                page_id: page.id.clone(),
                title: page.title.clone(),
            });
            self.knowledge_dialog = Some(KnowledgeDialog::RestoreSwap {
                page_id: page.id.clone(),
                title: page.title.clone(),
                disk_changed,
            });
        }
    }

    /// 去抖 400ms 后把编辑器内容写成 `.swp`。
    ///
    /// 每敲一个字就落盘没必要，但「点保存才写」也不够——崩溃和直接关窗口都会丢。
    /// 400ms 是这两者之间的折中（用户 2026-12-10 拍了「按推荐」）。
    pub(in crate::app) fn schedule_swap(&mut self, cx: &mut Context<Self>) {
        self.swap_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(400))
                .await;
            let _ = this.update(cx, |this, cx| this.write_swap(cx));
        }));
    }

    /// 现在就写草稿（不等去抖）。切页、失焦、关闭之前都走它。
    pub(in crate::app) fn flush_swap(&mut self, cx: &mut Context<Self>) {
        self.swap_task = None;
        self.write_swap(cx);
    }

    fn write_swap(&mut self, cx: &mut Context<Self>) {
        if !self.page_dirty(cx) {
            return;
        }
        let Some(row) = self.selected.and_then(|ix| self.rows.get(ix)) else {
            return;
        };
        let Some(page) = row.page.as_ref() else {
            return;
        };
        let body = self.editor.read(cx).value().to_string();
        let description = self.concept_description.read(cx).value().trim().to_string();
        let draft = ueberneon_storage::markdown::SwapDraft {
            english_name: Some(self.concept_english.read(cx).value().trim().to_string()),
            base_mtime_ms: self.page_base_mtime,
            body,
            description: Some(description),
        };
        if self.knowledge.write_page_swap(&page.id, &draft).is_err() {
            // 草稿没能落盘不阻塞编辑，但要说出来：界面上的「未保存」变成「没保护」。
            self.status = "草稿没能落盘（目录可能只读）".into();
            cx.notify();
        }
    }

    /// 「恢复」：把草稿放回编辑器。**不写盘**——保存仍然是人的动作。
    pub(in crate::app) fn restore_swap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pending) = self.pending_swap.clone() else {
            return;
        };
        let Ok(Some(draft)) = self.knowledge.page_swap(&pending.page_id) else {
            self.knowledge_dialog = None;
            self.pending_swap = None;
            cx.notify();
            return;
        };
        if let Some(name) = draft.english_name.as_ref() {
            self.concept_english
                .update(cx, |s, cx| s.set_value(name, window, cx));
        }
        let body = draft.body.clone();
        let description = draft.description.clone().unwrap_or_default();
        self.editor
            .update(cx, |state, cx| state.set_value(body, window, cx));
        self.concept_description
            .update(cx, |state, cx| state.set_value(&description, window, cx));
        self.dirty = true;
        self.page_mode = PageMode::Edit;
        self.page_render = None;
        self.swap_task = None;
        self.status = format!("已恢复「{}」的未保存修改（还没写盘）", pending.title);
        self.knowledge_dialog = None;
        self.pending_swap = None;
        cx.notify();
    }

    /// 「丢弃」：删掉草稿，编辑器留着磁盘上的版本。
    pub(in crate::app) fn discard_swap(&mut self, cx: &mut Context<Self>) {
        let Some(pending) = self.pending_swap.clone() else {
            return;
        };
        let _ = self.knowledge.discard_page_swap(&pending.page_id);
        self.status = format!("已丢弃「{}」的未保存修改", pending.title);
        self.knowledge_dialog = None;
        self.pending_swap = None;
        cx.notify();
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::app) fn create_concept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.new_concept.read(cx).value().trim().to_string();
        if title.is_empty() {
            return;
        }
        let created = self
            .knowledge
            .create_concept(&title, None)
            .and_then(|concept| {
                self.knowledge
                    .create_page_for_concept(&concept.id, &concept.title)?;
                Ok(concept)
            });

        match created {
            Ok(concept) => {
                self.new_concept
                    .update(cx, |state, cx| state.set_value("", window, cx));
                self.status = format!("已创建概念「{}」", concept.title);
                self.reload(window, cx);
                if let Some(ix) = self.rows.iter().position(|r| r.concept.id == concept.id) {
                    self.select(ix, window, cx);
                    // A brand-new page is empty; reading it helps nobody.
                    self.page_mode = PageMode::Edit;
                }
            }
            Err(e) => self.status = format!("创建失败: {e}"),
        }
        cx.notify();
    }

    pub(in crate::app) fn save_page(&mut self, cx: &mut Context<Self>) {
        // 选中行不在时，退回到「当前打开的那个概念页签」：页签还开着而选中丢了，
        // 点保存就什么也不发生是最坏的一种表现（看起来像按钮坏了）。
        let ix = match self.selected {
            Some(ix) if self.rows.get(ix).is_some() => ix,
            _ => match self
                .knowledge_active
                .as_deref()
                .and_then(|id| self.rows.iter().position(|row| row.concept.id == id))
            {
                Some(ix) => ix,
                None => {
                    self.status = "没有选中的概念".into();
                    cx.notify();
                    return;
                }
            },
        };
        let Some(page) = self.rows.get(ix).and_then(|r| r.page.clone()) else {
            self.status = "当前概念还没有页面".into();
            cx.notify();
            return;
        };
        let text = ConceptText::capture(
            &self.editor,
            &self.concept_description,
            &self.concept_english,
            cx,
        );
        match text.save(self.knowledge.as_ref(), &page.id, &self.page_loaded) {
            Ok(version) => {
                self.dirty = false;
                // 保存成功 = 草稿的使命结束。写盘在前，删草稿在后：
                // 写失败了草稿还在，下次打开还能恢复。
                let _ = self.knowledge.discard_page_swap(&page.id);
                self.page_base_mtime = self
                    .knowledge
                    .page_mtime_ms(&page.id)
                    .unwrap_or(self.page_base_mtime);
                self.swap_task = None;
                self.knowledge_drafts.remove(&self.rows[ix].concept.id);
                self.rows[ix].concept.english_name =
                    (!text.english.is_empty()).then(|| text.english.clone());
                self.rows[ix].concept.description =
                    (!text.description.is_empty()).then(|| text.description.clone());
                self.page_loaded = text;
                let concept_id = self.rows.get(ix).map(|row| row.concept.id.clone());
                let was_editing = self.rows.get(ix).is_some_and(|row| {
                    row.concept.status == ueberneon_domain::ConceptStatus::Editing
                });
                let mut marked_saved = false;
                if let (Some(concept_id), true) = (concept_id.as_deref(), was_editing) {
                    marked_saved = self.knowledge.mark_concept_saved(concept_id).is_ok();
                }
                let changed = version != page.version;
                self.status = match (changed, marked_saved) {
                    (true, _) => format!("已保存「{}」 v{version}", page.title),
                    (false, true) => format!("「{}」没有改动，已保存", page.title),
                    (false, false) => format!("「{}」没有改动", page.title),
                };
                if let Some(row) = self.rows.get_mut(ix) {
                    if let Some(p) = row.page.as_mut() {
                        p.version = version;
                    }
                    if marked_saved {
                        row.concept.status = ueberneon_domain::ConceptStatus::Saved;
                    }
                }
            }
            Err(e) => self.status = format!("保存失败: {e}"),
        }
        cx.notify();
    }

    /// 这一页有没有未保存的改动：正文脏过，或者摘要与载入时不同。
    pub(in crate::app) fn page_dirty(&self, cx: &Context<Self>) -> bool {
        // 比「载入时的值」，不只比事件标志：`set_value` 不发 Change。
        self.dirty
            || ConceptText::capture(
                &self.editor,
                &self.concept_description,
                &self.concept_english,
                cx,
            ) != self.page_loaded
    }

    pub(in crate::app) fn page_source(&self, cx: &mut Context<Self>) -> String {
        let body = self.editor.read(cx).value().to_string();
        renderable_body(&body).to_string()
    }

    pub(in crate::app) fn page_body_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        match self.page_mode {
            PageMode::Edit => div()
                .flex_1()
                .overflow_hidden()
                .p_2()
                .child(Textarea::new(&self.editor).h_full())
                .into_any_element(),
            PageMode::Read => {
                self.ensure_page_render(cx);
                let Some(render) = self.page_render.as_ref() else {
                    return div().flex_1().into_any_element();
                };
                if render.body.trim().is_empty() {
                    return div()
                        .flex_1()
                        .p_4()
                        .text_color(theme.muted_foreground)
                        .debug_selector(|| "knowledge-empty-body".into())
                        .child("这个页面还是空的。切到「编辑」开始写，或和 Agent 一起写。")
                        .into_any_element();
                }
                let markdown = render.markdown.clone();
                let images = render.images.clone();
                let unresolved = render.formulas.saturating_sub(render.rendered);
                let renderer = render.renderer.clone();
                let mut pane = v_flex().flex_1().overflow_hidden();
                if unresolved > 0 {
                    // Say which mode the app is in: "公式没渲染" without a reason
                    // reads as a bug, with one it reads as a setup step.
                    pane = pane.child(
                        div()
                            .px_4()
                            .pt_2()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!(
                                "{} 个公式未渲染（{}），下面显示 LaTeX 原文",
                                unresolved, renderer
                            )),
                    );
                }
                let resolver_images = images.clone();
                // wiki 的正文要有一条"行宽上限"：一页正文横跨 1400px 时，
                // 眼睛每行要回扫两次。680px 大约 34 个汉字，落在舒适区间里。
                pane.child(
                    div().flex_1().overflow_hidden().py_6().px_8().child(
                        // 可滚动的 TextView 按父容器高度布局。自动高度会让虚拟列表折叠。
                        div()
                            .size_full()
                            .debug_selector(|| "knowledge-reading-column".into())
                            .max_w(px(680.))
                            .mx_auto()
                            .text_size(rems(1.1875))
                            .line_height(relative(2.))
                            .child(
                                gpui_kit::component::text::TextView::markdown(
                                    ElementId::Name("page-markdown".into()),
                                    markdown,
                                )
                                .selectable(true)
                                .on_link_click(wiki_link::handler(
                                    cx.entity().downgrade(),
                                    self.selected_row()
                                        .and_then(|r| r.page.as_ref())
                                        .map(|p| p.id.clone()),
                                    None,
                                ))
                                .scrollable(true)
                                // 正文切衬线：这里和阅读纸是同一类地方——读文章，不是看表单。
                                .font_family(crate::app::theme::READING_FONT)
                                .image_source(
                                    move |uri: &gpui::SharedUri| {
                                        let raw = uri.to_string();
                                        if let Some(key) = raw.strip_prefix("math://")
                                            && let Ok(key) = key.parse::<u64>()
                                            && let Some(image) = resolver_images.get(&key)
                                        {
                                            return gpui::ImageSource::Image(image.clone());
                                        }
                                        gpui::ImageSource::from(uri.clone())
                                    },
                                ),
                            ),
                    ),
                )
                .into_any_element()
            }
        }
    }

    /// Re-render the page for the reader, if the body changed since last time.
    ///
    /// Rendering is synchronous and costs a subprocess round-trip per *new*
    /// formula; the sidecar caches, so a page you return to is free. The cost is
    /// paid once per edit, on the UI thread — acceptable for a page sized in
    /// kilobytes, and the honest alternative (async images) is a lot more
    /// machinery for a preview.
    pub(in crate::app) fn ensure_page_render(&mut self, cx: &mut Context<Self>) {
        let body = self.page_source(cx);
        if self
            .page_render
            .as_ref()
            .is_some_and(|render| render.body == body)
        {
            return;
        }
        let color = color_hex(cx.theme().foreground);
        let (markdown, images, formulas, rendered) = {
            let mut renderer = match self.math.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            markdown_with_formulas(&mut **renderer, &body, &color)
        };
        self.page_render = Some(PageRender {
            body,
            markdown,
            images: Arc::new(images),
            formulas,
            rendered,
            renderer: self.math_label.clone(),
        });
    }

    pub(in crate::app) fn set_page_mode(&mut self, mode: PageMode, cx: &mut Context<Self>) {
        self.page_mode = mode;
        self.persist_ui(cx);
        cx.notify();
    }

    /// 覆盖层里的「保存」：把编辑器内容并回草稿，并**立刻写盘**（没有第二步）。
    pub(crate) fn commit_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.llm_editor else {
            return;
        };
        let form = self.model_form(cx);
        match editor {
            ModelEditor::Provider => {
                let target = self
                    .llm_edit_id
                    .clone()
                    .and_then(|id| self.llm_draft.provider(&id).cloned());
                match target {
                    Some(stored) => {
                        let merged = model::merge_provider_form(&form, &stored);
                        if let Some(slot) = self.llm_draft.provider_mut(&stored.id) {
                            *slot = merged;
                        }
                    }
                    None => {
                        if form.base_url.trim().is_empty() {
                            self.llm_result = Some(Err("接口地址不能为空".into()));
                            cx.notify();
                            return;
                        }
                        let name = if form.label.trim().is_empty() {
                            "新服务".to_string()
                        } else {
                            form.label.trim().to_string()
                        };
                        let base_url = form.base_url.trim().to_string();
                        let api_key = form.api_key.trim().to_string();
                        let provider = self.llm_draft.add_provider();
                        provider.name = name;
                        provider.base_url = base_url;
                        provider.api_key = api_key;
                    }
                }
            }
            ModelEditor::Model => {
                let api_name = self.llm_model_api.read(cx).value().trim().to_string();
                if api_name.is_empty() {
                    self.llm_result = Some(Err("模型 ID 不能为空".into()));
                    cx.notify();
                    return;
                }
                let provider = self
                    .llm_edit_provider
                    .clone()
                    .or_else(|| self.llm_draft.selected_provider.clone());
                let Some(provider) = provider.clone() else {
                    self.llm_result = Some(Err("先选一个 Provider".into()));
                    cx.notify();
                    return;
                };
                let display = self.llm_model_display.read(cx).value().to_string();
                match self
                    .llm_edit_id
                    .clone()
                    .and_then(|id| self.llm_draft.model_mut(&id))
                {
                    Some(model) => {
                        model.api_name = api_name;
                        model.display_name = display;
                        model.provider = provider.clone();
                    }
                    None => {
                        let model = self.llm_draft.add_model(&provider, &api_name);
                        model.display_name = display;
                    }
                }
                self.llm_draft.selected_provider = Some(provider);
            }
        }
        self.llm_editor = None;
        self.llm_edit_id = None;
        self.llm_edit_provider = None;
        self.persist(window, cx);
    }
}
