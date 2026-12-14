//! 一份正在读的书：页签、页码、选区、几何与渲染缓存。
//!
//! 这一层是**阅读核心**，不认识对话，也不认识材料库（页签自带标题与页数）。
//! 两个宿主各持一份：独立阅读窗口一份，每个对话各一份
//! （`docs/changes/2026-12-04-chat-reader-dock.md` §4.1）。
//!
//! 这里的字段原样从 `WorkspaceView` 搬过来（S1 是纯搬家，行为不变）；
//! 谁拥有 `ReaderState`，谁就有一套独立的阅读。

use super::reader;
use super::*;

/// 阅读核心交给外部的**唯一**事实：选中了哪些字、在第几页、行框在哪。
///
/// 它不认识"引用"、不认识"对话"——把这段变成引用是 AI 层的事
/// （`apps/desktop/src/app/chat_quotes.rs`）。
#[derive(Clone)]
pub(crate) struct Excerpt {
    pub text: String,
    /// 1 起。
    pub page: u32,
    /// 页面 pt 的行框（原点左上），与 `MaterialSpan.rects` 同一单位。
    pub rects: Vec<ueberneon_material::Rect>,
}

/// 一个材料页签。只带**展示与定位**需要的东西，不挂在材料库上：
/// 阅读核心不持有 `Vec<MaterialRow>`，于是对话宿主也不必先有一份材料库。
impl ReaderTab {
    /// 从材料库的一行建页签。**四处构造点共用这一份**——以前同一个六字段字面量
    /// 抄了四遍（`open_in_reader_state` / 对话里开材料 / 恢复页签 / 阅读窗口开页签），
    /// 加一个字段要改四处。
    pub(in crate::app) fn from_row(row: &MaterialRow) -> Self {
        Self {
            material_id: row.material.id.clone(),
            target_kind: "material".to_string(),
            title: row.material.title.clone(),
            pages: row.pages,
            kind: row.material.material_type.clone(),
            blocks: row.blocks,
        }
    }
}

#[derive(Clone)]
pub(crate) struct ReaderTab {
    /// 页签指向的东西的 id：材料 id，或概念 id（看 `target_kind`）。
    pub material_id: String,
    /// `material` 或 `concept`。概念页签只给"一整个 md"，没有页、没有块。
    pub target_kind: String,
    pub title: String,
    /// 页数。**存在页签上**，于是阅读核心不依赖材料库：库没刷新、材料刚在别处
    /// 导入、甚至行已不在列表里，翻页与跳转都还知道这本书几页。
    pub pages: u32,
    /// 材料类型（`pdf` / `html` …）。同样存在页签上：阅读核心靠它选 viewer，
    /// 不必回头查材料库。
    pub kind: String,
    /// 段落数，只给工具栏那个计数用。
    pub blocks: i64,
}

impl ReaderTab {
    /// 一个概念页签：整篇 md 一屏滚到底，没有页。
    pub(in crate::app) fn concept(concept_id: &str, title: &str) -> Self {
        Self {
            material_id: concept_id.to_string(),
            target_kind: "concept".to_string(),
            title: title.to_string(),
            pages: 0,
            kind: "concept".to_string(),
            blocks: 0,
        }
    }

    pub(in crate::app) fn is_concept(&self) -> bool {
        self.target_kind == "concept"
    }
}

pub(crate) struct ReaderState {
    /// 这份状态归谁。异步回调（渲染页、写进度、OCR）靠它找回自己的宿主：
    /// 换进 `self.reader` 只是同步期间的临时状态，异步回调跑的时候早就换回去了。
    pub(crate) host: ReaderHost,
    /// 页签，按显示顺序。**阅读核心自己的页签**，与窗口的文档页签无关。
    pub(crate) tabs: Vec<ReaderTab>,
    /// 当前激活的页签下标。`tabs` 为空时不使用。
    pub(crate) active: usize,
    /// 材料服务（`Clone`：内部是 `Arc<Store>` + 解析器），翻页、读块、读章节都走它。
    /// 暂时只有构造时赋值：S2 起由 `ReaderState` 自己翻页、读块。
    #[allow(dead_code)]
    pub(crate) svc: ueberneon_material::MaterialService,
    /// 现在看到第几页（0 起）。**只由虚拟列表回调写入**：它表示「实际可见的范围」，
    /// 不表示「想去哪一页」。跳转不写这个字段，走 `jump_to_page`。
    pub(crate) page_index: u32,
    pub(crate) pdf_error: Option<String>,
    /// True while the page window is being rendered off the UI thread.
    pub(crate) page_loading: bool,
    /// Monotonic counter used to discard results of superseded page loads.
    pub(crate) page_load_gen: u64,
    pub(crate) page_task: Option<gpui::Task<()>>,

