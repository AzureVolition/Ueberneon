//! 知识空间页：概念列表与属性、正文编辑器、概念与前置知识操作。
//!
//! 子模块能访问 `WorkspaceView` 的私有字段（可见性范围是定义模块及其后代），
//! 所以这里只换文件、不换数据归属。

use super::*;

impl WorkspaceView {
    pub(in crate::app) fn knowledge_pane(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        // 分组的边界：某一行是不是它所在分组的第一行。第一行前面插一个分组标题，
        // 于是平铺列表变成一棵两层树。
        //
        // 分组不再是概念上的一个字符串字段，而是**正文文件所在的目录**
        // （`wiki_pages.path` 相对项目根）——地址就是分组。
        let mut seen_domains: Vec<String> = Vec::new();
        let mut first_of_domain: Vec<bool> = Vec::with_capacity(self.rows.len());
        for row in &self.rows {
            let domain = group_of(row);
            let first = !seen_domains.contains(&domain);
            if first {
                seen_domains.push(domain);
            }
            first_of_domain.push(first);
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
                    .child(Input::new(&self.search).small())
                    .child(
                        h_flex()
                            .gap_1()
                            .child(div().flex_1().child(Input::new(&self.new_concept).small()))
                            .child(Button::new("create-concept").small().label("+").on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.create_concept(window, cx);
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
                    .children(self.rows.iter().enumerate().map(|(ix, row)| {
                        let selected = self.selected == Some(ix);
                        let badge = status_badge(row.status, cx);
                        let vers = row.page.as_ref().map(|p| p.version);
                        let concept = row.concept.clone();
                        let evidence = row.evidence_count;
                        // 只标「修改中」。「已保存」是默认状态，标出来等于每行都挂一个
                        // "正常"标签——那是噪音，不是信息（用户 2026-12-04）。
                        let editing = concept.status == ueberneon_domain::ConceptStatus::Editing;
                        let theme = theme.clone();
                        let domain = group_of(row);
                        let header = first_of_domain[ix].then(|| {
                            div()
                                .px_3()
                                .pt_2()
                                .pb_1()
                                .text_size(px(10.))
                                .font_semibold()
                                .text_color(theme.text_muted())
                                .child(domain.clone())
                        });
                        v_flex()
                            .relative()
                            .when_some(header, |this, header| this.child(header))
                            .child(
                                h_flex()
                                    .id(("concept", ix))
                                    .w_full()
                                    .px_3()
                                    .py_1()
                                    .gap_2()
                                    .justify_between()
                                    .text_sm()
                                    .cursor_pointer()
                                    .when(selected, |this| this.bg(theme.muted))
                                    .child(
                                        // 星点 = 依据数：亮的是"依据多"，不是"我选中了它"。
                                        crate::app::theme::star_dot(evidence),
                                    )
                                    .child(
                                        v_flex()
                                            .min_w(px(0.))
                                            .child(div().child(concept.title.clone()))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(theme.muted_foreground)
                                                    .child(match (vers, evidence) {
                                                        (Some(v), n) => {
                                                            format!("v{v} · 依据 {n}")
                                                        }
                                                        (None, n) => format!("依据 {n}"),
                                                    }),
                                            ),
                                    )
                                    .when(editing, |this| {
                                        // 规格 §6.7：`修改中` = 暖色浅底 + 暖光字。
                                        this.child(
                                            div()
                                                .text_xs()
                                                .px_1p5()
                                                .rounded(px(4.))
                                                .bg(theme.learner_soft())
                                                .text_color(theme.learner())
                                                .child("修改中"),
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
                    }))
                    .when(self.rows.is_empty(), |this| {
                        this.child(
                            div()
                                .px_3()
                                .py_2()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child("还没有概念。在上方输入名称创建第一个。"),
                        )
                    }),
            )
    }

    pub(in crate::app) fn attributes_pane(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let Some(row) = self.selected_row() else {
            return v_flex()
                .size_full()
                .border_l_1()
                .border_color(theme.border)
                .into_any_element();
        };

        let concept_id = row.concept.id.clone();
        let prereqs = self
            .knowledge
            .get_prerequisites(&concept_id)
            .unwrap_or_default();
        let chain = self
            .knowledge
            .get_prerequisite_chain(&concept_id, 6)
            .unwrap_or_default();
        let dependents = self
            .knowledge
            .get_dependents(&concept_id)
            .unwrap_or_default();
        let sources = self
            .knowledge
            .prerequisite_sources(&concept_id)
            .unwrap_or_default();
        let evidence = self.learner.get_evidence(&concept_id).unwrap_or_default();

        v_flex()
            .size_full()
            .border_l_1()
            .border_color(theme.border)
            .child(
                div()
                    .px_3()
                    .py_2()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("CONCEPT"),
            )
            .child(
                v_flex()
                    .id("attrs-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .px_3()
                    .pb_3()
                    .gap_3()
                    .child(
                        div()
                            .text_base()
                            .font_semibold()
                            .child(row.concept.title.clone()),
                    )
                    .child(
                        div().text_xs().text_color(theme.muted_foreground).child(
                            row.concept
                                .description
                                .clone()
                                .unwrap_or_else(|| "（无描述）".to_string()),
                        ),
                    )
                    .child(self.section_title("前置知识（直接）", cx))
                    .child(self.list_block(
                        prereqs.iter().map(|c| c.title.clone()).collect(),
                        "暂无前置知识",
                        cx,
                    ))
                    .child(Input::new(&self.new_prereq).small())
                    .child(
                        Button::new("add-prereq")
                            .small()
                            .label("添加前置知识")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.add_prerequisite(window, cx);
                            })),
                    )
                    .child(self.section_title("前置链（传递）", cx))
                    .child(
                        self.list_block(
                            chain
                                .iter()
                                .map(|(c, d)| format!("{}  (深度 {})", c.title, d))
                                .collect(),
                            "暂无",
                            cx,
                        ),
                    )
                    .child(self.section_title("衍生概念（被依赖）", cx))
                    .child(self.list_block(
                        dependents.iter().map(|c| c.title.clone()).collect(),
                        "暂无：它还不是别的概念的前置",
                        cx,
                    ))
                    .child(self.section_title("来源（已接受的前置关系）", cx))
                    .when(sources.is_empty(), |this| {
                        this.child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child("没有记录原文来源。手动建立的关系不会凭空产生页码。"),
                        )
                    })
                    // 依据条（原型 §6.5）：上边线分组，左来源 200px、右跳转按钮 28×28、边用 `b5`。
                    // 不再是一条填色圆角行——那让它读成"可点的按钮"，而它是一条证据。
                    .children(
                        sources
                            .iter()
                            .enumerate()
                            .map(|(ix, (material_id, title, page))| {
                                let material_id = material_id.clone();
                                let page = *page;
                                h_flex()
                                    .id(format!("source-{material_id}-{page}"))
                                    .w_full()
                                    .py_2()
                                    .gap_3()
                                    .items_center()
                                    .cursor_pointer()
                                    .when(ix > 0, |this| {
                                        this.border_t_1().border_color(theme.border)
                                    })
                                    .child(
                                        v_flex()
                                            .w(px(crate::app::geometry::EVIDENCE_SOURCE_W))
                                            .flex_none()
                                            .child(div().text_sm().child(title.clone()))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_family(crate::app::theme::MONO_FONT)
                                                    .text_color(theme.text_muted())
                                                    .child(format!("p.{page}")),
                                            ),
                                    )
                                    .child(div().flex_1())
                                    .child(
                                        div()
                                            .size(px(crate::app::geometry::EVIDENCE_JUMP))
                                            .flex_none()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .rounded(px(crate::app::geometry::EVIDENCE_JUMP_RADIUS))
                                            .border_1()
                                            .border_color(theme.border_strong())
                                            .text_color(theme.accent)
                                            .child("›"),
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_evidence(&material_id, page, cx);
                                    }))
                            }),
                    )
                    .child(self.section_title("学习证据", cx))
                    .child(self.list_block(
                        evidence.iter().map(|e| truncate(&e.content, 40)).collect(),
                        "暂无证据",
                        cx,
                    )),
            )
            .into_any_element()
    }

    pub(in crate::app) fn section_title(
        &self,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();
        div()
            .text_xs()
            .pt_2()
            .border_t_1()
            .border_color(theme.border)
            .text_color(theme.muted_foreground)
            .child(label)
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
        let body = row
            .page
            .as_ref()
            .and_then(|p| self.knowledge.get_page_content(&p.id).ok())
            .unwrap_or_default();
        self.editor
            .update(cx, |state, cx| state.set_value(body, window, cx));
        self.dirty = false;
        self.selected_evidence = self
            .knowledge
            .concept_evidence(&self.rows[ix].concept.id)
            .unwrap_or_default();
    }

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
        let Some(ix) = self.selected else { return };
        let Some(page) = self.rows.get(ix).and_then(|r| r.page.clone()) else {
            self.status = "当前概念还没有页面".into();
            cx.notify();
            return;
        };
        let body = self.editor.read(cx).value().to_string();
        match self.knowledge.save_page_content(&page.id, &body) {
            Ok(version) => {
                self.dirty = false;
                self.status = format!("已保存「{}」 v{version}", page.title);
                if let Some(row) = self.rows.get_mut(ix)
                    && let Some(p) = row.page.as_mut()
                {
                    p.version = version;
                }
            }
            Err(e) => self.status = format!("保存失败: {e}"),
        }
        cx.notify();
    }

    pub(in crate::app) fn add_prerequisite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.selected else { return };
        let target = self.rows[ix].concept.clone();
        let name = self.new_prereq.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }

        let result = self.knowledge.ensure_concept(&name).and_then(|prereq| {
            if prereq.id == target.id {
                anyhow::bail!("不能把概念设为自己的前置知识");
            }
            self.knowledge.add_prerequisite(&prereq.id, &target.id)?;
            Ok(prereq)
        });

        match result {
            Ok(prereq) => {
                self.new_prereq
                    .update(cx, |state, cx| state.set_value("", window, cx));
                self.status = format!("已建立：{} → {}", prereq.title, target.title);
                self.reload(window, cx);
            }
            Err(e) => self.status = format!("添加前置知识失败: {e}"),
        }
        cx.notify();
    }

    /// Markdown source actually shown in `PageMode::Read`.
    ///
    /// Reads the editor rather than the saved page: previewing the file would
    /// silently hide unsaved edits, and the user would see the save "fail to
    /// apply" after switching modes.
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
                        .child("这个页面还是空的。切到「编辑」开始写，或让 Agent 提出内容后审批。")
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
                        div().w_full().max_w(px(680.)).child(
                            gpui_kit::component::text::TextView::markdown(
                                ElementId::Name("page-markdown".into()),
                                markdown,
                            )
                            .selectable(true)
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

/// 这一行属于哪个分组：正文文件所在的目录（`wiki_pages.path` 去掉文件名）。
///
/// 没有页面（项目之前的老数据）就归「未分类」——宁可把它们放在一起，
/// 也不按概念标题编一个假目录。
pub(in crate::app) fn group_of(row: &crate::app::ConceptRow) -> String {
    let Some(page) = row.page.as_ref() else {
        return "未分类".into();
    };
    match std::path::Path::new(&page.path).parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.to_string_lossy().to_string(),
        _ => "未分类".into(),
    }
}
