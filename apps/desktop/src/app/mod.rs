//! Workspace view — the three-pane knowledge workbench.
//!
//! ```text
//! ┌───────────────────────────────────────────────────────────┐
//! │ UeberNeon · Knowledge · Learner · Materials · Agent        │
//! ├────────────┬──────────────────────────┬───────────────────┤
//! │ concepts   │ wiki page editor         │ concept attributes│
//! │ ─────────  │  or material page (PDF)  │ prerequisites     │
//! │ materials  │                          │ evidence          │
//! ├────────────┴──────────────────────────┴───────────────────┤
//! │ status bar                                                 │
//! └───────────────────────────────────────────────────────────┘
//! ```

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, button::Button, button::ButtonVariants as _,
    h_flex, input::Input, input::InputEvent, input::InputState, input::Textarea,
    input::TextareaState, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ueberneon_agent::chat::{ContextOptions, ContextSource, Focus, SourceKind};
use ueberneon_agent::deep::{self, DeepOptions};
use ueberneon_agent::deepen::{self, DeepenOptions};
use ueberneon_agent::plan::{self as plan_gen, PlanOptions};
use ueberneon_agent::scan::{self, ScanOptions};
use ueberneon_agent_loop::model::{StreamSegment, ToolCallStatus};
use ueberneon_domain::{Concept, LearnerStatus, ProposalStatus, WikiPage};
use ueberneon_knowledge::{KnowledgeService, SqliteKnowledgeService};
use ueberneon_learner::{LearnerService, SqliteLearnerService};
use ueberneon_material::MaterialService;
use ueberneon_math::{MathRenderer, MathjaxRenderer, NoopMath};
use ueberneon_storage::Store;
use ueberneon_verify::{SympyVerifier, Verifier};

use crate::app::theme::DesignTokens as _;
use crate::reader::{self, Pos, Selection};
use services::run_with_llm;

actions!(
    ueberneon,
    [
        ToggleCommandPalette,
        ToggleAgentPanelAction,
        ToggleFocusAction
    ]
);

pub mod agent_loop;
pub mod chat;
pub mod chat_tabs;
pub mod knowledge;
pub mod learning;
pub mod library;
pub mod model;
pub mod pages;
pub mod prefs;
pub mod proposals;
pub mod reading;
pub mod services;
pub mod settings;
pub mod shell;
pub mod theme;
pub mod websearch;

use shell::{AgentPanelTab, WorkspacePage};

impl CenterPane {
    /// 持久化用的稳定字符串。
    pub fn id(self) -> &'static str {
        match self {
            Self::Wiki => "wiki",
            Self::Candidates => "candidates",
            Self::Relations => "relations",
            Self::Material => "material",
            Self::Chat => "chat",
            Self::Learner => "learner",
            Self::Proposals => "proposals",
            Self::Learning => "learning",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CenterPane {
    Wiki,
    Material,
    Candidates,
    Relations,
    Chat,
    Learner,
    Proposals,
    Learning,
}

/// How the centre pane presents the selected concept's body.
///
/// The Wiki body is Markdown and lives in the filesystem, so *reading* it should
/// not mean reading its source. `Read` renders it; `Edit` keeps the raw editor
/// because that is the only way to write Markdown by hand.
/// 一个标签指向的具体对象。标签粒度是「文档」：概念、材料、学习计划各自
/// 独立；概览/学习者/Agent/提案/设置是工作区级页面，各只有一个。
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum TabKind {
    Overview,
    Knowledge {
        concept_id: Option<String>,
    },
    Material {
        material_id: Option<String>,
    },
    Learning {
        plan_id: Option<String>,
    },
    Learner,
    /// 一个对话页签。一个页签对应一个会话，各开各的。
    Chat {
        session_id: String,
    },
    Proposals,
    Settings,
}

impl TabKind {
    pub fn pinned(&self) -> bool {
        matches!(self, Self::Overview)
    }

    pub fn page(&self) -> WorkspacePage {
        match self {
            Self::Overview => WorkspacePage::Overview,
            Self::Knowledge { .. } => WorkspacePage::Knowledge,
            Self::Material { .. } => WorkspacePage::Materials,
            Self::Learning { .. } => WorkspacePage::Learning,
            Self::Learner => WorkspacePage::Learner,
            Self::Chat { .. } => WorkspacePage::Chat,
            Self::Proposals => WorkspacePage::Proposals,
            Self::Settings => WorkspacePage::Settings,
        }
    }
}

/// 这个窗口穿什么外壳。
///
/// 主窗口是完整工作台（导航 + 正文 + Agent）；阅读窗口只装读材料需要的东西
/// （材料页签 + 正文 + 大纲 + 详情），没有导航、对话与状态栏。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ViewChrome {
    Full,
    Reader,
}

/// 一个打开的标签，连同它自己的文档状态。
///
/// `sub` / `page_index` / `draft` 是「切回来还在」的部分：知识标签记住正在看
/// 候选还是关系，材料标签记住页码，概念标签记住未保存的编辑。
#[derive(Clone, Debug)]
pub struct DocTab {
    pub kind: TabKind,
    pub title: String,
    pub sub: CenterPane,
    /// 学习计划标签正在看哪个上下文子页。
    pub plan_sub: PlanSub,
    /// 提案中心标签正在看哪一类状态。
    pub proposal_sub: ProposalSub,
    pub page_index: u32,
    pub draft: Option<String>,
    pub dirty: bool,
}

impl DocTab {
    pub fn new(kind: TabKind, title: impl Into<String>) -> Self {
        Self {
            kind,
            title: title.into(),
            sub: CenterPane::Wiki,
            plan_sub: PlanSub::default(),
            proposal_sub: ProposalSub::default(),
            page_index: 0,
            draft: None,
            dirty: false,
        }
    }

    pub fn pref(&self) -> prefs::TabPref {
        let (kind, id) = match &self.kind {
            TabKind::Overview => ("overview", None),
            TabKind::Knowledge { concept_id } => ("knowledge", concept_id.clone()),
            TabKind::Material { material_id } => ("material", material_id.clone()),
            TabKind::Learning { plan_id } => ("learning", plan_id.clone()),
            TabKind::Learner => ("learner", None),
            TabKind::Chat { session_id } => ("chat", Some(session_id.clone())),
            TabKind::Proposals => ("proposals", None),
            TabKind::Settings => ("settings", None),
        };
        prefs::TabPref {
            kind: kind.into(),
            id,
            page: (self.kind.page() == WorkspacePage::Materials).then_some(self.page_index),
            sub: match &self.kind {
                TabKind::Knowledge { .. } => Some(self.sub.id().to_string()),
                TabKind::Learning { .. } => Some(self.plan_sub.id().to_string()),
                TabKind::Proposals => Some(self.proposal_sub.id().to_string()),
                _ => None,
            },
        }
    }
}

/// 学习计划右侧上下文栏的子页。
///
/// 任务不在其中：任务主线常驻中间，切走会失去「我现在该做什么」这个唯一
/// 主体。子页只放参考信息。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlanSub {
    #[default]
    Knowledge,
    Materials,
    Notes,
    Sessions,
}

impl PlanSub {
    pub const ALL: [PlanSub; 4] = [
        PlanSub::Knowledge,
        PlanSub::Materials,
        PlanSub::Notes,
        PlanSub::Sessions,
    ];

    pub fn id(self) -> &'static str {
        match self {
            PlanSub::Knowledge => "knowledge",
            PlanSub::Materials => "materials",
            PlanSub::Notes => "notes",
            PlanSub::Sessions => "sessions",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id {
            "materials" => PlanSub::Materials,
            "notes" => PlanSub::Notes,
            "sessions" => PlanSub::Sessions,
            _ => PlanSub::Knowledge,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PlanSub::Knowledge => "知识",
            PlanSub::Materials => "材料",
            PlanSub::Notes => "笔记",
            PlanSub::Sessions => "会话",
        }
    }
}

/// 提案中心的状态筛选。
///
/// `Approved` 不设页签：没有任何代码写这个状态（`apply_proposal` 直接从
/// pending 走到 applied），放上去只会是一个永远空的页签。`Conflict` 把
/// 冲突与撤销并在一起：两者都是「这条提案已经作废」的终局。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProposalSub {
    #[default]
    Pending,
    Applied,
    Rejected,
    Conflict,
}

impl ProposalSub {
    pub const ALL: [ProposalSub; 4] = [
        ProposalSub::Pending,
        ProposalSub::Applied,
        ProposalSub::Rejected,
        ProposalSub::Conflict,
    ];

    pub fn id(self) -> &'static str {
        match self {
            ProposalSub::Pending => "pending",
            ProposalSub::Applied => "applied",
            ProposalSub::Rejected => "rejected",
            ProposalSub::Conflict => "conflict",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id {
            "applied" => ProposalSub::Applied,
            "rejected" => ProposalSub::Rejected,
            "conflict" => ProposalSub::Conflict,
            _ => ProposalSub::Pending,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ProposalSub::Pending => "待审",
            ProposalSub::Applied => "已应用",
            ProposalSub::Rejected => "已拒绝",
            ProposalSub::Conflict => "冲突·回退",
        }
    }

    pub fn matches(self, status: ueberneon_domain::ProposalStatus) -> bool {
        use ueberneon_domain::ProposalStatus as S;
        match self {
            ProposalSub::Pending => status == S::Pending,
            ProposalSub::Applied => status == S::Applied,
            ProposalSub::Rejected => status == S::Rejected,
            ProposalSub::Conflict => matches!(status, S::Conflict | S::Reverted),
        }
    }
}

/// 阅读器目录的一项。优先用导入器的章节；没有章节时退回 PDF 书签。#[derive(Clone, Debug, PartialEq)]
pub struct OutlineEntry {
    pub title: String,
    pub page: Option<u32>,
    pub level: u32,
}

/// 长目录首次打开时：只展开包含当前页的一级分支，其余收起。
///
/// 短目录（≤ 12 项）保持全展开；用户之后的手动折叠会覆盖这里的默认值。
pub(crate) fn default_collapsed(
    outline: &[OutlineEntry],
    current_page: Option<u32>,
) -> std::collections::HashSet<String> {
    // 长目录默认折叠，**只把当前页所在的那一支留着展开**——折叠是为了好找，
    // 不是为了把「你在这儿」藏起来。短目录一眼看得完，不折叠。
    let mut collapsed = std::collections::HashSet::new();
    let Some(page) = current_page else {
        return collapsed;
    };
    if outline.len() <= 12 {
        return collapsed;
    }
    for (index, entry) in outline.iter().enumerate() {
        let has_children = outline
            .get(index + 1)
            .is_some_and(|next| next.level > entry.level);
        if !has_children {
            continue;
        }
        let start = entry.page.unwrap_or(0);
        let end = outline[index + 1..]
            .iter()
            .find(|next| next.level <= entry.level)
            .and_then(|next| next.page)
            .unwrap_or(u32::MAX);
        if !(page >= start && page < end) {
            collapsed.insert(entry.title.clone());
        }
        if std::env::var_os("PKOS_FRAME_TRACE").is_some() && entry.level == 0 {
            // 排查「该展开的那支被折叠」：把决策的输入和结论一起打出来。
            eprintln!(
                "[collapse] page={page} entry={:?} page_range={}..{} {}",
                entry.title,
                start,
                end,
                if page >= start && page < end {
                    "OPEN"
                } else {
                    "COLLAPSED"
                }
            );
        }
    }
    collapsed
}

/// 最终折叠集合 = **默认现算** ⊕ **用户显式改动**。
///
/// 两层必须分开：
/// - 默认（`default_collapsed`）是 `(outline, 当前页)` 的纯函数，**不持久化**——
///   大纲规则一改就立刻生效，不会留下旧默认值冒充用户意图；
/// - 覆盖只记用户亲手点过的条目，持久化，优先级最高。
///
/// 之前把两者塞进同一个集合，于是「重开一本书」看到的可能是上一版规则算出来的
/// 旧默认值，而当前页那一支反而被折叠——分不清是谁的主意。
pub(crate) fn collapsed_titles(
    outline: &[OutlineEntry],
    current_page: Option<u32>,
    overrides: &std::collections::HashMap<String, bool>,
) -> std::collections::HashSet<String> {
    let mut collapsed = default_collapsed(outline, current_page);
    for (title, explicit) in overrides {
        if *explicit {
            collapsed.insert(title.clone());
        } else {
            collapsed.remove(title);
        }
    }
    collapsed
}

