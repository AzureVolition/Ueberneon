//! Workspace view — the three-pane knowledge workbench.
//!
//! Layout (IDE-like, knowledge-centric rather than chat-centric):
//!
//! ```text
//! ┌───────────────────────────────────────────────────────────┐
//! │ title bar: Personal Knowledge OS · spaces                 │
//! ├────────────┬──────────────────────────┬───────────────────┤
//! │ knowledge  │ wiki page editor         │ concept attributes│
//! │ tree       │  or material page (PDF)  │ prerequisites     │
//! ├────────────┴──────────────────────────┴───────────────────┤
//! │ status bar: workspace path · phase                        │
//! └───────────────────────────────────────────────────────────┘
//! ```

use std::sync::Arc;

use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, button::Button, h_flex, h_resizable,
    input::Input, input::InputEvent, input::InputState, input::Textarea, input::TextareaState,
    resizable_panel, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ueberneon_domain::{Concept, LearnerStatus, WikiPage};
use ueberneon_knowledge::{KnowledgeService, SqliteKnowledgeService};
use ueberneon_learner::{LearnerService, SqliteLearnerService};
use ueberneon_storage::Store;

use crate::pdf_view::{self, PdfPageView};

#[derive(Clone, Copy, PartialEq)]
pub enum CenterPane {
    Wiki,
    Material,
}

pub struct ConceptRow {
    pub concept: Concept,
    pub page: Option<WikiPage>,
    pub status: LearnerStatus,
}

pub struct Services {
    pub knowledge: Arc<dyn KnowledgeService>,
    pub learner: Arc<dyn LearnerService>,
    pub workspace_root: String,
    pub material_path: Option<std::path::PathBuf>,
}

impl Services {
    pub fn local(material_path: Option<std::path::PathBuf>) -> anyhow::Result<Self> {
        let workspace = ueberneon_storage::filesystem::Workspace::default_local()?;
        let root = workspace.root().display().to_string();
        let store = Arc::new(Store::open(workspace)?);
        Ok(Self {
            knowledge: Arc::new(SqliteKnowledgeService::new(store.clone())),
            learner: Arc::new(SqliteLearnerService::new(store)),
            workspace_root: root,
            material_path,
        })
    }
}

pub struct WorkspaceView {
    knowledge: Arc<dyn KnowledgeService>,
    learner: Arc<dyn LearnerService>,
    workspace_root: String,
    material_path: Option<std::path::PathBuf>,

    rows: Vec<ConceptRow>,
    selected: Option<usize>,

    editor: Entity<TextareaState>,
    search: Entity<InputState>,
    new_concept: Entity<InputState>,
    new_prereq: Entity<InputState>,

    center: CenterPane,
    pdf_page: Option<PdfPageView>,
    pdf_error: Option<String>,
    status: String,
    dirty: bool,
}

impl WorkspaceView {
    pub fn new(
        services: Services,
        editor: Entity<TextareaState>,
        search: Entity<InputState>,
        new_concept: Entity<InputState>,
        new_prereq: Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            knowledge: services.knowledge,
            learner: services.learner,
            workspace_root: services.workspace_root,
            material_path: services.material_path,
            rows: Vec::new(),
            selected: None,
            editor,
            search,
            new_concept,
            new_prereq,
            center: CenterPane::Wiki,
            pdf_page: None,
            pdf_error: None,
            status: String::new(),
            dirty: false,
        };

        view.search.update(cx, |state, cx| {
            state.set_placeholder("搜索概念…", window, cx);
        });
        view.new_concept.update(cx, |state, cx| {
            state.set_placeholder("新概念名称，回车创建", window, cx);
        });
        view.new_prereq.update(cx, |state, cx| {
            state.set_placeholder("添加前置知识，回车确认", window, cx);
        });

