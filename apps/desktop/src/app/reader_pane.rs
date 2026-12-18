//! 阅读面板：一个 GPUI 实体，持有那份正在读的书；两个宿主都嵌入它。
//!
//! 为什么必须是实体：阅读的渲染与事件要跨过同步窗口——虚拟列表的项在 **prepaint**
//! 阶段生成、事件回调在渲染**之后**才跑、异步完成（渲染页 / OCR / 翻译 / 进度）更晚。
//! 状态挂在宿主身上时，"这一回调该改哪一份状态"就只能靠调用方记得换进去；
//! 忘了不报错，只让功能静默失效（2026-12-04 之前漏了四次：虚拟列表项、事件回调、
//! 异步完成、右键浮层）。实体之后这条缝不存在了：项闭包天然拿着面板自己的句柄，
//! 异步任务挂在面板上，回调改的一定是同一份状态。
//!
//! 面板**不认识对话**：它对外的唯一出口是 [`Excerpt`]，把 `Excerpt` 变成引用是
//! AI 层的事（`chat_quotes.rs`）。需要宿主动手的事情（开另一本书、引用到对话、
//! 落偏好）一律发 [`ReaderEvent`]，由宿主在面板这一帧之外接住——面板的监听器里
//! 回调宿主会重入同一个借用，那条禁止写在 [`ReaderPane::shell`] 上。

use super::reader_state::{Excerpt, ReaderCapabilities, ReaderHost, ReaderState, ReaderTab};
use super::*;

/// 面板交给宿主的请求。**都是面板做不了的事**：换书要动材料库与文档页签、
/// 引用要动对话、偏好要写 `ui.json`。
///
/// 发出去之后由宿主在**本帧之外**接住（`cx.emit` 是延迟到帧末的），
/// 所以宿主处理它们时可以放心再回来读面板状态。
pub(in crate::app) enum ReaderEvent {
    /// 界面偏好该落盘了（页签 / 折叠 / 页码）。
    PersistPrefs,
    NewRelated(String),
    WikiQuote {
        session: String,
        text: String,
    },
    /// 读到第几页了：宿主的材料文档页签要跟着记（面板不碰页签）。
    ReadingPosition {
        page: u32,
    },
    /// 「引用到对话」：面板只交出一条事实（选中了哪些字、第几页、行框在哪）。
    Quote {
        session: String,
        material_id: String,
        title: String,
        excerpt: Excerpt,
    },
    /// 翻译选区：面板只管显示，模型配置与请求都在宿主那一侧
    /// （读哪一档、有没有配，都是宿主的设置）。
    Translate {
        source: String,
    },
    /// 按选区搜概念：搜索框、结果列表、跳页都在知识页上。
    Lookup {
        query: String,
    },
    /// 命中列表点到了**另一本书**：开材料是宿主的事。
    ///
    /// `status` 是跳转那句话（"跳转到第 7 页 · 第二章 · …"）。跟着事件一起走，
    /// 是因为宿主做完这一跳还会写自己的状态栏：顺序必须与原来一致
    /// （跳转那句话最后说，不被宿主的"跳转到第 N 页"盖掉）。
    OpenMaterial {
        material_id: String,
        page: u32,
        status: Option<String>,
    },
}

/// 点到一条检索命中的结果。**跨层的事实**：同一本就地跳，另一本要宿主动手。
pub(in crate::app) enum HitJump {
    /// 已经处理完（`Some` = 状态栏该说的那句话）。
    Done(Option<String>),
    /// 命中属于另一本书：请宿主打开它。
    OpenMaterial {
        material_id: String,
        page: u32,
        status: String,
    },
}

impl HitJump {
    /// 面板自己的监听器怎么落地这个结果：说完状态栏，再把换书请求发出去。
    pub(in crate::app) fn apply(self, pane: &ReaderPane, cx: &mut Context<ReaderPane>) {
        match self {
            HitJump::Done(status) => {
                if let Some(status) = status {
                    pane.set_status(status, cx);
                }
            }
            HitJump::OpenMaterial {
                material_id,
                page,
                status,
            } => {
                cx.emit(ReaderEvent::OpenMaterial {
                    material_id,
                    page,
                    status: Some(status),
                });
            }
        }
    }
}