/// 阅读器右侧面板：材料详情或知识上下文，二者共用一栏。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MaterialPanel {
    None,
    Detail,
    Context,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PageMode {
    Read,
    Edit,
}

/// Append a crash report to `<workspace>/.app/crash.log`.
///
/// A GPUI panic while the platform holds its borrow aborts the process, and the
/// default hook's output can be swallowed by the abort ("failed to initiate
/// panic"). A file is the only report that survives.
pub fn append_crash_log(dir: &std::path::Path, report: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    std::fs::create_dir_all(dir)?;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("crash.log"))?;
    writeln!(file, "{report}")
}

/// Markdown source actually handed to the renderer.
///
/// `page_body` already strips the YAML frontmatter when it loads a page, but the
/// editor is free text: a pasted page or a hand-written `---` block would
/// otherwise render as a horizontal rule plus a metadata list, which looks like
/// content but is not. Strip it defensively.
fn renderable_body(body: &str) -> &str {
    let (_, stripped) = ueberneon_storage::markdown::split_frontmatter(body);
    stripped.trim_start_matches('\n')
}

/// Font sizes formulas are typeset at, in CSS pixels. Inline math has to sit in
/// a line of body text; display math is its own paragraph and gets to be bigger.
const INLINE_FORMULA_PX: f32 = 14.0;
const DISPLAY_FORMULA_PX: f32 = 18.0;

/// 把一段带公式的 Markdown 备成可渲染的样子：公式换成 `![](math://<id>)` 图引用。
///
/// 页面正文与对话消息共用这一条：`TextView` 只认 mdast 节点与图片，
/// `$…$` 既不是节点也没法画，所以先过 MathJax 变成图，再把图塞回去。
///
/// 返回 `(markdown, images, 公式总数, 成功渲染数)`。渲染失败**保留 LaTeX 原文**：
/// 排不出来的公式仍然是作者写的字，丢掉就是丢内容。
fn markdown_with_formulas(
    renderer: &mut dyn MathRenderer,
    body: &str,
    color: &str,
) -> (
    String,
    std::collections::HashMap<u64, Arc<gpui::Image>>,
    usize,
    usize,
) {
    let mut markdown = String::with_capacity(body.len());
    let mut images: std::collections::HashMap<u64, Arc<gpui::Image>> =
        std::collections::HashMap::new();
    let mut formulas = 0usize;
    let mut rendered = 0usize;
    for segment in ueberneon_math::latex::split(body) {
        match segment {
            ueberneon_math::latex::Segment::Text(text) => markdown.push_str(&text),
            ueberneon_math::latex::Segment::Formula { tex, display } => {
                formulas += 1;
                let size = if display {
                    DISPLAY_FORMULA_PX
                } else {
                    INLINE_FORMULA_PX
                };
                match renderer.render(&tex, display, size, color) {
                    Some(formula) => {
                        let key = formula.cache_key();
                        images.entry(key).or_insert_with(|| {
                            Arc::new(gpui::Image {
                                format: gpui::ImageFormat::Svg,
                                bytes: formula.svg.clone().into_bytes(),
                                id: key,
                            })
                        });
                        if display {
                            markdown.push_str(&format!("\n\n![](math://{key})\n\n"));
                        } else {
                            markdown.push_str(&format!("![](math://{key})"));
                        }
                        rendered += 1;
                    }
                    None if display => markdown.push_str(&format!("\n\n$${tex}$$\n\n")),
                    None => markdown.push_str(&format!("${tex}$")),
                }
            }
        }
    }
    (markdown, images, formulas, rendered)
}

/// A page body prepared for the Markdown renderer.
///
/// Formulas are replaced by image references, because that is the only way to
/// get typeset math into a `TextView`: its plugin API works on mdast nodes and
/// `$…$` is not one, while images it already renders.
struct PageRender {
    /// The body this was produced from. Compared to skip re-rendering.
    body: String,
    /// Markdown with `![](math://<id>)` in place of each formula it could typeset.
    markdown: String,
    /// SVG images by id, for the `image_source` resolver.
    images: Arc<std::collections::HashMap<u64, Arc<gpui::Image>>>,
    /// How many formulas the body contains, and how many actually rendered.
    formulas: usize,
    rendered: usize,
    /// Renderer label, so the reader can say *why* math is still source text.
    renderer: String,
}

/// 对话里一条消息备好的 Markdown 与公式图。
///
/// 与 `PageRender` 同一套形状（来源 + 产物 + 图），按消息缓存：流式期间每帧
/// 都会重建，落地后就命中缓存不再重算。
struct ChatRender {
    /// 产出这份 markdown 的原文。比对它决定要不要重渲染。
    source: String,
    /// 是否跑过公式渲染。流式期间为 `false`（同步子进程，不能按帧调用）。
    with_math: bool,
    markdown: String,
    images: Arc<std::collections::HashMap<u64, Arc<gpui::Image>>>,
}

/// 对话里的一块 Markdown（正文 / 思考 / 提问）。公式图靠 `math://` 引用取回。
fn chat_markdown_element(
    id: String,
    markdown: String,
    images: Arc<std::collections::HashMap<u64, Arc<gpui::Image>>>,
) -> AnyElement {
    gpui_kit::component::text::TextView::markdown(ElementId::Name(id.into()), markdown)
        .selectable(true)
        .image_source(move |uri: &gpui::SharedUri| {
            let raw = uri.to_string();
            if let Some(key) = raw.strip_prefix("math://")
                && let Ok(key) = key.parse::<u64>()
                && let Some(image) = images.get(&key)
            {
                return gpui::ImageSource::Image(image.clone());
            }
            gpui::ImageSource::from(uri.clone())
        })
        .into_any_element()
}

/// Where the search hit sits on the page it points at.
///
/// The importer stores line geometry per block (see
/// `ueberneon_material::LineBox`), so a hit resolves to the lines that actually
/// contain the query instead of the reader re-finding them on rendered glyphs.
struct HitHighlight {
    material_id: String,
    /// 1-based page the rects belong to.
    page: u32,
    /// Line bands in **points, origin top-left**; scaled when painted.
    rects: Vec<ueberneon_material::Rect>,
}

/// `#rrggbb` for math SVG. MathJax paints with `currentColor`, which most SVG
/// renderers resolve to black — invisible on a dark theme.
fn color_hex(color: gpui::Hsla) -> String {
    let rgba = color.to_rgb();
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}",
        channel(rgba.r),
        channel(rgba.g),
        channel(rgba.b)
    )
}

pub struct ConceptRow {
    pub concept: Concept,
    pub page: Option<WikiPage>,
    pub status: LearnerStatus,
    /// 该概念有几条依据（A1：转正式的前提条件，界面要看得见）。
    pub evidence_count: usize,
}

/// A learning plan plus its derived progress.
pub struct PlanRow {
    pub plan: ueberneon_domain::LearningPlan,
    pub progress: ueberneon_storage::learning::Progress,
}

/// A stage with its tasks, ready to render.
pub struct StageBlock {
    pub stage: ueberneon_domain::LearningStage,
    pub tasks: Vec<ueberneon_domain::LearningTask>,
    pub progress: ueberneon_storage::learning::Progress,
}

/// 设置页「模型」区的页签。最后一格是网页获取：它和模型是两种 provider，
/// 但都属于「配置一次、到处要用」的东西，放同一页比单开一页少一次跳转。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelTab {
    Providers,
    Models,
    Routing,
    /// 网页获取：搜索 provider + token（`~/.ueberneon/web-search.json`）。
    WebSearch,
}

/// 哪个下拉被打开了。同一时刻只允许一个（打开一个就关掉另一个）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectTarget {
    /// 某档任务的主模型。
    Task(model::TaskLevel),
    /// 模型编辑器里的 Provider。
    EditorProvider,
}

/// 一次选区翻译的结果。
#[derive(Clone, Debug)]
pub struct Translation {
    pub source: String,
    pub target: String,
    pub text: String,
}

/// 正在编辑的对象（覆盖层）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelEditor {
    Provider,
    Model,
}

/// One rendered conversation turn.
#[derive(Clone)]
pub struct RenderedTurn {
    /// 库里那一行的 id：从这一轮分叉时当锚点。
    pub id: String,
    pub role: String,
    pub content: String,
    pub citations: Vec<ContextSource>,
    /// 这一轮的过程：思考段与工具调用，按发生顺序。
    ///
    /// 一轮只有这一个过程块（不是每段思考、每次工具各一块）。对话里默认收起：
    /// 想完了的内容不该一直占屏；完整轨迹（系统提示、请求原文、工具返回）
    /// 在「上下文」视图。
    pub process: Vec<ProcessStep>,
}

/// 一个对话页签的状态。
///
/// 属于**会话**，不属于工作区：两个对话页签各有各的输入框、问答记录与进行中的
/// 请求。早先这些字段挂在工作区上，所以「一个页签一个对话」会串话。
pub struct ChatState {
    pub messages: Vec<RenderedTurn>,
    pub input: Entity<InputState>,
    /// 库里有没有这个会话行。
    ///
    /// `false` = 草稿：点了「新建对话」但还没真的提问。草稿**不写库**
    /// （否则左侧列表会被一串「空」塞满），id 已经在手上，
    /// 第一次提问时用它落库（`persist_chat`）。重启后恢复的草稿也认得出自己。
    pub persisted: bool,
    pub asking: bool,
    /// 进行中的请求。关掉页签时随状态一起丢弃（GPUI 的 `Task` 一 drop 就取消）。
    pub task: Option<gpui::Task<()>>,
    /// 从选区/材料带过来的预设提示；发出去就清空。
    pub preset: Option<String>,
    /// 流式句柄：`asking` 期间有值，视图靠它边跑边看、也靠它停止。
    pub live: Option<std::sync::Arc<std::sync::Mutex<Option<agent_loop::LiveHandles>>>>,
    /// 现在看的是对话还是上下文。**切换视图**，不是叠在对话下面。
    pub pane: ChatPane,
    /// 上下文里点开了全文的那些消息 id（默认全收起）。
    pub context_open: std::collections::HashSet<String>,
}

/// 一个对话页签的两种视图。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ChatPane {
    /// 问答记录 + 输入框。
    #[default]
    Conversation,
    /// 这一轮真正发出去/收回来的东西。切换过来之后**不再显示对话**。
    Context,
}

impl ChatPane {
    pub fn label(self) -> &'static str {
        match self {
            Self::Conversation => "对话",
            Self::Context => "上下文",
        }
    }
}

/// 一次后台任务失败。只保留最近若干条，避免内存无限增长。
///
/// 失败不能只写进状态栏：状态栏下一帧就被新消息覆盖，用户会以为重试成功了。
/// Agent 面板的「活动」页签和概览的「需要处理」都读这份记录。
#[derive(Clone, Debug)]
pub struct JobFailure {
    pub scope: &'static str,
    pub message: String,
    pub at: chrono::DateTime<chrono::Local>,
}

pub struct MaterialRow {
    pub material: ueberneon_domain::Material,
    pub pages: u32,
    pub blocks: i64,
}

/// 材料库左侧树的过滤条件。
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub enum MaterialFilter {
    /// 全部材料，不看分组。
    #[default]
    All,
    /// 只看没有分组的材料。
    Unfiled,
    /// 某个分组——连同它的子分组。
    Folder(String),
}

/// 分组树展开后的一行。渲染顺序就是树的先序，折叠的节点不带子行。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderRow {
    pub id: String,
    pub name: String,
    pub depth: usize,
    /// 直接放在这个分组里的材料数。
    pub direct: usize,
    /// 含所有子分组的总数。
    pub total: usize,
    pub has_children: bool,
}

/// 一个分组连同它的所有后代。
///
/// 环路理论上被 `Store::move_material_folder` 挡住，这里仍然先看"加过了没"再入栈：
/// 渲染路径不能因为一份坏数据就转不动。
fn folder_with_descendants(
    folders: &[ueberneon_domain::MaterialFolder],
    root: &str,
) -> Vec<String> {
    let mut out = vec![root.to_string()];
    let mut cursor = 0;
    while cursor < out.len() {
        let current = out[cursor].clone();
        for folder in folders
            .iter()
            .filter(|f| f.parent_id.as_deref() == Some(current.as_str()))
        {
            if !out.contains(&folder.id) {
                out.push(folder.id.clone());
            }
        }
        cursor += 1;
    }
    out
}