    /// Pages currently loaded in the reader (previous / current / next).
    pub(crate) reader_pages: Vec<reader::RenderedPage>,
    /// 这组页面属于哪份材料。翻到另一份材料时不能复用页码相同的旧页。
    pub(crate) reader_pages_material: Option<String>,
    /// 网页快照的段落（材料页阅读用）：属于哪份材料、按原文顺序。
    /// 缓存是因为渲染每帧都会跑到；换材料时才重查一次。
    pub(crate) snapshot_blocks: Vec<ueberneon_domain::MaterialBlock>,
    pub(crate) snapshot_blocks_material: Option<String>,
    /// 快照里被点中的那一段（高亮它，用来在长页面上找位置）。
    pub(crate) snapshot_focus: Option<String>,
    /// 当前材料的目录（章节或 PDF 书签）。
    pub(crate) outline: Vec<OutlineEntry>,
    /// 每份材料的大纲折叠节点（按标题记），随偏好持久化。
    /// 用户**亲手点过**的折叠选择：标题 → 是否折叠。默认值不存这里（默认每次现算）。
    pub(crate) outline_overrides:
        std::collections::HashMap<String, std::collections::HashMap<String, bool>>,
    /// 全书页面尺寸（点）。连续滚动用它在未加载页上占位。
    pub(crate) reader_metrics: Vec<(f32, f32)>,
    pub(crate) reader_metrics_material: Option<String>,
    /// 正在加载的范围，避免滚动事件重复提交同一个请求。
    pub(crate) reader_loading_range: Option<(u32, u32)>,
    /// 缩放前记录的「顶部页 + 页内比例」，加载完成后据此恢复视口。
    pub(crate) pending_zoom_anchor: Option<(u32, f32)>,
    /// 上一次**请求**跳到的页（0 起）。它有两个用途，且只有两个：
    /// 1. `turn_page` 以它为基准，否则连击时每一击都从旧可见页算起，只前进一页；
    /// 2. 飞行期抑制把旧页落盘（标签页码 / 阅读位置）。
    ///
    /// **完成分支不得读它**——跳转完成时用的是闭包捕获的 `scroll_to`。读了就又回到
    /// 「页码瞬跳又回退」那个形状。
    pub(crate) requested_page: Option<u32>,
    /// 阅读器滚动句柄：加载完成后把当前页对齐到窗口中间，而不是从上一页顶部开始。
    pub(crate) reader_scroll: gpui_kit::component::VirtualListScrollHandle,
    /// 大纲那份滚动句柄。自己持有一份，才能读 `bounds` / `max_offset` 判断「到底能不能滚」。
    pub(crate) outline_scroll: gpui_kit::component::VirtualListScrollHandle,
    /// 首帧还不知道阅读区宽度；用它避免重复调度测量后的重绘。
    pub(crate) reader_width_pending: bool,
    /// 用过的页位图句柄（page → Arc<Image>），按页号保留最近一批。
    ///
    /// GPUI 的资产缓存只进不出：`Image::from_bytes` 的内容哈希是 key，解压后的
    /// `Arc<RenderImage>` 一旦进去就再没人挪走。所以要自己攥着句柄、主动还。
    pub(crate) reader_page_images:
        std::collections::HashMap<u32, std::sync::Arc<gpui_kit::RenderImage>>,
    /// 列表项尺寸（每页一条）。**每帧重建它是白做的**：5405 页那本书是 40KB 分配 +
    /// 40KB 深比较 × 60fps。只在 (总页数, 阅读区宽度, 缩放) 变化时重算。
    pub(crate) reader_item_sizes: Option<(
        (usize, u32, u32),
        std::rc::Rc<Vec<gpui_kit::Size<gpui_kit::Pixels>>>,
    )>,
    /// 每份材料上次读到的页，跨重启保留。
    pub(crate) reading_positions: std::collections::HashMap<String, u32>,
    /// 上次写库的进度，用来避免同值重复写。
    pub(crate) progress_last: std::collections::HashMap<String, (u32, f32, f32)>,
    /// 同一份材料的 PDF 只打开一次。
    pub(crate) pdf_cache: reader::PdfCache,
    /// 已解码页面位图的小缓存，减少 PNG 反复解码。
    /// Live selection, spanning any of the loaded pages.
    pub(crate) selection: Option<Selection>,
    /// 滚动停止后落进度的防抖任务：每来一次滚动就换掉旧的（旧任务被丢弃即取消）。
    pub(crate) progress_task: Option<gpui::Task<()>>,
    /// 停手后补高清的定时器（200ms）。与 `progress_task`（700ms）并列，互不顶掉。
    pub(crate) reader_highres_task: Option<gpui::Task<()>>,
    /// 已经低清上屏、还欠一个高清档的页 → 高清档的渲染比例。
    pub(crate) reader_pending_highres: std::collections::HashMap<u32, f32>,
    /// 右键唤出的选区操作栏：窗口坐标（`None` = 收着）。
    pub(crate) selection_menu: Option<gpui::Point<gpui::Pixels>>,
    /// 唤出菜单以来累计滚了多少像素。累计到 `MENU_SCROLL_CLOSE_PX` 才收菜单——
    /// 触摸板两指轻点右键会带出几像素的抖动，按"一滚就收"会把菜单刚画出来
    /// 就自己关掉。累加事件 delta 而不是读 `reader_scroll.offset()`：那个偏移
    /// 在虚拟列表下是内容坐标，实测能读到 -431151 这种值。
    pub(crate) selection_menu_scroll: f32,
    /// 唤出菜单的时刻。刚开出来的 150ms 内不响应"关掉"——有些输入法/触摸板
    /// 会在右键的同一串事件里补一个左键按下，那个事件会打到挡板上。
    pub(crate) selection_menu_opened_at: Option<std::time::Instant>,
    /// Drag anchor, set on mouse-down.
    pub(crate) sel_anchor: Option<Pos>,
    /// 锚点所在层：拖动 / Shift 扩展只在同一层里发生（跨层冻结）。
    pub(crate) sel_layer: Option<ueberneon_pdf::layout::Layer>,
    /// 鼠标移动要不要扩展选区。多击（选句）之后不放扩展——与浏览器一致，
    /// 要扩展就 Shift+点。拖动与 Shift 都会把它置真。
    pub(crate) sel_dragging: bool,
    /// Layout bounds of each loaded page, captured during prepaint so mouse
    /// handlers can convert window coordinates into page-local ones.
    pub(crate) page_bounds:
        std::rc::Rc<std::cell::RefCell<std::collections::HashMap<u32, gpui::Bounds<gpui::Pixels>>>>,
    /// Text of the current selection, cached for the toolbar and the Agent.
    pub(crate) selection_text: String,