        // Reload the tree when the search query changes.
        cx.subscribe_in(
            &view.search,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.reload(window, cx);
                }
            },
        )
        .detach();

        view.reload(window, cx);

        // Select the first concept so the app never opens on an empty editor.
        if !view.rows.is_empty() {
            view.select(0, window, cx);
        }
        if view.material_path.is_some() {
            view.load_pdf(0, cx);
        }
        view
    }

    // ── Data ───────────────────────────────────────────────────────────────

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value().to_string();
        let concepts = if query.trim().is_empty() {
            self.knowledge.list_concepts()
        } else {
            self.knowledge.search_concepts(&query)
        };

        match concepts {
            Ok(concepts) => {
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
                    rows.push(ConceptRow {
                        concept,
                        page,
                        status,
                    });
                }
                // Keep the selection pointing at the same concept id if possible.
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

    fn selected_id(&self) -> Option<String> {
        self.selected
            .and_then(|ix| self.rows.get(ix))
            .map(|r| r.concept.id.clone())
    }

    fn selected_row(&self) -> Option<&ConceptRow> {
        self.selected.and_then(|ix| self.rows.get(ix))
    }

    fn select(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix >= self.rows.len() {
            return;
        }
        self.selected = Some(ix);
        self.dirty = false;
        self.load_into_editor(ix, window, cx);
    }

    /// Put the selected concept's page body into the editor.
    fn load_into_editor(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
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
    }

    fn load_pdf(&mut self, page_index: u32, cx: &mut Context<Self>) {
        let Some(path) = self.material_path.clone() else {
            return;
        };
        match pdf_view::render_page(&path, page_index, 1.5) {
            Ok(page) => {
                self.pdf_page = Some(page);
                self.pdf_error = None;
            }
            Err(e) => {
                self.pdf_page = None;
                self.pdf_error = Some(e);
            }
        }
        cx.notify();
    }

    // ── Actions ────────────────────────────────────────────────────────────

    fn create_concept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.new_concept.read(cx).value().trim().to_string();
        if title.is_empty() {
            return;
        }
        let created = self
            .knowledge
            .create_concept(&title, None, None)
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
                }
            }
            Err(e) => self.status = format!("创建失败: {e}"),
        }
        cx.notify();
    }

    fn save_page(&mut self, cx: &mut Context<Self>) {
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

    fn add_prerequisite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
}

impl Render for WorkspaceView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();

        v_flex()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(self.title_bar(cx))
            .child(
                h_resizable("workspace")
                    .child(
                        resizable_panel()
                            .size(px(260.))
                            .size_range(px(200.)..px(420.))
                            .child(self.knowledge_pane(cx)),
                    )
                    .child(resizable_panel().child(self.center_pane(cx)))
                    .child(
                        resizable_panel()
                            .size(px(320.))
                            .size_range(px(260.)..px(520.))
                            .child(self.attributes_pane(cx)),
                    ),
            )
            .child(self.status_bar(cx))
    }
}