fn push_folder_rows(
    folders: &[ueberneon_domain::MaterialFolder],
    items: &std::collections::HashMap<String, Option<String>>,
    collapsed: &std::collections::HashSet<String>,
    parent: Option<&str>,
    depth: usize,
    out: &mut Vec<FolderRow>,
) {
    let mut children: Vec<&ueberneon_domain::MaterialFolder> = folders
        .iter()
        .filter(|f| f.parent_id.as_deref() == parent)
        .collect();
    children.sort_by_key(|f| (f.sort_order, f.name.clone()));
    for folder in children {
        let subtree = folder_with_descendants(folders, &folder.id);
        let total = items
            .values()
            .filter(|placed| placed.as_ref().is_some_and(|id| subtree.contains(id)))
            .count();
        let direct = items
            .values()
            .filter(|placed| placed.as_deref() == Some(folder.id.as_str()))
            .count();
        let has_children = folders
            .iter()
            .any(|f| f.parent_id.as_deref() == Some(folder.id.as_str()));
        out.push(FolderRow {
            id: folder.id.clone(),
            name: folder.name.clone(),
            depth,
            direct,
            total,
            has_children,
        });
        if has_children && !collapsed.contains(&folder.id) {
            push_folder_rows(folders, items, collapsed, Some(&folder.id), depth + 1, out);
        }
    }
}

/// 分组树的可见行：先序，折叠的节点不带子行。
pub fn folder_rows(
    folders: &[ueberneon_domain::MaterialFolder],
    items: &std::collections::HashMap<String, Option<String>>,
    collapsed: &std::collections::HashSet<String>,
) -> Vec<FolderRow> {
    let mut out = Vec::new();
    push_folder_rows(folders, items, collapsed, None, 0, &mut out);
    out
}

/// 这份材料在当前过滤条件下要不要显示。
fn material_passes_filter(
    filter: &MaterialFilter,
    material_id: &str,
    folders: &[ueberneon_domain::MaterialFolder],
    items: &std::collections::HashMap<String, Option<String>>,
) -> bool {
    let placed = items.get(material_id).and_then(|f| f.clone());
    match filter {
        MaterialFilter::All => true,
        MaterialFilter::Unfiled => placed.is_none(),
        MaterialFilter::Folder(id) => {
            placed.is_some_and(|folder| folder_with_descendants(folders, id).contains(&folder))
        }
    }
}

/// 材料库里的一张封面：解码后的位图 + 它的高宽比。
///
/// 高宽比从 PNG 头里读（`IHDR`），这样缩略图不会被拉扁——材料页尺寸各不相同，
/// 用一个固定框会把 A4 和信纸都压成同一个比例。
#[derive(Clone)]
pub struct CoverThumb {
    pub image: Arc<gpui_kit::Image>,
    pub height_for_width: f32,
}

/// 封面交给 `img()` 自己解码并缓存：GPUI 的资产系统按内容哈希去重，
/// 同一张封面不会解两次。页面位图已经不走这条路（它们用 `ImageSource::Render`），
/// 所以这里不需要再自建一层解码缓存。
fn cover_thumb(png: &[u8]) -> Option<CoverThumb> {
    let (width, height) = png_size(png)?;
    Some(CoverThumb {
        image: Arc::new(gpui_kit::Image::from_bytes(
            gpui_kit::ImageFormat::Png,
            png.to_vec(),
        )),
        height_for_width: height as f32 / width as f32,
    })
}

/// PNG 的宽高：直接读 `IHDR`，不依赖解码器。
fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || &bytes[1..4] != b"PNG" {
        return None;
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    (width > 0 && height > 0).then_some((width, height))
}

/// 拖动中的材料。落到分组行上 = 把它放进那个分组；落到「未分组」= 移出来。
#[derive(Clone, Debug)]
pub struct MaterialDrag(pub String);

struct MaterialDragPreview(String);

impl Render for MaterialDragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        div()
            .px_2()
            .py_1()
            .rounded(px(5.))
            .bg(theme.sidebar)
            .border_1()
            .border_color(theme.accent)
            .text_sm()
            .child(self.0.clone())
    }
}

pub struct Services {
    pub knowledge: Arc<dyn KnowledgeService>,
    pub learner: Arc<dyn LearnerService>,
    pub material: Arc<MaterialService>,
    pub workspace_root: String,
    /// A file to import on startup (from the command line).
    pub pending_import: Option<PathBuf>,
    /// Optional algebraic verifier plus its display label.
    pub verifier: Arc<std::sync::Mutex<Box<dyn Verifier>>>,
    pub verifier_label: String,
    /// Optional LaTeX renderer plus its display label.
    pub math: Arc<std::sync::Mutex<Box<dyn MathRenderer>>>,
    pub math_label: String,
}

pub struct WorkspaceView {
    knowledge: Arc<dyn KnowledgeService>,
    learner: Arc<dyn LearnerService>,
    material: Arc<MaterialService>,
    workspace_root: String,

    rows: Vec<ConceptRow>,
    selected: Option<usize>,
    /// 当前选中概念的依据（详情页列出来，可点到材料）。
    selected_evidence: Vec<ueberneon_storage::store::ConceptEvidenceRow>,
    /// 哪一行的行级菜单是打开的（存概念 id）。
    row_menu: Option<String>,
    /// 菜单弹出的窗口坐标：右键/「⋯」按下时的鼠标位置。
    row_menu_at: gpui::Point<gpui::Pixels>,

    materials: Vec<MaterialRow>,
    current_material: Option<usize>,
    /// 材料库分组树。分组是「怎么摆」，与材料行分开存（`material_folders`）。
    material_folders: Vec<ueberneon_domain::MaterialFolder>,
    /// material_id → folder_id（`None` = 明确放在未分组）。
    material_folder_items: std::collections::HashMap<String, Option<String>>,
    material_filter: MaterialFilter,
    collapsed_folders: std::collections::HashSet<String>,
    /// 新建或重命名分组共用的输入框；`folder_renaming` 有值表示正在改名。
    folder_input: Entity<InputState>,
    folder_renaming: Option<String>,
    /// 新建分组的输入行是否展开（改名时无论真假都显示）。
    folder_input_open: bool,
    /// 删除分组要按两次：子分组会跟着没，不能单击就执行。
    folder_pending_delete: Option<String>,
    /// material_id → 封面。（`None` 表示试过但没有，渲染占位块。）
    covers: std::collections::HashMap<String, Option<CoverThumb>>,
    /// 正在后台生成封面的材料，避免同一份材料排两次队。
    cover_jobs: std::collections::HashSet<String>,
    /// 生成失败过的材料：不每帧重试，重开库才会再试一次。
    cover_failed: std::collections::HashSet<String>,
    /// 现在看到第几页（0 起）。**只由虚拟列表回调写入**：它表示「实际可见的范围」，
    /// 不表示「想去哪一页」。跳转不写这个字段，走 `jump_to_page`。
    page_index: u32,
    pdf_error: Option<String>,
    /// True while the page window is being rendered off the UI thread.
    page_loading: bool,
    /// Monotonic counter used to discard results of superseded page loads.
    page_load_gen: u64,
    page_task: Option<gpui::Task<()>>,

    /// Pages currently loaded in the reader (previous / current / next).
    reader_pages: Vec<reader::RenderedPage>,
    /// 这组页面属于哪份材料。翻到另一份材料时不能复用页码相同的旧页。
    reader_pages_material: Option<String>,
    /// 网页快照的段落（材料页阅读用）：属于哪份材料、按原文顺序。
    /// 缓存是因为渲染每帧都会跑到；换材料时才重查一次。
    snapshot_blocks: Vec<ueberneon_domain::MaterialBlock>,
    snapshot_blocks_material: Option<String>,
    /// 快照里被点中的那一段（高亮它，用来在长页面上找位置）。
    snapshot_focus: Option<String>,
    /// 当前材料的目录（章节或 PDF 书签）。
    outline: Vec<OutlineEntry>,
    /// 每份材料的大纲折叠节点（按标题记），随偏好持久化。
    /// 用户**亲手点过**的折叠选择：标题 → 是否折叠。默认值不存这里（默认每次现算）。
    outline_overrides: std::collections::HashMap<String, std::collections::HashMap<String, bool>>,
    /// 全书页面尺寸（点）。连续滚动用它在未加载页上占位。
    reader_metrics: Vec<(f32, f32)>,
    reader_metrics_material: Option<String>,
    /// 正在加载的范围，避免滚动事件重复提交同一个请求。
    reader_loading_range: Option<(u32, u32)>,
    /// 缩放前记录的「顶部页 + 页内比例」，加载完成后据此恢复视口。
    pending_zoom_anchor: Option<(u32, f32)>,
    /// 上一次**请求**跳到的页（0 起）。它有两个用途，且只有两个：
    /// 1. `turn_page` 以它为基准，否则连击时每一击都从旧可见页算起，只前进一页；
    /// 2. 飞行期抑制把旧页落盘（标签页码 / 阅读位置）。
    ///
    /// **完成分支不得读它**——跳转完成时用的是闭包捕获的 `scroll_to`。读了就又回到
    /// 「页码瞬跳又回退」那个形状。
    requested_page: Option<u32>,
    /// 阅读器滚动句柄：加载完成后把当前页对齐到窗口中间，而不是从上一页顶部开始。
    reader_scroll: gpui_kit::component::VirtualListScrollHandle,
    /// 大纲那份滚动句柄。自己持有一份，才能读 `bounds` / `max_offset` 判断「到底能不能滚」。
    outline_scroll: gpui_kit::component::VirtualListScrollHandle,
    /// 首帧还不知道阅读区宽度；用它避免重复调度测量后的重绘。
    reader_width_pending: bool,
    /// 用过的页位图句柄（page → Arc<Image>），按页号保留最近一批。
    ///
    /// GPUI 的资产缓存只进不出：`Image::from_bytes` 的内容哈希是 key，解压后的
    /// `Arc<RenderImage>` 一旦进去就再没人挪走。所以要自己攥着句柄、主动还。
    reader_page_images: std::collections::HashMap<u32, std::sync::Arc<gpui_kit::RenderImage>>,
    /// 列表项尺寸（每页一条）。**每帧重建它是白做的**：5405 页那本书是 40KB 分配 +
    /// 40KB 深比较 × 60fps。只在 (总页数, 阅读区宽度, 缩放) 变化时重算。
    reader_item_sizes: Option<(
        (usize, u32, u32),
        std::rc::Rc<Vec<gpui_kit::Size<gpui_kit::Pixels>>>,
    )>,
    /// 每份材料上次读到的页，跨重启保留。
    reading_positions: std::collections::HashMap<String, u32>,
    /// 上次写库的进度，用来避免同值重复写。
    progress_last: std::collections::HashMap<String, (u32, f32, f32)>,
    /// 同一份材料的 PDF 只打开一次。
    pdf_cache: reader::PdfCache,
    /// 已解码页面位图的小缓存，减少 PNG 反复解码。
    /// Live selection, spanning any of the loaded pages.
    selection: Option<Selection>,
    /// 「从网址导入」的输入框。
    web_url: Entity<InputState>,
    /// 每个「过程」块自己的滚动句柄（键是块的 body key）。
    ///
    /// `chat_view(&self)` 是不可变的，要在渲染里拿到/新建句柄只能靠内部可变性。
    process_scroll: std::cell::RefCell<std::collections::HashMap<String, gpui::ScrollHandle>>,
    /// 滚动停止后落进度的防抖任务：每来一次滚动就换掉旧的（旧任务被丢弃即取消）。
    progress_task: Option<gpui::Task<()>>,
    /// 停手后补高清的定时器（200ms）。与 `progress_task`（700ms）并列，互不顶掉。
    reader_highres_task: Option<gpui::Task<()>>,
    /// 已经低清上屏、还欠一个高清档的页 → 高清档的渲染比例。
    reader_pending_highres: std::collections::HashMap<u32, f32>,
    /// 右键唤出的选区操作栏：窗口坐标（`None` = 收着）。
    selection_menu: Option<gpui::Point<gpui::Pixels>>,
    /// 唤出菜单以来累计滚了多少像素。累计到 `MENU_SCROLL_CLOSE_PX` 才收菜单——
    /// 触摸板两指轻点右键会带出几像素的抖动，按"一滚就收"会把菜单刚画出来
    /// 就自己关掉。累加事件 delta 而不是读 `reader_scroll.offset()`：那个偏移
    /// 在虚拟列表下是内容坐标，实测能读到 -431151 这种值。
    selection_menu_scroll: f32,
    /// 唤出菜单的时刻。刚开出来的 150ms 内不响应"关掉"——有些输入法/触摸板
    /// 会在右键的同一串事件里补一个左键按下，那个事件会打到挡板上。
    selection_menu_opened_at: Option<std::time::Instant>,
    /// Drag anchor, set on mouse-down.
    sel_anchor: Option<Pos>,
    /// 锚点所在层：拖动 / Shift 扩展只在同一层里发生（跨层冻结）。
    sel_layer: Option<ueberneon_pdf::layout::Layer>,
    /// 鼠标移动要不要扩展选区。多击（选句）之后不放扩展——与浏览器一致，
    /// 要扩展就 Shift+点。拖动与 Shift 都会把它置真。
    sel_dragging: bool,
    /// Layout bounds of each loaded page, captured during prepaint so mouse
    /// handlers can convert window coordinates into page-local ones.
    page_bounds:
        std::rc::Rc<std::cell::RefCell<std::collections::HashMap<u32, gpui::Bounds<gpui::Pixels>>>>,
    /// Text of the current selection, cached for the toolbar and the Agent.
    selection_text: String,