    /// LaTeX recognized from the current selection, if the user asked for it.
    pub(crate) formula_latex: Option<String>,
    /// True while an OCR request is in flight.
    pub(crate) recognizing: bool,
    pub(crate) ocr_task: Option<gpui::Task<()>>,
    /// Line bands of that hit on its page, painted under the selection.
    pub(crate) hit_highlight: Option<HitHighlight>,
    /// 阅读器选区翻译：结果（原文 / 译文 / 目标语言）、在途标记与任务句柄。
    pub(crate) translation: Option<Translation>,
    pub(crate) translating: bool,
    pub(crate) translate_task: Option<gpui::Task<()>>,
    // ── Reader ──
    /// 左侧章节大纲。**默认收起**（2026-12-04 用户：两个窗口都默认关）。
    /// 读正文是主任务，目录是用得着再展开的工具。
    pub(crate) reader_outline: bool,
    /// 页面渲染缩放。范围 1.0–2.5。
    pub(crate) reader_zoom: f32,
    /// 页码跳转输入。
    pub(crate) page_jump: Entity<InputState>,
}

impl ReaderState {
    /// `page_jump` 的构造要 `Window`，由宿主建好传进来。
    pub(crate) fn new(
        host: ReaderHost,
        svc: ueberneon_material::MaterialService,
        reading_positions: std::collections::HashMap<String, u32>,
        page_jump: Entity<InputState>,
    ) -> Self {
        Self {
            host,
            tabs: Vec::new(),
            active: 0,
            svc,
            reading_positions,
            page_jump,
            page_index: 0,
            pdf_error: None,
            page_loading: false,
            page_load_gen: 0,
            page_task: None,
            reader_pages: Vec::new(),
            reader_pages_material: None,
            snapshot_blocks: Vec::new(),
            snapshot_blocks_material: None,
            snapshot_focus: None,
            outline: Vec::new(),
            // 大纲折叠**不跨会话保存**：重开就是「当前页那一支展开、其余折叠」。
            outline_overrides: std::collections::HashMap::new(),
            reader_metrics: Vec::new(),
            reader_metrics_material: None,
            reader_loading_range: None,
            pending_zoom_anchor: None,
            requested_page: None,
            reader_scroll: gpui_kit::component::VirtualListScrollHandle::new(),
            outline_scroll: gpui_kit::component::VirtualListScrollHandle::new(),
            reader_width_pending: false,
            reader_page_images: std::collections::HashMap::new(),
            reader_item_sizes: None,
            progress_last: std::collections::HashMap::new(),
            pdf_cache: reader::PdfCache::default(),
            selection: None,
            progress_task: None,
            reader_highres_task: None,
            reader_pending_highres: std::collections::HashMap::new(),
            selection_menu: None,
            selection_menu_scroll: 0.0,
            selection_menu_opened_at: None,
            sel_anchor: None,
            sel_layer: None,
            sel_dragging: false,
            page_bounds: Default::default(),
            selection_text: String::new(),
            formula_latex: None,
            recognizing: false,
            ocr_task: None,
            hit_highlight: None,
            translation: None,
            translating: false,
            translate_task: None,
            reader_outline: false,
            reader_zoom: 1.5,
        }
    }
}

