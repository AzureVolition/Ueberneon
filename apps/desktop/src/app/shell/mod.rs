//! 应用外壳：顶栏、三栏工作区、底部状态栏。
//!
//! 这一层只负责布局与导航，不碰业务数据。三个主栏都可折叠：左导航、主工作区、
//! 右侧 Agent 面板。折叠状态是视图自身的 UI 状态，深色模式与布局偏好都属于
//! 「用户怎么用这个应用」，不属于领域数据。

use gpui_kit::component::{ActiveTheme as _, h_flex, h_resizable, resizable_panel, v_flex};
use gpui_kit::*;

use super::WorkspaceView;
use super::theme::DesignTokens as _;

pub mod app_bar;
pub mod backdrop;
pub mod command_palette;
pub mod import_dialog;
pub mod navigation;
pub mod overlay;
pub mod reader;
pub mod status_bar;
pub mod tabs;

pub(super) struct ReaderRequest {
    pub(super) id: String,
    pub(super) title: String,
    pub(super) page: u32,
}

impl super::DocTab {
    pub(super) fn begin_tear_off(&mut self) -> Option<(Self, std::rc::Rc<super::TabKind>)> {
        if self.tear_off.is_some() {
            return None;
        }
        let snapshot = self.clone();
        let request = std::rc::Rc::new(self.kind.clone());
        self.tear_off = Some(request.clone());
        Some((snapshot, request))
    }
}

/// 顶层工作区。与 `CenterPane` 的区别：`CenterPane` 是旧的工作区内部视图，
/// 这里描述的是左侧导航能到达的「空间」。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WorkspacePage {
    Knowledge,
    Materials,
    Learning,
    /// 对话。它不是一个"空间"，只是你开的那几张纸里的某一张（见
    /// `docs/decisions/0004-chat-as-tabs.md`）。
    Chat,
    Settings,
}

impl WorkspacePage {
    pub fn label(self) -> &'static str {
        match self {
            Self::Knowledge => "知识空间",
            // 与导航轨、状态栏的叫法一致；「材料」单独出现读着像集合名。
            Self::Materials => "材料库",
            Self::Learning => "学习计划",
            Self::Chat => "对话",
            Self::Settings => "设置",
        }
    }

    /// 标签页与状态栏共用的稳定 id。
    ///
    /// 2026-12-08 导航拆成图标轨后，导航条目不再靠它拼元素 id；等页面内的
    /// 副面板（S6 的列表分组）接上来会再用到，先留着。
    #[allow(dead_code)]
    pub fn id(self) -> &'static str {
        match self {
            Self::Knowledge => "knowledge",
            Self::Materials => "materials",
            Self::Learning => "learning",
            Self::Chat => "chat",
            Self::Settings => "settings",
        }
    }
}

/// 标签拖拽的载荷。拖动中可以落在另一个标签上（重排），也可以落在正文区域
/// （拆分为独立窗口）。
#[derive(Clone)]
pub(super) struct TabDrag(pub(super) usize);

/// Agent 侧栏的四个页签。

impl WorkspaceView {
    /// 切到某个工作区：能定位到具体文档就开文档标签，否则开工作区标签。
    pub(crate) fn go_to(
        &mut self,
        page: WorkspacePage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match page {
            WorkspacePage::Knowledge => {
                let ix = self
                    .selected
                    .or(if self.rows.is_empty() { None } else { Some(0) });
                if let Some(ix) = ix {
                    self.open_concept(ix, window, cx);
                } else {
                    self.open_kind(super::TabKind::Knowledge, "知识空间", window, cx);
                }
            }
            WorkspacePage::Materials => {
                // 材料页就是材料库：进来不需要"打开某一份材料"。
                // 以前这里会顺手 open_material(当前/第一份)，阅读搬进独立窗口之后
                // 那条路会直接弹出一个阅读窗口。
                self.open_kind(
                    super::TabKind::Material { material_id: None },
                    "材料",
                    window,
                    cx,
                );
            }
            WorkspacePage::Learning => {
                let ix = self
                    .open_plan
                    .or(if self.plans.is_empty() { None } else { Some(0) });
                if let Some(ix) = ix {
                    self.open_plan(ix, window, cx);
                } else {
                    self.open_kind(
                        super::TabKind::Learning { plan_id: None },
                        "学习计划",
                        window,
                        cx,
                    );
                }
            }
            // 没有「Agent 工作区」这个页面：选「对话」= 新开一个对话页签。
            WorkspacePage::Chat => self.new_chat_tab(window, cx),
            WorkspacePage::Settings => self.open_kind(super::TabKind::Settings, "设置", window, cx),
        }
    }

    /// 后台任务（导入完成、扫描开始）没有 `Window`，但仍要落到材料/知识标签。
    /// 这里只切换标签与派生数据，不碰需要窗口的编辑器。
    pub(crate) fn attach_material_tab(&mut self, cx: &mut Context<Self>) {
        let Some(ix) = self.current_material else {
            return;
        };
        let id = self.materials[ix].material.id.clone();
        let title = self.materials[ix].material.title.clone();
        let page = self.reader_pane.read(cx).state.page_index;
        self.sync_active_tab(cx);
        if let Some(pos) = self.tabs.iter().position(
            |t| matches!(&t.kind, super::TabKind::Material { material_id: Some(m) } if *m == id),
        ) {
            self.active_tab = pos;
            self.tabs[pos].page_index = page;
        } else {
            let mut tab = super::DocTab::new(
                super::TabKind::Material {
                    material_id: Some(id),
                },
                title,
            );
            tab.page_index = page;
            self.tabs.push(tab);
            self.active_tab = self.tabs.len() - 1;
        }
        self.page = WorkspacePage::Materials;
        self.center = super::CenterPane::Material;
        // 标签有了，阅读宿主也要真的有这本书。
        self.open_in_reader_state(ix, page, cx);
        self.persist_ui(cx);
        cx.notify();
    }