    /// LaTeX recognized from the current selection, if the user asked for it.
    formula_latex: Option<String>,
    /// True while an OCR request is in flight.
    recognizing: bool,
    ocr_task: Option<gpui::Task<()>>,

    /// Agent change proposals awaiting review.
    proposals: Vec<ueberneon_storage::store::ProposalRow>,
    /// True while a Level 3 run is in flight.
    deepening: bool,
    /// Body of the proposal currently expanded for inspection.
    open_proposal: Option<String>,
    /// 提案中心的证据栏是否展开（默认收起，把宽度留给 diff）。
    proposal_context: bool,
    /// 提案中心看哪一类状态的提案。
    proposal_sub: ProposalSub,
    /// 已展开步骤的推导，键是 `{proposal_id}#{推导下标}`。
    proposal_steps: std::collections::HashSet<String>,
    /// Line diff per pending proposal: current page body vs what it would become.
    /// Computed on reload, not per frame — a diff costs O(lines²).
    proposal_diffs: std::collections::HashMap<String, Vec<ueberneon_knowledge::diff::DiffLine>>,

    /// Optional algebraic verifier. Absent when SymPy is not installed — the app
    /// keeps working, derivations simply stay unverified.
    verifier: Arc<std::sync::Mutex<Box<dyn Verifier>>>,
    verifier_label: String,

    /// Optional LaTeX renderer for the page reader.
    math: Arc<std::sync::Mutex<Box<dyn MathRenderer>>>,
    math_label: String,
    /// The current page prepared for rendering: cached because it costs a
    /// subprocess round-trip per formula.
    page_render: Option<PageRender>,

    // ── Learning Space ──
    plans: Vec<PlanRow>,
    /// Currently open plan (index into `plans`).
    open_plan: Option<usize>,
    plan_stages: Vec<StageBlock>,
    /// 下一步：依赖已满足、还没做完的任务（`Store::actionable_tasks`）。
    plan_next: Vec<ueberneon_domain::LearningTask>,
    /// 右侧上下文栏是否展开。默认收起，把宽度留给任务主线。
    plan_context: bool,
    /// 右侧上下文栏当前子页。
    plan_sub: PlanSub,
    /// 删除计划需要两次点击：第一次只上膛，第二次才动数据库。
    plan_delete_armed: bool,
    plan_goal_input: Entity<InputState>,
    /// True while the Agent is generating a plan.
    planning: bool,
    /// Legal-source material search within an open plan.
    plan_material_query: Entity<InputState>,
    plan_material_results: Vec<ueberneon_providers::MaterialCandidate>,
    plan_material_searching: bool,
    /// `provider:id` currently being downloaded, to prevent double-clicks.
    plan_material_downloading: Option<String>,
    /// Resources of the open plan (recommended and imported).
    plan_resources: Vec<ueberneon_storage::learning::PlanResourceRow>,
    /// Knowledge scope of the open plan (targets / prerequisites / etc.).
    plan_knowledge: Vec<ueberneon_storage::learning::PlanKnowledgeRow>,
    /// Working notes of the open plan.
    working_notes: Vec<ueberneon_domain::WorkingNote>,
    note_title_input: Entity<InputState>,
    note_content_input: Entity<TextareaState>,
    /// When set, the next save updates this note instead of creating one.
    editing_note_id: Option<String>,
    /// Sessions of the open plan, and the currently running one.
    sessions: Vec<ueberneon_domain::LearningSession>,
    active_session: Option<ueberneon_domain::LearningSession>,

    editor: Entity<TextareaState>,
    search: Entity<InputState>,
    new_concept: Entity<InputState>,
    new_prereq: Entity<InputState>,
    import_path: Entity<InputState>,
    material_search: Entity<InputState>,

    /// Search hits over the current material's blocks.
    hits: Vec<ueberneon_material::BlockHit>,
    /// Index of the hit we jumped to, highlighted in the result list.
    active_hit: Option<usize>,
    /// Line bands of that hit on its page, painted under the selection.
    hit_highlight: Option<HitHighlight>,
    /// 1-based pages of the current material's chapters, for the chapter list.
    sections: Vec<ueberneon_material::DocumentSection>,

    /// Proxy for the Agent scan over the current material.
    candidates: Vec<ueberneon_storage::store::CandidateRow>,
    /// Relations the Agent proposed and the user has not judged yet.
    pending_relations: Vec<ueberneon_storage::store::ProposedRelationRow>,

    /// 左侧会话列表（最近更新的在前）。
    chat_sessions: Vec<ueberneon_storage::store::SessionRow>,
    /// 对话里点开了思考过程的那些消息 id。只为手感存在，不落偏好：
    /// 重启后全收起才是想要的默认（老项目同样只在内存里记）。
    chat_process_open: std::collections::HashSet<String>,
    /// 对话消息的 Markdown/公式缓存，key = 消息 id（流式那条是 `live-<会话>`）。
    chat_renders: std::sync::Mutex<std::collections::HashMap<String, ChatRender>>,
    /// 会话行菜单开着的那一条（右键或「⋯」唤出）。同一时刻只有一个。
    chat_menu: Option<String>,
    /// 菜单弹出的鼠标位置（窗口坐标）。
    chat_menu_at: gpui::Point<gpui::Pixels>,
    /// 已上膛的「删除对话」：存会话 id，再点一次才真删。
    chat_delete_armed: Option<String>,
    /// 全库待处理候选数（导航徽标用）。`candidates` 是按材料读的，不能当徽标。
    candidate_count: usize,
    /// 打开的对话，按会话 id 索引；页签用 `TabKind::Chat { session_id }` 指过来。
    chat_tabs: std::collections::BTreeMap<String, ChatState>,
    /// 当前激活的会话 id（= 激活页签那个）。
    active_chat: Option<String>,
    /// Dashboard snapshot for the Learner tab.
    learner_overview: Option<ueberneon_storage::store::LearnerOverview>,
    /// Pending evidence draft (type + text) for the selected concept.
    evidence_kind: ueberneon_domain::EvidenceType,
    evidence_input: Entity<InputState>,
    /// True while a scan request is in flight.
    scanning: bool,
    /// Keeps the background task alive for Level 1 scan / Level 2 deepen.
    ///
    /// **One slot per feature, never shared.** Dropping a `gpui::Task` cancels
    /// the future, so writing a second task into the same slot silently kills
    /// the first one — and the cancelled future never runs its completion
    /// callback, which is the only place the `*ing` flag is cleared. The result
    /// was a permanently stuck "分析中" state that required a restart.
    scan_task: Option<gpui::Task<()>>,
    /// Plan generation (Level 4).
    plan_task: Option<gpui::Task<()>>,
    /// Legal-source material search inside a plan.
    plan_search_task: Option<gpui::Task<()>>,
    /// Download-and-import of a plan material.
    plan_download_task: Option<gpui::Task<()>>,
    /// Level 3 deep curation of one concept.
    curate_task: Option<gpui::Task<()>>,
    /// True while a material import (hash + parse + rows) is in flight.
    importing: bool,
    import_task: Option<gpui::Task<()>>,
    /// Pumps page-progress messages into the status bar during an import.
    import_progress_task: Option<gpui::Task<()>>,
    /// 当前生效的模型配置，以及它为什么生效 / 不生效。
    ///
    /// 缓存只为渲染：动作点每次都重新 `llm::current()`，所以改配置不用重启；
    /// 渲染路径不读盘（见 `llm.rs` 模块注释）。
    /// 两档用途各自的解析结果（对话 / 后台抽取）。状态栏与面板头各读自己那一档。
    llm_fast: model::Resolution,
    llm_advanced: model::Resolution,
    /// 翻译档的解析结果（独立一档，不是 fast/advanced 的属性）。
    llm_translate: model::Resolution,
    /// 设置页的草稿：provider 列表 + 两档映射 + 当前选中的 provider。
    llm_draft: model::Draft,
    /// 当前正在编辑的用途（「用途模型」框与「设为某用途」按钮的目标）。
    llm_task: model::TaskLevel,
    /// 配置文件路径注入：`None` = `$HOME/.ueberneon/llm.json`。UI 测试注入临时路径，
    /// 否则会读到开发机上真实存在的配置。
    llm_path: Option<PathBuf>,
    /// 设置页 provider 表单的四个输入框。key 框永远是空的（不回填明文），靠占位符给末四位；
    /// `llm_model` 属于**用途**，不属于 provider。
    llm_label_input: Entity<InputState>,
    llm_base_url: Entity<InputState>,
    llm_model: Entity<InputState>,
    llm_api_key: Entity<InputState>,
    /// 设置页当前页签。
    llm_tab: ModelTab,
    /// 网页获取（A2）：选中的搜索 provider、token 输入框、已保存的 token。
    /// 输入框留空 = 不修改（与 provider 表单同一条规则），所以「已保存的」要单独记。
    web_provider: String,
    /// 配置文件路径注入：`None` = `$HOME/.ueberneon/web-search.json`。
    /// UI 测试注入临时路径，否则会读到开发机上真实存在的配置。
    web_path: Option<PathBuf>,
    web_token_input: Entity<InputState>,
    web_saved_token: Option<String>,
    /// 读盘时发现的问题（坏文件 / 没有 HOME）。
    web_problem: Option<String>,
    /// 保存结果：只说一句话，不弹窗。
    web_result: Option<Result<String, String>>,
    /// 覆盖层：正在新增/编辑哪种对象；`None` = 没有打开。
    llm_editor: Option<ModelEditor>,
    /// 正在编辑的对象 id；`None` = 新增。
    llm_edit_id: Option<String>,
    /// 模型编辑器里的 API 名 / 显示名，以及它归属哪个 provider。
    llm_model_api: Entity<InputState>,
    llm_model_display: Entity<InputState>,
    llm_edit_provider: Option<String>,
    /// 打开中的下拉（同一时刻只有一个）。
    llm_select: Option<SelectTarget>,
    /// 草稿里有「没能写进磁盘」的改动：此时进设置页**不要**用磁盘内容覆盖它。
    llm_dirty: bool,
    llm_busy: bool,
    llm_result: Option<Result<String, String>>,
    probe_task: Option<gpui::Task<()>>,
    /// 「获取模型」拉到的 id（已截断到 `MODEL_LIST_CAP`），以及被丢弃的数量与错误。
    llm_models: Vec<String>,
    llm_models_dropped: usize,
    llm_models_error: Option<String>,
    models_task: Option<gpui::Task<()>>,
    /// 阅读器选区翻译：结果（原文 / 译文 / 目标语言）、在途标记与任务句柄。
    translation: Option<Translation>,
    translating: bool,
    translate_task: Option<gpui::Task<()>>,