/// 一个宿主"要哪几项"。**两处阅读能力不对等的唯一声明处**。
///
/// 只决定入口可见性；标注的领域层（表、工具、权限）与它无关，谁都不许把两件事
/// 混在一起。`annotate` 这次不实现任何东西——留格子是为了让"将来只在独立窗口"
/// 这句话在代码里有落点（`docs/changes/2026-12-04-chat-reader-dock.md` §9.1）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ReaderCapabilities {
    /// 大纲侧栏。
    pub outline: bool,
    /// 页级检索条。
    pub search: bool,
    /// PDF 标注（本次不实现）。
    pub annotate: bool,
    /// 右键菜单里的「引用到对话」。
    pub quote: bool,
    /// 页码 / 进度 / 缩放那条底栏。
    pub page_bar: bool,
}

impl ReaderCapabilities {
    /// 独立窗口：读长书，能对着书做标注，但不跟模型说话。
    pub(crate) const WINDOW: Self = Self {
        outline: true,
        search: true,
        annotate: true,
        quote: false,
        page_bar: true,
    };
    /// 对话内：边读边问，宽度让给对话，所以没有详情与标注。
    pub(crate) const DOCK: Self = Self {
        outline: true,
        search: true,
        annotate: false,
        quote: true,
        page_bar: false,
    };
}

impl ReaderCapabilities {
    /// 宿主 → 能力表。**唯一的映射**：谁要哪几项只在这里决定。
    ///
    /// 两个常量仍然是声明的**唯一处**；这个函数只是把"哪个宿主用哪张表"
    /// 收成一个纯函数，于是没有哪一处能"忘了声明"。
    pub(crate) fn for_host(host: &ReaderHost) -> Self {
        match host {
            ReaderHost::Window => Self::WINDOW,
            ReaderHost::Chat(_) => Self::DOCK,
        }
    }
}