    /// 打开材料并定位到指定页。证据引用必须跳到它指向的页，而不是标签记住的页。
    /// 打开材料并定位到指定页。
    ///
    /// 证据跳转落在**阅读窗口**的对应页上：主窗口不再渲染正文。
    pub(crate) fn open_material_at(
        &mut self,
        material_id: &str,
        page: u32,
        cx: &mut Context<Self>,
    ) {
        // `page` 是 1-based（证据页码），阅读器的 `page_index` 是 0-based。
        self.open_in_reader_window(material_id, Some(page.saturating_sub(1)), cx);
    }

    /// 就地开/切一个材料页签并落到指定页（1-based）。阅读窗口内部跳转用它。
    fn open_material_tab_at(&mut self, material_id: &str, page: u32, cx: &mut Context<Self>) {
        let Some(mat_ix) = self
            .materials
            .iter()
            .position(|m| m.material.id == material_id)
        else {
            self.status = "该证据所属材料不在材料库中".into();
            cx.notify();
            return;
        };
        let page_index = page.saturating_sub(1);
        self.sync_active_tab(cx);
        if let Some(pos) = self.tabs.iter().position(|t| {
            matches!(&t.kind, super::TabKind::Material { material_id: Some(m) } if m == material_id)
        }) {
            self.tabs[pos].page_index = page_index;
            self.active_tab = pos;
        } else {
            let title = self.materials[mat_ix].material.title.clone();
            let mut tab = super::DocTab::new(
                super::TabKind::Material {
                    material_id: Some(material_id.to_string()),
                },
                title,
            );
            tab.page_index = page_index;
            self.tabs.push(tab);
            self.active_tab = self.tabs.len() - 1;
        }
        self.page = WorkspacePage::Materials;
        self.center = super::CenterPane::Material;
        self.open_in_reader_state(mat_ix, page_index, cx);
        // 不清空命中列表：证据跳转常常是从命中列表点进来的，清空会让列表
        // 在用户眼前消失。active_hit 由调用方决定。
        // 跳页统一走 jump_to_page：它不写 page_index（那是虚拟列表的字段）。
        let pane = self.reader_pane.clone();
        let why = pane.update(cx, |pane, cx| pane.jump_to_page(page_index, cx));
        if let Some(why) = why {
            self.status = why.into();
        }
        self.persist_ui(cx);
        cx.notify();
    }

    /// 从偏好恢复标签。对象已删除的标签直接丢弃，不回填一个指向空对象的壳。
    pub(crate) fn restore_tabs(
        &mut self,
        prefs: &super::prefs::UiPrefs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if prefs.tabs.is_empty() {
            return;
        }
        let mut tabs: Vec<super::DocTab> = Vec::new();
        for p in &prefs.tabs {
            let kind = p.kind.as_str();
            let tab = match kind {
                "knowledge" => Some(super::DocTab::new(super::TabKind::Knowledge, "知识空间")),
                "material" => match &p.id {
                    Some(id) => self
                        .materials
                        .iter()
                        .find(|m| m.material.id == *id)
                        .map(|m| {
                            let mut tab = super::DocTab::new(
                                super::TabKind::Material {
                                    material_id: Some(id.clone()),
                                },
                                m.material.title.clone(),
                            );
                            tab.page_index = p.page.unwrap_or(0);
                            tab
                        }),
                    None => Some(super::DocTab::new(
                        super::TabKind::Material { material_id: None },
                        "材料",
                    )),
                },
                "learning" => match &p.id {
                    Some(id) => self.plans.iter().find(|pl| pl.plan.id == *id).map(|pl| {
                        super::DocTab::new(
                            super::TabKind::Learning {
                                plan_id: Some(id.clone()),
                            },
                            pl.plan.title.clone(),
                        )
                    }),
                    None => Some(super::DocTab::new(
                        super::TabKind::Learning { plan_id: None },
                        "学习计划",
                    )),
                },
                // 旧偏好里存的是 cast 成工作区单例的 "agent" 页签：换成对话页签。
                // 沿用里面记的会话 id；没有就开一张草稿（不写库，见 new_chat_tab）。
                "agent" | "chat" => {
                    let id = p.id.clone().or_else(|| {
                        (kind == "agent").then(|| ueberneon_storage::Store::next_id("session"))
                    });
                    id.map(|session_id| {
                        let title = self.chat_tab_title(&session_id);
                        super::DocTab::new(super::TabKind::Chat { session_id }, title)
                    })
                }
                "settings" => Some(super::DocTab::new(super::TabKind::Settings, "设置")),
                _ => None,
            };
            let Some(mut tab) = tab else {
                continue;
            };
            if tab.kind.page() == WorkspacePage::Knowledge {
                tab.sub = super::CenterPane::Wiki;
            }
            if matches!(tab.kind, super::TabKind::Learning { .. }) {
                tab.plan_sub = super::PlanSub::from_id(p.sub.as_deref().unwrap_or(""));
            }
            if tabs.iter().any(|t| t.kind == tab.kind) {
                continue;
            }
            tabs.push(tab);
        }
        if tabs.is_empty() {
            return;
        }
        self.tabs = tabs;
        self.active_tab = prefs.active_tab.min(self.tabs.len() - 1);
        let active = self.active_tab;
        self.apply_tab(active, window, cx);
    }

    /// 关闭除 `keep` 与固定标签（概览）以外的所有标签。
    pub(crate) fn close_other_tabs(
        &mut self,
        keep: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if keep >= self.tabs.len() {
            return;
        }
        self.sync_active_tab(cx);
        let keep_kind = self.tabs[keep].kind.clone();
        let blocked = self.tabs.iter().enumerate().any(|(ix, t)| {
            ix != keep && !t.kind.pinned() && (t.dirty || (ix == self.active_tab && self.dirty))
        });
        if blocked {
            self.status = "有标签含未保存修改，先保存再关闭其他".into();
            cx.notify();
            return;
        }
        self.tabs.retain(|t| t.kind.pinned() || t.kind == keep_kind);
        self.active_tab = self
            .tabs
            .iter()
            .position(|t| t.kind == keep_kind)
            .unwrap_or(0);
        let active = self.active_tab;
        self.apply_tab(active, window, cx);
        self.tab_menu_open = false;
        self.persist_ui(cx);
        cx.notify();
    }