    // ── Shell ──
    /// Top-level workspace shown in the main column.
    page: WorkspacePage,
    /// 打开的标签，按显示顺序。概览固定存在。
    tabs: Vec<DocTab>,
    active_tab: usize,
    nav_visible: bool,
    agent_visible: bool,
    focus_mode: bool,
    agent_tab: AgentPanelTab,
    /// 知识空间右侧的属性检查器默认收起，把宽度留给正文。
    knowledge_inspector: bool,
    /// Global search in the app bar. Enter hands the query to the concept search.
    global_search: Entity<InputState>,
    /// 最近的后台失败，最新在前。只在本会话内累积。
    failures: Vec<JobFailure>,
    /// 三栏的当前宽度。拖拽结束后写回偏好。
    nav_width: f32,
    agent_width: f32,
    /// 三栏的拖拽状态。
    shell_state: Entity<gpui_kit::component::ResizableState>,
    // ── 命令面板 / 导入对话框 ──
    palette_open: bool,
    palette_selected: usize,
    palette_query: Entity<InputState>,
    import_dialog_open: bool,
    /// 标签栏的「关闭其他 / 关闭全部」菜单是否展开。
    tab_menu_open: bool,
    /// 标签栏的横向滚动句柄：开/切标签后把它滚进可视区。
    tab_scroll: gpui::ScrollHandle,
    /// 标签菜单的落点：点 `⋯` 时记下鼠标位置，菜单浮在那儿（靠边会向内翻）。
    tab_menu_at: gpui::Point<gpui::Pixels>,
    /// 拆出去的副窗口不写标签列表，避免覆盖主窗口的标签偏好。
    is_secondary_window: bool,
    /// 这个窗口的外壳形态。阅读窗口在创建后立刻置为 `Reader`。
    chrome: ViewChrome,
    /// 主窗口记着那个阅读窗口的句柄：单例复用，关掉了再新开。
    reader_window: Option<gpui::WindowHandle<WorkspaceView>>,
    // ── Reader ──
    /// 左侧章节大纲。
    reader_outline: bool,
    /// 右侧材料详情 / 知识上下文。
    material_panel: MaterialPanel,
    /// 页面渲染缩放。范围 1.0–2.5。
    reader_zoom: f32,
    /// 页码跳转输入。
    page_jump: Entity<InputState>,

    center: CenterPane,
    /// Read renders the page's Markdown, Edit opens the raw editor.
    page_mode: PageMode,
    status: String,
    dirty: bool,
}