impl ReaderState {
    /// 当前这本材料在材料库里的那一行。
    ///
    /// 阅读核心不拥有材料库（对话宿主不需要它），所以页签只记 id，
    /// 标题/页数在页签上，行数据由调用方给。
    pub(crate) fn active_row<'a>(&self, materials: &'a [MaterialRow]) -> Option<&'a MaterialRow> {
        let id = self.active_material_id()?;
        materials.iter().find(|row| row.material.id == id)
    }

    pub(crate) fn active_material_id(&self) -> Option<&str> {
        self.tabs
            .get(self.active)
            .map(|tab| tab.material_id.as_str())
    }

    /// 当前这本的页数（来自页签，不查库）。
    pub(crate) fn active_pages(&self) -> u32 {
        self.tabs.get(self.active).map(|tab| tab.pages).unwrap_or(0)
    }

    /// 选区 → 纯事实。没有选区、或所在页没加载时返回 `None`。
    pub(crate) fn selection_excerpt(&self) -> Option<Excerpt> {
        let text = self.selection_text.trim().to_string();
        if text.is_empty() {
            return None;
        }
        let selection = self.selection.as_ref()?;
        let page = self
            .reader_pages
            .iter()
            .find(|page| page.index == self.page_index)?;
        let rects = crate::reader::selection_rects(page, selection)
            .into_iter()
            .map(|(x, y, width, height)| ueberneon_material::Rect {
                x,
                y,
                width,
                height,
            })
            .collect();
        Some(Excerpt {
            text,
            page: self.page_index + 1,
            rects,
        })
    }

    /// 宿主标签，用于派生元素 id。
    ///
    /// 虚拟列表按 `(entity, id)` 复用元素状态；同一个窗口里两套阅读状态用同一个
    /// id，会互相复用上一套的布局记录（尺寸、偏移）。所以 id 必须带宿主。
    pub(crate) fn host_tag(&self) -> String {
        match &self.host {
            ReaderHost::Window => "win".into(),
            ReaderHost::Chat(session) => {
                let tail: String = session
                    .chars()
                    .rev()
                    .take(8)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect();
                format!("chat-{tail}")
            }
        }
    }

    /// 当前这本的标题（来自页签，不查库）。
    pub(crate) fn active_title(&self) -> Option<&str> {
        self.tabs.get(self.active).map(|tab| tab.title.as_str())
    }

    /// 现在打开的是不是概念（不是材料）。
    pub(crate) fn active_is_concept(&self) -> bool {
        self.tabs
            .get(self.active)
            .is_some_and(|tab| tab.is_concept())
    }

    /// 当前概念的 id（不是概念就 `None`）。
    pub(crate) fn active_concept_id(&self) -> Option<&str> {
        self.tabs
            .get(self.active)
            .filter(|tab| tab.is_concept())
            .map(|tab| tab.material_id.as_str())
    }

    /// 当前这本的材料类型（来自页签，不查库）。
    pub(crate) fn active_kind(&self) -> Option<&str> {
        self.tabs.get(self.active).map(|tab| tab.kind.as_str())
    }

    /// 当前这本的段落数。
    pub(crate) fn active_blocks(&self) -> i64 {
        self.tabs
            .get(self.active)
            .map(|tab| tab.blocks)
            .unwrap_or(0)
    }

    pub(crate) fn tab_ids(&self) -> Vec<String> {
        self.tabs
            .iter()
            .map(|tab| tab.material_id.clone())
            .collect()
    }

    /// 打开（或切到）一个材料页签。返回值 = 这是不是新开的一个。
    pub(crate) fn open(&mut self, tab: ReaderTab, page: u32) -> bool {
        debug_assert!(!tab.material_id.is_empty());
        if let Some(ix) = self
            .tabs
            .iter()
            .position(|t| t.material_id == tab.material_id)
        {
            if self.active_material_id() != Some(tab.material_id.as_str()) {
                self.forget_derived();
            }
            self.active = ix;
            self.page_index = page;
            return false;
        }
        self.forget_derived();
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
        self.page_index = page;
        true
    }

    pub(crate) fn activate(&mut self, ix: usize, page: u32) {
        if ix >= self.tabs.len() {
            return;
        }
        if ix != self.active {
            self.forget_derived();
        }
        self.active = ix;
        self.page_index = page;
    }

    /// 换书：派生数据必须一起清。
    ///
    /// 页面尺寸、已渲染页、位图句柄、列表项尺寸、滚动位置描述的**都是上一本书**。
    /// 留着它们，列表就按旧书的坐标布局、跳转却按新书的页号算——视口会停在
    /// 一个"没有位图"的页上（画出来是深色底，看起来就是黑屏）。
    ///
    /// 这条以前只写在 `load_page_range` 里（比 `reader_metrics_material`），
    /// 于是"换页签"这条路上没人清。放在这里，两个入口都覆盖到。
    pub(crate) fn forget_derived(&mut self) {
        self.reader_metrics.clear();
        self.reader_metrics_material = None;
        self.reader_item_sizes = None;
        self.reader_pages.clear();
        self.reader_pages_material = None;
        self.reader_page_images.clear();
        self.reader_pending_highres.clear();
        self.reader_loading_range = None;
        self.requested_page = None;
        self.pending_zoom_anchor = None;
        self.pdf_error = None;
        self.selection = None;
        self.selection_text.clear();
        self.hit_highlight = None;
    }

    /// 关掉一个页签。返回 `true` = 关掉的是最后一个（宿主该收起了）。
    pub(crate) fn close(&mut self, ix: usize) -> bool {
        if ix >= self.tabs.len() {
            return self.tabs.is_empty();
        }
        self.tabs.remove(ix);
        if self.active >= self.tabs.len() {
            self.active = self.tabs.len().saturating_sub(1);
        }
        self.tabs.is_empty()
    }

    /// 关掉**材料**页签，保留概念页签（`keep = None` 就是关掉所有材料）。
    ///
    /// 材料页签条上点的「关闭其他 / 关闭全部」只能动它自己看得见的东西：
    /// 概念页签不在那条上，就不该被一个看不见的动作删掉（用户 2026-12-12）。
    pub(crate) fn close_material_tabs(&mut self, keep: Option<&str>) {
        let active_id = self
            .tabs
            .get(self.active)
            .map(|tab| tab.material_id.clone());
        self.tabs.retain(|tab| {
            tab.is_concept() || keep.is_some_and(|id| tab.material_id.as_str() == id)
        });
        // 关掉的可能正是当前这一条：按 id 找回它落在哪，找不到就落到第一个。
        self.active = active_id
            .and_then(|id| self.tabs.iter().position(|tab| tab.material_id == id))
            .unwrap_or(0);
    }

    /// 页签展示数据。页签栏只认 `TabView`，两种宿主都从这里取。
    pub(crate) fn tab_views(&self) -> Vec<crate::app::shell::tabs::TabView> {
        self.tabs
            .iter()
            .map(|tab| crate::app::shell::tabs::TabView {
                title: tab.title.clone(),
                pinned: false,
                concept: tab.is_concept(),
            })
            .collect()
    }
}