pub(crate) struct ReaderPane {
    /// 这份阅读的全部状态。谁持有面板，谁就有一套独立的阅读。
    pub(in crate::app) state: ReaderState,
    /// 反向通道：状态栏文字、进度落库要记的文档页签、失败记录。
    ///
    /// 只在**框架回调**（监听器 / 异步完成）里用——那时宿主没有被借用。
    shell: gpui::WeakEntity<WorkspaceView>,
    /// 页级检索的输入框与命中列表。属于**这一份阅读**：两个宿主各有各的检索。
    pub(in crate::app) material_search: Entity<InputState>,
    pub(in crate::app) hits: Vec<ueberneon_material::BlockHit>,
    pub(in crate::app) active_hit: Option<usize>,
    /// 材料库里有哪些书（id → 页数）。阅读核心不持有材料库，这条快照只回答
    /// "这本还在库里吗 / 几页"，由宿主在 `reload_materials` 时刷新
    /// （`WorkspaceView::sync_reader_library`）。空表 = 还没同步过。
    pub(in crate::app) library: std::collections::HashMap<String, u32>,
    /// 面板自己在窗口里的矩形（prepaint 记下）。
    ///
    /// 右键浮层是面板自己画的，用面板内坐标：窗口坐标 − 这个原点。**夹取也按面板
    /// 自己的大小**——按窗口夹的话，靠窗口底边唤出的菜单会伸到页签条与输入区
    /// 底下，而它们排在面板后面、画得更晚，菜单就被盖住了（用户：「操作栏可能
    /// 被挡住」）。
    pub(in crate::app) pane_bounds:
        std::rc::Rc<std::cell::RefCell<Option<gpui::Bounds<gpui::Pixels>>>>,
    /// 页面缓存与 PDF 打开都落在这个工作区目录下。
    pub(in crate::app) workspace_root: String,
    // ── 概念页签（阅读窗口也能开概念，用户 2026-12-10） ──────────────────
    /// 读正文、写正文要走知识服务。
    pub(in crate::app) knowledge: Arc<dyn ueberneon_knowledge::KnowledgeService>,
    /// 记「在对话里改了概念」用（只有对话宿主的保存才记，见 `save_concept`）。
    pub(in crate::app) store: Arc<ueberneon_storage::Store>,
    /// 公式渲染器：和知识页预览同一套，阅读器里看概念不该比那边差。
    pub(in crate::app) math: Arc<std::sync::Mutex<Box<dyn MathRenderer>>>,
    pub(in crate::app) concept_body: Entity<TextareaState>,
    pub(in crate::app) concept_description: Entity<InputState>,
    /// 现在载入的是哪一页概念（page id）。
    pub(in crate::app) concept_page: Option<String>,
    pub(in crate::app) concept_english: Entity<InputState>,
    concept_loaded: ConceptText,
    comparison: Option<String>,
    wiki_kind: ueberneon_domain::WikiKind,
    pub(in crate::app) project_scope: Vec<String>,
    concept_version: i64,
    concept_scroll: std::collections::HashMap<String, ScrollHandle>,
    concept_drafts: std::collections::HashMap<String, ConceptDraft>,
    /// 预览还是编辑。默认预览：阅读窗口的主角是读。
    pub(in crate::app) concept_edit: bool,
}