impl WorkspaceView {
    pub fn new(services: Services, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // 注册 OCR 能力：`MaterialService::page_text` 用它把扫描页补成可检索文本。
        // 只注册不加载模型——真正的模型初始化发生在第一次真的需要 OCR 时。
        reader::install_ocr_provider();
        // Input states need a `Window`, so they are created here rather than by
        // the caller — one construction path for the app and for tests.
        let editor = cx.new(|cx| TextareaState::new(window, cx));
        let search = cx.new(|cx| InputState::new(window, cx));
        let new_concept = cx.new(|cx| InputState::new(window, cx));
        let new_prereq = cx.new(|cx| InputState::new(window, cx));
        let import_path = cx.new(|cx| InputState::new(window, cx));
        let web_url = cx.new(|cx| InputState::new(window, cx));
        let material_search = cx.new(|cx| InputState::new(window, cx));
        let folder_input = cx.new(|cx| InputState::new(window, cx));
        let global_search = cx.new(|cx| InputState::new(window, cx));
        let palette_query = cx.new(|cx| InputState::new(window, cx));
        let page_jump = cx.new(|cx| InputState::new(window, cx));
        let evidence_input = cx.new(|cx| InputState::new(window, cx));
        let plan_goal_input = cx.new(|cx| InputState::new(window, cx));
        let plan_material_query = cx.new(|cx| InputState::new(window, cx));
        let note_title_input = cx.new(|cx| InputState::new(window, cx));
        let note_content_input = cx.new(|cx| TextareaState::new(window, cx));

        let loaded = model::load_at(None);
        let llm_fast = loaded.fast.clone();
        let llm_advanced = loaded.advanced.clone();
        let llm_translate =
            model::resolve_translation(&loaded.read, &model::EnvView::from_process());
        let llm_draft = loaded.draft.clone();
        let selected = llm_draft.selected();
        let llm_label_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("给这个服务起个名字（如 OpenAI / 百炼）")
                .default_value(selected.map(|p| p.name.clone()).unwrap_or_default())
        });
        let llm_base_url = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(model::DEFAULT_BASE_URL)
                .default_value(selected.map(|p| p.base_url.clone()).unwrap_or_default())
        });
        let llm_model = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(model::DEFAULT_MODEL)
                .default_value(
                    llm_draft
                        .task(model::TaskLevel::Fast)
                        .primary
                        .as_deref()
                        .and_then(|id| llm_draft.model(id))
                        .map(|m| m.api_name.clone())
                        .unwrap_or_default(),
                )
        });
        let llm_model_api =
            cx.new(|cx| InputState::new(window, cx).placeholder("模型 ID（服务端 model 参数）"));
        let llm_model_display =
            cx.new(|cx| InputState::new(window, cx).placeholder("显示名（可留空）"));
        let llm_api_key = cx.new(|cx| {
            InputState::new(window, cx)
                // 遮罩必须在 state 上开：`content_type(Password)` 只改语义，不改渲染。
                .masked(true)
                .placeholder(model::api_key_placeholder(
                    selected.map(|p| p.api_key.as_str()),
                ))
        });

        let web_loaded = websearch::load();
        let web_provider = web_loaded.config.provider.clone();
        let web_saved_token = web_loaded.config.token.clone();
        let web_problem = web_loaded.problem.clone();
        let web_token_input = cx.new(|cx| {
            InputState::new(window, cx).masked(true).placeholder(
                web_saved_token
                    .as_deref()
                    .map(websearch::mask)
                    .unwrap_or_else(|| {
                        if web_provider == "brave" {
                            "Brave 的 X-Subscription-Token".to_string()
                        } else {
                            "这个来源不需要 token".to_string()
                        }
                    }),
            )
        });

        let ui_prefs = prefs::load(&services.workspace_root);
        // 进度以库为准：旧偏好里的页码先搬一次（先到先得），再整表读进内存。
        let legacy: Vec<(String, u32)> = ui_prefs
            .positions
            .iter()
            .map(|(id, page)| (id.clone(), *page))
            .collect();
        if let Err(e) = services.material.adopt_legacy_positions(&legacy) {
            eprintln!("[pkos] 迁移阅读进度失败: {e}");
        }
        let reading_positions: std::collections::HashMap<String, u32> = services
            .material
            .all_progress()
            .unwrap_or_default()
            .into_iter()
            .map(|p| (p.material_id, p.page_index))
            .collect();
        let shell_state = cx.new(|_| gpui_kit::component::ResizableState::default());
        let verifier_handle = services.verifier.clone();
        let verifier_label = services.verifier_label.clone();
        let math_handle = services.math.clone();
        let math_label = services.math_label.clone();
        let mut view = Self {
            knowledge: services.knowledge,
            learner: services.learner,
            material: services.material,
            workspace_root: services.workspace_root,
            rows: Vec::new(),
            selected_evidence: Vec::new(),
            row_menu: None,
            row_menu_at: gpui::Point::default(),
            selected: None,
            materials: Vec::new(),
            current_material: None,
            material_folders: Vec::new(),
            material_folder_items: std::collections::HashMap::new(),
            material_filter: MaterialFilter::All,
            collapsed_folders: std::collections::HashSet::new(),
            folder_input,
            folder_renaming: None,
            folder_input_open: false,
            folder_pending_delete: None,
            covers: std::collections::HashMap::new(),
            cover_jobs: std::collections::HashSet::new(),
            cover_failed: std::collections::HashSet::new(),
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
            reading_positions,
            progress_last: std::collections::HashMap::new(),
            pdf_cache: reader::PdfCache::default(),
            selection: None,
            process_scroll: std::cell::RefCell::new(std::collections::HashMap::new()),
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
            proposals: Vec::new(),
            deepening: false,
            open_proposal: None,
            proposal_sub: ProposalSub::default(),
            proposal_steps: std::collections::HashSet::new(),
            proposal_diffs: std::collections::HashMap::new(),
            verifier: verifier_handle,
            verifier_label,
            math: math_handle,
            math_label,
            page_render: None,
            plans: Vec::new(),
            open_plan: None,
            plan_stages: Vec::new(),
            plan_next: Vec::new(),
            plan_sub: PlanSub::default(),
            plan_delete_armed: false,
            plan_goal_input,
            planning: false,
            plan_material_query,
            plan_material_results: Vec::new(),
            plan_material_searching: false,
            plan_material_downloading: None,
            plan_resources: Vec::new(),
            plan_knowledge: Vec::new(),
            working_notes: Vec::new(),
            note_title_input,
            note_content_input,
            editing_note_id: None,
            sessions: Vec::new(),
            active_session: None,
            editor,
            search,
            new_concept,
            new_prereq,
            import_path,
            web_url,
            material_search,
            hits: Vec::new(),
            active_hit: None,
            hit_highlight: None,
            sections: Vec::new(),
            candidates: Vec::new(),
            pending_relations: Vec::new(),
            chat_sessions: Vec::new(),
            chat_process_open: std::collections::HashSet::new(),
            chat_renders: std::sync::Mutex::new(std::collections::HashMap::new()),
            chat_menu: None,
            chat_menu_at: gpui::Point::default(),
            chat_delete_armed: None,
            candidate_count: 0,
            chat_tabs: std::collections::BTreeMap::new(),
            active_chat: None,
            learner_overview: None,
            evidence_kind: ueberneon_domain::EvidenceType::SelfAssessment,
            evidence_input,
            scanning: false,
            scan_task: None,
            plan_task: None,
            plan_search_task: None,
            plan_download_task: None,
            curate_task: None,
            importing: false,
            import_task: None,
            import_progress_task: None,
            llm_fast,
            llm_advanced,
            llm_translate,
            llm_draft,
            llm_task: model::TaskLevel::Fast,
            llm_path: None,
            llm_label_input,
            llm_base_url,
            llm_model,
            llm_api_key,
            translation: None,
            translating: false,
            translate_task: None,
            llm_tab: ModelTab::Providers,
            web_provider,
            web_path: None,
            web_token_input,
            web_saved_token,
            web_problem,
            web_result: None,
            llm_editor: None,
            llm_edit_id: None,
            llm_model_api,
            llm_model_display,
            llm_edit_provider: None,
            llm_select: None,
            llm_dirty: false,
            llm_busy: false,
            llm_result: None,
            probe_task: None,
            llm_models: Vec::new(),
            llm_models_dropped: 0,
            llm_models_error: None,
            models_task: None,
            // 打开就在对话里：中间区默认是对话，不是 Wiki 正文。
            center: CenterPane::Chat,
            // Reading is the default: the Wiki is mostly written by the Agent and
            // approved by the user, so the common visit is "read what is here".
            page_mode: match ui_prefs.reading {
                prefs::ReadingMode::Read => PageMode::Read,
                prefs::ReadingMode::Edit => PageMode::Edit,
            },
            // 打开就在对话里（2026-11-24 用户拍板）：概览不再是默认落点。
            page: WorkspacePage::Chat,
            tabs: vec![DocTab::new(TabKind::Overview, "概览")],
            active_tab: 0,
            plan_context: ui_prefs.plan_context,
            proposal_context: ui_prefs.proposal_context,
            nav_visible: ui_prefs.nav_visible,
            agent_visible: ui_prefs.agent_visible,
            focus_mode: false,
            agent_tab: AgentPanelTab::Chat,
            knowledge_inspector: false,
            global_search,
            failures: Vec::new(),
            nav_width: ui_prefs.nav_width,
            agent_width: ui_prefs.agent_width,
            shell_state,
            palette_open: false,
            palette_selected: 0,
            palette_query,
            import_dialog_open: false,
            tab_menu_open: false,
            tab_scroll: gpui::ScrollHandle::new(),
            tab_menu_at: gpui::Point::default(),
            is_secondary_window: false,
            chrome: ViewChrome::Full,
            reader_window: None,
            reader_outline: true,
            material_panel: MaterialPanel::None,
            reader_zoom: 1.5,
            page_jump,
            status: String::new(),
            dirty: false,
        };

        // 拖拽结束后才发 Resized（不是每一帧），所以这里写文件不会打断拖动。
        cx.subscribe_in(
            &view.shell_state,
            window,
            |this, state, _: &gpui_kit::component::ResizablePanelEvent, _, cx| {
                let sizes = state.read(cx).sizes().clone();
                this.capture_widths(&sizes);
                this.persist_ui(cx);
            },
        )
        .detach();

        view.search
            .update(cx, |s, cx| s.set_placeholder("搜索概念…", window, cx));
        view.new_concept.update(cx, |s, cx| {
            s.set_placeholder("新概念名称，回车创建", window, cx)
        });
        view.new_prereq.update(cx, |s, cx| {
            s.set_placeholder("添加前置知识，回车确认", window, cx)
        });
        view.import_path.update(cx, |s, cx| {
            s.set_placeholder("PDF 绝对路径，或点「选择文件…」", window, cx)
        });
        view.global_search.update(cx, |s, cx| {
            s.set_placeholder("搜索概念、材料、计划…", window, cx)
        });
        view.palette_query.update(cx, |s, cx| {
            s.set_placeholder("输入命令或关键词…", window, cx)
        });
        view.page_jump
            .update(cx, |s, cx| s.set_placeholder("页码", window, cx));

        // 命令面板：输入即过滤，回车执行第一项。
        cx.subscribe_in(
            &view.palette_query,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    this.palette_selected = 0;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    this.run_selected_palette(window, cx);
                }
                _ => {}
            },
        )
        .detach();

        // 页码跳转：只接受有效页，越界夹到最后一页。
        cx.subscribe_in(
            &view.page_jump,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let raw = this.page_jump.read(cx).value().to_string();
                    match raw.trim().parse::<u32>() {
                        Ok(page) if page > 0 => {
                            this.jump_to_page(page - 1, cx);
                            this.page_jump
                                .update(cx, |s, cx| s.set_value("", window, cx));
                        }
                        _ => {
                            this.status = "页码必须是正整数".into();
                            cx.notify();
                        }
                    }
                }
            },
        )
        .detach();

        // 全局搜索：回车把关键词交给知识空间的概念搜索并跳过去。
        cx.subscribe_in(
            &view.global_search,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let query = this.global_search.read(cx).value().trim().to_string();
                    if query.is_empty() {
                        this.status = "全局搜索：请输入关键词".into();
                        cx.notify();
                        return;
                    }
                    this.search
                        .update(cx, |s, cx| s.set_value(&query, window, cx));
                    this.reload(window, cx);
                    this.go_to(WorkspacePage::Knowledge, window, cx);
                    this.status = format!("全局搜索：{query}");
                    cx.notify();
                }
            },
        )
        .detach();

        // The editor is the only place page text changes, so this is where
        // "unsaved" and the cached preview both start.
        cx.subscribe_in(
            &view.editor,
            window,
            |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.dirty = true;
                    // The preview (and its formulas) must follow the text.
                    this.page_render = None;
                    cx.notify();
                }
            },
        )
        .detach();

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

        cx.subscribe_in(
            &view.material_search,
            window,
            |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.run_material_search(cx);
                }
            },
        )
        .detach();

        view.reload(window, cx);
        if !view.rows.is_empty() {
            view.select(0, window, cx);
        }

        view.reload_materials(cx);
        view.reload_material_folders(cx);
        view.reload_pending_relations(cx);
        view.reload_candidate_count();
        view.reload_chat_sessions();
        view.reload_plans(cx);
        // 提案在启动时就要读：导航徽标的待审数量、提案页的列表都靠这份数据。
        // 以前只有「刷新」和深度整理结束时才读，重启后徽标恒为 0。
        view.reload_proposals(cx);
        view.restore_tabs(&ui_prefs, window, cx);
        // 恢复完页签后仍然落在对话：有对话页签就切过去，没有就开一个。
        view.ensure_chat_tab(window, cx);
        if let Some(path) = services.pending_import {
            view.import_file(path, cx);
        }
        if view.current_material.is_some() && !view.page_loading {
            // 恢复标签时已经发过一次加载（jump_to_page），这里再发一次会用同范围的
            // 新 generation 顶掉它，让「重启回到上次页」静默失效。
            view.defer_page_load(cx);
        }

        view
    }

    // ── Concepts ───────────────────────────────────────────────────────────

    /// 打开（或收起）第 `ix` 行的行级菜单。
    ///
    /// 两个触发器（右键、行尾「⋯」）都只调这一个方法：它先把选中切到该行（连同编辑器
    /// 重载与 `dirty` 复位），再切换菜单。把逻辑放在这里而不是闭包里，是因为闭包测不到。
    pub(crate) fn open_row_menu(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix >= self.rows.len() {
            return;
        }
        self.select(ix, window, cx);
        self.row_menu_at = window.mouse_position();
        let id = self.rows[ix].concept.id.clone();
        self.row_menu = if self.row_menu.as_deref() == Some(id.as_str()) {
            None
        } else {
            Some(id)
        };
        cx.notify();
    }

    /// 把**第 `ix` 行**的概念转正式（人工动作）。
    ///
    /// 按行身份而不是"当前选中"：行级菜单可以开在没被选中的那一行上，
    /// 用 `selected` 会把别的概念写成正式（评审 P0-1）。
    /// 没有依据时状态不变，只在状态栏说明原因。
    pub(crate) fn promote_concept_at(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(ix) else { return };
        let id = row.concept.id.clone();
        let title = self.rows[ix].concept.title.clone();
        match self.knowledge.promote_concept(&id) {
            Ok(()) => {
                self.status = format!("「{title}」已转正式");
                if let Ok(c) = self.knowledge.get_concept(&id) {
                    if let Some(c) = c {
                        self.rows[ix].concept = c;
                    }
                }
            }
            Err(e) => self.status = format!("不能转正式：{e}"),
        }
        self.row_menu = None;
        cx.notify();
    }

    // ── Materials ──────────────────────────────────────────────────────────

    /// 从**原件**重新解析当前材料：补上行字符区间，让引用能高亮。
    ///
    /// 用它的场合：材料是老版本解析器导进来的（`locator` 里的行没有字符区间），
    /// 引用只能「跳页不高亮」。与导入同一条纪律——阻塞解析放后台线程，进度走
    /// channel，状态栏说话；OCR 补写的页由 `MaterialService::reparse` 保住。
    fn reparse_current_material(&mut self, cx: &mut Context<Self>) {
        let Some(ix) = self.current_material else {
            self.status = "先选一份材料，再重新解析".into();
            cx.notify();
            return;
        };
        let Some(material_id) = self.materials.get(ix).map(|row| row.material.id.clone()) else {
            self.status = "先选一份材料，再重新解析".into();
            cx.notify();
            return;
        };
        if self.importing {
            self.status = "上一份材料还在解析，请等一下".into();
            cx.notify();
            return;
        }
        self.importing = true;
        self.status = "正在重新解析 …".into();
        cx.notify();

        let service = self.material.clone();
        let (progress_tx, mut progress_rx) = tokio::sync::mpsc::unbounded_channel::<(u32, u32)>();
        self.import_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let mut last_sent = 0u32;
                    let mut report = |done: u32, total: u32| {
                        if done == total || done.saturating_sub(last_sent) >= 25 {
                            last_sent = done;
                            let _ = progress_tx.send((done, total));
                        }
                    };
                    service.reparse_with_progress(&material_id, &mut report)
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.importing = false;
                match result {
                    Ok(report) => {
                        this.status = report.summary();
                        this.reload_materials(cx);
                        // 块被整批重写过：命中列表与当前页文本都作废，重取。
                        this.hits.clear();
                        this.active_hit = None;
                        let page = this.page_index;
                        this.jump_to_page(page, cx);
                    }
                    Err(e) => this.record_failure("材料重新解析", e.to_string()),
                }
                cx.notify();
            });
        }));

        self.import_progress_task = Some(cx.spawn(async move |this, cx| {
            while let Some((done, total)) = progress_rx.recv().await {
                let _ = this.update(cx, |this, cx| {
                    if !this.importing {
                        return;
                    }
                    this.status = format!("正在重新解析 {done}/{total} 页 …");
                    cx.notify();
                });
            }
        }));
    }

    /// The whole import pipeline, triggered by the button, the path field, or
    /// the command line. Import is Level 1 only: original file + text blocks.
    ///
    /// Runs off the UI thread: a full parse is one PDFium text call per page, so
    /// an 800-page book used to freeze the window for seconds. `background_spawn`
    /// is a real thread pool, not an async reactor, which is what a blocking
    /// parse needs.
    fn import_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.importing {
            self.status = "上一份材料还在导入，请等一下".into();
            cx.notify();
            return;
        }
        self.importing = true;
        self.status = format!("正在导入 {} …", path.display());
        eprintln!("[pkos] 导入开始: {}", path.display());
        cx.notify();

        let service = self.material.clone();
        // Progress channel: the parse runs on a blocking thread, the status bar
        // lives on the UI thread, so progress has to travel.
        let (progress_tx, mut progress_rx) = tokio::sync::mpsc::unbounded_channel::<(u32, u32)>();
        self.import_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    // One message per 25 pages: a 5400-page book would otherwise
                    // repaint the header 5400 times.
                    let mut last_sent = 0u32;
                    let mut report = |done: u32, total: u32| {
                        if done == total || done.saturating_sub(last_sent) >= 25 {
                            last_sent = done;
                            let _ = progress_tx.send((done, total));
                        }
                    };
                    service.import_with_progress(&path, None, &mut report)
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.importing = false;
                match result {
                    Ok(report) => {
                        eprintln!(
                            "[pkos] 导入完成: {} 页 / {} 块 / {} 条警告",
                            report.page_count,
                            report.block_count,
                            report.warnings.len()
                        );
                        let mut status = report.summary();
                        if let Some(first) = report.warnings.first() {
                            status = format!("{status}（{first}）");
                        }
                        this.status = status;
                        this.reload_materials(cx);
                        if let Some(ix) = this
                            .materials
                            .iter()
                            .position(|m| m.material.id == report.material.id)
                        {
                            this.current_material = Some(ix);
                            this.hits.clear();
                            this.active_hit = None;
                            this.attach_material_tab(cx);
                            // 新导入的书从第 1 页开始：只删掉旧写法会让视口停在上本书的位置。
                            this.jump_to_page(0, cx);
                        }
                    }
                    Err(e) => {
                        eprintln!("[pkos] 导入失败: {e}");
                        this.record_failure("材料导入", e.to_string());
                    }
                }
                cx.notify();
            });
        }));

        self.import_progress_task = Some(cx.spawn(async move |this, cx| {
            while let Some((done, total)) = progress_rx.recv().await {
                let _ = this.update(cx, |this, cx| {
                    // A late message must not overwrite the final summary.
                    if !this.importing {
                        return;
                    }
                    this.status = format!("正在导入 {done}/{total} 页 …");
                    cx.notify();
                });
            }
        }));
    }

    fn import_from_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.import_path.read(cx).value().trim().to_string();
        if raw.is_empty() {
            self.status = "请输入 PDF 路径，或点击「选择文件…」".into();
            cx.notify();
            return;
        }
        let path = PathBuf::from(shellexpand_home(&raw));
        self.import_path
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.import_file(path, cx);
    }

    /// Native file picker, **asynchronously**.
    ///
    /// `rfd::FileDialog::pick_file()` runs a nested modal event loop on the UI
    /// thread while GPUI still holds its `App` borrow. The first event that
    /// nested loop dispatches reenters the borrow and aborts the process with
    /// "RefCell already borrowed" — clicking 选择材料 crashed the app 100% of the
    /// time. GPUI's own prompt posts the dialog and hands the result back
    /// through a channel, so the UI thread never reenters itself.
    ///
    /// The typed-path field stays as a fallback for headless or broken
    /// environments.
    fn pick_and_import(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择要导入的材料".into()),
        });
        self.status = "等待选择文件…".into();
        cx.notify();

        cx.spawn(async move |this, cx| {
            // Every branch is distinct on purpose. "选完文件什么都没发生" is
            // otherwise indistinguishable between cancel, a platform that
            // cannot return a usable path (sandboxed URL), and a dead channel.
            let outcome = match receiver.await {
                Ok(Ok(Some(paths))) if !paths.is_empty() => Ok(paths),
                // The panel came back with nothing usable — on macOS this is
                // usually a security-scoped URL that cannot be turned into a
                // path, which is not the same as the user cancelling.
                Ok(Ok(Some(_))) => {
                    Err("选择器没有返回可用路径（可能是沙箱 URL 或权限问题）".to_string())
                }
                Ok(Ok(None)) => Err("已取消选择".to_string()),
                // The platform refused to show a dialog at all.
                Ok(Err(e)) => Err(format!("打开文件选择器失败: {e}")),
                Err(_) => Err("已取消选择（选择器通道中断）".to_string()),
            };
            eprintln!("[pkos] 文件选择结果: {outcome:?}");

            let paths = match outcome {
                Ok(paths) => paths,
                Err(message) => {
                    let reported = this.update(cx, |this, cx| {
                        this.status = if message.starts_with("已取消") {
                            message
                        } else {
                            format!("{message}；也可以直接填路径导入")
                        };
                        cx.notify();
                    });
                    if reported.is_err() {
                        eprintln!("[pkos] 更新状态失败：视图已消失");
                    }
                    return;
                }
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            if this
                .update(cx, |this, cx| this.import_file(path, cx))
                .is_err()
            {
                eprintln!("[pkos] 启动导入失败：视图已消失");
            }
        })
        .detach();
    }
}