/// 这份阅读归哪个宿主。
///
/// 只用来生成元素 id 与决定「引用到对话」往哪儿送：状态本身在 `ReaderPane` 里，
/// 一个宿主一个面板，谁也不抢谁的 `page_index`。
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum ReaderHost {
    /// 独立阅读窗口（这个窗口自己的面板）。
    Window,
    /// 某个对话的阅读器。
    Chat(String),
}

impl WorkspaceView {
    /// 这个窗口是阅读宿主吗（独立阅读窗口）。
    ///
    /// 与能力表分开：能力表回答"要哪几项"（面板构造时声明），这个回答"我在哪种壳里"。
    pub(in crate::app) fn in_reader_window(&self) -> bool {
        self.chrome == ViewChrome::Reader
    }

    /// 窗口宿主的阅读面板。
    pub(in crate::app) fn reader_pane(&self) -> &Entity<crate::app::reader_pane::ReaderPane> {
        &self.reader_pane
    }

    /// 把"当前材料"同时写进材料库选中项与阅读宿主。
    ///
    /// 分成两份之后，"材料库选中谁"和"阅读器在读哪本"是两个问题；但凡是
    /// **材料文档**（标签 / 导入完成 / 证据跳转）引起的切换，两者必须一起动，
    /// 否则会出现"选中了但阅读器里没有书"。
    pub(crate) fn open_in_reader_state(&mut self, ix: usize, page: u32, cx: &mut Context<Self>) {
        let Some(row) = self.materials.get(ix) else {
            return;
        };
        let tab = ReaderTab::from_row(row);
        self.current_material = Some(ix);
        self.reader_pane
            .update(cx, |pane, _| pane.open_tab(tab, page));
    }
}