impl WorkspaceView {
    fn title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        h_flex()
            .w_full()
            .px_3()
            .py_2()
            .gap_4()
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.sidebar)
            .child(div().font_semibold().child("Personal Knowledge OS"))
            .child(
                h_flex()
                    .gap_3()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child("Knowledge")
                    .child("Learner")
                    .child("Materials")
                    .child("Agent"),
            )
    }

    fn knowledge_pane(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();

        v_flex()
            .size_full()
            .bg(theme.sidebar)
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
                                v_flex()
                                    .child(div().child(row.concept.title.clone()))
                                    .when_some(vers, |this, v| {
                                        this.child(
                                            div()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .child(format!("v{v}")),
                                        )
                                    }),
                            )
                            .when_some(badge, |this, (label, color)| {
                                this.child(
                                    div()
                                        .text_xs()
                                        .px_1p5()
                                        .rounded(px(4.))
                                        .bg(color)
                                        .text_color(theme.background)
                                        .child(label),
                                )
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.select(ix, window, cx);
                                cx.notify();
                            }))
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

    fn center_pane(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let is_wiki = self.center == CenterPane::Wiki;
        let title = self
            .selected_row()
            .map(|r| match &r.page {
                Some(p) => format!("{} · v{}", p.title, p.version),
                None => r.concept.title.clone(),
            })
            .unwrap_or_else(|| "未选择概念".into());

        v_flex()
            .size_full()
            .bg(theme.background)
            .child(
                h_flex()
                    .px_3()
                    .py_1()
                    .gap_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .text_xs()
                    .child(self.tab_button("Wiki 页面", CenterPane::Wiki, is_wiki, cx))
                    .child(self.tab_button("材料 · PDF", CenterPane::Material, !is_wiki, cx))
                    .child(
                        div()
                            .ml_auto()
                            .text_color(theme.muted_foreground)
                            .child(title),
                    )
                    .child(
                        Button::new("save")
                            .small()
                            .label("保存")
                            .on_click(cx.listener(|this, _, _, cx| this.save_page(cx))),
                    ),
            )
            .child(if is_wiki {
                div()
                    .flex_1()
                    .overflow_hidden()
                    .p_2()
                    .child(Textarea::new(&self.editor).h_full())
                    .into_any_element()
            } else {
                self.material_view(cx)
            })
    }

    fn tab_button(
        &self,
        label: &'static str,
        target: CenterPane,
        active: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();
        div()
            .id(label)
            .px_2()
            .py_1()
            .rounded(px(4.))
            .cursor_pointer()
            .when(active, |this| {
                this.bg(theme.muted).text_color(theme.foreground)
            })
            .when(!active, |this| this.text_color(theme.muted_foreground))
            .child(label)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.center = target;
                if target == CenterPane::Material && this.pdf_page.is_none() {
                    this.load_pdf(0, cx);
                }
                cx.notify();
            }))
    }

    fn material_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        match (&self.pdf_page, &self.pdf_error) {
            (Some(page), _) => v_flex()
                .id("pdf-scroll")
                .flex_1()
                .overflow_y_scroll()
                .items_center()
                .py_4()
                .child(
                    img(page.image.clone())
                        .object_fit(ObjectFit::Contain)
                        .w(px(page.width))
                        .h(px(page.height)),
                )
                .into_any_element(),
            (None, Some(err)) => v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_2()
                .child(div().text_sm().child("材料渲染失败"))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(err.clone()),
                )
                .into_any_element(),
            (None, None) => v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child("尚未导入材料（Phase 3）"),
                )
                .into_any_element(),
        }
    }

    fn attributes_pane(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let Some(row) = self.selected_row() else {
            return v_flex()
                .size_full()
                .bg(theme.sidebar)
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
        let evidence = self.learner.get_evidence(&concept_id).unwrap_or_default();

        v_flex()
            .size_full()
            .bg(theme.sidebar)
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
                    .child(div().text_xs().text_color(theme.muted_foreground).child(
                        if row.concept.description.is_some() {
                            row.concept.description.clone().unwrap_or_default()
                        } else {
                            "（无描述）".to_string()
                        },
                    ))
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
                    .child(self.section_title("学习证据", cx))
                    .child(self.list_block(
                        evidence.iter().map(|e| truncate(&e.content, 40)).collect(),
                        "暂无证据（Phase 2）",
                        cx,
                    )),
            )
            .into_any_element()
    }

    fn section_title(&self, label: &'static str, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        div()
            .text_xs()
            .pt_2()
            .border_t_1()
            .border_color(theme.border)
            .text_color(theme.muted_foreground)
            .child(label)
    }

    fn list_block(
        &self,
        items: Vec<String>,
        empty: &'static str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();
        v_flex()
            .gap_1()
            .when(items.is_empty(), |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(empty),
                )
            })
            .children(items.into_iter().map(|item| {
                div()
                    .text_sm()
                    .px_2()
                    .py_1()
                    .rounded(px(4.))
                    .bg(theme.background)
                    .child(item)
            }))
    }

    fn status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let text = if self.status.is_empty() {
            format!("Workspace: {}", self.workspace_root)
        } else {
            self.status.clone()
        };
        h_flex()
            .w_full()
            .px_3()
            .py_1()
            .gap_2()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.sidebar)
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(text)
            .child("·")
            .child(format!("{} 个概念", self.rows.len()))
    }
}

/// Badge label for a learner status, plus the theme colour it should use.
/// `Unknown` returns `None` so no badge is shown: absence of a badge means
/// "no evidence yet", which is deliberately different from "weak".
///
/// The five levels map onto the four knowledge-gap classifications the Agent
/// will emit: Unknown -> Uncertain, Introduced -> Missing,
/// Understanding -> Derivable, Proficient/Mastered -> Known.
fn status_badge(
    status: LearnerStatus,
    cx: &mut Context<WorkspaceView>,
) -> Option<(&'static str, gpui::Hsla)> {
    let theme = cx.theme();
    let pair = match status {
        LearnerStatus::Unknown => return None,
        LearnerStatus::Introduced => ("待补充", theme.yellow),
        LearnerStatus::Understanding => ("可推导", theme.blue),
        LearnerStatus::Proficient => ("已掌握", theme.green),
        LearnerStatus::Mastered => ("熟练", theme.green),
    };
    Some(pair)
}

fn truncate(text: &str, max: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max {
        text.to_string()
    } else {
        let s: String = chars[..max].iter().collect();
        format!("{s}…")
    }
}

/// Build the four state objects the view needs, then the view itself.
/// Input states require a `Window`, so this runs inside the window builder.
pub fn build(
    services: Services,
    window: &mut Window,
    cx: &mut gpui::App,
) -> gpui::Entity<WorkspaceView> {
    let editor = cx.new(|cx| TextareaState::new(window, cx));
    let search = cx.new(|cx| InputState::new(window, cx));
    let new_concept = cx.new(|cx| InputState::new(window, cx));
    let new_prereq = cx.new(|cx| InputState::new(window, cx));

    cx.new(|cx| {
        WorkspaceView::new(
            services,
            editor,
            search,
            new_concept,
            new_prereq,
            window,
            cx,
        )
    })
}