    /// 关闭全部标签。主窗口只保留固定的概览；**阅读窗口没有别的可看，直接关窗**。
    pub(crate) fn close_all_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_active_tab(cx);
        if self.is_secondary_window {
            if self.tabs.iter().any(|t| t.dirty) || self.dirty {
                self.status = "有标签含未保存修改，先保存再关闭".into();
                cx.notify();
                return;
            }
            self.tabs.clear();
            self.active_tab = 0;
            self.tab_menu_open = false;
            // 先把"开过哪几本"写回去（现在是空的），再关窗；否则下次打开会恢复出一堆
            // 已经在这次关掉的页签。
            self.persist_ui(cx);
            window.remove_window();
            return;
        }
        let blocked =
            self.tabs.iter().enumerate().any(|(ix, t)| {
                !t.kind.pinned() && (t.dirty || (ix == self.active_tab && self.dirty))
            });
        if blocked {
            self.status = "有标签含未保存修改，先保存再关闭全部".into();
            cx.notify();
            return;
        }
        self.tabs.retain(|t| t.kind.pinned());
        // 关掉全部之后不留空窗口：落在对话上（首页就是对话，见 ADR 0004/0009）。
        if self.tabs.is_empty() && !self.is_secondary_window {
            self.ensure_chat_tab(window, cx);
        }
        self.active_tab = 0;
        self.apply_tab(0, window, cx);
        self.tab_menu_open = false;
        self.persist_ui(cx);
        cx.notify();
    }

    /// 把标签拆成独立窗口。拖到正文区域触发。
    pub(crate) fn tear_off_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(ix) else {
            return;
        };
        if tab.kind.pinned() {
            self.status = "概览不能拆分为独立窗口".into();
            cx.notify();
            return;
        }
        self.sync_active_tab(cx);
        let Some((tab, request)) = self.tabs[ix].begin_tear_off() else {
            return;
        };
        let services = self.fork_services();
        let options = super::frameless_window_options(tab.title.clone());
        let opened = cx.open_window(options, move |window, cx| {
            let view = cx.new(|cx| WorkspaceView::new(services, window, cx));
            view.update(cx, |v, cx| v.set_single_tab(tab, window, cx));
            view
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = opened.await.map(|_| ());
            let _ = this.update_in(cx, |view, window, cx| {
                view.finish_tear_off(request, result, window, cx);
            });
        })
        .detach();
    }

    pub(super) fn finish_tear_off(
        &mut self,
        request: std::rc::Rc<super::TabKind>,
        opened: anyhow::Result<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 标签可能已经重排，甚至已关闭并重新打开同一文档。
        let Some(ix) = self.tabs.iter().position(|tab| {
            tab.tear_off
                .as_ref()
                .is_some_and(|pending| std::rc::Rc::ptr_eq(pending, &request))
        }) else {
            return;
        };
        self.tabs[ix].tear_off = None;
        // 空学习页或材料页可能已原位打开文档，完成的请求只属于旧内容。
        if self.tabs[ix].kind != *request {
            return;
        }
        match opened {
            Ok(()) => {
                let title = self.tabs[ix].title.clone();
                let was_active = ix == self.active_tab;
                self.tabs.remove(ix);
                if self.tabs.is_empty() {
                    self.ensure_chat_tab(window, cx);
                    self.active_tab = 0;
                } else if was_active {
                    self.active_tab = ix.min(self.tabs.len() - 1);
                } else if self.active_tab > ix {
                    self.active_tab -= 1;
                }
                if was_active {
                    let active = self.active_tab;
                    self.apply_tab(active, window, cx);
                }
                self.status = format!("已在新窗口打开「{title}」");
                self.persist_ui(cx);
            }
            Err(e) => self.status = format!("拆分窗口失败：{e}"),
        }
        cx.notify();
    }

    /// 阅读窗口里开（或切到）一个材料页签。
    pub(crate) fn open_reader_tab(
        &mut self,
        material_id: &str,
        title: &str,
        page: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = page.unwrap_or(0);
        // 页签的字段全从材料库那一行来（`ReaderTab::from_row` 是唯一构造点）；
        // 库里找不到这一行时用调用方给的标题兜底，页数留 0。
        let mut tab = self
            .materials
            .iter()
            .find(|row| row.material.id == material_id)
            .map(crate::app::reader_state::ReaderTab::from_row)
            .unwrap_or_else(|| crate::app::reader_state::ReaderTab {
                material_id: material_id.to_string(),
                target_kind: "material".to_string(),
                title: title.to_string(),
                pages: 0,
                kind: String::new(),
                blocks: 0,
            });
        tab.title = title.to_string();
        let pane = self.reader_pane.clone();
        let why = pane.update(cx, |pane, cx| {
            pane.state.open(tab, target);
            pane.jump_to_page(target, cx)
        });
        if let Some(why) = why {
            self.status = why.into();
        }
        self.persist_ui(cx);
        cx.notify();
        let _ = window;
    }

    /// 副窗口只保留一个标签。
    pub(crate) fn set_single_tab(
        &mut self,
        tab: super::DocTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.is_secondary_window = true;
        self.tabs = vec![tab];
        self.active_tab = 0;
        self.apply_tab(0, window, cx);
        self.status = "已拆分为独立窗口".into();
        cx.notify();
    }

    fn fork_services(&self) -> super::Services {
        super::Services {
            knowledge: self.knowledge.clone(),
            learner: self.learner.clone(),
            material: self.material.clone(),
            workspace_root: self.workspace_root.clone(),
            pending_import: None,
            verifier: self.verifier.clone(),
            verifier_label: self.verifier_label.clone(),
            math: self.math.clone(),
            math_label: self.math_label.clone(),
        }
    }

    /// 打开或聚焦一个标签。
    fn open_kind(
        &mut self,
        kind: super::TabKind,
        title: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_tab(super::DocTab::new(kind, title), window, cx);
    }

    /// 打开概念。如果当前是个空的知识标签，就地替换，避免留下一个空壳。
    pub(crate) fn open_concept(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(ix) else {
            return;
        };
        let id = row.concept.id.clone();
        // 先把当前这份的未保存草稿收起来。**必须在切页签之前**：`select()`
        // 会把 dirty 清掉，那之后就再也分不清"改过的"和"从盘上读来的"。
        self.stash_knowledge_draft(cx);
        // 窗口页签只有一个「知识空间」；开概念是知识页自己的页签（0012）。
        match self
            .tabs
            .iter()
            .position(|t| t.kind == super::TabKind::Knowledge)
        {
            Some(pos) => {
                self.sync_active_tab(cx);
                self.active_tab = pos;
                // 不走 `apply_tab`：它会按窗口页签重读当前概念，把刚收好的草稿盖掉。
                self.page = super::WorkspacePage::Knowledge;
                self.center = super::CenterPane::Wiki;
            }
            None => self.open_kind(super::TabKind::Knowledge, "知识空间", window, cx),
        }
        // 打开概念 = 左栏的当前分组跟着走到它所在的分组：
        // 接着点 ＋ 新建，直觉上就该落在这里（用户 2026-12-10）。
        self.current_group = super::knowledge::group_path_of(&self.rows[ix]);
        self.open_concept_tab(&id, ix, window, cx);
    }

    /// 把概念放进知识页的页签条并激活它。已经开着就只切过去。
    pub(crate) fn open_concept_tab(
        &mut self,
        id: &str,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.knowledge_tabs.iter().any(|open| open == id) {
            self.knowledge_tabs.push(id.to_string());
        }
        self.knowledge_active = Some(id.to_string());
        self.center = super::CenterPane::Wiki;
        self.select(ix, window, cx);
        self.restore_knowledge_draft(id, window, cx);
        self.persist_ui(cx);
        cx.notify();
    }

    /// 收起当前概念的未保存草稿（切页签、关窗口之前调用）。
    pub(crate) fn stash_knowledge_draft(&mut self, cx: &mut Context<Self>) {
        // 先把还没落盘的草稿写下去：去抖还在等的话，切页签会把它丢掉。
        self.flush_swap(cx);
        let Some(id) = self.knowledge_active.clone() else {
            return;
        };
        if self.page_dirty(cx) {
            let text = super::ConceptText::capture(
                &self.editor,
                &self.concept_description,
                &self.concept_english,
                cx,
            );
            self.knowledge_drafts.insert(
                id,
                super::ConceptDraft {
                    original: self.page_loaded.clone(),
                    text,
                    editing: self.page_mode == super::PageMode::Edit,
                    mtime: self.page_base_mtime,
                },
            );
        } else {
            self.knowledge_drafts.remove(&id);
        }
    }

    /// 把某个概念之前留下的草稿放回编辑器。
    fn restore_knowledge_draft(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        match self.knowledge_drafts.get(id).cloned() {
            Some(draft) => {
                draft.text.fill(
                    &self.editor,
                    &self.concept_description,
                    &self.concept_english,
                    window,
                    cx,
                );
                self.page_loaded = draft.original;
                self.page_base_mtime = draft.mtime;
                if draft.editing {
                    self.page_mode = super::PageMode::Edit;
                }
                self.page_render = None;
                self.dirty = true;
            }
            None => self.dirty = false,
        }
    }

    /// 关闭知识页的一个概念页签。关掉最后一个 → 空态。
    pub(crate) fn close_concept_tab(&mut self, id: &str, cx: &mut Context<Self>) {
        // 未保存的草稿不能因为点错 × 就消失。
        let unsaved = self.knowledge_drafts.contains_key(id)
            || (self.knowledge_active.as_deref() == Some(id) && self.page_dirty(cx));
        if unsaved {
            self.status = "该页签有未保存的修改，保存后再关闭".into();
            cx.notify();
            return;
        }
        if let Some(pos) = self.knowledge_tabs.iter().position(|open| open == id) {
            self.knowledge_tabs.remove(pos);
        }
        self.knowledge_drafts.remove(id);
        if self.knowledge_active.as_deref() == Some(id) {
            self.knowledge_active = self.knowledge_tabs.last().cloned();
        }
        self.persist_ui(cx);
        cx.notify();
    }

    /// 在阅读窗口里打开一份材料。
    ///
    /// 阅读窗口是**单例**：已经开着就往里加一个材料页签，关掉了才新开一个。
    /// 两套窗口各自持有自己的服务与标签，靠重读库保持一致（不做跨窗口广播）。
    /// 打开材料时的起始页：**以库里的 `material_progress` 为准**。
    ///
    /// `reading_positions` 只是内存缓存，而每个窗口各持一份：阅读窗口写进库的进度，
    /// 主窗口那份副本看不到。于是「关掉阅读器再从库里打开」会退回到启动时的旧页
    /// （用户报的「新打开就是第一页」）。库是权威，内存只是兜底。
    pub(crate) fn saved_page(&self, material_id: &str, cx: &Context<Self>) -> u32 {
        self.material
            .progress(material_id)
            .ok()
            .flatten()
            .map(|progress| progress.page_index)
            .or_else(|| {
                self.reader_pane
                    .read(cx)
                    .state
                    .reading_positions
                    .get(material_id)
                    .copied()
            })
            .unwrap_or(0)
    }

    pub(crate) fn open_in_reader_window(
        &mut self,
        material_id: &str,
        page: Option<u32>,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self
            .materials
            .iter()
            .find(|row| row.material.id == material_id)
        else {
            return;
        };
        let title = row.material.title.clone();

        // 已经在阅读窗口里：就地开页签，别再开一个窗口（证据跳转走的就是这条）。
        if self.in_reader_window() {
            let target = page.unwrap_or_else(|| self.saved_page(material_id, cx));
            self.open_material_tab_at(material_id, target + 1, cx);
            return;
        }

        let page = page.unwrap_or_else(|| self.saved_page(material_id, cx));
        let id = material_id.to_string();

        if let Some(handle) = self.reader_window {
            if handle
                .update(cx, |view, window, cx| {
                    view.open_reader_tab(&id, &title, Some(page), window, cx);
                    window.activate_window();
                })
                .is_ok()
            {
                self.status = format!("已在阅读窗口打开「{title}」");
                cx.notify();
                return;
            }
            // 窗口被关掉了：换成新开。
            self.reader_window = None;
        }

        if !self.enqueue_reader_tab(ReaderRequest { id, title, page }) {
            return;
        }
        let services = self.fork_services();
        let root_in = self.workspace_root.clone();
        let options = super::frameless_window_options("阅读");
        let opened = cx.open_window(options, move |window, cx| {
            let view = cx.new(|cx| {
                let mut view = WorkspaceView::new(services, window, cx);
                view.chrome = super::ViewChrome::Reader;
                view.is_secondary_window = true;
                // 阅读窗口没有概览与对话：文档页签从空开始，材料页签在
                // `ReaderState.tabs` 里（阅读核心自己那份）。
                view.tabs.clear();
                view.active_tab = 0;
                view
            });
            view.update(cx, |view, cx| {
                // 先按偏好恢复上次开着的书，再把这次点的这本打开/激活。
                let prefs = super::prefs::load(&root_in);
                view.restore_reader_tabs(&prefs.reader_tabs, prefs.reader_active, window, cx);
            });
            view
        });
        cx.spawn(async move |this, cx| {
            let result = opened.await;
            let handle = result.as_ref().ok().copied();
            if this
                .update(cx, |view, cx| view.finish_reader_window(result, cx))
                .is_err()
                && let Some(handle) = handle
            {
                // 发起窗口已关闭，避免留下尚未接收材料的空阅读窗。
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            }
        })
        .detach();
    }

    /// 只有首个请求负责创建窗口，后续请求等同一个句柄。
    pub(super) fn enqueue_reader_tab(&mut self, request: ReaderRequest) -> bool {
        self.pending_reader_tabs.push(request);
        self.pending_reader_tabs.len() == 1
    }

    pub(super) fn finish_reader_window(
        &mut self,
        opened: anyhow::Result<WindowHandle<Self>>,
        cx: &mut Context<Self>,
    ) {
        let requests = std::mem::take(&mut self.pending_reader_tabs);
        let result = opened.and_then(|handle| {
            handle.update(cx, |view, window, cx| {
                for request in &requests {
                    view.open_reader_tab(
                        &request.id,
                        &request.title,
                        Some(request.page),
                        window,
                        cx,
                    );
                }
            })?;
            Ok(handle)
        });
        match result {
            Ok(handle) => {
                self.reader_window = Some(handle);
                if let Some(last) = requests.last() {
                    self.status = format!("已在新窗口打开「{}」", last.title);
                }
            }
            Err(e) => self.status = format!("打开阅读窗口失败：{e}"),
        }
        cx.notify();
    }

    /// 打开一份材料。**阅读在主窗口之外**：这里只把它送进阅读窗口。
    ///
    /// 主窗口的材料页是材料库（树 + 封面墙 + 详情），不渲染正文。
    pub(crate) fn open_material(
        &mut self,
        ix: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.materials.get(ix) else {
            return;
        };
        let id = row.material.id.clone();
        self.open_in_reader_window(&id, None, cx);
    }

    #[allow(dead_code)]
    fn open_material_tab_in_place(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.materials.get(ix) else {
            return;
        };
        let id = row.material.id.clone();
        let title = row.material.title.clone();
        let saved_page = self.saved_page(&id, cx);
        if let Some(pos) = self
            .tabs
            .iter()
            .position(|t| matches!(t.kind, super::TabKind::Material { material_id: None }))
        {
            self.sync_active_tab(cx);
            self.active_tab = pos;
            let tab = &mut self.tabs[pos];
            tab.kind = super::TabKind::Material {
                material_id: Some(id),
            };
            tab.title = title;
            tab.page_index = saved_page;
            self.apply_tab(pos, window, cx);
            self.persist_ui(cx);
            return;
        }
        self.open_tab(
            {
                let mut tab = super::DocTab::new(
                    super::TabKind::Material {
                        material_id: Some(id),
                    },
                    title,
                );
                tab.page_index = saved_page;
                tab
            },
            window,
            cx,
        );
    }

    pub(crate) fn open_plan(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.plans.get(ix) else {
            return;
        };
        // 换计划时删除要重新上膛：上膛状态绝不能跟到另一个计划上。
        self.plan_delete_armed = false;
        let id = row.plan.id.clone();
        let title = row.plan.title.clone();
        if let Some(pos) = self
            .tabs
            .iter()
            .position(|t| matches!(t.kind, super::TabKind::Learning { plan_id: None }))
        {
            self.sync_active_tab(cx);
            self.active_tab = pos;
            let tab = &mut self.tabs[pos];
            tab.kind = super::TabKind::Learning { plan_id: Some(id) };
            tab.title = title;
            self.apply_tab(pos, window, cx);
            self.persist_ui(cx);
            return;
        }
        self.open_tab(
            super::DocTab::new(super::TabKind::Learning { plan_id: Some(id) }, title),
            window,
            cx,
        );
    }

    /// 打开标签；同一个对象只保留一个标签。
    pub(crate) fn open_tab(
        &mut self,
        tab: super::DocTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(ix) = self.tabs.iter().position(|t| t.kind == tab.kind) {
            self.activate_tab(ix, window, cx);
            return;
        }
        self.sync_active_tab(cx);
        self.tabs.push(tab);
        self.active_tab = self.tabs.len() - 1;
        let active = self.active_tab;
        self.reveal_tab(active);
        self.apply_tab(active, window, cx);
        self.persist_ui(cx);
    }

    /// 切到第 `ix` 个标签，先把当前标签的状态收好。
    pub(crate) fn activate_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix >= self.tabs.len() {
            return;
        }
        if ix != self.active_tab {
            self.sync_active_tab(cx);
            self.active_tab = ix;
            self.reveal_tab(ix);
            self.apply_tab(ix, window, cx);
        }
        self.persist_ui(cx);
        cx.notify();
    }

    /// 把第 `ix` 个标签滚进标签栏的可视区。
    ///
    /// 标签一多，新开的那个会生在屏幕外面——用户看不到自己刚开了什么。
    fn reveal_tab(&self, ix: usize) {
        if self
            .tabs
            .get(ix)
            .is_some_and(|t| matches!(t.kind, super::TabKind::Chat { .. }))
        {
            let visible = self.tabs[..ix]
                .iter()
                .filter(|t| matches!(t.kind, super::TabKind::Chat { .. }))
                .count();
            self.tab_scroll
                .scroll_to_item(if self.compact_sessions() { 0 } else { visible });
        }
    }

    /// 把当前文档状态写回它所属的标签。切走/关闭/保存偏好前都要调用。
    pub(crate) fn sync_active_tab(&mut self, cx: &mut Context<Self>) {
        let pane = self.reader_pane.clone();
        let (page_index, requested) = {
            let state = pane.read(cx);
            (state.state.page_index, state.state.requested_page)
        };
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        if let super::TabKind::Material {
            material_id: Some(id),
        } = &tab.kind
        {
            // 与标签页码同一条规则：跳转在飞时不把旧页写进阅读位置。
            if requested.is_none() {
                let id = id.clone();
                self.reader_pane
                    .as_mut(cx)
                    .state
                    .reading_positions
                    .insert(id, page_index);
            }
        }
        match &tab.kind {
            super::TabKind::Knowledge => {
                tab.sub = super::CenterPane::Wiki;
                // 概念草稿属于知识页自己的页签（`knowledge_drafts`），
                // 不再挂在窗口页签上。
            }
            super::TabKind::Material { .. } => {
                // 跳转还在飞行时不要落盘：此刻的 page_index 还是上一页，
                // 落下去就成了「跳转成功但标签记住的是旧页」。用 requested_page 而不是
                // page_loading 更精确——普通滚动触发的补齐加载同样会置 page_loading，
                // 那种情况本来就该照常落盘。
                if requested.is_none() {
                    tab.page_index = page_index;
                }
            }
            super::TabKind::Learning { .. } => tab.plan_sub = self.plan_sub,
            _ => {}
        }
    }

    /// 载入标签对应的文档状态。不负责保存当前标签。
    pub(in crate::app) fn apply_tab(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tabs.get(ix) else {
            return;
        };
        let kind = tab.kind.clone();
        let page_index = tab.page_index;
        let draft = tab.draft.clone();
        let dirty = tab.dirty;
        let plan_sub = tab.plan_sub;
        self.history.overlay = false;
        self.page = kind.page();

        match kind {
            // 进设置页就重新读一次配置：手改过 llm.json 或多窗口保存过，
            // 这里是唯一能回填输入框的时机（回填需要 `&mut Window`）。
            super::TabKind::Settings => self.refresh_model_form(window, cx),
            super::TabKind::Knowledge => {
                self.center = super::CenterPane::Wiki;
                let active = self.knowledge_active.clone();
                if let Some(id) = active {
                    if let Some(row_ix) = self.rows.iter().position(|r| r.concept.id == id) {
                        self.select(row_ix, window, cx);
                        self.restore_knowledge_draft(&id, window, cx);
                        if dirty {
                            if let Some(text) = draft {
                                self.editor
                                    .update(cx, |state, cx| state.set_value(&text, window, cx));
                                self.page_render = None;
                                self.dirty = true;
                            }
                        }
                    } else {
                        self.status = "这个标签指向的概念已不存在".into();
                    }
                }
            }
            super::TabKind::Material { material_id } => {
                self.center = super::CenterPane::Material;
                if self.saved_wiki.is_some() {
                    self.refresh_wiki_library(cx);
                }
                match material_id {
                    Some(id) => {
                        if let Some(mat_ix) =
                            self.materials.iter().position(|m| m.material.id == id)
                        {
                            let pages = self.materials[mat_ix].pages;
                            // 材料文档 = 阅读宿主正在读的那一本。两边一起动，
                            // 否则主窗口的材料标签会"选中了但阅读器里没有书"。
                            self.open_in_reader_state(
                                mat_ix,
                                page_index.min(pages.saturating_sub(1)),
                                cx,
                            );
                            // 恢复「上次看到第几页」也走单入口，否则切回来会落在旧页。
                            let target = page_index.min(pages.saturating_sub(1));
                            let pane = self.reader_pane.clone();
                            let why = pane.update(cx, |pane, cx| {
                                pane.forget_hits();
                                pane.jump_to_page(target, cx)
                            });
                            if let Some(why) = why {
                                self.status = why.into();
                            }
                        } else {
                            self.current_material = None;
                            self.reader_pane.update(cx, |pane, _| {
                                pane.state.tabs.clear();
                                pane.state.reader_pages.clear();
                            });
                            self.status = "这个标签指向的材料已不存在".into();
                        }
                    }
                    None => {
                        self.current_material = None;
                        self.reader_pane.update(cx, |pane, _| {
                            pane.state.tabs.clear();
                            pane.state.reader_pages.clear();
                        });
                    }
                }
            }
            super::TabKind::Learning { plan_id } => {
                self.center = super::CenterPane::Learning;
                self.plan_sub = plan_sub;
                match plan_id {
                    Some(id) => {
                        if let Some(plan_ix) = self.plans.iter().position(|p| p.plan.id == id) {
                            self.open_plan = Some(plan_ix);
                            self.reload_plan_detail(plan_ix, cx);
                        } else {
                            self.open_plan = None;
                            self.status = "这个标签指向的学习计划已不存在".into();
                        }
                    }
                    None => self.open_plan = None,
                }
            }
            super::TabKind::Chat { session_id } => {
                let session_id = session_id.clone();
                self.open_chat(&session_id, window, cx);
            }
        }
    }

    /// `CenterPane` 的内部跳转也要落到正确的标签上。
    pub(crate) fn show_center(
        &mut self,
        center: super::CenterPane,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match center {
            // 知识页只有一个子页（概念）。点它就复用（或新开）知识页签并落到概念。
            //
            // 以前这里有个坑：`Wiki` 走的是 `go_to`，而 `go_to` 只激活已有的
            // 知识页签、再按页签记着的 `sub` 恢复——页签记着别的子页时点了没反应
            // （用户 2026-12-04 报的"点不进去"）。现在统一显式设 sub 与 center。
            super::CenterPane::Wiki => {
                let on_knowledge = matches!(
                    self.tabs.get(self.active_tab).map(|t| &t.kind),
                    Some(super::TabKind::Knowledge)
                );
                if !on_knowledge {
                    self.open_kind(super::TabKind::Knowledge, "知识空间", window, cx);
                }
                self.center = super::CenterPane::Wiki;
                let active = self.active_tab;
                if let Some(tab) = self.tabs.get_mut(active) {
                    tab.sub = super::CenterPane::Wiki;
                }
                self.persist_ui(cx);
                cx.notify();
            }
            super::CenterPane::Material => self.go_to(WorkspacePage::Materials, window, cx),
            super::CenterPane::Learning => self.go_to(WorkspacePage::Learning, window, cx),
            // 「跳到对话区」不等于「开一个新对话」：有就切过去，没有才开。
            super::CenterPane::Chat => self.ensure_chat_tab(window, cx),
        }
    }

    /// 关闭一个标签。概览固定，关不掉。
    pub(crate) fn close_tab_at(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(ix) else {
            return;
        };
        if tab.kind.pinned() {
            return;
        }
        if let super::TabKind::Chat { session_id } = &tab.kind
            && self
                .chat_tabs
                .get(session_id)
                .is_some_and(|chat| chat.reader_pane.read(cx).has_drafts(cx))
        {
            self.status = "对话内有未保存的概念，请先保存".into();
            cx.notify();
            return;
        }
        // 未保存的草稿不能因为点错关闭按钮就消失。先保存，或明确放弃。
        //
        // 知识页的草稿挂在概念页签上（`knowledge_drafts`）：关掉「知识空间」这个
        // 窗口页签会连它们一起丢掉，所以这里也要拦一道。
        let knowledge_drafts = matches!(tab.kind, super::TabKind::Knowledge)
            && (!self.knowledge_drafts.is_empty() || self.dirty);
        if tab.dirty
            || (ix == self.active_tab
                && self.dirty
                && !matches!(tab.kind, super::TabKind::Knowledge))
            || knowledge_drafts
        {
            self.status = "该标签有未保存的修改，保存后再关闭".into();
            cx.notify();
            return;
        }
        self.sync_active_tab(cx);
        let was_active = ix == self.active_tab;
        self.tabs.remove(ix);
        if self.tabs.is_empty() {
            // 阅读窗口没有别的可看：关掉最后一本书就把窗口一起关掉（用户：彻底关闭）。
            if self.is_secondary_window {
                self.active_tab = 0;
                self.persist_ui(cx);
                window.remove_window();
                return;
            }
            // 页签全关了就留空：不自动补一个（对话页签是用户开的，不是系统开的）。
            self.active_tab = 0;
            self.persist_ui(cx);
            cx.notify();
            return;
        } else if was_active {
            self.active_tab = ix.min(self.tabs.len() - 1);
        } else if self.active_tab > ix {
            self.active_tab -= 1;
        }
        if was_active {
            let active = self.active_tab;
            self.apply_tab(active, window, cx);
        }
        self.persist_ui(cx);
        cx.notify();
    }

    /// 拖拽重排。激活标签跟着它自己走，而不是跟着索引。
    pub(crate) fn move_tab(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if from >= self.tabs.len() || to >= self.tabs.len() || from == to {
            return;
        }
        // 概览固定在最左；不允许把别的标签拖到它前面。
        let to = if to == 0 { 1 } else { to };
        if to == from || to >= self.tabs.len() {
            return;
        }
        self.sync_active_tab(cx);
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        if self.active_tab == from {
            self.active_tab = to;
        } else if from < self.active_tab && to >= self.active_tab {
            self.active_tab -= 1;
        } else if from > self.active_tab && to <= self.active_tab {
            self.active_tab += 1;
        }
        self.persist_ui(cx);
        cx.notify();
    }

    pub(super) fn render_shell(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        // 记下这一帧的宽度：页内布局（知识页右栏）要靠它决定收不收。
        // 渲染期只写这一个字段，不 notify——它不是状态变化，是量尺。
        self.viewport_width = window.viewport_size().width.as_f32();
        if !self.narrow_history() {
            self.history.overlay = false;
        }
        let shell_state = self.shell_state.clone();
        let body = if self.focus_mode {
            // 专注模式：只留主工作区。
            self.main_workspace(window, cx)
        } else if self.nav_visible {
            let wants_panel = self.page == WorkspacePage::Materials;
            let column = if wants_panel {
                // 图标轨占掉的 56px 要从这里让出来：外面再包一层能收窄的容器，
                // 否则可拖面板按内容撑，被轨道顶出窗口（`⋯` 菜单按钮跑到 1920 外）。
                div().flex_1().min_w(px(0.)).h_full().child(
                    h_resizable("shell")
                        .with_state(&shell_state)
                        .child(
                            resizable_panel()
                                .size(px(self.nav_width))
                                .size_range(px(180.)..px(320.))
                                .child(self.navigation(cx)),
                        )
                        .child(resizable_panel().child(self.main_workspace(window, cx))),
                )
            } else {
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .child(self.main_workspace(window, cx))
            };
            column.into_any_element()
        } else {
            self.main_workspace(window, cx)
        };

        let mut root = v_flex()
            .size_full()
            .relative()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(self.app_bar(window, cx));

        if self.focus_mode {
            root = root.child(
                h_flex()
                    .w_full()
                    .px_3()
                    .py_1()
                    .justify_between()
                    .border_b_1()
                    .border_color(theme.border)
                    .bg(theme.sidebar)
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted())
                            .child("专注模式"),
                    )
                    .child(
                        super::shell::app_bar::shell_icon_button("focus-exit", "退出专注")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.focus_mode = false;
                                cx.notify();
                            })),
                    ),
            );
        }

        root = root
            .on_action(cx.listener(|this, _: &super::SaveConcept, window, cx| {
                match this.page {
                    WorkspacePage::Knowledge
                        if this.knowledge_active.is_some()
                            && this.knowledge_dialog.is_none()
                            && super::ConceptText::focused(
                                &this.editor,
                                &this.concept_description,
                                &this.concept_english,
                                window,
                                cx,
                            ) =>
                    {
                        this.save_page(cx)
                    }
                    WorkspacePage::Chat
                        if this.chat().is_some_and(|chat| {
                            let pane = chat.reader_pane.read(cx);
                            !chat.reader_collapsed
                                && chat.pane == super::ChatPane::Conversation
                                && pane.state.active_is_concept()
                                && super::ConceptText::focused(
                                    &pane.concept_body,
                                    &pane.concept_description,
                                    &pane.concept_english,
                                    window,
                                    cx,
                                )
                        }) =>
                    {
                        if let Some(pane) = this.chat().map(|chat| chat.reader_pane.clone()) {
                            this.status = match pane.update(cx, |pane, cx| pane.save_concept(cx)) {
                                Ok(version) => format!("已保存 · v{version}"),
                                Err(error) => error,
                            };
                        }
                    }
                    _ => {}
                }
                cx.notify();
            }))
            .on_action(
                cx.listener(|this, _: &super::ToggleCommandPalette, window, cx| {
                    this.toggle_palette(window, cx);
                }),
            )
            .on_action(
                cx.listener(|this, _: &super::ToggleFocusAction, _window, cx| {
                    this.focus_mode = !this.focus_mode;
                    cx.notify();
                }),
            );

        root.child(div().flex_1().min_h(px(0.)).child(body))
            .child(self.status_bar(cx))
            .child(self.command_palette(window, cx))
            .child(self.import_dialog(window, cx))
            // 模型编辑器用视图内覆盖层（视觉上是 modal）：OS 级 dialog 需要窗口根是
            // `Root`，而 ui_tests 的窗口没有，见变更文档 §5.3。
            .child(super::pages::settings::editor_overlay(self, cx))
            .child(super::pages::knowledge::dialog_overlay(self, cx))
            .child(super::folder_picker::render(self, window, cx))
            .child(super::pages::settings::select_overlay(self, cx))
            // 行级菜单也在顶层：挂在行里会被滚动容器裁剪、被后面的行盖住。
            .child(super::pages::knowledge::row_menu_overlay(self, window, cx))
            // 左栏 ＋ 的菜单：同样挂顶层，别被滚动容器裁掉。
            .child(super::pages::knowledge::new_menu_overlay(self, window, cx))
            // 会话行菜单同理：挂在顶层，才不会被导航的滚动容器裁掉。
            .child(super::shell::navigation::session_menu_overlay(
                self, window, cx,
            ))
            // 对话的项目多选菜单：同样挂顶层。
            .child(super::shell::navigation::chat_projects_overlay(
                self, window, cx,
            ))
            // 标签栏菜单同理：浮在最上层，才不会被标签行的横滚裁掉。
            //
            // sink 由**点的是哪条页签条**决定：主窗口与对话内那条共用
            // `tab_menu_open` / `tab_menu_at`，在这里写死 `Main` 的话，
            // 在对话内那条上点「关闭全部」会跑去 `close_all_tabs`——把当前对话
            // 页签一起关掉（用户 2026-12-12：「还是去了新对话，或者是把当前对话给关了」）。
            .child(tabs::tab_menu_overlay(
                self,
                tabs::TabStripMode::MAIN,
                window,
                cx,
            ))
            .into_any_element()
    }

    /// 标签菜单该落到**哪条页签条**上：只有窗口级两条有菜单，所以两种可能。
    ///
    /// 记住它是因为菜单挂在窗口根上做浮层，离被点的位置很远——动作得知道
    /// 自己该动谁的页签列表。对话内那条不再画 `⋯`（`TabStripMode::DOCK.menu`），
    /// 于是上一版为"三条共用"加的那套分派规则连同它的兜底一起消失。
    pub(crate) fn tab_menu_sink(&self) -> tabs::TabSink {
        match &self.tab_menu_sink {
            Some(tabs::TabSink::Reader) => tabs::TabSink::Reader,
            _ if self.is_secondary_window => tabs::TabSink::Reader,
            _ => tabs::TabSink::Main,
        }
    }

    /// 主工作区：标签栏 + 当前页面。
    fn main_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .size_full()
            .min_w_0()
            .child(
                div()
                    .id("workspace-drop")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_hidden()
                    .on_drop(cx.listener(|this, drag: &TabDrag, window, cx| {
                        this.tear_off_tab(drag.0, window, cx);
                    }))
                    .child(self.page_content(window, cx)),
            )
            .into_any_element()
    }

    /// 页面分发。每个分支返回整块内容，页面内部不再关心外壳。
    ///
    /// **一个页签都没有时给默认页**（用户 2026-12-08：全关了就什么都没有）。
    /// 默认是知识空间——它是"我库里有什么"的那一页，不依赖任何一本书或一个会话；
    /// 不自动补一个页签，否则"关掉最后一个"会看起来关不掉。
    fn page_content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.tabs.is_empty() && !self.is_secondary_window {
            return super::pages::knowledge::render(self, cx);
        }
        match self.page {
            WorkspacePage::Knowledge => super::pages::knowledge::render(self, cx),
            WorkspacePage::Materials => super::pages::materials::render(self, cx),
            WorkspacePage::Learning => super::pages::learning::render(self, cx),
            WorkspacePage::Chat => self.chat_view(window, cx),
            WorkspacePage::Settings => super::pages::settings::render(self, cx),
        }
    }
}

/// 外壳各部分对 `WorkspaceView` 的入口。
///
/// 子模块里的函数用 `pub(super)` 暴露，方法本身也只在 `app` 内可见。
impl WorkspaceView {
    pub(super) fn app_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        app_bar::app_bar(self, window, cx)
    }

    pub(super) fn navigation(&self, cx: &mut Context<Self>) -> impl IntoElement {
        navigation::navigation(self, cx)
    }

    pub(in crate::app) fn workspace_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        tabs::workspace_tabs(self, tabs::TabStripMode::MAIN, tabs::TabSink::Main, cx)
    }

    pub(super) fn status_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        status_bar::status_bar(self, cx)
    }

    pub(super) fn command_palette(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        command_palette::render(self, window, cx)
    }

    pub(super) fn import_dialog(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        import_dialog::render(self, window, cx)
    }
}