#[cfg(test)]
impl WorkspaceView {
    /// 测试用：把材料库第 `ix` 份放进阅读宿主。
    ///
    /// 以前测试直接写 `view.current_material = Some(ix)`——那是"阅读器当前材料"
    /// 与"材料库选中项"共用一个字段的年代。分成两份之后，测试要明确表达的是
    /// "阅读宿主打开了这一份"，所以走这个助手（它顺手也设库选中项，保持旧断言可用）。
    pub(crate) fn test_open_reader_material(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.test_open_reader_material_at(ix, 0, cx);
    }

    pub(crate) fn test_open_reader_material_at(
        &mut self,
        ix: usize,
        page: u32,
        cx: &mut Context<Self>,
    ) {
        self.open_in_reader_state(ix, page, cx);
    }

    /// 测试用：阅读宿主关掉所有书（材料库选中项也清掉）。
    pub(crate) fn test_close_reader(&mut self, cx: &mut Context<Self>) {
        self.reader_pane.update(cx, |pane, _| {
            pane.state.tabs.clear();
            pane.state.active = 0;
        });
        self.current_material = None;
    }

    /// 测试驱动面板动作。
    ///
    /// 这些是**一行转发**，不是第二份实现：阅读的动作只有面板上那一份，
    /// 这里只是让测试不必每次写 `pane.update(cx, ..)`——面板自己拿到 `cx` 时
    /// 走的是同一个方法。
    pub(crate) fn begin_selection(
        &mut self,
        page: u32,
        x: f32,
        y: f32,
        shift: bool,
        click_count: usize,
        cx: &mut Context<Self>,
    ) {
        let pane = self.reader_pane.clone();
        pane.update(cx, |pane, cx| {
            pane.begin_selection(page, x, y, shift, click_count, cx)
        });
    }

    pub(crate) fn extend_selection(&mut self, page: u32, x: f32, y: f32, cx: &mut Context<Self>) {
        let pane = self.reader_pane.clone();
        pane.update(cx, |pane, cx| pane.extend_selection(page, x, y, cx));
    }

    pub(crate) fn finish_selection(&mut self, cx: &mut Context<Self>) {
        let pane = self.reader_pane.clone();
        pane.update(cx, |pane, cx| pane.finish_selection(cx));
    }

    pub(crate) fn open_selection_menu(
        &mut self,
        page: u32,
        x: f32,
        y: f32,
        at: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        let pane = self.reader_pane.clone();
        pane.update(cx, |pane, cx| pane.open_selection_menu(page, x, y, at, cx));
    }

    pub(crate) fn close_selection_menu(&mut self, cx: &mut Context<Self>) {
        let pane = self.reader_pane.clone();
        pane.update(cx, |pane, cx| pane.close_selection_menu(cx));
    }

    pub(crate) fn jump_to_page(&mut self, page: u32, cx: &mut Context<Self>) {
        let pane = self.reader_pane.clone();
        let why = pane.update(cx, |pane, cx| pane.jump_to_page(page, cx));
        if let Some(why) = why {
            self.status = why.into();
        }
    }