impl Render for WorkspaceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let trace = frame_trace_begin();
        let element = match self.chrome {
            ViewChrome::Full => self.render_shell(window, cx),
            ViewChrome::Reader => shell::reader::render(self, window, cx),
        };
        frame_trace_end(trace);
        element
    }
}

impl WorkspaceView {
    // ── 网页获取（A2）──────────────────────────────────────────────────────

    fn resolution(&self, purpose: model::TaskLevel) -> &model::Resolution {
        match purpose {
            model::TaskLevel::Fast => &self.llm_fast,
            model::TaskLevel::Advanced => &self.llm_advanced,
            model::TaskLevel::Translate => &self.llm_translate,
        }
    }

    /// 记录一次后台失败：状态栏给一句话，活动页签留下完整记录。
    pub(crate) fn record_failure(&mut self, scope: &'static str, message: impl Into<String>) {
        let message = message.into();
        self.status = format!("{scope}失败：{message}");
        self.failures.insert(
            0,
            JobFailure {
                scope,
                message,
                at: chrono::Local::now(),
            },
        );
        self.failures.truncate(20);
    }

    pub(crate) fn clear_failures(&mut self) {
        self.failures.clear();
        self.status = "已清除失败记录".into();
    }

    /// 界面偏好落盘。只在用户真的改了布局时调用，渲染路径不写文件。
    fn persist_ui(&mut self, cx: &Context<Self>) {
        self.sync_active_tab(cx);
        // 副窗口只更新布局/主题，不覆盖主窗口的标签列表。
        if self.is_secondary_window {
            let mut p = prefs::load(&self.workspace_root);
            p.dark = cx.theme().mode.is_dark();
            p.nav_visible = self.nav_visible;
            p.agent_visible = self.agent_visible;
            p.plan_context = self.plan_context;
            p.proposal_context = self.proposal_context;
            p.reading = match self.page_mode {
                PageMode::Read => prefs::ReadingMode::Read,
                PageMode::Edit => prefs::ReadingMode::Edit,
            };
            p.nav_width = self.nav_width;
            p.agent_width = self.agent_width;
            // 页签是界面状态：关窗后再开，还是那几本。
            p.reader_tabs = self.reader_tab_ids();
            p.reader_active = self.active_tab;
            prefs::save(&self.workspace_root, &p);
            return;
        }
        let prefs = prefs::UiPrefs {
            dark: cx.theme().mode.is_dark(),
            nav_visible: self.nav_visible,
            agent_visible: self.agent_visible,
            plan_context: self.plan_context,
            proposal_context: self.proposal_context,
            reading: match self.page_mode {
                PageMode::Read => prefs::ReadingMode::Read,
                PageMode::Edit => prefs::ReadingMode::Edit,
            },
            nav_width: self.nav_width,
            agent_width: self.agent_width,
            tabs: self.tabs.iter().map(DocTab::pref).collect(),
            active_tab: self.active_tab,
            // 页码已经搬进 `material_progress`：偏好文件不再写它，两个窗口同时开
            // 也就不会再互相覆盖。
            positions: std::collections::HashMap::new(),
            reader_tabs: self.reader_tab_ids(),
            reader_active: self.active_tab,
        };
        prefs::save(&self.workspace_root, &prefs);
    }

    /// 把拖拽后的宽度记到视图状态，顺序取决于当前显示了哪几栏。
    fn capture_widths(&mut self, sizes: &[gpui::Pixels]) {
        match (self.nav_visible, self.agent_visible) {
            (true, true) if sizes.len() >= 3 => {
                self.nav_width = sizes[0].as_f32();
                self.agent_width = sizes[2].as_f32();
            }
            (true, false) if sizes.len() >= 2 => {
                self.nav_width = sizes[0].as_f32();
            }
            (false, true) if sizes.len() >= 2 => {
                self.agent_width = sizes[1].as_f32();
            }
            _ => {}
        }
    }

    pub(crate) fn set_nav_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.nav_visible == visible {
            return;
        }
        self.nav_visible = visible;
        self.persist_ui(cx);
        cx.notify();
    }

    pub(crate) fn set_agent_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.agent_visible == visible {
            return;
        }
        self.agent_visible = visible;
        self.persist_ui(cx);
        cx.notify();
    }
}

/// Badge label for a learner status, plus the theme colour it should use.
/// `Unknown` returns `None` so no badge is shown: absence of a badge means
/// "no evidence yet", which is deliberately different from "weak".
///
/// The levels map onto the four knowledge-gap classifications the Agent emits:
/// Unknown -> Uncertain, Introduced -> Missing, Understanding -> Derivable,
/// Proficient/Mastered -> Known.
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

fn stat_chip(label: &'static str, value: usize, color: gpui::Hsla) -> impl IntoElement {
    h_flex()
        .gap_1()
        .child(
            div()
                .text_base()
                .font_semibold()
                .text_color(color)
                .child(value.to_string()),
        )
        .child(div().child(label))
}

fn learner_status_label(status: ueberneon_domain::LearnerStatus) -> &'static str {
    use ueberneon_domain::LearnerStatus as S;
    match status {
        S::Unknown => "未评估",
        S::Introduced => "已接触",
        S::Understanding => "基本理解",
        S::Proficient => "能够独立使用",
        S::Mastered => "有充分证据掌握",
    }
}

fn plan_status_badge(
    status: ueberneon_domain::PlanStatus,
    cx: &mut Context<WorkspaceView>,
) -> (&'static str, gpui::Hsla) {
    use ueberneon_domain::PlanStatus as P;
    let theme = cx.theme();
    match status {
        P::Draft => ("草稿", theme.muted_foreground),
        P::Planning => ("规划中", theme.blue),
        P::Ready => ("就绪", theme.blue),
        P::Active => ("进行中", theme.green),
        P::Paused => ("已暂停", theme.yellow),
        P::Completed => ("已完成", theme.green),
        P::Archived => ("已归档", theme.muted_foreground),
    }
}

fn stage_status_label(status: ueberneon_domain::StageStatus) -> &'static str {
    use ueberneon_domain::StageStatus as S;
    match status {
        S::Locked => "未解锁",
        S::Available => "可开始",
        S::Active => "进行中",
        S::Completed => "已完成",
    }
}

fn ability_label(ability: ueberneon_domain::Ability) -> &'static str {
    use ueberneon_domain::Ability as A;
    match ability {
        A::Recognize => "识别",
        A::Explain => "解释",
        A::Derive => "推导",
        A::Apply => "应用",
        A::Transfer => "迁移",
    }
}

/// Human-readable form of a relation type, for the review panel.
struct RelationKind {
    name: &'static str,
    arrow: &'static str,
    explanation: &'static str,
}

impl RelationKind {
    fn label(&self) -> &'static str {
        self.name
    }
    fn arrow(&self) -> &'static str {
        self.arrow
    }
    fn explain(&self) -> &'static str {
        self.explanation
    }
}

fn relation_type_label(kind: ueberneon_domain::KnowledgeRelationType) -> RelationKind {
    use ueberneon_domain::KnowledgeRelationType as K;
    match kind {
        K::PrerequisiteOf => RelationKind {
            name: "前置",
            arrow: "→ 需要先学 →",
            explanation: "左边是学右边之前需要掌握的知识。接受后会进入前置链。",
        },
        K::DerivedFrom => RelationKind {
            name: "推导",
            arrow: "← 由…推出 ←",
            explanation: "左边由右边推导而来。",
        },
        K::RelatedTo => RelationKind {
            name: "相关",
            arrow: "↔",
            explanation: "两者相关，但没有方向性依赖。",
        },
        K::PartOf => RelationKind {
            name: "属于",
            arrow: "⊂",
            explanation: "左边是右边的一部分。",
        },
        K::SupportedBy => RelationKind {
            name: "支持",
            arrow: "← 支持 ←",
            explanation: "左边得到右边支持。",
        },
        K::Contradicts => RelationKind {
            name: "矛盾",
            arrow: "✕",
            explanation: "两者存在冲突，需要人工判断。",
        },
        K::AppliedIn => RelationKind {
            name: "应用",
            arrow: "⇒",
            explanation: "左边应用于右边。",
        },
        K::RepresentedBy => RelationKind {
            name: "表示",
            arrow: "≡",
            explanation: "左边可以用右边表示。",
        },
    }
}

/// Badge label + colour for a candidate status. `accepted` is the only state
/// that means "this is now curated knowledge".
fn candidate_badge(
    status: ueberneon_domain::CandidateStatus,
    cx: &mut Context<WorkspaceView>,
) -> (&'static str, gpui::Hsla) {
    use ueberneon_domain::CandidateStatus as S;
    let theme = cx.theme();
    match status {
        S::Extracted => ("已抽取", theme.blue),
        S::Matched => ("命中已有", theme.green),
        S::Proposed => ("提议", theme.blue),
        S::Uncertain => ("待确认", theme.yellow),
        S::Accepted => ("已沉淀", theme.green),
        S::Rejected => ("已拒绝", theme.muted_foreground),
    }
}

/// 把库里一个会话的消息分组为「一轮一块」。
///
/// 分组规则：遇到 `user` 开始新的一轮；`input`（模型收到的输入）、`assistant`、
/// `tool` 都归到当前轮。`tool` 结果按 `tool_call_id` 配回它那次调用。
/// 一轮里的一个过程步骤：一段思考，或一次工具调用。
///
/// 对话里**一轮只有一个过程块**（`RenderedTurn.process`）：堆叠难看的根源是
/// 每一段思考、每一次工具各占一块，这里把它们收成一条有序清单。
#[derive(Clone, Debug, PartialEq)]
pub enum ProcessStep {
    /// 一段思考（库里一行 assistant 的 `reasoning_content`）。
    Thinking(String),
    /// 一次工具调用。`status` 只有流式期间知道——库里只存调用本身。
    Tool {
        name: String,
        summary: String,
        status: Option<String>,
    },
}

/// 过程块的标题计数：`(几段思考, 几次工具)`。
fn process_counts(steps: &[ProcessStep]) -> (usize, usize) {
    let thoughts = steps
        .iter()
        .filter(|step| matches!(step, ProcessStep::Thinking(_)))
        .count();
    (thoughts, steps.len() - thoughts)
}

/// 上下文视图里的一块：**库里真实的一条 message**。
///
/// `request` 行不进列表——它是"这次请求发了什么"的日志，每次都带着整段历史，
/// 列出来就是成片重复；要看的是 message 记录本身。
struct ContextEntry {
    /// 消息 id（展开状态的 key）。
    key: String,
    /// 左侧标签：`你` / `Agent` / `工具返回 · WebSearch`。
    label: String,
    /// 收起时露出的那一行（≤60 字，单行）。
    preview: String,
    /// 展开后的正文（Markdown；记录类内容已经围栏）。
    body: String,
    /// 要不要跑公式（只有 Agent 的正文要）。
    with_math: bool,
    /// 本地时间 `HH:MM:SS`。
    at: String,
}

/// 一段文字的预览：第一行非空内容，最多 60 字。
fn preview_line(text: &str) -> String {
    let line = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("")
        .trim();
    // `truncate` 会把省略号算在返回值里，所以留一格给它。
    truncate(line, 59)
}

fn hhmmss(at: chrono::DateTime<chrono::Utc>) -> String {
    at.with_timezone(&chrono::Local)
        .format("%H:%M:%S")
        .to_string()
}

/// 材料页空空如也时该说什么。两件事不能混：
///
/// - **库里有材料、只是这次没打开**：提示去左边选一份；
/// - **库里真的什么都没有**：提示去导入。
///
/// 早先只有后一句，于是「启动不再自动选中第一份」（`reload_materials`）之后，
/// 库里有五本书的用户会看到「还没有材料」——和他的库直接矛盾。
fn materials_hint(has_materials: bool) -> &'static str {
    if has_materials {
        "左侧选一份材料开始读"
    } else {
        "还没有材料。左侧「选择文件…」导入 PDF。"
    }
}

