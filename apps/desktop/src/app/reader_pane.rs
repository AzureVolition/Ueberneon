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
    /// 读到第几页了：宿主的材料文档页签要跟着记（面板不碰页签）。
    ReadingPosition { page: u32 },
    /// 「引用到对话」：面板只交出一条事实（选中了哪些字、第几页、行框在哪）。
    Quote {
        session: String,
        material_id: String,
        title: String,
        excerpt: Excerpt,
    },
    /// 翻译选区：面板只管显示，模型配置与请求都在宿主那一侧
    /// （读哪一档、有没有配，都是宿主的设置）。
    Translate { source: String },
    /// 按选区搜概念：搜索框、结果列表、跳页都在知识页上。
    Lookup { query: String },
    /// 「问 Agent」：把选中的那段填进对话输入框，发不发由人按回车决定。
    Ask { source: String },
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
}

impl ReaderPane {
    pub(in crate::app) fn new(
        shell: gpui::WeakEntity<WorkspaceView>,
        host: ReaderHost,
        svc: ueberneon_material::MaterialService,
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

        Self {
            state: ReaderState::new(host, svc, reading_positions, page_jump),
            shell,
            material_search,
            hits: Vec::new(),
            active_hit: None,
            library: std::collections::HashMap::new(),
            pane_bounds: Default::default(),
            workspace_root,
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

    /// 阅读面板本体：工具栏 + 检索条 + 大纲 + 正文 + （独立窗口的）底栏 + 右键浮层。
    ///
    /// 两个宿主调的是**这一个**函数，区别只有构造时声明的 `caps`。
    pub(in crate::app) fn reader_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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

        // 面板自己的矩形：零尺寸画布只读 `bounds`（不影响布局）。
        let pane_bounds = self.pane_bounds.clone();

        v_flex()
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .relative()
            // 阅读内容铺纸色：页面位图是画在纸上的，四周不该是外壳的夜色。
            .bg(theme.paper())
            .child(canvas(
                move |bounds, _, _| {
                    *pane_bounds.borrow_mut() = Some(bounds);
                },
                |_, _, _, _| {},
            ))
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