impl ReaderPane {
    pub(in crate::app) fn new(
        shell: gpui::WeakEntity<WorkspaceView>,
        host: ReaderHost,
        svc: ueberneon_material::MaterialService,
        knowledge: Arc<dyn ueberneon_knowledge::KnowledgeService>,
        store: Arc<ueberneon_storage::Store>,
        math: Arc<std::sync::Mutex<Box<dyn MathRenderer>>>,
        reading_positions: std::collections::HashMap<String, u32>,
        workspace_root: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let page_jump = cx.new(|cx| InputState::new(window, cx));
        page_jump.update(cx, |state, cx| state.set_placeholder("页码", window, cx));
        // 页码跳转：只接受有效页，越界夹到最后一页。
        cx.subscribe_in(
            &page_jump,
            window,
            |pane, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let raw = pane.state.page_jump.read(cx).value().to_string();
                    match raw.trim().parse::<u32>() {
                        Ok(page) if page > 0 => {
                            if let Some(why) = pane.jump_to_page(page - 1, cx) {
                                pane.set_status(why, cx);
                            }
                            pane.state
                                .page_jump
                                .update(cx, |s, cx| s.set_value("", window, cx));
                        }
                        _ => pane.set_status("页码必须是正整数", cx),
                    }
                }
            },
        )
        .detach();

        let material_search = cx.new(|cx| InputState::new(window, cx));
        // 输入即检索：结果与命中列表都属于这一份阅读。
        cx.subscribe_in(
            &material_search,
            window,
            |pane, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    if let Some(status) = pane.run_material_search(cx) {
                        pane.set_status(status, cx);
                    }
                }
            },
        )
        .detach();

        let concept_body = cx.new(|cx| TextareaState::new(window, cx));
        let concept_description = cx.new(|cx| InputState::new(window, cx));

        let concept_english = cx.new(|cx| InputState::new(window, cx));
        if matches!(host, ReaderHost::Chat(_)) {
            cx.subscribe(&concept_body, |pane, _, event, cx| {
                pane.draft_changed(event, cx)
            })
            .detach();
            for field in [&concept_description, &concept_english] {
                cx.subscribe(field, |pane, _, event, cx| pane.draft_changed(event, cx))
                    .detach();
            }
        }
        Self {
            state: ReaderState::new(host, svc, reading_positions, page_jump),
            shell,
            material_search,
            hits: Vec::new(),
            active_hit: None,
            library: std::collections::HashMap::new(),
            pane_bounds: Default::default(),
            workspace_root,
            knowledge,
            store,
            math,
            concept_body,
            concept_description,
            concept_page: None,
            concept_english,
            concept_loaded: ConceptText::default(),
            comparison: None,
            wiki_kind: Default::default(),
            project_scope: Vec::new(),
            concept_version: 0,
            concept_scroll: Default::default(),
            concept_drafts: Default::default(),
            concept_edit: false,
        }
    }

    // ── 反向通道（只在框架回调里用） ───────────────────────────────────────

    /// 把宿主叫回来做一件**不碰本面板**的事。
    ///
    /// 三条纪律（这条缝踩过重入）：
    /// 1. 只允许在框架回调（监听器 / 异步完成）里调——那时宿主没有被借用；
    ///    从宿主自己的方法里调会重入同一个借用（`RefCell` 直接 panic）。
    /// 2. 回调里**不许**再碰本面板的字段：那同样是重入。所以这条通道只有两个用途：
    ///    **状态栏文字**与**失败记录**（都只改宿主的标量/列表）。
    /// 3. 其他一切需要宿主动手的事（换书、引用、落偏好、翻译、查知识）走
    ///    [`ReaderEvent`]：它延迟到帧末，那时本面板的借用已经放开。
    pub(in crate::app) fn shell<R>(
        &self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut WorkspaceView, &mut Context<WorkspaceView>) -> R,
    ) -> Option<R> {
        self.shell.update(cx, f).ok()
    }

    /// 状态栏那句话。阅读器自己产出的消息都走这里，宿主的 `status` 仍是唯一显示处。
    pub(in crate::app) fn set_status(&self, text: impl Into<String>, cx: &mut Context<Self>) {
        let text = text.into();
        self.shell(cx, |view, cx| {
            view.status = text;
            cx.notify();
        });
    }

    /// 记一条失败（状态栏 + 「活动」页签的失败清单）。
    pub(in crate::app) fn record_failure(
        &self,
        scope: &'static str,
        message: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        let message = message.into();
        self.shell(cx, |view, _| view.record_failure(scope, message));
    }

    /// 让宿主把界面偏好写回 `ui.json`。**延迟**到帧末：那时面板的借用已经放开，
    /// 宿主才读得到页签列表。
    pub(in crate::app) fn persist_prefs(&self, cx: &mut Context<Self>) {
        cx.emit(ReaderEvent::PersistPrefs);
    }

    /// 宿主刷新材料库之后，把"库里有哪些书"同步进来。
    pub(in crate::app) fn set_library(&mut self, library: std::collections::HashMap<String, u32>) {
        self.library = library;
    }

    /// 这个宿主要哪几项。
    ///
    /// `WINDOW` / `DOCK` 仍是**两处宿主差异的唯一声明处**（`reader_state.rs`）；
    /// 这里只是把"哪个宿主用哪张表"收成一处纯函数，免得某处忘了声明。
    pub(in crate::app) fn caps(&self) -> ReaderCapabilities {
        ReaderCapabilities::for_host(&self.state.host)
    }

    /// 现在这本还在材料库里吗。
    pub(in crate::app) fn active_in_library(&self) -> bool {
        self.state
            .active_material_id()
            .is_some_and(|id| self.library.contains_key(id))
    }

    /// 当前这本的页数（库里那份）。阅读核心自己那份在页签上，
    /// 这一份只用来回答"库里还有没有这本书"。
    pub(in crate::app) fn library_pages(&self, material_id: &str) -> Option<u32> {
        self.library.get(material_id).copied()
    }

    // ── 渲染 ────────────────────────────────────────────────────────────────

    // ── 概念页签：整篇 md，一屏滚到底 ───────────────────────────────────────

    /// 换了一条概念就重新读；同一条不重复灌（否则会把没保存的字冲掉）。
    pub(in crate::app) fn refresh_external_concept(
        &mut self,
        project: &str,
        cx: &mut Context<Self>,
    ) {
        if self.concept_page.is_some()
            && !self.concept_dirty(cx)
            && (self.project_scope.is_empty() || self.project_scope.iter().any(|id| id == project))
        {
            self.concept_version = -1;
            cx.notify();
        }
    }

    pub(in crate::app) fn ensure_concept_loaded(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(concept_id) = self.state.active_concept_id().map(str::to_string) else {
            return;
        };
        let page = self
            .knowledge
            .page_in_scope(&concept_id, &self.project_scope)
            .ok()
            .flatten();
        if let Some(previous) = self.concept_page.as_ref() {
            let same = page.as_ref().is_some_and(|p| p.id == *previous);
            if same
                && page
                    .as_ref()
                    .is_some_and(|p| p.version == self.concept_version)
            {
                return;
            }
            if self.concept_dirty(cx) {
                if same {
                    return;
                }
                let text = self.concept_text(cx);
                self.concept_drafts.insert(
                    previous.clone(),
                    ConceptDraft {
                        original: self.concept_loaded.clone(),
                        text,
                        editing: self.concept_edit,
                        mtime: 0,
                    },
                );
            }
        }
        self.concept_page = None;
        let Some(page) = page else { return };
        let (original, text, editing) = if let Some(draft) =
            self.concept_drafts.remove(&page.id).or_else(|| {
                let path = self.draft_path(&page.id).ok()??;
                serde_json::from_slice(&std::fs::read(path).ok()?).ok()
            }) {
            (draft.original, draft.text, draft.editing)
        } else {
            let Ok(text) = ConceptText::read(self.knowledge.as_ref(), &page.id) else {
                return;
            };
            (
                text.clone(),
                text,
                self.concept_edit && self.concept_version == -1,
            )
        };
        text.fill(
            &self.concept_body,
            &self.concept_description,
            &self.concept_english,
            window,
            cx,
        );
        self.concept_loaded = original;
        self.wiki_kind = ueberneon_domain::WikiKind::from_header(&page.page_type);
        self.comparison = None;
        self.concept_page = Some(page.id);
        self.concept_version = page.version;
        self.concept_edit = editing;
    }

    fn draft_path(&self, id: &str) -> anyhow::Result<Option<std::path::PathBuf>> {
        match &self.state.host {
            ReaderHost::Chat(session) => Ok(Some(self.store.chat_draft_path(session, id)?)),
            _ => Ok(None),
        }
    }
    fn draft_changed(&self, event: &InputEvent, cx: &mut Context<Self>) {
        if matches!(event, InputEvent::Change) {
            if let Err(e) = self.persist_chat_draft(cx) {
                self.set_status(format!("暂存草稿失败：{e}"), cx);
            }
            cx.notify();
        }
    }
    fn persist_chat_draft(&self, cx: &App) -> anyhow::Result<()> {
        let Some(id) = self.concept_page.as_deref() else {
            return Ok(());
        };
        let Some(path) = self.draft_path(id)? else {
            return Ok(());
        };
        let text = self.concept_text(cx);
        if text == self.concept_loaded {
            if path.try_exists()? {
                std::fs::remove_file(path)?;
            }
        } else {
            let draft = ConceptDraft {
                original: self.concept_loaded.clone(),
                text,
                editing: true,
                mtime: 0,
            };
            ueberneon_storage::markdown::write_page_atomic(&path, &serde_json::to_string(&draft)?)?;
        }
        Ok(())
    }
    fn concept_text(&self, cx: &App) -> ConceptText {
        ConceptText::capture(
            &self.concept_body,
            &self.concept_description,
            &self.concept_english,
            cx,
        )
    }

    pub(in crate::app) fn has_drafts(&self, cx: &App) -> bool {
        !self.concept_drafts.is_empty() || self.concept_dirty(cx)
    }

    pub(in crate::app) fn tab_has_draft(&self, ix: usize, cx: &App) -> bool {
        let Some(tab) = self
            .state
            .tabs
            .get(ix)
            .filter(|tab| tab.target_kind == "concept")
        else {
            return false;
        };
        self.knowledge
            .pages_for_concept(&tab.material_id)
            .map(|pages| {
                pages.iter().any(|p| {
                    self.concept_drafts.contains_key(&p.id)
                        || (self.concept_page.as_deref() == Some(p.id.as_str())
                            && self.concept_dirty(cx))
                })
            })
            .unwrap_or_else(|_| self.has_drafts(cx))
    }

    pub(in crate::app) fn concept_dirty(&self, cx: &App) -> bool {
        self.concept_page.is_some() && self.concept_text(cx) != self.concept_loaded
    }

    /// 显式保存才更新材料阅读版。发送前的暂存只更新工作副本。
    pub(in crate::app) fn save_concept(&mut self, cx: &mut Context<Self>) -> Result<i64, String> {
        self.write_concept(true, cx)
    }
    pub(in crate::app) fn flush_concept(&mut self, cx: &mut Context<Self>) -> Result<i64, String> {
        self.write_concept(false, cx)
    }
    /// 写盘并刷新基线。返回版本号（调用方去说状态栏那句）。
    ///
    /// **不碰 shell**：宿主可能正好在被借用（测试里就是从宿主更新里调进来的）。
    fn write_concept(&mut self, publish: bool, cx: &mut Context<Self>) -> Result<i64, String> {
        let Some(page_id) = self.concept_page.clone() else {
            return Err("还没载入概念".to_string());
        };
        let active = self.state.active_concept_id().ok_or("请选择要保存的概念")?;
        if !self
            .knowledge
            .page_in_scope(active, &self.project_scope)
            .map_err(|e| e.to_string())?
            .is_some_and(|p| p.id == page_id)
        {
            return Err("概念已切换，请等待页面载入".to_owned());
        }
        let text = self.concept_text(cx);
        let before = self.concept_loaded.for_dialogue();
        let after = text.for_dialogue();
        let version = text
            .save(self.knowledge.as_ref(), &page_id, &self.concept_loaded)
            .map_err(|error| format!("保存失败：{error}"))?;

        let status = if publish {
            ueberneon_domain::ConceptStatus::Saved
        } else {
            ueberneon_domain::ConceptStatus::Editing
        };
        self.knowledge
            .set_concept_status(active, status)
            .map_err(|e| e.to_string())?;
        // **只有对话宿主**才把改动攒给下一轮：知识页 / 独立阅读窗口的修改不送
        // （用户 2026-12-10）。攒的是"改了什么"，所以存前后两份。
        if let ReaderHost::Chat(session) = &self.state.host
            && before != after
        {
            let title = self.state.active_title().unwrap_or("概念").to_string();
            let _ = self
                .store
                .add_session_concept_edit(session, &page_id, &title, &before, &after);
            // 顺便把"这条算这段对话编辑过的"记上：`session_concepts.updated_at`
            // 就是它的编辑时间（打开页签不写这张表，见 `open_concept_in_chat_reader`）。
            // 没有这一行，概念条永远停在他被 agent 建/改的那一刻。
            if let Some(concept_id) = self.state.active_concept_id().map(str::to_string) {
                let _ =
                    self.store
                        .touch_session_concept(session, &concept_id, Some(&page_id), &title);
            }
        }

        self.concept_loaded = text;
        self.comparison = None;
        self.concept_version = version;
        self.persist_chat_draft(cx).map_err(|e| e.to_string())?;
        cx.notify();
        Ok(version)
    }

    fn compare_saved(&self, cx: &App) -> anyhow::Result<String> {
        use ueberneon_knowledge::diff::{DiffKind, lines};
        use ueberneon_storage::markdown::{frontmatter_field, split_frontmatter};
        let page = self
            .store
            .get_page(self.concept_page.as_deref().unwrap_or_default())?
            .ok_or_else(|| anyhow::anyhow!("页面不存在"))?;
        let raw = self.store.saved_markdown(&page)?.unwrap_or_default();
        let (header, body) = split_frontmatter(&raw);
        let field = |key| {
            header
                .and_then(|h| frontmatter_field(h, key))
                .unwrap_or_default()
        };
        let old = ConceptText {
            description: field("description"),
            english: field("english_name"),
            body: body.trim_start_matches('\n').into(),
        };
        let changed: Vec<_> = lines(&old.for_dialogue(), &self.concept_text(cx).for_dialogue())
            .into_iter()
            .filter_map(|line| {
                let prefix = match line.kind {
                    DiffKind::Added => "+",
                    DiffKind::Removed => "−",
                    DiffKind::Equal => return None,
                };
                Some(format!("{prefix} {}", line.text))
            })
            .collect();
        Ok(if changed.is_empty() {
            "与保存版相同".into()
        } else {
            changed.join("\n")
        })
    }

    pub(in crate::app) fn concept_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.ensure_concept_loaded(window, cx);
        let theme = cx.theme().clone();
        let title = self.state.active_title().unwrap_or("概念").to_string();
        if self.concept_page.is_none() {
            return div()
                .p_4()
                .text_color(theme.text_muted())
                .child("暂时无法读取此概念，请检查文件是否存在")
                .into_any_element();
        }
        let summary = self.concept_description.read(cx).value().trim().to_owned();
        let dirty = self.concept_dirty(cx);
        let edit = self.concept_edit;

        let _ = window;
        let body: AnyElement = if let Some(diff) = self.comparison.clone() {
            div()
                .id("wiki-diff")
                .overflow_y_scroll()
                .flex_1()
                .min_h_0()
                .p_4()
                .max_w(rems(45.))
                .mx_auto()
                .w_full()
                .child(diff)
                .into_any_element()
        } else if edit {
            div()
                .max_w(rems(45.))
                .mx_auto()
                .w_full()
                .flex_1()
                .min_h(px(0.))
                .p_2()
                .debug_selector(|| "reader-concept-editor".to_string())
                .child(Textarea::new(&self.concept_body).h_full())
                .into_any_element()
        } else {
            let source =
                super::renderable_body(&self.concept_body.read(cx).value().to_string()).to_string();
            let color = super::color_hex(cx.theme().foreground);
            let (markdown, images, _formulas, _rendered) = {
                let mut renderer = match self.math.lock() {
                    Ok(guard) => guard,
                    Err(poisoned) => poisoned.into_inner(),
                };
                super::markdown_with_formulas(&mut **renderer, &source, &color)
            };
            div()
                .id("reader-concept-scroll")
                .track_scroll(
                    self.concept_scroll
                        .entry(self.concept_page.clone().unwrap_or_default())
                        .or_default(),
                )
                .font_family(theme::READING_FONT)
                .text_size(rems(1.1875))
                .line_height(relative(2.))
                .w_full()
                .max_w(rems(45.))
                .mx_auto()
                .flex_1()
                .min_h(px(0.))
                .overflow_y_scroll()
                .p_4()
                .debug_selector(|| "reader-concept-preview".to_string())
                .child(
                    super::markdown_view(
                        "reader-concept-markdown".to_string(),
                        markdown,
                        Arc::new(images),
                    )
                    .on_link_click(wiki_link::handler(
                        self.shell.clone(),
                        self.concept_page.clone(),
                        match &self.state.host {
                            ReaderHost::Chat(id) => Some(id.clone()),
                            _ => None,
                        },
                    )),
                )
                .into_any_element()
        };

        v_flex()
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .bg(theme.background)
            .child(
                h_flex()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .items_center()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(concept_text::heading(title, &self.concept_english, cx))
                    .when(dirty, |this| {
                        this.child(div().text_xs().text_color(theme.warning).child("未保存"))
                    })
                    .child(
                        h_flex()
                            .ml_auto()
                            .gap_1()
                            .child(
                                Button::new("reader-concept-mode")
                                    .debug_selector(|| "reader-concept-mode".to_string())
                                    .xsmall()
                                    .ghost()
                                    .label(if edit { "预览" } else { "编辑" })
                                    .on_click(cx.listener(|pane, _, _, cx| {
                                        pane.comparison = None;
                                        pane.concept_edit = !pane.concept_edit;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("reader-concept-save")
                                    .debug_selector(|| "reader-concept-save".to_string())
                                    .xsmall()
                                    .label("保存")
                                    .on_click(cx.listener(|pane, _, _, cx| {
                                        let message = match pane.save_concept(cx) {
                                            Ok(version) => format!("已保存 · v{version}"),
                                            Err(error) => error,
                                        };
                                        pane.set_status(message, cx);
                                    })),
                            ),
                    ),
            )
            .when(edit, |el| {
                el.child(
                    h_flex()
                        .gap_1()
                        .items_center()
                        .flex_wrap()
                        .px_3()
                        .py_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.text_muted())
                                .child(format!(
                                    "{} · {}",
                                    self.wiki_kind.label(),
                                    self.wiki_kind.outline()
                                )),
                        )
                        .child(div().flex_1())
                        .when(matches!(self.state.host, ReaderHost::Chat(_)), |el| {
                            el.child(
                                Button::new("wiki-quote")
                                    .xsmall()
                                    .ghost()
                                    .label("引用选段")
                                    .on_click(cx.listener(|pane, _, _, cx| {
                                        let text =
                                            pane.concept_body.read(cx).selected_value().to_string();
                                        if text.trim().is_empty() {
                                            pane.set_status("请先选中正文", cx);
                                            return;
                                        }
                                        if let ReaderHost::Chat(session) = &pane.state.host {
                                            cx.emit(ReaderEvent::WikiQuote {
                                                session: session.clone(),
                                                text: format!(
                                                    "「{}」\n{}",
                                                    pane.state.active_title().unwrap_or("Wiki"),
                                                    text
                                                ),
                                            });
                                        }
                                    })),
                            )
                            .child(
                                Button::new("wiki-related-new")
                                    .xsmall()
                                    .ghost()
                                    .label("＋ 相关页")
                                    .on_click(cx.listener(|pane, _, _, cx| {
                                        if let Some(source) = pane.concept_page.clone() {
                                            cx.emit(ReaderEvent::NewRelated(source))
                                        }
                                    })),
                            )
                        })
                        .child(
                            Button::new("wiki-diff-toggle")
                                .xsmall()
                                .ghost()
                                .label(if self.comparison.is_some() {
                                    "返回编辑"
                                } else {
                                    "看改动"
                                })
                                .on_click(cx.listener(|pane, _, _, cx| {
                                    if pane.comparison.take().is_none() {
                                        match pane.compare_saved(cx) {
                                            Ok(diff) => pane.comparison = Some(diff),
                                            Err(e) => pane.set_status(e.to_string(), cx),
                                        }
                                    }
                                    cx.notify();
                                })),
                        ),
                )
                .child(concept_text::fields(
                    &self.concept_description,
                    &self.concept_english,
                    cx,
                ))
            })
            .when(!edit && !summary.is_empty(), |el| {
                el.child(
                    div()
                        .px_4()
                        .pt_3()
                        .text_sm()
                        .text_color(theme.text_muted())
                        .child(summary),
                )
            })
            .child(body)
            .into_any_element()
    }

    /// 阅读面板本体：工具栏 + 检索条 + 大纲 + 正文 + （独立窗口的）底栏 + 右键浮层。
    ///
    /// 两个宿主调的是**这一个**函数，区别只有构造时声明的 `caps`。
    pub(in crate::app) fn reader_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // 概念页签走另一条渲染：整篇 md，没有页、没有检索条、没有大纲。
        if self.state.active_is_concept() {
            return self.concept_view(window, cx);
        }
        let theme = cx.theme().clone();
        let caps = self.caps();
        // 全靠页签上的信息：阅读核心不回头查材料库。
        let title = self
            .state
            .active_title()
            .unwrap_or("未打开材料")
            .to_string();
        // 「有没有页」也由收口点决定，和正文用同一个判断。
        let is_snapshot = self
            .state
            .active_kind()
            .and_then(|kind| self.state.svc.viewer_kind(kind))
            == Some(ueberneon_material::ViewerKind::Text);
        let blocks = self.state.active_blocks();
        let has_tabs = !self.state.tabs.is_empty();

        let toolbar = self.toolbar(&title, &theme, cx);
        let search = self.material_search_bar(cx);
        let outline = (has_tabs && caps.outline && self.state.reader_outline)
            .then(|| crate::app::pages::materials::outline_panel(self, cx));
        let body = self.material_view(cx);
        let page_bar =
            (caps.page_bar && has_tabs).then(|| self.page_bar(is_snapshot, blocks, &theme, cx));
        let menu = self.selection_menu_overlay(window, cx);

        // 面板自己的矩形：外层铺满面板且不参与排版，内层画布只读边界。
        let pane_bounds = self.pane_bounds.clone();

        v_flex()
            .debug_selector(|| "material-reader-surface".into())
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .relative()
            // 阅读内容铺纸色：页面位图是画在纸上的，四周不该是外壳的夜色。
            .bg(theme.paper())
            .child(
                div().absolute().inset_0().child(
                    canvas(
                        move |bounds, _, _| {
                            *pane_bounds.borrow_mut() = Some(bounds);
                        },
                        |_, _, _, _| {},
                    )
                    .size_full(),
                ),
            )
            .child(toolbar)
            .child(search)
            .child(
                h_flex()
                    .flex_1()
                    .min_h(px(0.))
                    .when_some(outline, |this, panel| this.child(panel))
                    .child(div().flex_1().min_w(px(0.)).h_full().child(body)),
            )
            .when_some(page_bar, |this, bar| this.child(bar))
            .child(menu)
            .into_any_element()
    }

    /// 阅读窗口的底栏：页码、进度、缩放。
    ///
    /// 这三样回答的是"我在哪、看多大"——状态，不是命令。放在面板里而不是窗口壳里，
    /// 是因为它的按钮改的是面板状态：挂在宿主上就成了"宿主按钮改面板"，
    /// 那条路一重入就死。是否画由 `caps.page_bar` 决定（对话内那条不画）。
    fn page_bar(
        &self,
        is_snapshot: bool,
        blocks: i64,
        theme: &gpui_kit::component::Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use gpui_kit::component::{Sizable as _, button::Button};

        let pages = self.state.active_pages();
        let mut bar = h_flex()
            .w_full()
            .h(crate::app::geometry::status_bar_height())
            .flex_none()
            .px_3()
            .gap_2()
            .bg(theme.sidebar)
            .border_t_1()
            .border_color(theme.border)
            .text_xs()
            .text_color(theme.muted_foreground);

        if is_snapshot {
            bar = bar.child(format!("{blocks} 段"));
        } else {
            let progress = if pages == 0 {
                0.0
            } else {
                ((self.state.page_index + 1) as f32 / pages as f32).clamp(0.0, 1.0)
            };
            bar = bar
                .child(
                    Button::new("reader-prev")
                        .xsmall()
                        .outline()
                        .label("◀")
                        .on_click(cx.listener(|pane, _, _, cx| {
                            pane.turn_page(-1, cx);
                            pane.persist_prefs(cx);
                        })),
                )
                .child(format!(
                    "第 {}/{} 页",
                    (self.state.page_index + 1).min(pages),
                    pages
                ))
                .child(
                    Button::new("reader-next")
                        .xsmall()
                        .outline()
                        .label("▶")
                        .on_click(cx.listener(|pane, _, _, cx| {
                            pane.turn_page(1, cx);
                            pane.persist_prefs(cx);
                        })),
                )
                // 进度：一条 2px 的线加一个点。深度不靠文字重复一遍。
                .child(
                    div()
                        .flex_1()
                        .min_w(px(80.))
                        .h(px(2.))
                        .rounded(px(2.))
                        .bg(theme.border)
                        .relative()
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .top_0()
                                .h(px(2.))
                                .rounded(px(2.))
                                .bg(theme.primary)
                                .w(gpui::relative(progress)),
                        ),
                )
                .child(
                    Button::new("reader-zoom-out")
                        .xsmall()
                        .outline()
                        .label("−")
                        .on_click(cx.listener(|pane, _, _, cx| {
                            pane.zoom_by(-0.25, cx);
                        })),
                )
                .child(format!("{:.0}%", self.state.reader_zoom * 100.0))
                .child(
                    Button::new("reader-zoom-in")
                        .xsmall()
                        .outline()
                        .label("+")
                        .on_click(cx.listener(|pane, _, _, cx| {
                            pane.zoom_by(0.25, cx);
                        })),
                );
        }

        bar.into_any_element()
    }

    /// 缩放的显示动作：面板改状态，状态栏那句话由面板自己说。
    fn zoom_by(&mut self, delta: f32, cx: &mut Context<Self>) {
        let zoom = self.set_reader_zoom(delta, cx);
        self.set_status(format!("缩放 {:.0}%", zoom * 100.0), cx);
    }

    /// 打开（或切到）一个材料页签，并落到那一页。
    ///
    /// 宿主调它（材料库双击、citation chip 点回来、对话里点「+」）：只改面板状态，
    /// 不碰宿主——所以从宿主方法里调是安全的。
    pub(in crate::app) fn open_tab(&mut self, tab: ReaderTab, page: u32) {
        // **不清命中列表**：证据跳转与命中列表常常就是从这张列表点进来的，
        // 清掉会让它在用户眼前消失（旧世界同一条判据）。
        self.state.open(tab, page);
    }

    /// 换书 / 关页签时，命中列表属于上一本，必须一起清。
    pub(in crate::app) fn forget_hits(&mut self) {
        self.hits.clear();
        self.active_hit = None;
    }

    /// 关掉一个页签。返回 `true` = 关掉的是最后一个（宿主该收起了）。
    pub(in crate::app) fn close_tab(&mut self, ix: usize) -> bool {
        let closing_active = ix == self.state.active;
        let last = self.state.close(ix);
        if closing_active {
            // 命中列表属于刚才那本书，跟着一起走。
            self.forget_hits();
        }
        last
    }
}

impl gpui::EventEmitter<ReaderEvent> for ReaderPane {}

impl gpui::Render for ReaderPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.reader_view(window, cx)
    }
}