/// 把库里的消息排成上下文的块。纯函数，便于直接喂记录测。
///
/// 只保留真的和模型交换过的 message：`user` / `assistant` / `tool`（旧库的
/// `input` 行当成"模型收到的输入"）。`request` 与 `system` 行跳过（见 `ContextEntry`）。
fn context_entries(messages: &[ueberneon_storage::store::ChatMessageRecord]) -> Vec<ContextEntry> {
    let mut entries = Vec::new();
    for m in messages {
        let at = hhmmss(m.created_at);
        match m.role.as_str() {
            "user" => entries.push(ContextEntry {
                key: m.id.clone(),
                label: "你".into(),
                preview: preview_line(&m.content),
                body: m.content.clone(),
                with_math: false,
                at,
            }),
            "context" => entries.push(ContextEntry {
                key: m.id.clone(),
                label: "候选材料".into(),
                preview: preview_line(&m.content),
                // 候选材料是材料正文：原样围栏，不跑 markdown 也不跑公式。
                body: fenced_markdown(&m.content),
                with_math: false,
                at,
            }),
            "system" => entries.push(ContextEntry {
                key: m.id.clone(),
                label: "系统提示".into(),
                preview: preview_line(&m.content),
                body: fenced_markdown(&m.content),
                with_math: false,
                at,
            }),
            "assistant" => {
                // 一条 assistant message 里可能同时有思考、工具调用、正文。
                // 揉成一块读不出层次（用户：思考和正文怎么在一个块里了），
                // 所以拆成子条目——仍然隶属于**同一条 message**，key 带后缀。
                let reasoning = m
                    .reasoning
                    .as_deref()
                    .filter(|text| !text.trim().is_empty());
                if let Some(reasoning) = reasoning {
                    entries.push(ContextEntry {
                        key: format!("{}-think", m.id),
                        label: format!("思考 · {} 字", reasoning.chars().count()),
                        preview: preview_line(reasoning),
                        body: fenced_markdown(reasoning),
                        with_math: false,
                        at: at.clone(),
                    });
                }
                let calls: Vec<llm::ToolCall> = m
                    .tool_calls_json
                    .as_deref()
                    .and_then(|json| serde_json::from_str(json).ok())
                    .unwrap_or_default();
                for (ix, call) in calls.iter().enumerate() {
                    entries.push(ContextEntry {
                        key: format!("{}-tool-{ix}", m.id),
                        label: format!("工具调用 · {}", call.name),
                        preview: preview_line(&call.arguments),
                        body: fenced_markdown(&format!("{}\n参数：{}", call.name, call.arguments)),
                        with_math: false,
                        at: at.clone(),
                    });
                }
                if !m.content.trim().is_empty() {
                    entries.push(ContextEntry {
                        key: m.id.clone(),
                        label: "Agent".into(),
                        preview: preview_line(&m.content),
                        body: m.content.clone(),
                        // 只有正文（回答）可能带公式。
                        with_math: true,
                        at: at.clone(),
                    });
                }
            }
            "tool" => {
                let name = m.tool_name.clone().unwrap_or_else(|| "工具".into());
                entries.push(ContextEntry {
                    key: m.id.clone(),
                    label: format!("工具返回 · {name}"),
                    preview: preview_line(&m.content),
                    body: fenced_markdown(&m.content),
                    with_math: false,
                    at,
                });
            }
            "input" => entries.push(ContextEntry {
                key: m.id.clone(),
                label: "输入 · 模型收到的".into(),
                preview: preview_line(&m.content),
                body: fenced_markdown(&m.content),
                with_math: false,
                at,
            }),
            // `request`（请求 payload）与 `system` 不是 message 记录本身。
            _ => {}
        }
    }
    entries
}

/// 把一段文本**原样**放进 Markdown 代码块：不跑 markdown 语法，也不跑公式。
///
/// 思考内容与上下文里的输入/工具步骤都是模型的草稿：里面的 `$$`、`*`、`- `
/// 只是字符，被当成语法渲染就会误排；`$$` 更糟——它会让 LaTeX 切分把整段
/// 当公式送去渲染子进程。围起来还多一层保险：`ueberneon_math::latex::split`
/// 遇到围栏整段跳过（`crates/math/src/latex.rs:31`）。
///
/// 围栏长度取正文里最长的反引号串 +1（至少三个），否则正文里的 ``` 会把它
/// 提前闭合。
fn fenced_markdown(text: &str) -> String {
    let mut longest = 0usize;
    let mut run = 0usize;
    for ch in text.chars() {
        if ch == '`' {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    let fence = "`".repeat((longest + 1).max(3));
    format!("{fence}\n{}\n{fence}", text.trim_end())
}

/// 过程块的一行标题。流式与落地共用一份文案，免得两处慢慢走散。
///
/// 收起时只说"有多少"；展开时（还在跑）说的是"正在干什么"。
/// 过程块的最大高度：超过就出内部滚动条。
const PROCESS_MAX_H: f32 = 320.0;
/// 滚动条宽度（px）。
const PROCESS_BAR_W: f32 = 4.0;

/// 这一下滚轮要不要留在过程块里。
///
/// **符号约定**（实机日志校准过，别凭直觉）：gpui 的 `delta.y` 为**负**表示往下滚
/// （内容上移、`offset` 减小），为正表示往上滚。`offset.y`：0 是顶部，`-max` 是底部；
/// 滚动监听会先累加再交给绘制阶段夹取，所以现场可能读到越界的值（`-4684` 而
/// `max` 只有 `4403`），这里先夹回 `[-max, 0]` 再判断。
///
/// 还有余量就截断（只动过程块），没有余量就放给外层。
fn keep_wheel_inside(delta_y: f32, offset_y: f32, max_y: f32) -> bool {
    if max_y <= 0.0 || delta_y == 0.0 {
        return false;
    }
    let offset_y = offset_y.clamp(-max_y, 0.0);
    if delta_y < 0.0 {
        offset_y > -max_y
    } else {
        offset_y < 0.0
    }
}

/// 滚动条滑块：`(距顶部, 高度)`；内容没溢出返回 `None`。
///
/// 高度按视口²/内容算（内容 = 视口 + 可滚距离），最矮 24px 保证能看见。
fn scrollbar_thumb(view_h: f32, offset_y: f32, max_y: f32) -> Option<(f32, f32)> {
    if view_h <= 0.0 || max_y <= 0.0 {
        return None;
    }
    let content = view_h + max_y;
    let height = (view_h * view_h / content).clamp(24.0_f32.min(view_h), view_h);
    let travel = (view_h - height).max(0.0);
    let progress = (-offset_y / max_y).clamp(0.0, 1.0);
    Some((progress * travel, height))
}

fn process_title(steps: &[ProcessStep], collapsed: bool) -> String {
    let (thoughts, tools) = process_counts(steps);
    if collapsed {
        return format!("过程 · {thoughts} 段思考 · {tools} 次工具");
    }
    match steps.last() {
        Some(ProcessStep::Thinking(text)) => {
            format!("过程 · 思考中… {} 字", text.chars().count())
        }
        Some(ProcessStep::Tool {
            name,
            status: Some(status),
            ..
        }) => format!("过程 · 调用 {name} · {status}"),
        _ => format!("过程 · {thoughts} 段思考 · {tools} 次工具"),
    }
}

/// 工具调用的一行摘要：挑最像"查什么"的那个参数，截断成一行。
///
/// 参数与结果全文不在这里——那属于「上下文」视图，对话里摊开只会盖住正文。
fn tool_args_summary(args: &serde_json::Value) -> String {
    for field in ["query", "q", "url", "path", "name", "title"] {
        if let Some(value) = args.get(field).and_then(|v| v.as_str())
            && !value.trim().is_empty()
        {
            return truncate(value.trim(), 48);
        }
    }
    String::new()
}

/// 流式块被切成的东西：一轮的过程（思考与工具）、一段正文。
///
/// 顺序就是 `segments` 的顺序——先想什么、再调什么、最后答什么，这个顺序本身
/// 就是信息（老项目 `render_segments` 也是按 segments 走的）。
#[derive(Clone, Debug, PartialEq)]
enum LiveBlock {
    /// 这一轮到目前为止的过程（思考段 + 工具行），**只占一块**。
    ///
    /// `collapsed` = 后面已经出现正文：过程结束了，收成一行。
    Process {
        steps: Vec<ProcessStep>,
        collapsed: bool,
    },
    Text(String),
}

/// 把流式片段切成块。纯函数，便于直接喂 segments 测。
///
/// 规则：`Reasoning` 与 `ToolCall` 都往**同一个**过程块里追加（连续思考并成一段）；
/// 一旦出现 `Text`，过程块封口（`collapsed: true`），正文另起一块。
/// 用户要的「思考结束、工具调用结束后自动折叠」就是这条——不再按段堆块。
fn live_blocks(segments: &[StreamSegment]) -> Vec<LiveBlock> {
    let mut blocks: Vec<LiveBlock> = Vec::new();
    let mut steps: Vec<ProcessStep> = Vec::new();
    for segment in segments {
        match segment {
            StreamSegment::Reasoning(chunk) => match steps.last_mut() {
                Some(ProcessStep::Thinking(text)) => text.push_str(chunk),
                _ => steps.push(ProcessStep::Thinking(chunk.clone())),
            },
            StreamSegment::ToolCall(record) => steps.push(ProcessStep::Tool {
                name: record.tool_name.clone(),
                summary: tool_args_summary(&record.args),
                status: Some(tool_status_label(&record.status).to_string()),
            }),
            StreamSegment::Text(chunk) => {
                if !steps.is_empty() {
                    blocks.push(LiveBlock::Process {
                        steps: std::mem::take(&mut steps),
                        collapsed: true,
                    });
                }
                match blocks.last_mut() {
                    Some(LiveBlock::Text(text)) => text.push_str(chunk),
                    _ => blocks.push(LiveBlock::Text(chunk.clone())),
                }
            }
        }
    }
    if !steps.is_empty() {
        blocks.push(LiveBlock::Process {
            steps,
            collapsed: false,
        });
    }
    blocks
}

/// 工具调用状态的短标签。对话里只显示这一行，参数与结果在「上下文」视图。
fn tool_status_label(status: &ToolCallStatus) -> &'static str {
    match status {
        ToolCallStatus::Running => "运行中…",
        ToolCallStatus::Success => "完成",
        ToolCallStatus::Failed(_) => "失败",
        ToolCallStatus::Denied(_) => "被拒绝",
        ToolCallStatus::AwaitingApproval { .. } => "等待审批",
        ToolCallStatus::Pending => "排队",
    }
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

/// Expand a leading `~` so a pasted path works.
fn shellexpand_home(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix("~/")
        && let Some(home) = std::env::var_os("HOME")
    {
        return PathBuf::from(home).join(rest).to_string_lossy().to_string();
    }
    raw.to_string()
}

/// Build the view entity for a window.
///
/// The input states are created by `WorkspaceView::new` (they need a `Window`),
/// so a test can build the same view with one call instead of replicating the
/// twelve `cx.new(...)` lines.
pub fn build(
    services: Services,
    window: &mut Window,
    cx: &mut gpui::App,
) -> gpui::Entity<WorkspaceView> {
    cx.new(|cx| WorkspaceView::new(services, window, cx))
}

#[cfg(test)]
mod ui_tests;

/// 帧耗时埋点：`PKOS_FRAME_TRACE=1` 时每 60 帧打一行。
///
/// 只量「构建元素树」这一段。它小、帧还是掉，就说明时间在布局/绘制/GPU，
/// 不在我们的 render 里——那是一句能定方向的话，比继续猜便宜得多。
fn frame_trace_begin() -> Option<std::time::Instant> {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ON.get_or_init(|| std::env::var_os("PKOS_FRAME_TRACE").is_some()) {
        return None;
    }
    Some(std::time::Instant::now())
}

fn frame_trace_end(start: Option<std::time::Instant>) {
    let Some(start) = start else {
        return;
    };
    use std::sync::Mutex;
    static STATS: Mutex<(f64, f64, u32)> = Mutex::new((0.0, 0.0, 0));
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    let mut stats = STATS.lock().unwrap_or_else(|p| p.into_inner());
    stats.0 += ms;
    stats.1 = stats.1.max(ms);
    stats.2 += 1;
    if stats.2 >= 60 {
        // 同一批帧里发了几次页面加载：一直涨就是「反复重新加载」（读一个范围 → 帧 → 再读）。
        let loads = reading::load::take_load_counter();
        eprintln!(
            "[frame] n={} render avg={:.2}ms max={:.2}ms loads={}",
            stats.2,
            stats.0 / stats.2 as f64,
            stats.1,
            loads
        );
        *stats = (0.0, 0.0, 0);
    }
}