    pub(crate) fn set_reader_zoom(&mut self, delta: f32, cx: &mut Context<Self>) {
        let pane = self.reader_pane.clone();
        let zoom = pane.update(cx, |pane, cx| pane.set_reader_zoom(delta, cx));
        self.status = format!("缩放 {:.0}%", zoom * 100.0);
    }

    pub(crate) fn run_material_search(&mut self, cx: &mut Context<Self>) {
        let pane = self.reader_pane.clone();
        if let Some(status) = pane.update(cx, |pane, cx| pane.run_material_search(cx)) {
            self.status = status;
        }
    }

    pub(crate) fn jump_to_hit(&mut self, index: usize, cx: &mut Context<Self>) {
        let pane = self.reader_pane.clone();
        let outcome = pane.update(cx, |pane, cx| pane.jump_to_hit(index, cx));
        match outcome {
            reader_pane::HitJump::Done(status) => {
                if let Some(status) = status {
                    self.status = status;
                }
            }
            reader_pane::HitJump::OpenMaterial {
                material_id,
                page,
                status,
            } => {
                self.open_evidence(&material_id, page, cx);
                self.status = status;
            }
        }
    }

    pub(crate) fn load_current_page(&mut self, cx: &mut Context<Self>) {
        let pane = self.reader_pane.clone();
        pane.update(cx, |pane, cx| pane.load_current_page(cx));
    }

    pub(crate) fn load_page_range(
        &mut self,
        lo: u32,
        hi: u32,
        notify: bool,
        scroll_to: Option<u32>,
        cx: &mut Context<Self>,
    ) {
        let pane = self.reader_pane.clone();
        pane.update(cx, |pane, cx| {
            pane.load_page_range(lo, hi, notify, scroll_to, cx)
        });
    }

    pub(crate) fn record_progress(&mut self, cx: &mut Context<Self>) {
        let pane = self.reader_pane.clone();
        pane.update(cx, |pane, cx| pane.record_progress(cx));
    }

    pub(crate) fn snapshot_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let pane = self.reader_pane.clone();
        pane.update(cx, |pane, cx| pane.snapshot_view(cx))
    }

    pub(crate) fn material_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let pane = self.reader_pane.clone();
        pane.update(cx, |pane, cx| pane.material_view(cx))
    }

    /// 测试取数路径：窗口宿主的阅读状态（面板是它唯一的持有者）。
    pub(crate) fn reader_state<'a>(&'a self, cx: &'a App) -> &'a ReaderState {
        &self.reader_pane.read(cx).state
    }

    /// 测试改数路径：拿到面板本身的可变借用，`.state` 就是那份状态。
    ///
    /// 返回面板而不是 `&mut ReaderState`，是因为状态被实体持有：
    /// 借用必须由实体发、由实体收（`GpuiBorrow`）。
    pub(crate) fn reader_state_mut<'a>(
        &'a self,
        cx: &'a mut App,
    ) -> gpui::GpuiBorrow<'a, crate::app::reader_pane::ReaderPane> {
        self.reader_pane.as_mut(cx)
    }
}

#[cfg(test)]
mod tests {
    // 不写 `use super::*;`：会连带把 gpui 的 `test` 宏带进来，`#[test]` 递归展开。
    use super::ReaderCapabilities;

    /// 对话内不给详情与标注：这两样是"对着书做"的工具，不是"跟模型说话"的工具。
    #[test]
    fn the_dock_has_no_annotation() {
        assert!(!ReaderCapabilities::DOCK.annotate);
    }

    /// 大纲与页级检索两处都要：读一本书就要能翻目录、能搜。
    #[test]
    fn both_hosts_can_read_the_outline_and_search() {
        for caps in [ReaderCapabilities::WINDOW, ReaderCapabilities::DOCK] {
            assert!(caps.outline);
            assert!(caps.search);
        }
    }

    /// 「引用到对话」只属于对话宿主。
    #[test]
    fn only_the_dock_quotes_into_a_conversation() {
        assert!(ReaderCapabilities::DOCK.quote);
        assert!(!ReaderCapabilities::WINDOW.quote);
    }
}
