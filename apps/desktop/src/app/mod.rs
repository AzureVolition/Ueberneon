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

actions!(
    ueberneon,
    [
        ToggleCommandPalette,
        ToggleAgentPanelAction,
        ToggleFocusAction
    ]
);

pub mod agent_loop;
pub mod model;
pub mod pages;
pub mod prefs;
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

/// 阅读器页面之间的间距与上下留白。滚动偏移用同一组常量计算，避免视觉与
/// 计算漂移。
const READER_PAGE_GAP: f32 = 16.0;
const READER_PAGE_PAD: f32 = 0.0;

/// 长目录首次打开时：只展开包含当前页的一级分支，其余收起。
///
/// 短目录（≤ 12 项）保持全展开；用户之后的手动折叠会覆盖这里的默认值。
pub(crate) fn default_collapsed(
    outline: &[OutlineEntry],
    current_page: Option<u32>,
) -> std::collections::HashSet<String> {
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
        if !has_children || entry.level != 0 {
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

fn cover_thumb(cache: &reader::ImageCache, material_id: &str, png: &[u8]) -> Option<CoverThumb> {
    let (width, height) = png_size(png)?;
    Some(CoverThumb {
        image: cache.get_or_decode((material_id, u32::MAX, 0), png),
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

/// Build a provider and run `fut` on a fresh current-thread tokio runtime.
///
/// `reqwest` needs a reactor and GPUI's executor is not tokio, so the runtime is
/// created inside the background task. Kept in one place so the two scan levels
/// cannot drift apart.
fn run_with_llm<T, F, Fut>(config: model::LlmConfig, f: F) -> anyhow::Result<T>
where
    F: FnOnce(std::sync::Arc<dyn llm::Provider>) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<T>>,
{
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async move {
        let provider = model::provider_for(&config).map_err(anyhow::Error::msg)?;
        f(std::sync::Arc::from(provider)).await
    })
}

/// Build the verifier once at startup.
///
/// Probe, don't assume: SymPy may be missing, and a missing verifier is a
/// normal state (derivations stay `unverified`), not an error.
fn build_verifier(workspace_root: &str) -> (Arc<std::sync::Mutex<Box<dyn Verifier>>>, String) {
    let dir = std::path::Path::new(workspace_root)
        .join(".app")
        .join("verify");
    match SympyVerifier::install(&dir, "python3") {
        Ok(mut verifier) => {
            if verifier.probe() {
                let label = verifier.id();
                (
                    Arc::new(std::sync::Mutex::new(
                        Box::new(verifier) as Box<dyn Verifier>
                    )),
                    label,
                )
            } else {
                (
                    Arc::new(std::sync::Mutex::new(
                        Box::new(ueberneon_verify::NoopVerifier) as Box<dyn Verifier>,
                    )),
                    "未安装 sympy".to_string(),
                )
            }
        }
        Err(_) => (
            Arc::new(std::sync::Mutex::new(
                Box::new(ueberneon_verify::NoopVerifier) as Box<dyn Verifier>,
            )),
            "未安装 sympy".to_string(),
        ),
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

impl Services {
    pub fn local(pending_import: Option<PathBuf>) -> anyhow::Result<Self> {
        Self::at(
            ueberneon_storage::filesystem::Workspace::default_local()?,
            pending_import,
        )
    }

    /// Services over an explicit workspace.
    ///
    /// Exists so tests (and a future "open another profile" path) do not have to
    /// touch `~/.ueberneon/knowledge-os`.
    pub fn at(
        workspace: ueberneon_storage::filesystem::Workspace,
        pending_import: Option<PathBuf>,
    ) -> anyhow::Result<Self> {
        let root = workspace.root().display().to_string();
        let store = Arc::new(Store::open(workspace)?);
        // Reconcile any orphan page file left by a crash between the atomic
        // file write and the DB commit. Best-effort: cleanup must not block the
        // app from opening.
        let _ = store.sweep_orphan_pages();
        // A process that died mid-import leaves runs claiming to be running
        // forever; nothing else would ever close them.
        if let Err(e) = store.fail_stale_runs() {
            eprintln!("[pkos] 清理僵死的导入任务失败: {e}");
        }
        let (verifier, verifier_label) = build_verifier(&root);
        let (math, math_label) = build_math(&root);
        Ok(Self {
            knowledge: Arc::new(SqliteKnowledgeService::new(store.clone())),
            learner: Arc::new(SqliteLearnerService::new(store.clone())),
            material: Arc::new(MaterialService::new(store)),
            workspace_root: root,
            pending_import,
            verifier,
            verifier_label,
            math,
            math_label,
        })
    }
}

/// Where `scripts/setup-math.sh` puts MathJax.
fn math_module_root() -> PathBuf {
    if let Ok(root) = std::env::var("UEBERNEON_MATH_ROOT") {
        return PathBuf::from(root);
    }
    let home = std::env::var("HOME").unwrap_or_default();
    PathBuf::from(home)
        .join(".ueberneon")
        .join("knowledge-os")
        .join("sidecars")
        .join("math")
}

/// Optional LaTeX rendering. Absent MathJax means formulas stay LaTeX source —
/// the same text the author wrote, which is readable enough to keep the app
/// usable and ugly.
fn build_math(workspace_root: &str) -> (Arc<std::sync::Mutex<Box<dyn MathRenderer>>>, String) {
    let noop = |label: String| {
        (
            Arc::new(std::sync::Mutex::new(
                Box::new(NoopMath) as Box<dyn MathRenderer>
            )),
            label,
        )
    };
    let module_root = math_module_root();
    if !MathjaxRenderer::module_present(&module_root) {
        return noop("未安装 MathJax（scripts/setup-math.sh）".to_string());
    }
    let dir = std::path::Path::new(workspace_root)
        .join(".app")
        .join("math");
    match MathjaxRenderer::install(&dir, &module_root, "node") {
        Ok(renderer) => (
            Arc::new(std::sync::Mutex::new(
                Box::new(renderer) as Box<dyn MathRenderer>
            )),
            "MathJax".to_string(),
        ),
        Err(e) => noop(format!("公式渲染不可用: {e}")),
    }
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
    outline_collapsed: std::collections::HashMap<String, std::collections::HashSet<String>>,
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
    /// 首帧还不知道阅读区宽度；用它避免重复调度测量后的重绘。
    reader_width_pending: bool,
    /// 每份材料上次读到的页，跨重启保留。
    reading_positions: std::collections::HashMap<String, u32>,
    /// 上次写库的进度，用来避免同值重复写。
    progress_last: std::collections::HashMap<String, (u32, f32, f32)>,
    /// 同一份材料的 PDF 只打开一次。
    pdf_cache: reader::PdfCache,
    /// 已解码页面位图的小缓存，减少 PNG 反复解码。
    image_cache: reader::ImageCache,
    /// Live selection, spanning any of the loaded pages.
    selection: Option<Selection>,
    /// Drag anchor, set on mouse-down.
    sel_anchor: Option<Pos>,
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
            outline_collapsed: ui_prefs
                .outline_collapsed
                .iter()
                .map(|(id, titles)| (id.clone(), titles.iter().cloned().collect()))
                .collect(),
            reader_metrics: Vec::new(),
            reader_metrics_material: None,
            reader_loading_range: None,
            pending_zoom_anchor: None,
            requested_page: None,
            reader_scroll: gpui_kit::component::VirtualListScrollHandle::new(),
            reader_width_pending: false,
            reading_positions,
            progress_last: std::collections::HashMap::new(),
            pdf_cache: reader::PdfCache::default(),
            image_cache: reader::ImageCache::default(),
            selection: None,
            sel_anchor: None,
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

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value().to_string();
        let concepts = if query.trim().is_empty() {
            self.knowledge.list_concepts()
        } else {
            self.knowledge.search_concepts(&query)
        };

        match concepts {
            Ok(concepts) => {
                // 一次问完所有概念的依据条数：逐概念查会变成 N+1，而 reload 挂在
                // 搜索框的每次输入上（评审 P1）。
                let counts = self.knowledge.concept_evidence_counts().unwrap_or_default();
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
                    let evidence_count = counts.get(&concept.id).copied().unwrap_or(0);
                    rows.push(ConceptRow {
                        concept,
                        page,
                        status,
                        evidence_count,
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
        self.selected_evidence = self
            .knowledge
            .concept_evidence(&self.rows[ix].concept.id)
            .unwrap_or_default();
    }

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
                    // A brand-new page is empty; reading it helps nobody.
                    self.page_mode = PageMode::Edit;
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

    fn reload_materials(&mut self, cx: &mut Context<Self>) {
        match self.material.list() {
            Ok(items) => {
                self.materials = items
                    .into_iter()
                    .map(|(material, pages, blocks)| MaterialRow {
                        material,
                        pages,
                        blocks,
                    })
                    .collect();
                // 这里**不**替人挑一份。「库里排第一」不是「你打开了它」：
                // 早先这里无条件 `current_material = Some(0)`，于是对话页、
                // 候选页、材料页都在说一份用户从来没打开过的材料。
                // 选中只发生在两处：用户点了一份材料，或者刚导入了新书。
            }
            Err(e) => self.status = format!("加载材料失败: {e}"),
        }
        // 缺封面的材料在这里排队补（后台渲染，不挡界面）。
        self.ensure_covers(cx);
        cx.notify();
    }

    /// 让库里的封面都就位：能读缓存就读，缺的排进后台补。
    ///
    /// 封面是「第 1 页的缩略图」，属于派生的派生：它缺席只影响好不好找，
    /// 不影响材料能不能读。所以失败一律吞掉，只记在 `cover_failed` 里不重试。
    fn ensure_covers(&mut self, cx: &mut Context<Self>) {
        let mut jobs: Vec<(String, String, PathBuf)> = Vec::new();
        for row in &self.materials {
            let id = row.material.id.clone();
            if self.covers.contains_key(&id) || self.cover_failed.contains(&id) {
                continue;
            }
            let Some(source) = self.material.original_file(&id).ok().flatten() else {
                self.cover_failed.insert(id);
                continue;
            };
            if let Some(png) = reader::load_cover(&self.workspace_root, &id, &source) {
                self.covers
                    .insert(id.clone(), cover_thumb(&self.image_cache, &id, &png));
                continue;
            }
            // 网页快照没有「页」，也就没有封面。
            if row.material.material_type != "pdf" {
                self.cover_failed.insert(id);
                continue;
            }
            if !self.cover_jobs.insert(id.clone()) {
                continue;
            }
            jobs.push((id, self.workspace_root.clone(), source));
        }
        if jobs.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            for (id, root, source) in jobs {
                let (root2, source2, id2) = (root.clone(), source.clone(), id.clone());
                let wrote = cx
                    .background_spawn(async move { reader::generate_cover(&root, &id, &source) })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.cover_jobs.remove(&id2);
                    let thumb = if wrote {
                        reader::load_cover(&root2, &id2, &source2)
                            .and_then(|png| cover_thumb(&this.image_cache, &id2, &png))
                    } else {
                        None
                    };
                    match thumb {
                        Some(thumb) => {
                            this.covers.insert(id2.clone(), Some(thumb));
                        }
                        None => {
                            this.covers.insert(id2.clone(), None);
                            this.cover_failed.insert(id2.clone());
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// 重新读分组树与「材料→分组」关系。
    ///
    /// 过滤条件指向的分组可能已经被删掉（或它的父被删），指向不存在的分组会让
    /// 材料列表永远空着——所以这里顺手把悬空的过滤退回「全部」。
    fn reload_material_folders(&mut self, cx: &mut Context<Self>) {
        match (self.material.folders(), self.material.folder_items()) {
            (Ok(folders), Ok(items)) => {
                self.material_folders = folders;
                self.material_folder_items = items;
                if let MaterialFilter::Folder(id) = &self.material_filter {
                    if !self.material_folders.iter().any(|f| &f.id == id) {
                        self.material_filter = MaterialFilter::All;
                    }
                }
                if let Some(pending) = &self.folder_pending_delete {
                    if !self.material_folders.iter().any(|f| &f.id == pending) {
                        self.folder_pending_delete = None;
                    }
                }
            }
            (Err(e), _) | (_, Err(e)) => self.status = format!("加载分组失败: {e}"),
        }
        cx.notify();
    }

    /// 输入框里那一个动作：正在改名就改名，否则新建（新建在选中的分组下面）。
    fn submit_folder_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.folder_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            self.status = "分组名不能为空".into();
            cx.notify();
            return;
        }
        let result = match self.folder_renaming.clone() {
            Some(id) => self.material.rename_folder(&id, &name),
            None => {
                let parent = match &self.material_filter {
                    MaterialFilter::Folder(id) => Some(id.clone()),
                    _ => None,
                };
                self.material
                    .create_folder(parent.as_deref(), &name)
                    .map(|_| ())
            }
        };
        match result {
            Ok(()) => {
                self.status = match &self.folder_renaming {
                    Some(_) => format!("已改名为「{name}」"),
                    None => format!("已新建分组「{name}」"),
                };
                self.folder_renaming = None;
                self.folder_input
                    .update(cx, |state, cx| state.set_value("", window, cx));
                self.reload_material_folders(cx);
            }
            Err(e) => self.status = format!("分组操作失败: {e}"),
        }
        cx.notify();
    }

    fn start_folder_rename(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.material_folders.iter().find(|f| f.id == id) else {
            return;
        };
        let name = folder.name.clone();
        self.folder_renaming = Some(id.to_string());
        // 输入框里先放原名：改名是一次编辑，不是重新打字。
        self.folder_input
            .update(cx, |state, cx| state.set_value(&name, window, cx));
        self.folder_pending_delete = None;
        cx.notify();
    }

    fn cancel_folder_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.folder_renaming = None;
        self.folder_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        cx.notify();
    }

    /// 删除分组要按两次：子分组会跟着没，材料只是退回未分组。
    ///
    /// 第一步不删，只把按钮变成「确认删除」并说清后果；第二次才真的删。
    fn delete_folder_step(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.folder_pending_delete.as_deref() != Some(id) {
            let children = self
                .material_folders
                .iter()
                .filter(|f| f.parent_id.as_deref() == Some(id))
                .count();
            let placed = self
                .material_folder_items
                .values()
                .filter(|v| v.is_some())
                .count();
            self.folder_pending_delete = Some(id.to_string());
            self.status = if children > 0 {
                format!(
                    "这个分组下有 {children} 个子分组；再点一次确认删除（{placed} 份材料会回到未分组，原件不动）"
                )
            } else {
                format!("再点一次确认删除（材料会回到未分组，原件不动）")
            };
            cx.notify();
            return;
        }
        match self.material.delete_folder(id) {
            Ok(()) => {
                self.status = "已删除分组；材料回到未分组，原件没动".into();
                if self.material_filter == MaterialFilter::Folder(id.to_string()) {
                    self.material_filter = MaterialFilter::All;
                }
                self.folder_pending_delete = None;
                self.reload_material_folders(cx);
            }
            Err(e) => {
                self.folder_pending_delete = None;
                self.status = format!("删除分组失败: {e}");
            }
        }
        cx.notify();
    }

    /// 把材料放进分组（`None` = 退回未分组）。
    fn file_material(&mut self, material_id: &str, folder: Option<&str>, cx: &mut Context<Self>) {
        match self.material.file_material(material_id, folder) {
            Ok(()) => {
                let name = folder
                    .and_then(|id| self.material_folders.iter().find(|f| f.id == id))
                    .map(|f| f.name.clone());
                self.status = match name {
                    Some(name) => format!("已放进「{name}」"),
                    None => "已移出分组".into(),
                };
                self.reload_material_folders(cx);
            }
            Err(e) => self.status = format!("移动失败: {e}"),
        }
        cx.notify();
    }

    fn toggle_folder_collapsed(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.collapsed_folders.remove(id) {
            self.collapsed_folders.insert(id.to_string());
        }
        cx.notify();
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

    /// Hybrid search over the **current** material's blocks.
    ///
    /// Scoped on purpose: a hit carries only a page number, so a global search
    /// would show "p.42" for a different book and jump to page 42 of whatever
    /// happens to be open.
    fn run_material_search(&mut self, cx: &mut Context<Self>) {
        let query = self.material_search.read(cx).value().to_string();
        self.active_hit = None;
        // A new query makes the old bands meaningless.
        self.hit_highlight = None;
        if query.trim().is_empty() {
            self.hits.clear();
            cx.notify();
            return;
        }
        let Some(row) = self.current_material.and_then(|ix| self.materials.get(ix)) else {
            self.status = "请先选择一份材料".into();
            self.hits.clear();
            cx.notify();
            return;
        };
        let material_id = row.material.id.clone();
        match self.material.search_hits_in(&material_id, &query, 50) {
            Ok(hits) => {
                let mode = hits
                    .first()
                    .map(|h| h.matched_by)
                    .map(|m| match m {
                        ueberneon_material::SearchMode::FullText => "倒排索引",
                        ueberneon_material::SearchMode::Substring => "子串匹配",
                    })
                    .unwrap_or("");
                self.status = if hits.is_empty() {
                    format!("「{}」未命中", query.trim())
                } else {
                    format!("「{}」命中 {} 处（{}）", query.trim(), hits.len(), mode)
                };
                self.hits = hits;
            }
            Err(e) => {
                self.hits.clear();
                self.status = format!("搜索失败: {e}");
            }
        }
        cx.notify();
    }

    /// 只读计数（导航徽标用）：全库待处理的候选，不加载列表。
    fn reload_candidate_count(&mut self) {
        if let Ok(count) = self.material.store().candidate_count() {
            self.candidate_count = count.max(0) as usize;
        }
    }

    fn reload_candidates(&mut self, cx: &mut Context<Self>) {
        let Some(ix) = self.current_material else {
            self.candidates.clear();
            return;
        };
        let Some(material_id) = self.materials.get(ix).map(|row| row.material.id.clone()) else {
            return;
        };
        self.reload_candidate_count();
        match self.material.store().list_candidates(&material_id) {
            Ok(rows) => self.candidates = rows,
            Err(e) => {
                self.candidates.clear();
                self.status = format!("读取候选失败: {e}");
            }
        }
        cx.notify();
    }

    /// Level 1 scan. Runs the LLM call on GPUI's background executor so the UI
    /// stays responsive; the tokio runtime is created *inside* that task because
    /// `reqwest` needs a reactor and GPUI's executor is not tokio.
    fn start_scan(&mut self, cx: &mut Context<Self>) {
        if self.scanning {
            return;
        }
        self.attach_knowledge_sub(CenterPane::Candidates, cx);
        let Some(ix) = self.current_material else {
            self.status = "请先选择一份材料".into();
            cx.notify();
            return;
        };
        let config = match self.llm_config(model::level_for(model::LlmAction::Scan), cx) {
            Some(c) => c,
            None => return,
        };
        let Some(row) = self.materials.get(ix) else {
            return;
        };
        self.scanning = true;
        self.status = format!("正在扫描「{}」…", row.material.title);
        cx.notify();

        let material_id = row.material.id.clone();
        let material_title = row.material.title.clone();
        let store = self.material.store_arc();

        self.scan_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    run_with_llm(config, |provider| async move {
                        scan::scan_material(
                            store,
                            provider,
                            &material_id,
                            &material_title,
                            ScanOptions::default(),
                        )
                        .await
                    })
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.scanning = false;
                match result {
                    Ok(outcome) => {
                        let open = this
                            .candidates
                            .iter()
                            .filter(|r| r.candidate.status.is_open())
                            .count();
                        this.status = outcome.summary(open);
                        this.reload_candidates(cx);
                    }
                    Err(e) => this.record_failure("知识扫描", e.to_string()),
                }
                cx.notify();
            });
        }));
    }

    /// Level 2: deepen one chapter, on demand.
    ///
    /// Level 1 sweeps a whole book coarsely; this is what the user actually
    /// needs while reading — analyse *this* chapter properly, including
    /// propositions and prerequisite suggestions.
    fn deepen_chapter(&mut self, section_index: usize, cx: &mut Context<Self>) {
        if self.scanning {
            self.status = "已有分析任务在运行".into();
            cx.notify();
            return;
        }
        let Some(ix) = self.current_material else {
            self.status = "请先选择一份材料".into();
            cx.notify();
            return;
        };
        let Some(section) = self.sections.get(section_index).cloned() else {
            return;
        };
        let config = match self.llm_config(model::level_for(model::LlmAction::Deepen), cx) {
            Some(c) => c,
            None => return,
        };
        let Some(row) = self.materials.get(ix) else {
            return;
        };
        self.scanning = true;

        let chapter = section
            .title
            .clone()
            .unwrap_or_else(|| format!("第 {} 节", section.order + 1));
        self.status = format!("正在深化「{chapter}」…");
        cx.notify();

        let material_id = row.material.id.clone();
        let material_title = row.material.title.clone();
        let section_id = section.id.clone();
        let store = self.material.store_arc();
        let knowledge = self.knowledge.clone();

        self.scan_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    run_with_llm(config, |provider| async move {
                        deepen::deepen_chapter(
                            store,
                            knowledge,
                            provider,
                            &material_id,
                            &material_title,
                            &section_id,
                            DeepenOptions::default(),
                        )
                        .await
                    })
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.scanning = false;
                match result {
                    Ok(outcome) => {
                        this.status = outcome.summary(&chapter);
                        this.reload_candidates(cx);
                        this.reload_pending_relations(cx);
                    }
                    Err(e) => this.record_failure("按章深化", e.to_string()),
                }
                cx.notify();
            });
        }));
    }

    fn reload_learner(&mut self, cx: &mut Context<Self>) {
        match self.learner.overview() {
            Ok(overview) => self.learner_overview = Some(overview),
            Err(e) => self.status = format!("读取学习者数据失败: {e}"),
        }
        cx.notify();
    }

    /// Set one ability to a preset score, or clear it back to "no evidence".
    fn set_ability(
        &mut self,
        ability: ueberneon_domain::Ability,
        score: Option<f64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ix) = self.selected else {
            self.status = "请先在左栏选择一个概念".into();
            cx.notify();
            return;
        };
        let concept_id = self.rows[ix].concept.id.clone();
        let title = self.rows[ix].concept.title.clone();
        let result = if score.is_some() {
            self.learner.set_ability(&concept_id, ability, score)
        } else {
            self.learner.clear_ability(&concept_id, ability)
        };
        match result {
            Ok(()) => {
                self.status = match score {
                    Some(s) => format!("「{title}」{} = {:.0}%", ability.as_str(), s * 100.0),
                    None => format!("「{title}」{} 已标记为未评估", ability.as_str()),
                };
            }
            Err(e) => self.status = format!("保存能力失败: {e}"),
        }
        self.reload_learner(cx);
        self.reload(window, cx);
        cx.notify();
    }

    /// Record the drafted evidence against the selected concept.
    fn record_evidence(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.selected else {
            self.status = "请先在左栏选择一个概念".into();
            cx.notify();
            return;
        };
        let content = self.evidence_input.read(cx).value().trim().to_string();
        if content.is_empty() {
            self.status = "证据内容不能为空".into();
            cx.notify();
            return;
        }
        let concept_id = self.rows[ix].concept.id.clone();
        let title = self.rows[ix].concept.title.clone();
        let kind = self.evidence_kind;
        let material_id = self
            .current_material
            .and_then(|m| self.materials.get(m))
            .map(|m| m.material.id.clone());

        let result = self.learner.record_evidence(
            &concept_id,
            kind,
            &content,
            None,
            None,
            material_id.as_deref(),
        );
        match result {
            Ok(_) => {
                self.evidence_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.status = format!("已记录「{}」的{}证据", title, kind.label());
                self.reload_learner(cx);
            }
            Err(e) => self.status = format!("记录证据失败: {e}"),
        }
        cx.notify();
    }

    fn reload_plans(&mut self, cx: &mut Context<Self>) {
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

    fn reload_plan_detail(&mut self, index: usize, cx: &mut Context<Self>) {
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

    fn toggle_task(&mut self, task_id: &str, done: bool, cx: &mut Context<Self>) {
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
    fn generate_plan(&mut self, cx: &mut Context<Self>) {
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
    fn activate_plan(&mut self, cx: &mut Context<Self>) {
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
    fn set_plan_status(&mut self, status: ueberneon_domain::PlanStatus, cx: &mut Context<Self>) {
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
    fn request_plan_delete(&mut self, cx: &mut Context<Self>) {
        self.plan_delete_armed = true;
        self.status = "再点一次确认删除。已策展的知识与材料不会受影响".into();
        cx.notify();
    }

    fn cancel_plan_delete(&mut self, cx: &mut Context<Self>) {
        self.plan_delete_armed = false;
        cx.notify();
    }

    /// 第二次点击才真的删。计划引用概念，不拥有概念——删计划不删知识。
    fn confirm_plan_delete(&mut self, cx: &mut Context<Self>) {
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
    fn search_plan_materials(&mut self, cx: &mut Context<Self>) {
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
    fn download_plan_candidate(&mut self, key: String, cx: &mut Context<Self>) {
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
    fn recommend_plan_candidate(&mut self, key: String, cx: &mut Context<Self>) {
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
    fn add_selected_concept_to_plan(&mut self, cx: &mut Context<Self>) {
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
    fn advance_plan_knowledge(&mut self, pk_id: String, cx: &mut Context<Self>) {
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

    fn remove_plan_knowledge(&mut self, pk_id: String, cx: &mut Context<Self>) {
        let Some(ix) = self.open_plan else { return };
        match self.material.store().remove_plan_knowledge(&pk_id) {
            Ok(()) => self.reload_plan_detail(ix, cx),
            Err(e) => self.status = format!("移除失败: {e}"),
        }
        cx.notify();
    }

    /// Turn a candidate in the plan's knowledge scope into a formal concept via
    /// a proposal. The Agent proposes; the user approves in the 提案 tab.
    fn promote_plan_candidate(&mut self, pk_id: String, cx: &mut Context<Self>) {
        let Some(ix) = self.open_plan else { return };
        let Some(plan_id) = self.plans.get(ix).map(|r| r.plan.id.clone()) else {
            return;
        };
        let Some(candidate_id) = self
            .plan_knowledge
            .iter()
            .find(|r| r.id == pk_id)
            .and_then(|r| r.candidate_id.clone())
        else {
            return;
        };
        match self.material.store().propose_concept_from_candidate(
            &candidate_id,
            Some(&plan_id),
            "从学习计划知识范围晋升为正式概念",
        ) {
            Ok(_) => {
                self.status = "已生成晋升提案，去「提案」页签审核".into();
                self.reload_plan_detail(ix, cx);
                self.reload_proposals(cx);
            }
            Err(e) => self.status = format!("生成提案失败: {e}"),
        }
        cx.notify();
    }

    /// Create a new note, or update the note being edited.
    fn save_working_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
    fn start_edit_note(&mut self, note_id: String, window: &mut Window, cx: &mut Context<Self>) {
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

    fn cancel_edit_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing_note_id = None;
        self.note_title_input.update(cx, |s, cx| {
            s.set_value("", window, cx);
        });
        self.note_content_input.update(cx, |s, cx| {
            s.set_value("", window, cx);
        });
        cx.notify();
    }

    fn delete_working_note(&mut self, note_id: String, cx: &mut Context<Self>) {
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

    /// Start a study session on the open plan.
    fn start_session(&mut self, cx: &mut Context<Self>) {
        self.start_session_on(None, cx);
    }

    /// Start a session focused on one task, or on the plan as a whole.
    ///
    /// The task id is the difference between「我学了半小时」和「我推进了这一步」：
    /// 历史里能看出时间是花在哪个任务上的。
    fn start_session_on(&mut self, task_id: Option<String>, cx: &mut Context<Self>) {
        let Some(ix) = self.open_plan else { return };
        let Some(plan_id) = self.plans.get(ix).map(|r| r.plan.id.clone()) else {
            return;
        };
        if self.active_session.is_some() {
            self.status = "已经有一个进行中的会话，先结束它".into();
            cx.notify();
            return;
        }
        match self
            .material
            .store()
            .start_session(&plan_id, task_id.as_deref())
        {
            Ok(session) => {
                self.status = format!("学习会话已开始（{}）", session.id);
                self.reload_plan_detail(ix, cx);
            }
            Err(e) => self.status = format!("开始会话失败: {e}"),
        }
        cx.notify();
    }

    /// Close the running session on the open plan.
    fn end_active_session(&mut self, cx: &mut Context<Self>) {
        let Some(ix) = self.open_plan else { return };
        let Some(session_id) = self.active_session.as_ref().map(|s| s.id.clone()) else {
            return;
        };
        match self.material.store().end_session(&session_id, None, None) {
            Ok(()) => {
                self.status = "学习会话已结束".into();
                self.reload_plan_detail(ix, cx);
            }
            Err(e) => self.status = format!("结束会话失败: {e}"),
        }
        cx.notify();
    }

    /// Load pending *and* applied proposals: the applied ones are what undo acts
    /// on, and a list that only ever shows pending work has no way back.
    fn reload_proposals(&mut self, cx: &mut Context<Self>) {
        match self.material.store().proposals(false) {
            Ok(rows) => {
                self.proposals = rows;
                self.proposal_diffs.clear();
                for row in &self.proposals {
                    if row.status != ProposalStatus::Pending {
                        continue;
                    }
                    // A create_concept proposal has no page to diff against yet.
                    let Some(page_id) = row.page_id.clone() else {
                        continue;
                    };
                    let Ok(current) = self.knowledge.get_page_content(&page_id) else {
                        continue;
                    };
                    let proposed = row
                        .payload
                        .get("body")
                        .and_then(|b| b.as_str())
                        .unwrap_or("");
                    self.proposal_diffs.insert(
                        row.id.clone(),
                        ueberneon_knowledge::diff::lines(&current, proposed),
                    );
                }
                // 应用/拒绝/切换筛选后，旧选中项可能已经不在当前列表里。
                self.ensure_proposal_selection();
            }
            Err(e) => self.status = format!("读取提案失败: {e}"),
        }
        cx.notify();
    }

    /// 选中项必须落在当前筛选里。
    ///
    /// 应用或拒绝一条提案后它就从「待审」里消失了，详情区不能继续显示一条
    /// 已经处理完的提案 —— 那会让用户以为还有东西等着决定。回退到当前筛选
    /// 的第一条（列表按生成时间倒序）。
    fn ensure_proposal_selection(&mut self) {
        let sub = self.proposal_sub;
        let still_visible = self.open_proposal.as_deref().is_some_and(|id| {
            self.proposals
                .iter()
                .any(|row| row.id == id && sub.matches(row.status))
        });
        if still_visible {
            return;
        }
        self.open_proposal = self
            .proposals
            .iter()
            .find(|row| sub.matches(row.status))
            .map(|row| row.id.clone());
    }

    /// Undo an applied proposal: the page goes back to the body it replaced,
    /// as a new version. Refused when the user edited the page afterwards.
    fn undo_proposal(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.proposals.get(index) else {
            return;
        };
        let id = row.id.clone();
        let title = row.page_title.clone().unwrap_or_else(|| "页面".into());
        let page_id = row.page_id.clone();
        match self.material.store().undo_proposal(&id) {
            Ok(report) => {
                self.status = format!("已撤销「{}」：正文恢复为 v{}", title, report.new_version);
                self.reload_proposals(cx);
                self.reload(window, cx);
                // If the undone page is the one on screen, show what it is now.
                if let (Some(page_id), Some(ix)) = (page_id, self.selected)
                    && self.rows[ix].page.as_ref().map(|p| &p.id) == Some(&page_id)
                {
                    self.load_into_editor(ix, window, cx);
                }
            }
            Err(e) => self.status = format!("撤销失败: {e}"),
        }
        cx.notify();
    }

    /// Level 3: deep-curate the selected concept and file a proposal.
    ///
    /// Deliberately does *not* write the Wiki — the output is a proposal the
    /// user reviews. A model-written derivation must never appear as fact.
    ///
    /// `clippy::await_holding_lock` is allowed on purpose: the verifier guard is
    /// held across the curation `.await` so that no second run can grab the
    /// SymPy sidecar midway. It is the only handle this task takes, so it cannot
    /// deadlock against itself.
    #[allow(clippy::await_holding_lock)]
    fn deep_curate(&mut self, cx: &mut Context<Self>) {
        if self.deepening {
            return;
        }
        let Some(ix) = self.selected else {
            self.status = "先选一个概念".into();
            cx.notify();
            return;
        };
        let concept_id = self.rows[ix].concept.id.clone();
        let concept_title = self.rows[ix].concept.title.clone();

        let config = match self.llm_config(model::level_for(model::LlmAction::DeepCurate), cx) {
            Some(c) => c,
            None => return,
        };
        self.deepening = true;
        self.status = format!(
            "正在深度整理「{concept_title}」…（验证器：{}）",
            self.verifier_label
        );
        cx.notify();

        let store = self.material.store_arc();
        let knowledge = self.knowledge.clone();
        let verifier = self.verifier.clone();

        self.curate_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    run_with_llm(config, |provider| async move {
                        // Verification runs inside the same blocking task: SymPy
                        // checks are fast, and serialising them avoids two
                        // concurrent simplify() calls fighting over one sidecar.
                        //
                        // The guard is deliberately held across the `.await`
                        // below (clippy::await_holding_lock): the whole point is
                        // that no second curation can grab the verifier midway.
                        // Nothing else on this task can deadlock on it, and the
                        // task owns the only handle it takes.
                        let mut guard = verifier
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        deep::deep_curate(
                            store,
                            knowledge,
                            provider,
                            &concept_id,
                            DeepOptions::default(),
                            guard.as_mut(),
                        )
                        .await
                    })
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.deepening = false;
                match result {
                    Ok(outcome) => {
                        this.status = outcome.summary(&concept_title);
                        this.reload_proposals(cx);
                        this.center = CenterPane::Proposals;
                    }
                    Err(e) => this.record_failure("深度整理", e.to_string()),
                }
                cx.notify();
            });
        }));
    }

    fn apply_proposal(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.proposals.get(index) else {
            return;
        };
        let id = row.id.clone();
        let is_create_concept = row.proposal_type == "create_concept";
        if is_create_concept {
            let title = row
                .payload
                .get("title")
                .and_then(|t| t.as_str())
                .unwrap_or("新概念")
                .to_string();
            match self.material.store().apply_create_concept_proposal(&id) {
                Ok(report) => {
                    self.status = format!("已创建正式概念「{title}」并写入 Wiki");
                    let _ = report;
                    self.reload_proposals(cx);
                    self.reload(window, cx);
                    if let Some(ix) = self.open_plan {
                        self.reload_plan_detail(ix, cx);
                    }
                }
                Err(e) => self.status = format!("应用失败: {e}"),
            }
            cx.notify();
            return;
        }
        let title = row.page_title.clone().unwrap_or_else(|| "页面".into());
        match self.material.store().apply_proposal(&id) {
            Ok(report) => {
                self.status = format!(
                    "已应用提案「{title}」→ v{}（保存 {} 段推导，状态为待验证）",
                    report.new_version, report.derivations_saved
                );
                self.reload_proposals(cx);
                self.reload(window, cx);
            }
            Err(e) => self.status = format!("应用失败: {e}"),
        }
        cx.notify();
    }

    fn reject_proposal(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(row) = self.proposals.get(index) else {
            return;
        };
        let id = row.id.clone();
        match self.material.store().reject_proposal(&id) {
            Ok(()) => {
                self.status = "已拒绝该提案".into();
                self.reload_proposals(cx);
            }
            Err(e) => self.status = format!("拒绝失败: {e}"),
        }
        cx.notify();
    }

    /// 状态栏里「当前：…」该写什么。
    ///
    /// 只按**当前页面**判断，不做跨页兜底：在对话页就不该声称「当前：某份材料」。
    pub(crate) fn status_context(&self) -> Option<String> {
        match self.page {
            WorkspacePage::Learning => self
                .open_plan
                .and_then(|ix| self.plans.get(ix))
                .map(|p| p.plan.title.clone()),
            WorkspacePage::Materials => self
                .current_material
                .and_then(|ix| self.materials.get(ix))
                .map(|m| m.material.title.clone()),
            WorkspacePage::Knowledge => self.selected_row().map(|r| r.concept.title.clone()),
            _ => None,
        }
    }

    /// 这一轮对话的焦点：**只有真的在看材料**时才带材料。
    ///
    /// `current_material` 在启动时被设成 `Some(0)`（列表第一份），拿它当
    /// 「当前材料」会让对话页签在问「你好」时也收到一页材料原文。
    pub(crate) fn chat_focus(&self) -> Focus {
        let on_material = self.center == CenterPane::Material;
        let material = on_material
            .then(|| self.current_material.and_then(|ix| self.materials.get(ix)))
            .flatten();
        Focus {
            material_id: material.map(|m| m.material.id.clone()),
            material_title: material.map(|m| m.material.title.clone()),
            page: on_material.then(|| self.page_index + 1),
            // A real selection, when there is one, beats "the whole page".
            selection: self
                .chat()
                .and_then(|c| c.preset.clone())
                .filter(|s| !s.trim().is_empty()),
            // Anchor the answer to the plan the user is studying, if any.
            learning_context: self.open_plan.and_then(|ix| self.plans.get(ix)).map(|row| {
                let topic = row.plan.goal.topic.trim();
                if topic.is_empty() {
                    format!("学习计划「{}」", row.plan.title)
                } else {
                    format!("学习计划「{}」（{}）", row.plan.title, topic)
                }
            }),
        }
    }

    /// 当前对话是否正在等回答（状态栏、Agent 面板、按钮禁用都用它）。
    pub(crate) fn chat_busy(&self) -> bool {
        self.chat().is_some_and(|c| c.asking)
    }

    /// 当前激活的那个对话。
    pub(crate) fn chat(&self) -> Option<&ChatState> {
        self.chat_tabs.get(self.active_chat.as_deref()?)
    }

    pub(crate) fn chat_mut(&mut self) -> Option<&mut ChatState> {
        let id = self.active_chat.clone()?;
        self.chat_tabs.get_mut(&id)
    }

    /// 对话页顶部那行写什么：**这个会话自己的标题**。
    ///
    /// 早先这里拼的是 `current_material`，于是站在任何对话页顶部都能看到
    /// 「对话 · 园林设计」——那是库里排第一的材料，不是你在读的东西。
    /// 对话不属于任何材料（`GLOSSARY.md`），标题就不该替它认领一份。
    ///
    /// 标题取页签上的那一个：草稿是「新对话」，问出第一句后是那句摘要，
    /// 两边永远同一份字，不用第二套命名。
    pub(crate) fn chat_header_title(&self) -> String {
        let Some(session) = self.active_chat.as_deref() else {
            return "对话".into();
        };
        self.tabs
            .iter()
            .find(|tab| matches!(&tab.kind, TabKind::Chat { session_id } if session_id == session))
            .map(|tab| tab.title.trim().to_string())
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| "对话".into())
    }

    /// 确保某个会话有对话状态（输入框 + 记录），返回它的 id。
    ///
    /// 打开页签、恢复偏好、点「新建对话」都走这里：状态只建一次，切回来还是同一份。
    fn open_chat(&mut self, session_id: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.active_chat = Some(session_id.to_string());
        self.center = CenterPane::Chat;
        if self.chat_tabs.contains_key(session_id) {
            // 已经建过：**不重读库**。库里只反映「回答落地」的轮次，重读会把
            // 还没落库的那一轮（提问中 / 正在思考）抹掉——切走再切回来就丢了。
            cx.notify();
            return false;
        }
        let input = cx.new(|cx| InputState::new(window, cx));
        // 回车即发送：订阅挂在**这个会话的**输入框上，不会串到别的对话。
        cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.ask(window, cx);
            }
        })
        .detach();
        let messages = self.chat_history(session_id);
        // 库是唯一真相：这里问一次，重启恢复的草稿才不会把自己当成真会话。
        let persisted = self
            .material
            .store()
            .session_exists(session_id)
            .unwrap_or(false);
        self.chat_tabs.insert(
            session_id.to_string(),
            ChatState {
                messages,
                input,
                persisted,
                asking: false,
                task: None,
                preset: None,
                live: None,
                pane: ChatPane::Conversation,
                context_open: std::collections::HashSet::new(),
            },
        );
        cx.notify();
        true
    }

    /// 从库里读某个会话的全部消息（含轨迹行）。
    fn session_messages(
        &self,
        session_id: &str,
    ) -> Vec<ueberneon_storage::store::ChatMessageRecord> {
        self.material
            .store()
            .messages(session_id)
            .unwrap_or_default()
    }

    /// 对话视图要的那部分：人看的问答，**按轮**分组。
    ///
    /// 一轮 = 一条 `user` 到下一个 `user` 之前。中间带 `tool_calls` 的 assistant 行
    /// 不单独成条：它的思考与工具调用都进这一轮的 `process`
    /// ——否则对话里会堆满"思考块 + 工具块"（用户原话：堆叠不好看）。
    ///
    /// `tool` 行与 `request` 行一律不进对话：前者是工具返回（`process` 已经概括），
    /// 后者是"这次请求发了什么"的日志，属于「上下文」视图。
    fn chat_history(&self, session_id: &str) -> Vec<RenderedTurn> {
        let mut turns: Vec<RenderedTurn> = Vec::new();
        let mut process: Vec<ProcessStep> = Vec::new();
        for m in self.session_messages(session_id) {
            match m.role.as_str() {
                "user" => {
                    // 上一轮没有最终回答（被取消）：过程单独落一条，别并到新问题里。
                    if !process.is_empty() {
                        turns.push(RenderedTurn {
                            id: format!("round-{}", turns.len()),
                            role: "assistant".into(),
                            content: String::new(),
                            citations: Vec::new(),
                            process: std::mem::take(&mut process),
                        });
                    }
                    turns.push(RenderedTurn {
                        id: m.id,
                        role: "user".into(),
                        // user 行就是原话：检索结果已经是一条独立的 `context` 行。
                        content: m.content,
                        citations: Vec::new(),
                        process: Vec::new(),
                    });
                }
                "assistant" => {
                    if let Some(reasoning) = m.reasoning.filter(|r| !r.trim().is_empty()) {
                        process.push(ProcessStep::Thinking(reasoning));
                    }
                    let calls: Vec<llm::ToolCall> = m
                        .tool_calls_json
                        .as_deref()
                        .and_then(|json| serde_json::from_str(json).ok())
                        .unwrap_or_default();
                    if calls.is_empty() {
                        turns.push(RenderedTurn {
                            id: m.id,
                            role: "assistant".into(),
                            content: m.content,
                            citations: serde_json::from_str(&m.citations_json).unwrap_or_default(),
                            process: std::mem::take(&mut process),
                        });
                    } else {
                        for call in calls {
                            let args: serde_json::Value = serde_json::from_str(&call.arguments)
                                .unwrap_or(serde_json::Value::Null);
                            process.push(ProcessStep::Tool {
                                name: call.name,
                                summary: tool_args_summary(&args),
                                status: None,
                            });
                        }
                    }
                }
                _ => {}
            }
        }
        if !process.is_empty() {
            turns.push(RenderedTurn {
                id: format!("round-{}", turns.len()),
                role: "assistant".into(),
                content: String::new(),
                citations: Vec::new(),
                process,
            });
        }
        turns
    }

    /// 确保有一个对话页签并切过去；已经有就切过去，不新开会话。
    ///
    /// 启动落点、以及「选区 → 问 Agent」这类旁路入口用它，避免点一次生一个空会话。
    pub(crate) fn ensure_chat_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 已经站在某个对话页签上：只要中间区还在对话。
        let on_active_chat = self.tabs.iter().any(|tab| {
            matches!(&tab.kind, TabKind::Chat { session_id }
                if self.active_chat.as_deref() == Some(session_id.as_str()))
        });
        if on_active_chat {
            self.center = CenterPane::Chat;
            cx.notify();
            return;
        }
        // 有别的对话页签（从偏好恢复的）：切过去。`activate_tab` 会走
        // `apply_tab` → `open_chat`，page/center/激活会话一起对上。
        if let Some(pos) = self
            .tabs
            .iter()
            .position(|tab| matches!(tab.kind, TabKind::Chat { .. }))
        {
            self.activate_tab(pos, window, cx);
            return;
        }
        self.new_chat_tab(window, cx);
    }

    /// 读会话列表（导航用）。
    fn reload_chat_sessions(&mut self) {
        self.chat_sessions = self
            .material
            .store()
            .list_agent_sessions(50)
            .unwrap_or_default();
    }

    /// 打开一个已存在的会话：有页签就切过去，没有就按这个 id 开一个。
    pub(crate) fn open_chat_session(
        &mut self,
        session_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = self
            .chat_sessions
            .iter()
            .find(|s| s.id == session_id)
            .map(|s| s.title.clone())
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| "对话".to_string());
        if let Some(pos) = self.tabs.iter().position(
            |tab| matches!(&tab.kind, TabKind::Chat { session_id: id } if id == session_id),
        ) {
            self.activate_tab(pos, window, cx);
            return;
        }
        self.open_chat(session_id, window, cx);
        self.open_tab(
            DocTab::new(
                TabKind::Chat {
                    session_id: session_id.to_string(),
                },
                title,
            ),
            window,
            cx,
        );
    }

    /// 停止当前这一轮的生成。循环会把**已收到的内容**落库，然后正常收尾。
    fn stop_chat(&mut self, cx: &mut Context<Self>) {
        let cancelled = self
            .chat()
            .and_then(|c| c.live.as_ref())
            .and_then(|slot| slot.lock().ok().and_then(|guard| guard.clone()))
            .map(|handles| {
                handles.cancel.cancel();
            });
        if cancelled.is_some() {
            self.status = "已请求停止…".into();
        }
        cx.notify();
    }

    /// 打开/收起会话行菜单（右键或「⋯」）。
    ///
    /// 位置取鼠标：菜单浮在**点击处**，与概念行菜单（`open_row_menu`）同一套手感。
    /// 换一条会话就重新上膛——不能把上一条的"确认删除"带到新菜单上。
    pub(crate) fn open_chat_menu(
        &mut self,
        session_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.chat_menu_at = window.mouse_position();
        self.chat_delete_armed = None;
        self.chat_menu = if self.chat_menu.as_deref() == Some(session_id) {
            None
        } else {
            Some(session_id.to_string())
        };
        cx.notify();
    }

    /// 会话最后一轮的锚点。列表菜单的 fork 锚在这里——列表说不出第几轮，
    /// 于是它等于"整段复制"，与对话里逐轮的「从这里分叉」是同一次操作的粗细粒度。
    fn last_round_anchor(&self, session_id: &str) -> Option<String> {
        self.session_messages(session_id)
            .into_iter()
            .filter(|m| m.role == "user")
            .next_back()
            .map(|m| m.id)
    }

    /// 删掉**整个会话**：库里的行、它的页签、以及内存里的对话状态。
    ///
    /// 删的若是当前对话，激活会话落到还开着的那个对话页签；一个都不剩就把
    /// `active_chat` 清空，对话区显示「还没有对话」空态——**不自动新建**，
    /// 空会话正是会话列表里「空」标记想避免的噪音。
    pub(crate) fn delete_chat_session(
        &mut self,
        session_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 正在生成的对话删到一半没有意义：先让它停。
        if self.chat_tabs.get(session_id).is_some_and(|c| c.asking) {
            self.status = "这个对话还在生成，先点「停止」再删".into();
            self.chat_menu = None;
            self.chat_delete_armed = None;
            cx.notify();
            return;
        }
        // 草稿（还没落库）在库里没有行可删，但页签该关。
        let draft = self
            .chat_tabs
            .get(session_id)
            .is_some_and(|chat| !chat.persisted);
        match self.material.store().delete_session(session_id) {
            Ok(None) if draft => {
                self.status = "已关闭这个对话（它还没落库）".into();
                self.close_chat(session_id, window, cx);
            }
            Ok(None) => self.status = "没找到要删的对话".into(),
            Ok(Some(n)) => {
                self.status = format!("已删除对话（{n} 条消息）");
                self.close_chat(session_id, window, cx);
            }
            Err(e) => self.status = format!("删除失败: {e}"),
        }
        self.chat_menu = None;
        self.chat_delete_armed = None;
        cx.notify();
    }

    /// 关掉某个会话的所有页签、清掉内存里的对话状态。
    ///
    /// 激活会话跟着当前页签走：还站在对话上就切到那个，一个对话都不剩就清空
    /// （对话区显示「还没有对话」空态，**不自动新建**——那会立刻多出一个空会话）。
    fn close_chat(&mut self, session_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.chat_tabs.remove(session_id);
        // 从后往前关：每关一个都会重算激活页签，倒序下标才不会错位。
        let doomed: Vec<usize> = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, tab)| {
                matches!(&tab.kind, TabKind::Chat { session_id: id } if id == session_id)
            })
            .map(|(ix, _)| ix)
            .collect();
        for ix in doomed.into_iter().rev() {
            self.close_tab_at(ix, window, cx);
        }
        let on_chat = self
            .tabs
            .get(self.active_tab)
            .map(|tab| tab.kind.clone())
            .and_then(|kind| match kind {
                TabKind::Chat { session_id } => Some(session_id),
                _ => None,
            });
        self.active_chat = on_chat;
        self.reload_chat_sessions();
    }

    /// 从某一轮分叉：复制到该轮结束开一个新对话，并切过去。
    ///
    /// `anchor` 是该轮的提问消息 id。原对话不动，所以这是「换个方向再问一遍」
    /// 的安全入口——不用毁掉已经答过的那几轮。
    pub(crate) fn fork_chat_at(
        &mut self,
        session_id: &str,
        anchor: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chat_tabs.get(session_id).is_some_and(|c| c.asking) {
            self.status = "这个对话还在生成，等它答完再分叉".into();
            self.chat_menu = None;
            cx.notify();
            return;
        }
        let Some(anchor) = anchor else {
            self.status = "这个对话还没有可以分叉的轮次".into();
            self.chat_menu = None;
            cx.notify();
            return;
        };
        match self.material.store().fork_session_at(session_id, anchor) {
            Ok(Some(fork)) => {
                self.reload_chat_sessions();
                let title = self
                    .chat_sessions
                    .iter()
                    .find(|s| s.id == fork)
                    .map(|s| s.title.clone())
                    .unwrap_or_else(|| "分支".into());
                self.status = format!("已从这一轮分叉出「{title}」");
                self.open_chat_session(&fork, window, cx);
            }
            Ok(None) => self.status = "没找到要分叉的那一轮".into(),
            Err(e) => self.status = format!("分叉失败: {e}"),
        }
        self.chat_menu = None;
        cx.notify();
    }

    /// 一条对话消息的 Markdown 与公式图（按 key 缓存，原文变了才重算）。
    ///
    /// `with_math = false` 时不跑 MathJax：公式渲染是同步子进程往返，
    /// 流式期间每 60ms 一帧会把 UI 拖死（`markdown_with_formulas` 的注释）。
    /// 没有 `$` 的文本直接原样返回，连切分都不做。
    fn chat_markdown(
        &self,
        key: &str,
        text: &str,
        with_math: bool,
        color: &str,
    ) -> (
        String,
        Arc<std::collections::HashMap<u64, Arc<gpui::Image>>>,
    ) {
        let mut cache = match self.chat_renders.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(hit) = cache.get(key)
            && hit.source == text
            && hit.with_math == with_math
        {
            return (hit.markdown.clone(), hit.images.clone());
        }
        let (markdown, images) = if with_math && text.contains('$') {
            let mut renderer = match self.math.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            let (markdown, images, _, _) = markdown_with_formulas(&mut **renderer, text, color);
            (markdown, Arc::new(images))
        } else {
            (text.to_string(), Arc::new(std::collections::HashMap::new()))
        };
        cache.insert(
            key.to_string(),
            ChatRender {
                source: text.to_string(),
                with_math,
                markdown: markdown.clone(),
                images: images.clone(),
            },
        );
        (markdown, images)
    }

    /// 从库里重读某个会话的对话（回答落地之后调用：库里是唯一真相）。
    fn reload_chat(&mut self, session_id: &str) {
        let history = self.chat_history(session_id);
        if let Some(chat) = self.chat_tabs.get_mut(session_id) {
            chat.messages = history;
            chat.context_open.clear();
        }
    }

    /// 这个对话是不是空的：库里一行消息都没有。
    ///
    /// 只看库，不看内存里的 `messages`——那个列表在回答落地前不重读，
    /// 判定迟早会跟库里不一致（草稿在库里本来就没有行，自然是空的）。
    fn chat_is_empty(&self, session_id: &str) -> bool {
        self.material
            .store()
            .messages(session_id)
            .map(|m| m.is_empty())
            .unwrap_or(true)
    }

    /// 把草稿对话落库（第一次提问之前调）。返回能不能继续发问。
    ///
    /// 落库之后**立刻**重读会话列表：条目要跟着"你开始问了"出现，而不是跟着回答
    /// ——回答要好几秒，那几秒的空窗就是用户看到的"新对话迟迟不出现"。
    fn persist_chat(&mut self, session_id: &str, title: &str, cx: &mut Context<Self>) -> bool {
        if self
            .chat_tabs
            .get(session_id)
            .is_some_and(|chat| chat.persisted)
        {
            return true;
        }
        match self.material.store().create_session(session_id, title) {
            Ok(()) => {
                if let Some(chat) = self.chat_tabs.get_mut(session_id) {
                    chat.persisted = true;
                }
                self.reload_chat_sessions();
                true
            }
            Err(e) => {
                self.status = format!("新建对话失败: {e}");
                cx.notify();
                false
            }
        }
    }

    /// 开一个新对话：复用空对话，否则开一张草稿。**不写库。**
    ///
    /// 顺序：① 已经开着的空对话页签 → 切过去；② 库里的 0 消息会话 → 打开它；
    /// ③ 都没有才开草稿。点一下「新建对话」就往库里塞一个空会话，左侧列表会被
    /// 一行行「空」塞满，而这正是用户抱怨的东西。
    pub(crate) fn new_chat_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // ① 开着的空对话：切过去，别再造一个。
        let open_empty = self.tabs.iter().find_map(|tab| match &tab.kind {
            TabKind::Chat { session_id } if self.chat_is_empty(session_id) => {
                Some(session_id.clone())
            }
            _ => None,
        });
        if let Some(id) = open_empty {
            if let Some(pos) = self.tabs.iter().position(
                |tab| matches!(&tab.kind, TabKind::Chat { session_id } if session_id == &id),
            ) {
                self.activate_tab(pos, window, cx);
            } else {
                self.open_chat_session(&id, window, cx);
            }
            return;
        }
        // ② 库里的空会话（上次开了没问就走开）：打开它，省一条空行。
        //    列表里的消息数不一定是最新的，所以拿 id 回库里确认一次——
        //    否则刚问过的会话会被自己列表里的旧计数骗成"空"。
        let empty = self
            .chat_sessions
            .iter()
            .find(|s| s.messages == 0)
            .map(|s| s.id.clone())
            .filter(|id| self.chat_is_empty(id));
        if let Some(id) = empty {
            self.open_chat_session(&id, window, cx);
            return;
        }
        // ③ 都没有：开草稿。id 现在就定下来——页签、偏好、落库都用它。
        let draft = Store::next_id("session");
        self.open_chat(&draft, window, cx);
        self.open_tab(
            DocTab::new(TabKind::Chat { session_id: draft }, "新对话"),
            window,
            cx,
        );
    }

    /// 展开/收起上下文里的一条消息。状态只在内存里，不落偏好。
    fn toggle_context(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(chat) = self.chat_mut()
            && !chat.context_open.remove(key)
        {
            chat.context_open.insert(key.to_string());
        }
        cx.notify();
    }

    /// 展开/收起某条回答的思考过程。状态只在内存里，不落偏好。
    fn toggle_process(&mut self, message_id: &str, cx: &mut Context<Self>) {
        if !self.chat_process_open.remove(message_id) {
            self.chat_process_open.insert(message_id.to_string());
        }
        cx.notify();
    }

    /// 清空对话输入框。**只在确定要发出去之后**调。
    ///
    /// 读值与清空分开，是因为模型配置检查夹在中间：配置缺失时提前返回，
    /// 输入框必须原样留着，否则用户敲的问题就没了（`ask` 里的注释）。
    fn clear_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(chat) = self.chat_mut() {
            chat.input
                .update(cx, |state, cx| state.set_value("", window, cx));
        }
    }

    /// Ask the Agent about the current material, with the open page as focus.
    fn ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat_busy() {
            return;
        }
        let Some(session_id) = self.active_chat.clone() else {
            return;
        };
        let question = match self.chat() {
            Some(chat) => chat.input.read(cx).value().trim().to_string(),
            None => return,
        };
        if question.is_empty() {
            return;
        }
        let config = match self.llm_config(model::level_for(model::LlmAction::Ask), cx) {
            Some(c) => c,
            None => return,
        };
        // 到这里才清空输入框：读值在配置检查之前（要判空），清空放在这之后
        // ——配置缺失会提前返回，那时清空等于把用户敲的问题吞掉。
        self.clear_question(window, cx);
        // 草稿到这一步才落库：消息一写就要外键对上，而且"点了新建对话"本身
        // 不该在库里留痕（D2）。标题直接用这句提问，列表里立刻认得出。
        if !self.persist_chat(&session_id, &truncate(question.trim(), 60), cx) {
            return;
        }

        let focus = self.chat_focus();

        if let Some(chat) = self.chat_mut() {
            chat.asking = true;
            chat.preset = None;
            // 先把问题显示出来（库里也会在跑之前写一份，重读时以库为准）。
            chat.messages.push(RenderedTurn {
                id: String::new(),
                role: "user".into(),
                content: question.clone(),
                citations: Vec::new(),
                process: Vec::new(),
            });
        }
        // 页签标题跟着第一句提问走（D2）：还叫「新对话」的才改，改过的别动。
        if let Some(pos) = self.tabs.iter().position(
            |tab| matches!(&tab.kind, TabKind::Chat { session_id: id } if id == &session_id),
        ) && self.tabs[pos].title == "新对话"
        {
            self.tabs[pos].title = truncate(question.trim(), 14);
        }
        self.center = CenterPane::Chat;
        self.status = "正在思考…".into();
        cx.notify();

        let store = self.material.store_arc();
        let knowledge = self.knowledge.clone();
        // 流式句柄的落点：后台跑起来之后填进来，UI 每 50ms 读一次。
        let live: std::sync::Arc<std::sync::Mutex<Option<agent_loop::LiveHandles>>> =
            std::sync::Arc::new(std::sync::Mutex::new(None));
        if let Some(chat) = self.chat_mut() {
            chat.live = Some(live.clone());
        }
        let session = Some(session_id.clone());
        let asked_in = session_id.clone();
        // 后台任务里要用一份自己的克隆：`asked_in` 之后还要在 UI 回调里用。
        let run_session = session_id.clone();
        let live_for_run = live.clone();
        let work_dir = PathBuf::from(&self.workspace_root);
        // 搜索来源与 token 来自设置页（`~/.ueberneon/web-search.json`）。
        let search_provider = self.web_provider.clone();
        let search_token = self.web_saved_token.clone();

        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    // 老循环的 `execute` 会 `tokio::spawn`，所以这里必须自带 runtime。
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()?;
                    let input = agent_loop::RunInput {
                        session_id: run_session.clone(),
                        question: question.clone(),
                        focus,
                        options: ContextOptions::default(),
                        search_provider,
                        search_token,
                        work_dir,
                        live: Some(live_for_run),
                    };
                    let reply = runtime.block_on(agent_loop::ask(
                        config,
                        store.clone(),
                        knowledge.clone(),
                        input,
                    ))?;
                    // 提问与过程已经由循环逐条写进库了（`StoreHistorySink`）。
                    // 这里只补两件它不知道的事：引用挂到回答上、页签标题回写。
                    if let Some(session) = &session
                        && let Ok(citations) = serde_json::to_string(&reply.cited)
                    {
                        let _ = store.attach_citations(session, &citations);
                    }
                    Ok::<_, anyhow::Error>(reply)
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                // 结果回到**发起提问的那个会话**，哪怕用户已经切了页签。
                if let Some(chat) = this.chat_tabs.get_mut(&asked_in) {
                    chat.asking = false;
                }
                match result {
                    Ok(reply) => {
                        this.status = if reply.cited.is_empty() {
                            "已回答（未引用来源）".into()
                        } else {
                            format!(
                                "已回答 · 引用 {} 处来源（检索到 {} 条）",
                                reply.cited.len(),
                                reply.used_all_sources
                            )
                        };
                        // 对话与轨迹都从库里读（循环逐条写完，内存不留第二份）。
                        this.reload_chat(&asked_in);
                        this.reload_chat_sessions();
                    }
                    Err(e) => {
                        // 提问已经入库了（跑之前就写），所以这里不是"撤回"，
                        // 而是按库重画：你会看到问题、看不到回答——这就是发生的事。
                        this.reload_chat(&asked_in);
                        this.record_failure("Agent 对话", e.to_string());
                    }
                }
                cx.notify();
            });
        });
        if let Some(chat) = self.chat_tabs.get_mut(&session_id) {
            chat.task = Some(task);
        }

        // 流式期间的重绘：每 60ms 摸一次 segments（只读内存），答完就自己退出。
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_spawn(async {
                    std::thread::sleep(std::time::Duration::from_millis(60));
                })
                .await;
                let still_asking = this
                    .update(cx, |this, cx| {
                        let asking = this.chat().is_some_and(|c| c.asking);
                        if asking {
                            cx.notify();
                        }
                        asking
                    })
                    .unwrap_or(false);
                if !still_asking {
                    break;
                }
            }
        })
        .detach();
    }

    fn reload_pending_relations(&mut self, cx: &mut Context<Self>) {
        match self.knowledge.proposed_relations() {
            Ok(rows) => self.pending_relations = rows,
            Err(e) => {
                self.pending_relations.clear();
                self.status = format!("读取待审核关系失败: {e}");
            }
        }
        cx.notify();
    }

    fn review_relation(&mut self, index: usize, accept: bool, cx: &mut Context<Self>) {
        let Some(row) = self.pending_relations.get(index) else {
            return;
        };
        let id = row.id.clone();
        let label = format!("{} → {}", row.source_title, row.target_title);
        let result = if accept {
            self.knowledge.accept_relation(&id)
        } else {
            self.knowledge.reject_relation(&id)
        };
        match result {
            Ok(()) => {
                self.status = if accept {
                    format!("已接受「{label}」，现在可以从前置链看到它")
                } else {
                    format!("已拒绝「{label}」")
                };
            }
            Err(e) => self.status = format!("审核失败: {e}"),
        }
        self.reload_pending_relations(cx);
        cx.notify();
    }

    /// 从提案跳回它改的那一页 Wiki。
    ///
    /// 走 `go_to(Knowledge)`：它按 `selected` 打开对应概念标签，所以必须先
    /// 把选中项对准那个页面，否则会打开一个不相关的概念。
    fn open_proposal_page(&mut self, page_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let found = self
            .rows
            .iter()
            .position(|row| row.page.as_ref().map(|p| p.id.as_str()) == Some(page_id));
        match found {
            Some(ix) => {
                self.selected = Some(ix);
                self.go_to(WorkspacePage::Knowledge, window, cx);
            }
            None => {
                self.status = "这条提案对应的页面已经不在知识空间里".into();
                cx.notify();
            }
        }
    }

    /// Jump to the material page backing a proposed relation.
    fn open_evidence(&mut self, material_id: &str, page: u32, cx: &mut Context<Self>) {
        // 阅读在主窗口之外：这里只负责把阅读窗口带到那一页。
        self.open_material_at(material_id, page, cx);
        if self.reader_window.is_some() || self.chrome == ViewChrome::Reader {
            self.status = format!("跳转到第 {page} 页");
        }
        cx.notify();
    }

    fn promote_candidate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.candidates.get(index) else {
            return;
        };
        let candidate = row.candidate.clone();
        let pages = self
            .material
            .store()
            .candidate_evidence_pages(&candidate.id)
            .unwrap_or_default();
        match self.knowledge.promote_candidate(&candidate, &pages) {
            Ok((concept, page)) => {
                self.status = format!("已沉淀「{}」→ Wiki v{}", concept.title, page.version);
                self.reload_candidates(cx);
                // Refresh the concept tree so the new concept shows up at once.
                self.reload(window, cx);
            }
            Err(e) => self.status = format!("沉淀失败: {e}"),
        }
        cx.notify();
    }

    fn reject_candidate(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(row) = self.candidates.get(index) else {
            return;
        };
        let id = row.candidate.id.clone();
        let title = row.candidate.title.clone();
        match scan::reject_candidate(self.material.store(), &id) {
            Ok(()) => {
                self.status = format!("已拒绝「{title}」");
                self.reload_candidates(cx);
            }
            Err(e) => self.status = format!("拒绝失败: {e}"),
        }
        cx.notify();
    }

    /// Jump to the page of a search hit.
    ///
    /// Goes through `open_evidence` rather than poking `page_index` directly:
    /// the hit knows which material it belongs to, and jumping must switch that
    /// too. Setting only the page number is how "search hit in book B" used to
    /// land on page N of book A.
    fn jump_to_hit(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(hit) = self.hits.get(index) else {
            return;
        };
        let Some(page) = hit.page else {
            self.status = "该结果没有页码定位".into();
            cx.notify();
            return;
        };
        let material_id = hit.material_id.clone();
        let chapter = hit
            .section_title
            .clone()
            .unwrap_or_else(|| "（无章节）".into());
        self.active_hit = Some(index);

        // Resolve the hit to the lines it came from *before* opening the page:
        // the block knows its own geometry, the reader does not have to guess.
        let query = self.material_search.read(cx).value().trim().to_string();
        let locator =
            serde_json::from_str::<ueberneon_material::SourceLocator>(&hit.block.locator_json).ok();
        let (highlight, note) = match locator {
            Some(locator) if !locator.lines().is_empty() => {
                let lines = locator.lines();
                let matched = ueberneon_material::matching_lines(lines, &query);
                let rects: Vec<ueberneon_material::Rect> = matched
                    .iter()
                    .filter_map(|ix| lines.get(*ix))
                    .map(|line| line.rect)
                    .collect();
                let note = if rects.is_empty() {
                    // The index matched a block, but not this page's words:
                    // typically an alias, or a hit in another block of the page.
                    Some("本页没有找到原文（可能由别名命中）")
                } else {
                    None
                };
                (
                    Some(HitHighlight {
                        material_id: material_id.clone(),
                        page,
                        rects,
                    }),
                    note,
                )
            }
            _ => (
                None,
                // Materials imported before line geometry existed. We will not
                // search glyphs at paint time to paper over it — the fix is a
                // re-scan, and saying so is more useful than a silent jump.
                Some("该材料没有行级位置信息（重新扫描后可高亮命中）"),
            ),
        };
        self.hit_highlight = highlight;
        self.open_evidence(&material_id, page, cx);
        self.status = match note {
            Some(note) => format!("跳转到第 {page} 页 · {chapter} · {note}"),
            None => format!("跳转到第 {page} 页 · {chapter}"),
        };
        cx.notify();
    }

    /// Load a window of pages around the current one: previous, current, next.
    ///
    /// Loading three pages is what makes cross-page selection possible while
    /// staying cheap — rendering an 800-page book up front is not an option.
    /// Load the page window *after* the first frame.
    ///
    /// Rendering three pages (bitmap + glyph boxes) takes ~100ms. Doing that
    /// inside `WorkspaceView::new` made startup long enough to collide with a
    /// platform event callback and abort the app ("RefCell already borrowed").
    /// Deferring one frame removes the race and the startup jank.
    fn defer_page_load(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            // Yield so the window can finish opening first.
            cx.background_spawn(async {}).await;
            let _ = this.update(cx, |this, cx| this.load_current_page(cx));
        })
        .detach();
    }

    /// 去第 `page_index` 页（0 起）。**所有跳转的唯一入口**。
    ///
    /// 两条不可协商的约定：
    /// 1. 目标在这里就算好、夹好，作为局部量传进异步闭包；完成时不允许重读自身状态。
    /// 2. 不写 `self.page_index`——它是「现在看到第几页」，由虚拟列表回调独占写入。
    ///    写了就会和列表抢同一个字段，也就是这次 bug 的成因。
    pub(crate) fn jump_to_page(&mut self, page_index: u32, cx: &mut Context<Self>) {
        let Some(ix) = self.current_material else {
            self.status = "没有打开的材料，无法跳页".into();
            cx.notify();
            return;
        };
        let pages_total = self.materials.get(ix).map(|row| row.pages).unwrap_or(0);
        if pages_total == 0 {
            self.status = "这份材料还没有解析出页面".into();
            cx.notify();
            return;
        }
        let target = page_index.min(pages_total - 1);
        // 进行中的缩放锚点属于被这次跳转顶掉的那次加载，留着会被下一次完成分支取走。
        self.pending_zoom_anchor = None;
        self.requested_page = Some(target);
        let lo = target.saturating_sub(1);
        let hi = (target + 1).min(pages_total - 1);
        self.load_page_range(lo, hi, true, Some(target), cx);
        self.record_progress(cx);
    }

    fn load_current_page(&mut self, cx: &mut Context<Self>) {
        let Some(ix) = self.current_material else {
            return;
        };
        let Some(row) = self.materials.get(ix) else {
            return;
        };
        let pages_total = row.pages;
        if pages_total == 0 {
            let material_id = row.material.id.clone();
            self.sections = self.material.sections(&material_id).unwrap_or_default();
            self.reader_pages.clear();
            self.reader_metrics.clear();
            self.pdf_error = Some("这份材料还没有解析出页面".into());
            cx.notify();
            return;
        }
        let page = self.page_index.min(pages_total - 1);
        let lo = page.saturating_sub(1);
        let hi = (page + 1).min(pages_total.saturating_sub(1));
        // 不传跳转目标：重载保持当前位置（例如 OCR 回填后的重渲染）。
        self.load_page_range(lo, hi, true, None, cx);
    }

    /// 加载 `[lo, hi]` 的页面位图与全书页面尺寸。
    ///
    /// 连续滚动时调用方会按可视范围传入更大的区间；页面尺寸只算一次并落盘，
    /// 未加载的页在视图里用同尺寸占位，滚动条长度因此从一开始就是整本书。
    /// `scroll_to`: 加载完成后要停到哪一页（0 起）。跳转把它当**局部量**捕获进异步闭包，
    /// 完成时绝不回头读 `self.page_index`——那正是「页码瞬跳又回退」的成因。
    fn load_page_range(
        &mut self,
        lo: u32,
        hi: u32,
        notify: bool,
        scroll_to: Option<u32>,
        cx: &mut Context<Self>,
    ) {
        let Some(ix) = self.current_material else {
            return;
        };
        let Some(row) = self.materials.get(ix) else {
            return;
        };
        let material_id = row.material.id.clone();
        let pages_total = row.pages;
        if pages_total == 0 {
            return;
        }
        let lo = lo.min(pages_total - 1);
        let hi = hi.min(pages_total - 1);

        // The selection refers to page/char indices; if the loaded range moves,
        // the old selection is no longer meaningful. Clear it now rather than
        // when the render lands, so a drag cannot start on stale geometry.
        self.selection = None;
        self.sel_anchor = None;
        self.selection_text.clear();
        self.formula_latex = None;

        if self.reader_metrics_material.as_deref() != Some(material_id.as_str()) {
            self.reader_metrics.clear();
        }

        self.page_load_gen = self.page_load_gen.wrapping_add(1);
        let generation = self.page_load_gen;
        self.page_loading = true;
        self.reader_loading_range = Some((lo, hi));
        if notify {
            cx.notify();
        }

        let service = self.material.clone();
        let zoom = self.reader_zoom;
        let workspace_root = self.workspace_root.clone();
        let pdf_cache = self.pdf_cache.clone();
        let image_cache = self.image_cache.clone();
        let load_material_id = material_id.clone();
        // 只为当前页跑扫描页 OCR；相邻页等成为当前页再处理，避免一次加载卡很久。
        // 跳转时以目标页为准；纯重载（scroll_to 为 None）才读当前可见页。
        let focus_page = scroll_to.unwrap_or(self.page_index);
        // 只复用同一份材料、同一缩放的页面。
        let existing = if self.reader_pages_material.as_deref() == Some(material_id.as_str()) {
            self.reader_pages.clone()
        } else {
            Vec::new()
        };
        self.page_task = Some(cx.spawn(async move |this, cx| {
            let rendered = cx
                .background_spawn(async move {
                    let sections = service.sections(&load_material_id).unwrap_or_default();
                    let file = match service.original_file(&load_material_id) {
                        Ok(Some(path)) => path,
                        Ok(None) => {
                            return (
                                sections,
                                Vec::new(),
                                Vec::new(),
                                Vec::new(),
                                Some("找不到原始文件".to_string()),
                            );
                        }
                        Err(e) => {
                            return (
                                sections,
                                Vec::new(),
                                Vec::new(),
                                Vec::new(),
                                Some(format!("读取原件路径失败: {e}")),
                            );
                        }
                    };
                    let doc = match pdf_cache.get_or_open(&load_material_id, &file) {
                        Ok(doc) => doc,
                        Err(e) => {
                            return (sections, Vec::new(), Vec::new(), Vec::new(), Some(e));
                        }
                    };

                    // 目录：优先用导入器解析出的章节；没有章节时用 PDF 书签。
                    let outline: Vec<OutlineEntry> = if sections.is_empty() {
                        doc.bookmarks()
                            .unwrap_or_default()
                            .into_iter()
                            .map(|b| OutlineEntry {
                                title: b.title,
                                page: b.page_index.map(|index| index + 1),
                                level: b.level,
                            })
                            .collect()
                    } else {
                        sections
                            .iter()
                            .map(|section| OutlineEntry {
                                title: section
                                    .title
                                    .clone()
                                    .unwrap_or_else(|| format!("第 {} 节", section.order + 1)),
                                page: section.start_page,
                                level: 0,
                            })
                            .collect()
                    };

                    // 全书页面尺寸：命中缓存就直接用，否则读一遍并落盘。
                    let metrics =
                        reader::page_cache::load_metrics(&workspace_root, &load_material_id, &file)
                            .unwrap_or_else(|| {
                                let mut metrics = Vec::with_capacity(pages_total as usize);
                                for index in 0..pages_total {
                                    let (w, h) = doc.page_size(index).unwrap_or((612.0, 792.0));
                                    metrics.push((w, h));
                                }
                                reader::page_cache::save_metrics(
                                    &workspace_root,
                                    &load_material_id,
                                    &file,
                                    &metrics,
                                );
                                metrics
                            });

                    let mut pages = Vec::new();
                    let mut first_error = None;
                    for index in lo..=hi {
                        if let Some(loaded) = existing
                            .iter()
                            .find(|p| p.index == index && (p.scale - zoom).abs() < 0.001)
                        {
                            pages.push(loaded.clone());
                            continue;
                        }
                        match reader::load_page(
                            &doc,
                            index,
                            zoom,
                            &workspace_root,
                            &load_material_id,
                            &file,
                            &image_cache,
                        ) {
                            Ok((mut page, _fully_cached)) => {
                                // 扫描页两件事分开做，各自失败都不阻塞页面渲染：
                                //   1. 字符盒（渲染侧）：页面缓存优先，取不到就没有选区；
                                //   2. 文本（内容侧）：交给 page_text 走 OCR 并回填页块。
                                if page.chars.is_empty() && index == focus_page {
                                    let (pw_pt, ph_pt) =
                                        doc.page_size(index).unwrap_or((612.0, 792.0));
                                    let boxes = reader::ocr_page_chars(
                                        &workspace_root,
                                        &load_material_id,
                                        &file,
                                        index + 1,
                                        &page.png,
                                        page.width,
                                        page.height,
                                        pw_pt,
                                        ph_pt,
                                    );
                                    if !boxes.is_empty() {
                                        page.chars = Arc::new(boxes);
                                    }
                                    if let Err(e) = service.page_text_with_doc(
                                        &load_material_id,
                                        index + 1,
                                        &doc,
                                    ) {
                                        eprintln!(
                                            "[pkos] 扫描页文本获取失败（第 {} 页）: {e}",
                                            index + 1
                                        );
                                    }
                                }
                                pages.push(page);
                            }
                            Err(e) => {
                                if first_error.is_none() {
                                    first_error = Some(e);
                                }
                            }
                        }
                    }
                    (sections, outline, metrics, pages, first_error)
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                // A newer range was requested while this one rendered.
                if this.page_load_gen != generation {
                    return;
                }
                this.page_loading = false;
                this.reader_loading_range = None;
                let (sections, outline, metrics, pages, error) = rendered;
                this.sections = sections;
                this.outline = outline;
                // 首次打开长目录：只展开当前页所在的一级分支。
                if !this.outline_collapsed.contains_key(&material_id) {
                    let collapsed = default_collapsed(
                        &this.outline,
                        Some(scroll_to.unwrap_or(this.page_index).saturating_add(1)),
                    );
                    this.outline_collapsed
                        .insert(material_id.clone(), collapsed);
                }
                this.reader_metrics = metrics;
                this.reader_metrics_material = Some(material_id.clone());
                this.reader_pages = pages;
                this.reader_pages_material = Some(material_id);
                // 缩放：按缩放前记录的页内比例恢复视口；普通跳转对齐页顶。
                // 跳转优先于缩放锚点：同一帧里既缩放又跳页时，用户要的是跳到那页。
                let anchor = this.pending_zoom_anchor.take();
                let jump_target = scroll_to;
                this.requested_page = None;
                match (jump_target, anchor) {
                    (Some(target), _) => {
                        this.reader_scroll
                            .scroll_to_item(target as usize, ScrollStrategy::Top);
                    }
                    (None, Some((page, fraction))) => {
                        let offset = reader_offset_for(
                            &this.reader_metrics,
                            page,
                            fraction,
                            this.reader_zoom,
                        );
                        this.reader_scroll
                            .base_handle()
                            .set_offset(point(px(0.), px(-offset.as_f32())));
                    }
                    (None, None) => {}
                }
                this.pdf_error = match error {
                    Some(error) => {
                        this.record_failure("页面渲染", &error);
                        Some(error)
                    }
                    None => None,
                };
                cx.notify();
            });
        }));
    }

    /// 记下读到哪儿。写库，不写界面偏好：两个窗口同时开也不会互相覆盖。
    ///
    /// 只在值真的变了才写（翻页会频繁触发）；失败静默——进度不是关键路径，
    /// 不能因为它弹错。
    fn record_progress(&mut self, cx: &mut Context<Self>) {
        let Some(ix) = self.current_material else {
            return;
        };
        let Some(id) = self.materials.get(ix).map(|m| m.material.id.clone()) else {
            return;
        };
        let (anchor_page, fraction) = if self.reader_metrics.is_empty() {
            (self.page_index, 0.0)
        } else {
            self.reader_top_anchor()
        };
        let scale = self.reader_zoom;
        if self.progress_last.get(&id).copied() == Some((anchor_page, fraction, scale)) {
            return;
        }
        self.progress_last
            .insert(id.clone(), (anchor_page, fraction, scale));
        self.reading_positions.insert(id.clone(), anchor_page);
        if let Err(e) = self
            .material
            .set_progress(&id, anchor_page, scale, fraction)
        {
            eprintln!("[pkos] 写阅读进度失败: {e}");
        }
        // 页签页码跟着走：切回来时用的是同一个数。
        let active = self.active_tab;
        if let Some(tab) = self.tabs.get_mut(active) {
            if matches!(tab.kind, TabKind::Material { .. }) {
                tab.page_index = anchor_page;
            }
        }
        let _ = cx;
    }

    /// 视口顶部所在的页与页内比例。
    fn reader_top_anchor(&self) -> (u32, f32) {
        let zoom = self.reader_zoom;
        let offset = (-self.reader_scroll.offset().y).max(px(0.)).as_f32();
        page_for_offset(&self.reader_metrics, offset, zoom)
    }

    fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.selection = None;
        self.sel_anchor = None;
        self.selection_text.clear();
        self.formula_latex = None;
        cx.notify();
    }

    /// Begin a drag at a page-local point.
    fn begin_selection(&mut self, page: u32, x: f32, y: f32, cx: &mut Context<Self>) {
        let Some(rendered) = self.reader_pages.iter().find(|p| p.index == page) else {
            return;
        };
        let Some(index) = reader::hit_test(&rendered.chars, x, y) else {
            return;
        };
        let start = reader::snap_to_word(&rendered.chars, index);
        let end = reader::snap_to_word_end(&rendered.chars, index);
        let anchor = Pos { page, ch: start };
        self.sel_anchor = Some(anchor);
        self.selection = Some(Selection {
            start: anchor,
            end: Pos { page, ch: end },
        });
        self.update_selection_text();
        cx.notify();
    }

    /// Extend the drag to a page-local point.
    fn extend_selection(&mut self, page: u32, x: f32, y: f32, cx: &mut Context<Self>) {
        let Some(anchor) = self.sel_anchor else {
            return;
        };
        let Some(rendered) = self.reader_pages.iter().find(|p| p.index == page) else {
            return;
        };
        let Some(index) = reader::hit_test(&rendered.chars, x, y) else {
            return;
        };
        // Snap outward: dragging left takes the word start, dragging right the
        // word end. Compared in reading order so cross-page drags behave.
        let candidate = Pos { page, ch: index };
        let ch = if candidate >= anchor {
            reader::snap_to_word_end(&rendered.chars, index)
        } else {
            reader::snap_to_word(&rendered.chars, index)
        };
        self.selection = Some(Selection::new(anchor, Pos { page, ch }));
        self.update_selection_text();
        cx.notify();
    }

    fn finish_selection(&mut self, cx: &mut Context<Self>) {
        self.sel_anchor = None;
        if self.selection_text.is_empty() {
            self.selection = None;
        }
        cx.notify();
    }

    fn update_selection_text(&mut self) {
        self.selection_text = match self.selection {
            Some(selection) => reader::selected_text(&selection, &self.reader_pages),
            None => String::new(),
        };
    }

    /// Copy the current selection to the system clipboard.
    fn copy_selection(&mut self, cx: &mut Context<Self>) {
        if self.selection_text.is_empty() {
            self.status = "先拖选一段文字".into();
            cx.notify();
            return;
        }
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(self.selection_text.clone()));
        self.status = format!("已复制 {} 字", self.selection_text.chars().count());
        cx.notify();
    }

    /// Recognise the current selection as a formula (UniMERNet → LaTeX).
    ///
    /// Blocking ONNX inference runs on GPUI's background executor; the UI stays
    /// responsive and the result lands in `formula_latex`.
    fn recognize_formula(&mut self, cx: &mut Context<Self>) {
        if self.recognizing {
            return;
        }
        let Some(selection) = self.selection else {
            self.status = "先拖选公式".into();
            cx.notify();
            return;
        };

        // OCR the page that holds the selection's start.
        let Some(page) = self
            .reader_pages
            .iter()
            .find(|p| p.index == selection.start.page)
        else {
            self.status = "找不到对应页面".into();
            cx.notify();
            return;
        };

        // Selection may span pages; OCR only makes sense on one page's crop.
        let cropped = reader::crop_selection_png(page, &selection, 6.0);
        let Some((png, width, height)) = cropped else {
            self.status = "选区太小，无法识别".into();
            cx.notify();
            return;
        };

        let backends = ueberneon_ocr::discover_models();
        if backends.is_empty() {
            self.status =
                "未安装公式模型：把 UniMERNet 模型包放到 ~/.ueberneon/formula-models/".into();
            cx.notify();
            return;
        }

        self.recognizing = true;
        self.formula_latex = None;
        self.status = format!("正在识别公式（{}×{}）…", width, height);
        cx.notify();

        self.ocr_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let backend = ueberneon_ocr::backend_arc()
                        .map_err(|e| anyhow::anyhow!("公式模型加载失败: {e}"))?;
                    let image = image::load_from_memory(&png)
                        .map_err(|e| anyhow::anyhow!("解码选区图像失败: {e}"))?;
                    let rgba = image.to_rgba8();
                    let (w, h) = rgba.dimensions();
                    let raw = backend
                        .recognize_rgba(rgba.as_raw(), w, h)
                        .map_err(|e| anyhow::anyhow!("识别失败: {e}"))?;
                    Ok::<String, anyhow::Error>(ueberneon_ocr::cleanup_latex(&raw))
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.recognizing = false;
                match result {
                    Ok(latex) if !latex.trim().is_empty() => {
                        this.status = "公式已识别，可复制 LaTeX".into();
                        this.formula_latex = Some(latex);
                    }
                    Ok(_) => this.status = "模型没有返回内容".into(),
                    Err(e) => this.status = format!("{e}"),
                }
                cx.notify();
            });
        }));
    }

    /// Send the selection to the Agent for explanation.
    fn explain_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selection_text.trim().is_empty() {
            self.status = "先拖选一段文字".into();
            cx.notify();
            return;
        }
        let text = self.selection_text.clone();
        let asked = format!(
            "解释这段内容，并指出它在本章中的位置与作用。如果涉及前置知识，请点明。\n\n「{}」",
            truncate(&text, 400)
        );
        // 问题直接填进**当前对话**的输入框，用户能看到、能改，再自己发送；
        // 还没有对话就先开一个（默认落点就是对话）。
        if self.active_chat.is_none() {
            self.ensure_chat_tab(window, cx);
        }
        let input = self.chat().map(|c| c.input.clone());
        if let Some(input) = input {
            input.update(cx, |state, cx| state.set_value(&asked, window, cx));
        }
        if let Some(chat) = self.chat_mut() {
            chat.preset = Some(text);
        }
        self.agent_tab = AgentPanelTab::Chat;
        self.set_agent_visible(true, cx);
        self.status = "已把选中内容带到 Agent 输入框，确认后发送".into();
        cx.notify();
    }

    /// 翻译选区：用「任务路由」里配的翻译模型（fast 优先，缺则 advanced）。
    ///
    /// 结果就地显示在选区条下方（不做覆盖层）：用户刚选完就在看结果，少一次关闭动作。
    fn translate_selection(&mut self, cx: &mut Context<Self>) {
        let source = self.selection_text.trim().to_string();
        if source.is_empty() {
            self.status = "先拖选一段文字".into();
            cx.notify();
            return;
        }

        let loaded = model::load_at(self.llm_path.as_deref());
        self.llm_fast = loaded.fast.clone();
        self.llm_advanced = loaded.advanced.clone();
        let resolution = model::resolve_translation(&loaded.read, &model::EnvView::from_process());
        let Some(config) = resolution.config.clone() else {
            // 没配翻译模型要如实说，而不是静默什么也不做。
            let reason = resolution.describe();
            self.status = reason.clone();
            self.llm_result = Some(Err(reason));
            cx.notify();
            return;
        };

        // 目标语言：按中文字符占比猜一次，用户可以在结果里改回来。
        let han = source
            .chars()
            .filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c))
            .count();
        let target = if han * 2 >= source.chars().count() {
            "English"
        } else {
            "中文"
        };
        let max_tokens = (source.chars().count() as u32 * 2).clamp(64, 1024);
        let prompt = format!(
            "把下面这段内容翻译成{target}。保持公式、术语与编号不变，只输出译文，不要解释。\n\n{source}"
        );

        self.translating = true;
        self.translation = None;
        self.status = format!("正在翻译（{target}）…");
        cx.notify();

        let target_label = target.to_string();
        self.translate_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    run_with_llm(config, |provider| async move {
                        let request = llm::Request {
                            messages: vec![llm::Message {
                                role: llm::Role::User,
                                content: Some(prompt),
                                ..Default::default()
                            }],
                            tools: Vec::new(),
                            temperature: 0.0,
                            max_tokens,
                        };
                        let stream = provider
                            .stream(&request)
                            .await
                            .map_err(|e| anyhow::anyhow!("模型请求失败: {e}"))?;
                        let report = model::probe_text(stream)
                            .await
                            .map_err(anyhow::Error::msg)?;
                        Ok::<String, anyhow::Error>(report.text)
                    })
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.translating = false;
                match result {
                    Ok(text) => {
                        this.status = format!("已翻译成{target_label}");
                        this.translation = Some(Translation {
                            source,
                            target: target_label,
                            text,
                        });
                    }
                    Err(e) => this.record_failure("翻译", e.to_string()),
                }
                cx.notify();
            });
        }));
    }

    /// 用选区第一行去知识空间搜概念。找不到就如实说找不到，不假装跳转成功。
    fn lookup_selection_in_knowledge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query: String = self
            .selection_text
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .chars()
            .take(24)
            .collect();
        if query.is_empty() {
            self.status = "先拖选一段文字".into();
            cx.notify();
            return;
        }
        self.search
            .update(cx, |state, cx| state.set_value(&query, window, cx));
        self.reload(window, cx);
        self.go_to(WorkspacePage::Knowledge, window, cx);
        self.status = if self.rows.is_empty() {
            format!("没有找到与「{query}」相关的概念")
        } else {
            format!("按选区搜索：{query}（{} 个结果）", self.rows.len())
        };
        cx.notify();
    }

    /// 阅读缩放。重新渲染当前页窗口，范围 100%–250%。
    fn set_reader_zoom(&mut self, delta: f32, cx: &mut Context<Self>) {
        let next = (self.reader_zoom + delta).clamp(1.0, 2.5);
        if (next - self.reader_zoom).abs() < 0.001 {
            return;
        }
        // 缩放前记住视口顶部落在哪一页、页内多少比例，加载完成后恢复。
        if self.current_material.is_some() && !self.reader_metrics.is_empty() {
            self.pending_zoom_anchor = Some(self.reader_top_anchor());
        }
        self.reader_zoom = next;
        self.status = format!("缩放 {:.0}%", next * 100.0);
        self.load_current_page(cx);
    }

    fn turn_page(&mut self, delta: i64, cx: &mut Context<Self>) {
        let Some(ix) = self.current_material else {
            return;
        };
        let pages = self.materials.get(ix).map(|m| m.pages).unwrap_or(0);
        if pages == 0 {
            return;
        }
        // 以「上一次请求的目标」为基准：连击时不至于每一击都从旧可见页算起。
        let next = stepped_page(self.requested_page.unwrap_or(self.page_index), delta, pages);
        self.jump_to_page(next, cx);
        self.persist_ui(cx);
    }
}

impl Render for WorkspaceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.chrome {
            ViewChrome::Full => self.render_shell(window, cx),
            ViewChrome::Reader => shell::reader::render(self, window, cx),
        }
    }
}

impl WorkspaceView {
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
                        let concept = row.concept.clone();
                        let evidence = row.evidence_count;
                        let (status_label, status_color) = match concept.status {
                            ueberneon_domain::ConceptStatus::Provisional => ("暂定", theme.warning),
                            ueberneon_domain::ConceptStatus::Active => ("正式", theme.accent),
                            ueberneon_domain::ConceptStatus::Deprecated => {
                                ("废弃", theme.muted_foreground)
                            }
                        };
                        let theme = theme.clone();
                        v_flex().relative().child(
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
                                .child(
                                    div()
                                        .text_xs()
                                        .px_1p5()
                                        .rounded(px(4.))
                                        .bg(status_color)
                                        .text_color(theme.background)
                                        .child(status_label),
                                )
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

    /// 当前过滤条件下有几份材料（标题栏用）。
    fn visible_material_count(&self) -> usize {
        self.materials
            .iter()
            .filter(|row| {
                material_passes_filter(
                    &self.material_filter,
                    &row.material.id,
                    &self.material_folders,
                    &self.material_folder_items,
                )
            })
            .count()
    }

    /// 封面墙：库页的主区域。单击选中看详情，双击进阅读窗口。
    fn library_grid(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let cards: Vec<(usize, String, String, u32, i64, Option<CoverThumb>, u32)> = self
            .materials
            .iter()
            .enumerate()
            .filter(|(_, row)| {
                material_passes_filter(
                    &self.material_filter,
                    &row.material.id,
                    &self.material_folders,
                    &self.material_folder_items,
                )
            })
            .map(|(ix, row)| {
                let cover = self.covers.get(&row.material.id).cloned().flatten();
                let read_to = self
                    .reading_positions
                    .get(&row.material.id)
                    .copied()
                    .unwrap_or(0);
                (
                    ix,
                    row.material.id.clone(),
                    row.material.title.clone(),
                    row.pages,
                    row.blocks,
                    cover,
                    read_to,
                )
            })
            .collect();
        let empty = cards.is_empty();

        let mut grid = h_flex()
            .id("library-grid")
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .items_start()
            .content_start()
            .flex_wrap()
            .gap_3()
            .p_3()
            .overflow_y_scroll();

        for (ix, material_id, title, pages, blocks, cover, read_to) in cards {
            let selected = self.current_material == Some(ix);
            let card_w = 104.0;
            let cover_h = cover
                .as_ref()
                .map(|c| (card_w * c.height_for_width).clamp(104.0, 168.0))
                .unwrap_or(140.0);
            let progress = if pages > 0 && read_to > 0 {
                format!("读到 {}/{} 页", (read_to + 1).min(pages), pages)
            } else if pages > 0 {
                format!("{pages} 页 · {blocks} 块")
            } else {
                format!("{blocks} 段")
            };
            grid = grid.child(
                v_flex()
                    .id(("card", ix))
                    .w(px(card_w))
                    .gap_1()
                    .cursor_pointer()
                    .on_drag(MaterialDrag(material_id.clone()), move |drag, _, _, cx| {
                        cx.stop_propagation();
                        cx.new(|_| MaterialDragPreview(drag.0.clone()))
                    })
                    .on_click(
                        cx.listener(move |this, event: &gpui::ClickEvent, _window, cx| {
                            // 单击 = 选中看详情；双击 = 进阅读窗口。
                            this.current_material = Some(ix);
                            if event.click_count() >= 2 {
                                this.open_in_reader_window(&material_id, None, cx);
                            }
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .w(px(card_w))
                            .h(px(cover_h))
                            .rounded(px(3.))
                            .overflow_hidden()
                            .border_1()
                            .border_color(if selected { theme.accent } else { theme.border })
                            .bg(theme.muted)
                            .children(cover.map(|c| {
                                img(c.image).w(px(card_w)).h(px(cover_h)).into_any_element()
                            })),
                    )
                    .child(div().text_xs().child(title))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(progress),
                    ),
            );
        }

        if empty {
            grid = grid.child(
                div()
                    .p_4()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(if self.materials.is_empty() {
                        "还没有材料。左上角「选择文件…」导入一份 PDF。"
                    } else {
                        "这个分组里还没有材料。把材料拖到左侧分组上。"
                    }),
            );
        }
        grid
    }

    /// 打开「新建分组」的输入行（分组标题栏那一行按钮也走这里）。
    fn start_new_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.folder_renaming = None;
        self.folder_input_open = true;
        self.folder_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        cx.notify();
    }

    fn materials_pane(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let tree_rows = folder_rows(
            &self.material_folders,
            &self.material_folder_items,
            &self.collapsed_folders,
        );
        let unfiled = self
            .materials
            .iter()
            .filter(|row| {
                self.material_folder_items
                    .get(&row.material.id)
                    .and_then(|f| f.clone())
                    .is_none()
            })
            .count();
        let mut tree = v_flex()
            .px_2()
            .py_1()
            .gap_0p5()
            .border_b_1()
            .border_color(theme.border);
        tree = tree.child(
            h_flex()
                .justify_between()
                .px_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("分组"),
                )
                .child(
                    Button::new("new-folder")
                        .xsmall()
                        .outline()
                        .label("+ 分组")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.start_new_folder(window, cx);
                        })),
                ),
        );

        // 新建 / 改名共用一行输入：位置固定在分组标题下，不跟着行跑。
        if self.folder_input_open || self.folder_renaming.is_some() {
            let renaming = self.folder_renaming.is_some();
            tree = tree.child(
                h_flex()
                    .gap_1()
                    .px_1()
                    .child(div().flex_1().child(Input::new(&self.folder_input).small()))
                    .child(
                        Button::new("folder-submit")
                            .xsmall()
                            .label(if renaming { "改名" } else { "新建" })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.submit_folder_input(window, cx);
                                this.folder_input_open = false;
                            })),
                    )
                    .child(
                        Button::new("folder-cancel")
                            .xsmall()
                            .outline()
                            .label("取消")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.cancel_folder_edit(window, cx);
                                this.folder_input_open = false;
                            })),
                    ),
            );
        }

        let all_active = self.material_filter == MaterialFilter::All;
        tree = tree.child(
            h_flex()
                .id("folder-all")
                .w_full()
                .px_2()
                .py_1()
                .rounded(px(4.))
                .text_sm()
                .cursor_pointer()
                .when(all_active, |this| this.bg(theme.muted))
                .hover(|this| this.bg(theme.surface_hover()))
                .child(div().flex_1().child("全部材料"))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(self.materials.len().to_string()),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.material_filter = MaterialFilter::All;
                    cx.notify();
                })),
        );

        for (row_ix, row) in tree_rows.iter().enumerate() {
            let active = self.material_filter == MaterialFilter::Folder(row.id.clone());
            let collapsed = self.collapsed_folders.contains(&row.id);
            let pending_delete = self.folder_pending_delete.as_deref() == Some(row.id.as_str());
            let drop_id = row.id.clone();
            let filter_id = row.id.clone();
            let rename_id = row.id.clone();
            let delete_id = row.id.clone();
            let toggle_id = row.id.clone();
            let has_children = row.has_children;
            let depth = row.depth;
            let total = row.total;
            let direct = row.direct;
            tree = tree.child(
                h_flex()
                    .id(("folder", row_ix))
                    .w_full()
                    .px_2()
                    .py_1()
                    .gap_1()
                    .rounded(px(4.))
                    .text_sm()
                    .cursor_pointer()
                    .when(active, |this| this.bg(theme.muted))
                    .hover(|this| this.bg(theme.surface_hover()))
                    .on_drop(cx.listener(move |this, drag: &MaterialDrag, _, cx| {
                        this.file_material(&drag.0, Some(&drop_id), cx);
                    }))
                    .child({
                        // 叶子节点没有折叠可点：给个空位占住缩进，点击不出错也不变形。
                        let caret = div()
                            .id(("folder-caret", row_ix))
                            .w(px(12.))
                            .text_xs()
                            .text_color(theme.text_muted())
                            .child(if !has_children {
                                " "
                            } else if collapsed {
                                "▸"
                            } else {
                                "▾"
                            });
                        if has_children {
                            caret.on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_folder_collapsed(&toggle_id, cx);
                            }))
                        } else {
                            caret
                        }
                    })
                    .child(
                        div()
                            .id(("folder-name", row_ix))
                            .ml(px(depth as f32 * 10.))
                            .flex_1()
                            .child(row.name.clone())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.material_filter = MaterialFilter::Folder(filter_id.clone());
                                cx.notify();
                            })),
                    )
                    .child(div().text_xs().text_color(theme.text_muted()).child(
                        if total == direct {
                            total.to_string()
                        } else {
                            format!("{direct}/{total}")
                        },
                    ))
                    .child(
                        div()
                            .id(("folder-rename", row_ix))
                            .px_1()
                            .text_xs()
                            .text_color(theme.text_muted())
                            .hover(|this| this.text_color(theme.foreground))
                            .child("✎")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.start_folder_rename(&rename_id, window, cx);
                            })),
                    )
                    .child(
                        div()
                            .id(("folder-delete", row_ix))
                            .px_1()
                            .text_xs()
                            .text_color(if pending_delete {
                                theme.danger
                            } else {
                                theme.text_muted()
                            })
                            .hover(|this| this.text_color(theme.danger))
                            .child(if pending_delete { "确认删除" } else { "×" })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.delete_folder_step(&delete_id, cx);
                            })),
                    ),
            );
        }

        let unfiled_active = self.material_filter == MaterialFilter::Unfiled;
        tree = tree.child(
            h_flex()
                .id("folder-unfiled")
                .w_full()
                .px_2()
                .py_1()
                .rounded(px(4.))
                .text_sm()
                .cursor_pointer()
                .when(unfiled_active, |this| this.bg(theme.muted))
                .hover(|this| this.bg(theme.surface_hover()))
                .on_drop(cx.listener(|this, drag: &MaterialDrag, _, cx| {
                    this.file_material(&drag.0, None, cx);
                }))
                .child(div().flex_1().child("未分组"))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(unfiled.to_string()),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.material_filter = MaterialFilter::Unfiled;
                    cx.notify();
                })),
        );

        v_flex()
            .size_full()
            .bg(theme.sidebar)
            .border_r_1()
            .border_t_1()
            .border_color(theme.border)
            .child(
                v_flex()
                    .p_2()
                    .gap_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        h_flex()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(format!("MATERIALS · {}", self.materials.len())),
                            )
                            .child(Button::new("pick-pdf").small().label("选择文件…").on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.pick_and_import(cx);
                                }),
                            )),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .child(div().flex_1().child(Input::new(&self.import_path).small()))
                            .child(Button::new("import-pdf").small().label("导入").on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.import_from_field(window, cx);
                                }),
                            )),
                    ),
            )
            .child(tree)
    }

    /// Markdown source actually shown in `PageMode::Read`.
    ///
    /// Reads the editor rather than the saved page: previewing the file would
    /// silently hide unsaved edits, and the user would see the save "fail to
    /// apply" after switching modes.
    fn page_source(&self, cx: &mut Context<Self>) -> String {
        let body = self.editor.read(cx).value().to_string();
        renderable_body(&body).to_string()
    }

    fn page_body_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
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
                pane.child(
                    div().flex_1().overflow_hidden().p_4().child(
                        gpui_kit::component::text::TextView::markdown(
                            ElementId::Name("page-markdown".into()),
                            markdown,
                        )
                        .selectable(true)
                        .scrollable(true)
                        .image_source(move |uri: &gpui::SharedUri| {
                            let raw = uri.to_string();
                            if let Some(key) = raw.strip_prefix("math://")
                                && let Ok(key) = key.parse::<u64>()
                                && let Some(image) = resolver_images.get(&key)
                            {
                                return gpui::ImageSource::Image(image.clone());
                            }
                            gpui::ImageSource::from(uri.clone())
                        }),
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
    fn ensure_page_render(&mut self, cx: &mut Context<Self>) {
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

    /// 解析某用途当前生效的模型配置；没有就说明原因并返回 `None`。
    ///
    /// 每次动作都重新读盘（一次 `stat` + 一次几百字节读，发生在用户点击时），
    /// 所以改完配置不用重启。渲染路径不调用它，只读缓存的 `llm_fast` / `llm_advanced`。
    fn llm_config(
        &mut self,
        purpose: model::TaskLevel,
        cx: &mut Context<Self>,
    ) -> Option<model::LlmConfig> {
        let loaded = model::load_at(self.llm_path.as_deref());
        self.llm_fast = loaded.fast;
        self.llm_advanced = loaded.advanced;
        self.llm_translate =
            model::resolve_translation(&loaded.read, &model::EnvView::from_process());
        let resolution = self.resolution(purpose).clone();
        match resolution.config {
            Some(config) => Some(config),
            None => {
                self.status = resolution.describe();
                cx.notify();
                None
            }
        }
    }

    /// 设置页三个输入框的当前文本。
    ///
    /// 校验与合并都在 `model` 里，这里只负责把字符串取出来——界面不该自己判断
    /// 「key 留空算不算错」。
    pub(crate) fn model_form(&self, cx: &App) -> model::FormValues {
        model::FormValues {
            label: self.llm_label_input.read(cx).value().to_string(),
            base_url: self.llm_base_url.read(cx).value().to_string(),
            model: self.llm_model.read(cx).value().to_string(),
            api_key: self.llm_api_key.read(cx).value().to_string(),
        }
    }

    /// 按 `llm_draft` + 三个输入框拼出一份待保存的草稿。
    ///
    /// 「留空 = 不修改」只作用于 key（provider 表单）；用途模型框就是它的字面值，
    /// 空就是空，保存时由 `validate` 拒绝。
    fn draft_from_form(&self, cx: &App) -> model::Draft {
        let mut draft = self.llm_draft.clone();
        let form = self.model_form(cx);
        if let Some(id) = draft.selected_provider.clone()
            && let Some(stored) = draft.provider(&id).cloned()
        {
            let merged = model::merge_provider_form(&form, &stored);
            if let Some(slot) = draft.provider_mut(&id) {
                *slot = merged;
            }
        }

        // 「用途模型」框就是这一档主模型的 API 名：
        // 已有同名模型就复用，没有就在当前 provider 下新建一个（默认带 chat + translation）。
        let api_name = form.model.trim().to_string();
        if let Some(provider) = draft.selected_provider.clone() {
            // 空输入不当作「清空主模型」：任务路由已经能直接选中模型，
            // 把空框解释成「删掉主模型」会让保存莫名失败。
            if !api_name.is_empty() {
                let model_id = draft.add_model(&provider, &api_name).id.clone();
                let mut task = draft.task(self.llm_task);
                task.primary = Some(model_id);
                draft.set_task(self.llm_task, task);
            }
        }
        draft
    }

    /// 回填三个输入框。
    ///
    /// 规则只有一条：**草稿里有就回填，没有就留空**；key 框永远不填明文，
    /// 只把末四位写进占位符。`selected` 为空（首次启动 / 只靠 env）时三框清空。
    fn apply_model_parts(
        &mut self,
        draft: &model::Draft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selected = draft.selected();
        let label = selected.map(|p| p.name.clone()).unwrap_or_default();
        let base_url = selected.map(|p| p.base_url.clone()).unwrap_or_default();
        let api_key = selected.map(|p| p.api_key.clone());
        let model = draft
            .task(self.llm_task)
            .primary
            .as_deref()
            .and_then(|id| draft.model(id))
            .map(|m| m.api_name.clone())
            .unwrap_or_default();

        self.llm_label_input
            .update(cx, |state, cx| state.set_value(label, window, cx));
        self.llm_base_url
            .update(cx, |state, cx| state.set_value(base_url, window, cx));
        self.llm_model
            .update(cx, |state, cx| state.set_value(model, window, cx));
        let placeholder = model::api_key_placeholder(api_key.as_deref());
        self.llm_api_key.update(cx, |state, cx| {
            state.set_value("", window, cx);
            state.set_placeholder(placeholder, window, cx);
        });
    }

    /// 重新读盘：两档解析结果 + 草稿 + 输入框。调用它需要 `&mut Window`。
    fn reload_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let loaded = model::load_at(self.llm_path.as_deref());
        self.llm_fast = loaded.fast;
        self.llm_advanced = loaded.advanced;
        self.llm_translate =
            model::resolve_translation(&loaded.read, &model::EnvView::from_process());
        self.llm_draft = loaded.draft;
        self.apply_model_parts(&self.llm_draft.clone(), window, cx);
    }

    /// 进入设置页：重新读配置并回填。
    ///
    /// 这是「手改过 llm.json / 另一个窗口保存过」之后唯一的刷新入口——回填 `InputState`
    /// 需要 `&mut Window`，而五个 LLM 动作点只有 `Context`，它们只更新来源行。
    pub(crate) fn refresh_model_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.llm_dirty {
            // 上一轮改动没能写进磁盘（校验不过/写失败）：保留内存里的草稿，
            // 只刷新来源行，否则用户刚填的东西会在切页时静默消失。
            let loaded = model::load_at(self.llm_path.as_deref());
            self.llm_fast = loaded.fast;
            self.llm_advanced = loaded.advanced;
            self.llm_translate =
                model::resolve_translation(&loaded.read, &model::EnvView::from_process());
            self.status = "有改动尚未保存，见上方原因".into();
        } else {
            self.reload_model(window, cx);
        }
        cx.notify();
    }

    pub(crate) fn set_model_tab(&mut self, tab: ModelTab, cx: &mut Context<Self>) {
        self.llm_tab = tab;
        self.llm_editor = None;
        cx.notify();
    }

    // ── 网页获取（A2）──────────────────────────────────────────────────────

    /// 当前搜索来源给人看的名字。
    pub(crate) fn web_source_label(&self) -> String {
        ueberneon_providers::websearch::resolve(&self.web_provider)
            .map(|p| p.label().to_string())
            .unwrap_or_else(|| format!("{}（未知来源）", self.web_provider))
    }

    /// 当前来源要不要 token。
    pub(crate) fn web_needs_token(&self) -> bool {
        ueberneon_providers::websearch::resolve(&self.web_provider)
            .map(|p| p.needs_token())
            .unwrap_or(true)
    }

    pub(crate) fn web_token_state(&self) -> &'static str {
        match &self.web_saved_token {
            Some(_) => "有 token",
            None => "无 token",
        }
    }

    /// 换搜索来源：立刻写盘（与模型配置「改动立即生效」一致，没有保存按钮）。
    pub(crate) fn set_web_provider(
        &mut self,
        provider: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.web_provider == provider {
            return;
        }
        self.web_provider = provider.to_string();
        self.refresh_web_token_input(window, cx);
        self.persist_web_config(cx);
    }

    /// 保存 token。**留空 = 不修改**：输入框不回填明文，所以空串只能是「没动它」。
    pub(crate) fn save_web_token(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.web_token_input.read(cx).value().trim().to_string();
        if !typed.is_empty() {
            self.web_saved_token = Some(typed);
        }
        self.refresh_web_token_input(window, cx);
        self.persist_web_config(cx);
    }

    /// 清掉 token（换机器、换 key、不想再留着的时候）。
    pub(crate) fn clear_web_token(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.web_saved_token = None;
        self.refresh_web_token_input(window, cx);
        self.persist_web_config(cx);
    }

    fn refresh_web_token_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = match &self.web_saved_token {
            Some(token) => websearch::mask(token),
            None if self.web_needs_token() => {
                "这个来源的 token（如 Brave 的 X-Subscription-Token）".to_string()
            }
            None => "这个来源不需要 token".to_string(),
        };
        self.web_token_input.update(cx, |state, cx| {
            state.set_value("", window, cx);
            state.set_placeholder(placeholder, window, cx);
        });
    }

    fn web_config_path(&self) -> Result<PathBuf, String> {
        match &self.web_path {
            Some(path) => Ok(path.clone()),
            None => websearch::save_path(),
        }
    }

    /// 重新读盘（测试注入路径之后用）。
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn reload_web_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let loaded = match &self.web_path {
            Some(path) => websearch::load_at(Some(path)),
            None => websearch::load(),
        };
        self.web_provider = loaded.config.provider;
        self.web_saved_token = loaded.config.token;
        self.web_problem = loaded.problem;
        self.refresh_web_token_input(window, cx);
        cx.notify();
    }

    fn persist_web_config(&mut self, cx: &mut Context<Self>) {
        let config = websearch::WebConfig {
            provider: self.web_provider.clone(),
            token: self.web_saved_token.clone(),
        };
        match self
            .web_config_path()
            .and_then(|path| websearch::save_at(&path, &config))
        {
            Ok(()) => {
                self.web_problem = None;
                self.web_result = Some(Ok(format!(
                    "已保存：{}（{}）",
                    self.web_source_label(),
                    self.web_token_state()
                )));
            }
            Err(e) => self.web_result = Some(Err(e)),
        }
        cx.notify();
    }

    /// 打开 provider 编辑器（`id` 为 `None` 表示新增）。
    pub(crate) fn open_provider_editor(
        &mut self,
        id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 先写回当前表单，别把正在编辑的值丢掉。
        self.llm_draft = self.draft_from_form(cx);
        self.llm_edit_id = id.clone();
        if let Some(id) = &id {
            self.llm_draft.selected_provider = Some(id.clone());
        }
        let provider = id
            .as_deref()
            .and_then(|id| self.llm_draft.provider(id))
            .cloned();
        let (name, base_url, key) = match &provider {
            Some(p) => (p.name.clone(), p.base_url.clone(), p.api_key.clone()),
            None => (String::new(), String::new(), String::new()),
        };
        self.llm_label_input
            .update(cx, |state, cx| state.set_value(name, window, cx));
        self.llm_base_url
            .update(cx, |state, cx| state.set_value(base_url, window, cx));
        let placeholder = model::api_key_placeholder(Some(key.as_str()));
        self.llm_api_key.update(cx, |state, cx| {
            state.set_value("", window, cx);
            state.set_placeholder(placeholder, window, cx);
        });
        self.llm_editor = Some(ModelEditor::Provider);
        cx.notify();
    }

    /// 打开 model 编辑器（`id` 为 `None` 表示新增）。
    pub(crate) fn open_model_editor(
        &mut self,
        id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.llm_draft = self.draft_from_form(cx);
        self.llm_edit_id = id.clone();
        let existing = id
            .as_deref()
            .and_then(|id| self.llm_draft.model(id))
            .cloned();
        let (api_name, display, provider) = match &existing {
            Some(m) => (
                m.api_name.clone(),
                m.display_name.clone(),
                m.provider.clone(),
            ),
            None => (
                String::new(),
                String::new(),
                self.llm_draft.selected_provider.clone().unwrap_or_default(),
            ),
        };
        self.llm_edit_provider = if provider.is_empty() {
            None
        } else {
            Some(provider)
        };
        self.llm_model_api
            .update(cx, |state, cx| state.set_value(api_name, window, cx));
        self.llm_model_display
            .update(cx, |state, cx| state.set_value(display, window, cx));
        self.llm_editor = Some(ModelEditor::Model);
        self.llm_select = None;
        cx.notify();
    }

    pub(crate) fn close_model_editor(&mut self, cx: &mut Context<Self>) {
        self.llm_editor = None;
        self.llm_edit_id = None;
        self.llm_edit_provider = None;
        self.llm_select = None;
        cx.notify();
    }

    /// 把草稿写到磁盘。**每次改动都调它**——界面没有「保存」按钮。
    ///
    /// 注意它**不看 `llm_busy`**：拉取/测试连接是网络动作，与「改配置要落盘」无关；
    /// 早先版本在网络忙时静默跳过写盘，界面改了、磁盘没改。
    fn persist(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let draft = self.llm_draft.clone();
        let outcome = match self.llm_path.clone() {
            Some(path) => model::save_draft(&path, &draft),
            None => model::save_draft_current(&draft),
        };
        match outcome {
            Ok(settings) => {
                self.llm_dirty = false;
                // 用磁盘上的事实刷新来源行与输入框（草稿 == 磁盘，所以不会丢东西）。
                let loaded = model::load_at(self.llm_path.as_deref());
                self.llm_fast = loaded.fast;
                self.llm_advanced = loaded.advanced;
                self.llm_translate =
                    model::resolve_translation(&loaded.read, &model::EnvView::from_process());
                self.llm_draft = loaded.draft;
                self.apply_model_parts(&self.llm_draft.clone(), window, cx);
                let env = model::EnvView::from_process();
                self.status =
                    model::saved_notice(&settings, &env).unwrap_or_else(|| "已保存".to_string());
                self.llm_result = Some(Ok("已保存".into()));
            }
            Err(failure) => {
                // 校验不过/写盘失败：**不写盘**，草稿留在内存，原因说清楚。
                self.llm_dirty = true;
                let message = format!("未保存：{}", failure.message());
                self.status = message.clone();
                self.llm_result = Some(Err(message));
            }
        }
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

    /// 按 id 删 provider（列表里每个卡片各自一个按钮）。
    pub(crate) fn delete_provider_by_id(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.llm_draft = self.draft_from_form(cx);
        self.llm_draft.remove_provider(&id);
        if self.llm_draft.providers.is_empty() {
            // 删到最后一个 = 清除全部配置；留一个空壳文件会把 env 一起废掉。
            self.clear_model(window, cx);
            return;
        }
        self.apply_model_parts(&self.llm_draft.clone(), window, cx);
        self.status = "已删除该服务（它的模型与相关任务引用也一并清掉，记得保存）".into();
        cx.notify();
    }

    /// 拉取列表里点一个 id：直接加进当前 provider（能力默认 chat）。
    pub(crate) fn add_fetched_model(
        &mut self,
        api_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.llm_draft = self.draft_from_form(cx);
        let Some(provider) = self.llm_draft.selected_provider.clone() else {
            self.llm_result = Some(Err("先选一个 Provider".into()));
            cx.notify();
            return;
        };
        let already = self
            .llm_draft
            .models
            .iter()
            .any(|m| m.provider == provider && m.api_name == api_name);
        self.llm_draft.add_model(&provider, &api_name);
        self.status = if already {
            format!("{api_name} 已经在列表里")
        } else {
            format!("已加入 {api_name}")
        };
        self.persist(window, cx);
    }

    /// 「从服务拉取」：用**表单里的** base_url + key 调一次 `/models`（还没保存也能拉）。
    pub(crate) fn fetch_models(&mut self, cx: &mut Context<Self>) {
        if self.llm_busy {
            return;
        }
        let Some(stored) = self.llm_draft.selected().cloned() else {
            self.llm_models_error = Some("先选一个 Provider".to_string());
            cx.notify();
            return;
        };
        // 留空 = 不修改：表单里没写 key 时用已保存的那把。
        let provider = model::merge_provider_form(&self.model_form(cx), &stored);
        self.llm_busy = true;
        self.llm_models.clear();
        self.llm_models_error = None;
        self.status = "正在获取模型列表…".into();
        cx.notify();

        self.models_task = Some(cx.spawn(async move |this, cx| {
            let fetched = cx
                .background_spawn(async move {
                    model::list_models(&provider.base_url, &provider.api_key)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.llm_busy = false;
                match fetched {
                    Ok(models) => {
                        let (kept, dropped) = model::cap_models(models);
                        this.llm_models_dropped = dropped;
                        this.status = format!("拉到 {} 个模型", kept.len() + dropped);
                        this.llm_models = kept;
                    }
                    Err(error) => {
                        // 拉不到只影响列表：手填仍然可用。
                        this.status = format!("获取模型失败：{error}");
                        this.llm_models_error = Some(error);
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(crate) fn delete_model(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.llm_draft.remove_model(&id);
        self.persist(window, cx);
    }

    /// 任务路由：开关 / 主模型 / 翻译模型 / 翻译开关。
    pub(crate) fn set_task_enabled(
        &mut self,
        level: model::TaskLevel,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut task = self.llm_draft.task(level);
        task.enabled = enabled;
        self.llm_draft.set_task(level, task);
        self.persist(window, cx);
    }

    /// 打开/关闭某个下拉。同一时刻只允许一个，且打开下拉会关掉编辑器。
    pub(crate) fn toggle_select(&mut self, target: SelectTarget, cx: &mut Context<Self>) {
        self.llm_select = if self.llm_select == Some(target) {
            None
        } else {
            // 两个弹层不能同时开：留一个就不会有「关不掉的那一层」。
            self.llm_editor = None;
            Some(target)
        };
        cx.notify();
    }

    pub(crate) fn close_select(&mut self, cx: &mut Context<Self>) {
        self.llm_select = None;
        cx.notify();
    }

    /// 下拉里点了一项：主模型直接落盘；Provider 选择只改编辑器里的归属（保存时一起写）。
    pub(crate) fn pick_option(
        &mut self,
        target: SelectTarget,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.llm_select = None;
        match target {
            SelectTarget::Task(level) => {
                let mut task = self.llm_draft.task(level);
                task.primary = Some(id);
                task.enabled = true;
                self.llm_draft.set_task(level, task);
                self.persist(window, cx);
            }
            SelectTarget::EditorProvider => {
                self.llm_edit_provider = Some(id);
                cx.notify();
            }
        }
    }

    /// 「取消」拉取模型列表：丢弃任务即取消，不必等超时。
    pub(crate) fn cancel_fetch(&mut self, cx: &mut Context<Self>) {
        self.models_task = None;
        self.llm_busy = false;
        self.llm_models_error = Some("已取消".to_string());
        self.status = "已取消获取模型列表".into();
        cx.notify();
    }

    pub(crate) fn clear_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.llm_busy {
            return;
        }
        let outcome = match self.llm_path.clone() {
            Some(path) => model::clear(&path),
            None => model::clear_current(),
        }
        .map(|()| "已清除模型配置".to_string())
        .map_err(|e| e.message());
        match &outcome {
            Ok(message) => {
                self.reload_model(window, cx);
                self.status = message.clone();
            }
            Err(message) => self.status = message.clone(),
        }
        self.llm_result = Some(outcome);
        cx.notify();
    }

    /// 测试连接：验这一档当前**解析出来的**配置能不能用。
    ///
    /// 先 `GET /models`（不生成 token），只有网关不支持它时才退化到 1 token 探测。
    pub(crate) fn verify_task(&mut self, level: model::TaskLevel, cx: &mut Context<Self>) {
        if self.llm_busy {
            return;
        }
        let resolution = self.resolution(level).clone();
        let Some(config) = resolution.config.clone() else {
            let reason = resolution.describe();
            self.llm_result = Some(Err(reason.clone()));
            self.status = reason;
            cx.notify();
            return;
        };
        self.llm_busy = true;
        self.llm_result = None;
        self.status = format!("正在测试{}的连接…", level.label());
        cx.notify();

        // 句柄必须存下来：丢掉的 `Task` 会被取消，完成回调不跑，`llm_busy` 永远卡住。
        self.probe_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { model::verify(&config) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.llm_busy = false;
                let message = match &result {
                    Ok(model::VerifyReport::Models { count }) => {
                        format!("连接可用（/models 返回 {count} 个模型，未生成 token）")
                    }
                    Ok(model::VerifyReport::Chat { note }) => format!("已连接（{note}）"),
                    Err(e) => format!("连接失败：{e}"),
                };
                this.status = message.clone();
                this.llm_result = Some(match result {
                    Ok(_) => Ok(message),
                    Err(e) => Err(format!("连接失败：{e}")),
                });
                cx.notify();
            });
        }));
    }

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
            outline_collapsed: self
                .outline_collapsed
                .iter()
                .map(|(id, titles)| {
                    let mut titles: Vec<String> = titles.iter().cloned().collect();
                    titles.sort();
                    (id.clone(), titles)
                })
                .collect(),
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

    fn set_page_mode(&mut self, mode: PageMode, cx: &mut Context<Self>) {
        self.page_mode = mode;
        self.persist_ui(cx);
        cx.notify();
    }

    fn material_search_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let has_hits = !self.hits.is_empty();

        v_flex()
            .w_full()
            .border_b_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .px_2()
                    .py_1()
                    .gap_2()
                    .child(
                        div()
                            .w(px(220.))
                            .child(Input::new(&self.material_search).small()),
                    )
                    .when(has_hits, |this| {
                        this.child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(format!("{} 处命中，点击跳页", self.hits.len())),
                        )
                    }),
            )
            .when(has_hits, |this| {
                this.child(
                    v_flex()
                        .id("hit-list")
                        .max_h(px(160.))
                        .overflow_y_scroll()
                        .py_1()
                        .children(self.hits.iter().enumerate().map(|(ix, hit)| {
                            let active = self.active_hit == Some(ix);
                            let page = hit
                                .page
                                .map(|p| p.to_string())
                                .unwrap_or_else(|| "?".into());
                            let chapter = hit
                                .section_title
                                .clone()
                                .unwrap_or_else(|| "（无章节）".into());
                            h_flex()
                                .id(("hit", ix))
                                .w_full()
                                .px_3()
                                .py_1()
                                .gap_2()
                                .text_xs()
                                .cursor_pointer()
                                .when(active, |this| this.bg(theme.muted))
                                .child(
                                    div()
                                        .w(px(48.))
                                        .flex_shrink_0()
                                        .text_color(theme.muted_foreground)
                                        .child(format!("p.{page}")),
                                )
                                .child(div().flex_1().overflow_hidden().child(hit.snippet.clone()))
                                .child(
                                    div()
                                        .w(px(120.))
                                        .flex_shrink_0()
                                        .text_color(theme.muted_foreground)
                                        .child(chapter),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.jump_to_hit(ix, cx);
                                }))
                        })),
                )
            })
    }

    /// Learner Wiki: dashboard counts + self-assessment + evidence entry.
    ///
    /// This half of the product is what makes answers personal, so the panel is
    /// explicit about the difference between "未评估" (no evidence) and "weak"
    /// (evidence of a low score).
    fn learner_view(&self, cx: &mut Context<Self>) -> AnyElement {
        use ueberneon_domain::{Ability, LearnerStatus};

        let theme = cx.theme().clone();
        let overview = self.learner_overview.clone().unwrap_or_default();
        let selected = self.selected_row().map(|r| r.concept.clone());
        let selected_state = selected.as_ref().and_then(|concept| {
            overview
                .rows
                .iter()
                .find(|r| r.concept_id == concept.id)
                .cloned()
        });

        v_flex()
            .size_full()
            .child(
                v_flex()
                    .id("learner-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .p_3()
                    .gap_3()
                    .when(selected.is_none(), |this| {
                        this.child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child("先在左栏选择一个概念，即可自评与记录证据。"),
                        )
                    })
                    .when_some(selected.clone(), |this, concept| {
                        let state = selected_state.clone();
                        let status = state
                            .as_ref()
                            .map(|s| s.status)
                            .unwrap_or(LearnerStatus::Unknown);
                        this.child(
                            v_flex()
                                .gap_2()
                                .p_3()
                                .rounded(px(6.))
                                .border_1()
                                .border_color(theme.border)
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_base()
                                                .font_semibold()
                                                .child(concept.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .px_1p5()
                                                .rounded(px(4.))
                                                .bg(theme.muted)
                                                .child(learner_status_label(status)),
                                        )
                                        .child(
                                            Button::new("learner-open-knowledge")
                                                .xsmall()
                                                .label("打开知识概念 →")
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.go_to(
                                                        WorkspacePage::Knowledge,
                                                        window,
                                                        cx,
                                                    );
                                                })),
                                        )
                                        .child(
                                            div()
                                                .ml_auto()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .child(
                                                    match state
                                                        .as_ref()
                                                        .and_then(|s| s.last_reviewed_at)
                                                    {
                                                        Some(at) => format!(
                                                            "上次评估 {}",
                                                            at.with_timezone(&chrono::Local)
                                                                .format("%Y-%m-%d %H:%M")
                                                        ),
                                                        None => "尚未评估".to_string(),
                                                    },
                                                ),
                                        ),
                                )
                                // ── five abilities ──
                                .children(Ability::ALL.into_iter().map(|ability| {
                                    let current = state.as_ref().and_then(|s| {
                                        s.abilities
                                            .iter()
                                            .find(|a| a.ability == ability)
                                            .and_then(|a| a.score)
                                    });
                                    let concept_id = concept.id.clone();
                                    v_flex()
                                        .gap_1()
                                        .child(
                                            h_flex()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .w(px(72.))
                                                        .text_sm()
                                                        .child(ability_label(ability)),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(theme.muted_foreground)
                                                        .child(match current {
                                                            Some(score) => {
                                                                format!("{:.0}%", score * 100.0)
                                                            }
                                                            None => "未评估".to_string(),
                                                        }),
                                                ),
                                        )
                                        .child(
                                            h_flex()
                                                .gap_1()
                                                .children(
                                                    [0.0f64, 0.25, 0.5, 0.75, 1.0].into_iter().map(
                                                        |preset| {
                                                            let active = current
                                                                .map(|c| (c - preset).abs() < 0.01)
                                                                .unwrap_or(false);
                                                            Button::new(format!(
                                                                "score-{}-{concept_id}-{}",
                                                                ability.as_str(),
                                                                (preset * 100.0) as i64
                                                            ))
                                                            .xsmall()
                                                            .label(format!(
                                                                "{:.0}%",
                                                                preset * 100.0
                                                            ))
                                                            .when(active, |b| b.primary())
                                                            .on_click(cx.listener(
                                                                move |this, _, window, cx| {
                                                                    this.set_ability(
                                                                        ability,
                                                                        Some(preset),
                                                                        window,
                                                                        cx,
                                                                    );
                                                                },
                                                            ))
                                                        },
                                                    ),
                                                )
                                                .child(
                                                    Button::new(format!(
                                                        "clear-{}-{concept_id}",
                                                        ability.as_str()
                                                    ))
                                                    .xsmall()
                                                    .label("未评估")
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.set_ability(
                                                                ability, None, window, cx,
                                                            );
                                                        },
                                                    )),
                                                ),
                                        )
                                }))
                                .child(
                                    h_flex()
                                        .gap_1()
                                        .pt_1()
                                        .child(
                                            Button::new("mark-reviewed")
                                                .xsmall()
                                                .label("标记已复习")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    if let Some(ix) = this.selected {
                                                        let id = this.rows[ix].concept.id.clone();
                                                        match this.learner.mark_reviewed(&id, 7) {
                                                            Ok(()) => {
                                                                this.status =
                                                                    "已记录本次复习".into();
                                                                this.reload_learner(cx);
                                                            }
                                                            Err(e) => {
                                                                this.status =
                                                                    format!("记录失败: {e}")
                                                            }
                                                        }
                                                        cx.notify();
                                                    }
                                                })),
                                        )
                                        .child(
                                            Button::new("set-understanding")
                                                .xsmall()
                                                .label("标记为基本理解")
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    if let Some(ix) = this.selected {
                                                        let id = this.rows[ix].concept.id.clone();
                                                        match this.learner.set_status(
                                                            &id,
                                                            LearnerStatus::Understanding,
                                                            Some(0.5),
                                                        ) {
                                                            Ok(()) => {
                                                                this.status =
                                                                    "已标记为基本理解".into();
                                                                this.reload_learner(cx);
                                                                this.reload(window, cx);
                                                            }
                                                            Err(e) => {
                                                                this.status =
                                                                    format!("设置失败: {e}")
                                                            }
                                                        }
                                                        cx.notify();
                                                    }
                                                })),
                                        ),
                                ),
                        )
                    })
                    // ── evidence entry ──
                    .when_some(selected.clone(), |this, concept| {
                        this.child(
                            v_flex()
                                .gap_2()
                                .p_3()
                                .rounded(px(6.))
                                .border_1()
                                .border_color(theme.border)
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child("记录学习证据（阅读 < 练习 < 推导 < 迁移）"),
                                )
                                .child(h_flex().flex_wrap().gap_1().children(
                                    ueberneon_domain::EvidenceType::ALL.into_iter().map(|kind| {
                                        let active = self.evidence_kind == kind;
                                        Button::new(format!("evkind-{}", kind.as_str()))
                                            .xsmall()
                                            .label(kind.label())
                                            .when(active, |b| b.primary())
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.evidence_kind = kind;
                                                cx.notify();
                                            }))
                                    }),
                                ))
                                .child(Input::new(&self.evidence_input).small())
                                .child(
                                    Button::new("record-evidence")
                                        .small()
                                        .label(format!("记录到「{}」", concept.title))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.record_evidence(window, cx);
                                        })),
                                ),
                        )
                    })
                    // ── history ──
                    .when_some(selected, |this, concept| {
                        let evidence = self.learner.get_evidence(&concept.id).unwrap_or_default();
                        this.child(self.section_title("证据历史", cx)).child(
                            self.list_block(
                                evidence
                                    .iter()
                                    .map(|e| {
                                        format!(
                                            "[{}] {} · {}",
                                            e.evidence_type.label(),
                                            e.content,
                                            e.created_at
                                                .with_timezone(&chrono::Local)
                                                .format("%m-%d %H:%M")
                                        )
                                    })
                                    .collect(),
                                "还没有证据",
                                cx,
                            ),
                        )
                    }),
            )
            .into_any_element()
    }

    /// 正在流式输出的那一块：文本 + 思考（折叠成字数）+ 已排队的工具调用。
    ///
    /// 数据来自循环的 `segments`（只读内存，不查库）；50ms 刷一次由 `ask` 启动的
    /// 后台任务驱动，所以这里只管把当下这一刻画出来。
    fn live_block(
        &self,
        key: &str,
        slot: &std::sync::Arc<std::sync::Mutex<Option<agent_loop::LiveHandles>>>,
        theme: &gpui_kit::component::Theme,
        math_color: &str,
    ) -> AnyElement {
        let Some(handles) = slot.lock().ok().and_then(|guard| guard.clone()) else {
            return div().into_any_element();
        };
        let segments = handles
            .segments
            .lock()
            .map(|segs| segs.clone())
            .unwrap_or_default();
        let blocks = live_blocks(&segments);

        let mut block = v_flex().w_full().gap_1().child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("Agent"),
        );
        if blocks.is_empty() {
            block = block.child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted())
                    .child("正在等待模型输出…"),
            );
        }
        for (ix, live) in blocks.into_iter().enumerate() {
            block = block.child(match live {
                LiveBlock::Process { steps, collapsed } => {
                    // 流式期间**只留一行状态**（D3/D4）：还在长的思考与工具行
                    // 都不铺开——半截 markdown 既晃眼又难看。落地后点开才有全文。
                    let title = process_title(&steps, collapsed);
                    v_flex()
                        .w_full()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .px_2()
                                .py_1()
                                .text_xs()
                                .text_color(theme.text_muted())
                                .child(if collapsed {
                                    format!("▸ {title}")
                                } else {
                                    format!("▾ {title}")
                                }),
                        )
                        .into_any_element()
                }
                LiveBlock::Text(text) => {
                    let (markdown, images) =
                        self.chat_markdown(&format!("{key}-text-{ix}"), &text, false, math_color);
                    div()
                        .w_full()
                        .p_2()
                        .rounded(px(6.))
                        .bg(theme.background)
                        .border_1()
                        .border_color(theme.border)
                        .text_sm()
                        .child(chat_markdown_element(
                            format!("live-text-md-{ix}"),
                            markdown,
                            images,
                        ))
                        .into_any_element()
                }
            });
        }
        block.into_any_element()
    }

    /// 过程块的正文：按顺序列思考段与工具行。
    ///
    /// 流式与落地共用这一个：区别只在 `with_math`（流式不跑公式子进程）。
    fn process_steps_view(
        &self,
        key: &str,
        steps: &[ProcessStep],
        theme: &gpui_kit::component::Theme,
        math_color: &str,
        with_math: bool,
    ) -> AnyElement {
        v_flex()
            .w_full()
            .gap_1()
            .children(steps.iter().enumerate().map(|(ix, step)| match step {
                ProcessStep::Thinking(text) => {
                    // 思考当纯文本（D7）：围栏挡住 markdown 语法与公式子进程。
                    let _ = with_math;
                    let (markdown, images) = self.chat_markdown(
                        &format!("{key}-think-{ix}"),
                        &fenced_markdown(text),
                        false,
                        math_color,
                    );
                    div()
                        .id(SharedString::from(format!("step-think-{key}-{ix}")))
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(chat_markdown_element(
                            format!("step-md-{key}-{ix}"),
                            markdown,
                            images,
                        ))
                        .into_any_element()
                }
                ProcessStep::Tool {
                    name,
                    summary,
                    status,
                } => {
                    let mut line = name.clone();
                    if !summary.is_empty() {
                        line.push_str(" · ");
                        line.push_str(summary);
                    }
                    if let Some(status) = status {
                        line.push_str(" · ");
                        line.push_str(status);
                    }
                    div()
                        .text_xs()
                        .text_color(theme.accent)
                        .child(line)
                        .into_any_element()
                }
            }))
            .into_any_element()
    }

    /// 上下文视图：**一条 message 一块**，全部从库里读，默认收起只露一行。
    ///
    /// 不做"按轮分组"：模型交换的是 message，不是"轮"；`request` 行是请求日志
    /// （每次带整段历史），列出来就是成片重复（见 `ContextEntry`）。
    fn chat_context_view(
        &self,
        theme: &gpui_kit::component::Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(session_id) = self.active_chat.clone() else {
            return div().into_any_element();
        };
        let math_color = color_hex(theme.foreground);
        let entries = context_entries(&self.session_messages(&session_id));
        if entries.is_empty() {
            return v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_2()
                .p_4()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child("这个对话还没有消息"),
                )
                .child(div().text_xs().text_color(theme.text_muted()).child(
                    "你问的、Agent 答的、工具返回的都会逐条列在这里，\
                     发出第一条提问之后就能回放。",
                ))
                .into_any_element();
        }

        let open = self
            .chat()
            .map(|chat| chat.context_open.clone())
            .unwrap_or_default();

        v_flex()
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .gap_2()
            .p_3()
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!("{} 条消息 · 点一行展开", entries.len())),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("chat-context-back")
                            .xsmall()
                            .outline()
                            .label("回到对话")
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(chat) = this.chat_mut() {
                                    chat.pane = ChatPane::Conversation;
                                }
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .id("chat-context-scroll")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .child(
                        v_flex()
                            .w_full()
                            .gap_1()
                            .children(entries.iter().map(|entry| {
                                let is_open = open.contains(&entry.key);
                                let key = entry.key.clone();
                                let (markdown, images) = self.chat_markdown(
                                    &format!("ctx-{}", entry.key),
                                    &entry.body,
                                    entry.with_math,
                                    &math_color,
                                );
                                let mut block = v_flex()
                                    .w_full()
                                    .rounded(px(6.))
                                    .border_1()
                                    .border_color(theme.border)
                                    .child(
                                        h_flex()
                                            // `on_click` 挂在 stateful 元素上，先给 id。
                                            .id(SharedString::from(format!(
                                                "ctx-row-{}",
                                                entry.key
                                            )))
                                            .w_full()
                                            .gap_2()
                                            .items_center()
                                            .px_2()
                                            .py_1()
                                            .cursor_pointer()
                                            .hover(|style| style.bg(theme.surface_hover()))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(theme.text_muted())
                                                    .child(if is_open { "▾" } else { "▸" }),
                                            )
                                            .child(
                                                div()
                                                    .flex_none()
                                                    .text_xs()
                                                    .text_color(theme.foreground)
                                                    .child(entry.label.clone()),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w(px(0.))
                                                    .text_xs()
                                                    .text_color(theme.muted_foreground)
                                                    .child(entry.preview.clone()),
                                            )
                                            .child(
                                                div()
                                                    .flex_none()
                                                    .text_xs()
                                                    .text_color(theme.text_muted())
                                                    .child(entry.at.clone()),
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.toggle_context(&key, cx);
                                            })),
                                    );
                                if is_open {
                                    block = block.child(
                                        div()
                                            .id(SharedString::from(format!(
                                                "ctx-body-{}",
                                                entry.key
                                            )))
                                            .px_2()
                                            .pb_2()
                                            .max_h(px(480.))
                                            .overflow_y_scroll()
                                            .child(chat_markdown_element(
                                                format!("ctx-md-{}", entry.key),
                                                markdown,
                                                images,
                                            )),
                                    );
                                }
                                block.into_any_element()
                            })),
                    ),
            )
            .into_any_element()
    }

    /// Conversation view. Answers show citation chips that jump to the source.    /// Conversation view. Answers show citation chips that jump to the source.
    fn chat_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        // 没有激活对话时给一句「点左边新建」，而不是 panic 或空白。
        let Some(chat) = self.chat() else {
            return v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child("还没有对话"),
                )
                .child(
                    Button::new("chat-empty-new")
                        .small()
                        .label("＋ 新建对话")
                        .on_click(cx.listener(|this, _, window, cx| this.new_chat_tab(window, cx))),
                )
                .into_any_element();
        };
        let input = chat.input.clone();
        let messages = chat.messages.clone();
        let asking = chat.asking;
        let pane = chat.pane;

        // 流式块：只在等回答时出现（数据在内存里，库里只有已完成的"条"）。
        let math_color = color_hex(theme.foreground);
        let live_key = format!("live-{}", self.active_chat.clone().unwrap_or_default());
        let live_view = asking
            .then(|| chat.live.clone())
            .flatten()
            .map(|slot| self.live_block(&live_key, &slot, &theme, &math_color));

        v_flex()
            .size_full()
            .child(
                h_flex()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .text_xs()
                    .child(
                        div()
                            .text_color(theme.muted_foreground)
                            .child(self.chat_header_title()),
                    )
                    .child(
                        div()
                            .ml_auto()
                            .text_color(theme.muted_foreground)
                            .child(self.llm_fast.describe()),
                    )
                    // 切换视图：对话 / 上下文。上下文视图里**不显示对话**。
                    .child(
                        Button::new("chat-pane-conversation")
                            .xsmall()
                            .outline()
                            .label(ChatPane::Conversation.label())
                            .when(pane == ChatPane::Conversation, |b| b.primary())
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(chat) = this.chat_mut() {
                                    chat.pane = ChatPane::Conversation;
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("chat-pane-context")
                            .xsmall()
                            .outline()
                            .label(ChatPane::Context.label())
                            .when(pane == ChatPane::Context, |b| b.primary())
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(chat) = this.chat_mut() {
                                    chat.pane = ChatPane::Context;
                                }
                                cx.notify();
                            })),
                    ),
            )
            .when(pane == ChatPane::Conversation, |this| {
                this.child(
                    v_flex()
                        .id("chat-scroll")
                        .flex_1()
                        .overflow_y_scroll()
                        .p_3()
                        .gap_3()
                        .children(messages.iter().map(|turn| {
                            let is_user = turn.role == "user";
                            let turn_id = turn.id.clone();
                            let session_for_fork = self.active_chat.clone();
                            let thinking_open = self.chat_process_open.contains(&turn.id);
                            v_flex()
                                .w_full()
                                .gap_1()
                                .child(
                                    h_flex()
                                        .w_full()
                                        .gap_2()
                                        .items_center()
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .child(if is_user { "你" } else { "Agent" }),
                                        )
                                        // 分叉的粒度是**一整轮**（提问 + 思考 + 工具 + 回答）：
                                        // 单条分出去会毁掉 tool 配对。入口挂在提问那一行。
                                        // 分叉不动原对话，所以不像删除那样要二次确认。
                                        .when(!asking && is_user && !turn.id.is_empty(), |this| {
                                            this.child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "fork-round-{turn_id}"
                                                    )))
                                                    .ml_auto()
                                                    .text_xs()
                                                    .cursor_pointer()
                                                    .text_color(theme.text_muted())
                                                    .hover(|style| style.bg(theme.surface_hover()))
                                                    .child("从这里分叉")
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            let Some(session) =
                                                                session_for_fork.clone()
                                                            else {
                                                                return;
                                                            };
                                                            this.fork_chat_at(
                                                                &session,
                                                                Some(&turn_id),
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                            )
                                        }),
                                )
                                // 这一轮的过程（思考 + 工具）：一轮只占一块，
                                // 默认收起，点标题展开（D3/D7）。
                                .when(!turn.process.is_empty(), |this| {
                                    let key = turn.id.clone();
                                    let body_key = format!("process-body-{key}");
                                    let (thoughts, tools) = process_counts(&turn.process);
                                    let mut block = v_flex()
                                        .w_full()
                                        .gap_1()
                                        .rounded(px(6.))
                                        .border_1()
                                        .border_color(theme.border)
                                        .child(
                                            div()
                                                .id(SharedString::from(format!("process-{key}")))
                                                .px_2()
                                                .py_1()
                                                .text_xs()
                                                .cursor_pointer()
                                                .text_color(theme.text_muted())
                                                .hover(|style| style.bg(theme.surface_hover()))
                                                .child(format!(
                                                    "{} 过程 · {thoughts} 段思考 · {tools} 次工具",
                                                    if thinking_open { "▾" } else { "▸" }
                                                ))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.toggle_process(&key, cx);
                                                })),
                                        );
                                    if thinking_open {
                                        block = block.child(
                                            div()
                                                .id(SharedString::from(body_key))
                                                .px_2()
                                                .pb_2()
                                                .max_h(px(320.))
                                                .overflow_y_scroll()
                                                // gpui 的滚动监听从 `should_handle_scroll`（纯命中测试）
                                                // 派发：指针同时落在过程块和对话列表里，两个监听器
                                                // 都会滚。这里在 Bubble 阶段截断，让外层收不到——
                                                // 同一个元素的滚动监听先于这个 handler 注册，
                                                // 所以自己已经滚过了（见 gpui-pre div.rs:390 / :2640）。
                                                .on_scroll(|_, _, cx| cx.stop_propagation())
                                                .child(self.process_steps_view(
                                                    &format!("turn-{}", turn.id),
                                                    &turn.process,
                                                    &theme,
                                                    &math_color,
                                                    true,
                                                )),
                                        );
                                    }
                                    this.child(block)
                                })
                                // 被取消的轮次只有过程、没有正文：不画空气泡。
                                .when(!turn.content.trim().is_empty(), |this| {
                                    let key = format!(
                                        "turn-{}-{}",
                                        turn.role,
                                        if turn.id.is_empty() {
                                            "pending"
                                        } else {
                                            turn.id.as_str()
                                        }
                                    );
                                    let (markdown, images) =
                                        self.chat_markdown(&key, &turn.content, true, &math_color);
                                    this.child(
                                        div()
                                            .w_full()
                                            .p_2()
                                            .rounded(px(6.))
                                            .bg(if is_user {
                                                theme.muted
                                            } else {
                                                theme.background
                                            })
                                            .border_1()
                                            .border_color(theme.border)
                                            .text_sm()
                                            .child(chat_markdown_element(
                                                format!("md-{key}"),
                                                markdown,
                                                images,
                                            )),
                                    )
                                })
                                .when(!turn.citations.is_empty(), |this| {
                                    this.child(h_flex().flex_wrap().gap_1().children(
                                        turn.citations.iter().enumerate().map(|(ci, source)| {
                                            let label = match source.kind {
                                                SourceKind::MaterialPage => {
                                                    // 引用的标题与页码来自 CiteMaterial 的结果：
                                                    // 「材料 p.N」会把不同材料混成一个。
                                                    format!("[{}] {}", source.index, source.title)
                                                }
                                                SourceKind::WikiConcept => format!(
                                                    "[{}] Wiki · {}",
                                                    source.index, source.title
                                                ),
                                                SourceKind::LearnerState => {
                                                    format!("[{}] 学习者档案", source.index)
                                                }
                                                SourceKind::LearningContext => {
                                                    format!("[{}] 学习计划", source.index)
                                                }
                                            };
                                            let material_id = source.material_id.clone();
                                            let page = source.page;
                                            let concept_id = source.concept_id.clone();
                                            // 引用的精确位置在 `span.rects` 里（页面 pt、
                                            // 原点左上），渲染期直接拿来画——不查库、不再算几何。
                                            let citation_rects = source
                                                .span
                                                .as_ref()
                                                .map(|span| span.rects.clone())
                                                .filter(|rects| !rects.is_empty());
                                            div()
                                                .id(format!("cite-{}-{}", turn.content.len(), ci))
                                                .text_xs()
                                                .px_1p5()
                                                .rounded(px(4.))
                                                .bg(theme.muted)
                                                .cursor_pointer()
                                                .child(label)
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        if let (Some(mid), Some(page)) =
                                                            (&material_id, page)
                                                        {
                                                            this.hit_highlight =
                                                                citation_rects.as_ref().map(
                                                                    |rects| HitHighlight {
                                                                        material_id: mid.clone(),
                                                                        page,
                                                                        rects: rects.clone(),
                                                                    },
                                                                );
                                                            this.open_evidence(mid, page, cx);
                                                        } else if let Some(cid) = &concept_id
                                                            && let Ok(Some(concept)) =
                                                                this.knowledge.get_concept(cid)
                                                        {
                                                            this.status = format!(
                                                                "回答引用了 Wiki 概念「{}」",
                                                                concept.title
                                                            );
                                                            if let Some(ix) =
                                                                this.rows.iter().position(|r| {
                                                                    r.concept.id == concept.id
                                                                })
                                                            {
                                                                this.open_concept(ix, window, cx);
                                                            }
                                                            cx.notify();
                                                        }
                                                    },
                                                ))
                                        }),
                                    ))
                                })
                        }))
                        .when_some(live_view, |this, block| this.child(block))
                        .when(messages.is_empty(), |this| {
                            this.child(
                                div()
                                    .p_3()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(
                                        "还没有对话。在下方提问，Agent 会结合当前页、\
                                         Wiki 概念与你的学习档案回答；引用材料原文时会记下页码与原文位置。",
                                    ),
                            )
                        })
                        .when(asking, |this| {
                            this.child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child("正在思考…"),
                            )
                        }),
                )
            })
            .when(pane == ChatPane::Conversation, |this| {
                this.child(
                    h_flex()
                        .p_2()
                        .gap_2()
                        .border_t_1()
                        .border_color(theme.border)
                        .child(div().flex_1().child(Input::new(&input).small()))
                        .child(if asking {
                            // 流式期间给它一个出口：停止 = 取消令牌，循环会把
                            // 已收到的内容落库，然后正常收尾。
                            Button::new("chat-stop")
                                .small()
                                .outline()
                                .label("停止")
                                .on_click(cx.listener(|this, _, _, cx| this.stop_chat(cx)))
                                .into_any_element()
                        } else {
                            Button::new("send")
                                .small()
                                .label("发送")
                                .on_click(cx.listener(|this, _, window, cx| this.ask(window, cx)))
                                .into_any_element()
                        }),
                )
            })
            .when(pane == ChatPane::Context, |this| {
                this.child(self.chat_context_view(&theme, cx))
            })
            .into_any_element()
    }

    /// Review surface for Agent-proposed relations.
    ///
    /// This is the human half of the collaboration contract: the Agent proposes,
    /// and nothing enters the learning path until it is accepted here.
    fn relations_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();

        v_flex()
            .size_full()
            .child(
                h_flex()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .text_xs()
                    .child(
                        div()
                            .text_color(theme.muted_foreground)
                            .child(format!(
                                "{} 条待审核 · 接受后才会进入前置链",
                                self.pending_relations.len()
                            )),
                    )
                    .child(
                        Button::new("reload-relations")
                            .small()
                            .label("刷新")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reload_pending_relations(cx);
                            })),
                    ),
            )
            .child(
                v_flex()
                    .id("relation-list")
                    .flex_1()
                    .overflow_y_scroll()
                    .p_2()
                    .gap_1()
                    .children(self.pending_relations.iter().enumerate().map(|(ix, row)| {
                        let kind = relation_type_label(row.relation_type);
                        let confidence = row
                            .confidence
                            .map(|c| format!("{c:.2}"))
                            .unwrap_or_else(|| "-".into());
                        let evidence = row.evidence.clone();

                        v_flex()
                            .w_full()
                            .p_2()
                            .gap_1()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(theme.border)
                            .child(
                                h_flex()
                                    .w_full()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .child(row.source_title.clone()),
                                    )
                                    .child(div().text_xs().child(kind.arrow()))
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .child(row.target_title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .px_1p5()
                                            .rounded(px(4.))
                                            .bg(theme.muted)
                                            .text_color(theme.muted_foreground)
                                            .child(kind.label()),
                                    )
                                    .child(
                                        div()
                                            .ml_auto()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child(format!("置信度 {confidence}")),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(kind.explain()),
                            )
                            .when(!evidence.is_empty(), |this| {
                                this.child(
                                    h_flex()
                                        .flex_wrap()
                                        .gap_1()
                                        .children(evidence.into_iter().enumerate().map(
                                            |(ei, (material_id, page))| {
                                                div()
                                                    .id(format!("ev-{ix}-{ei}"))
                                                    .text_xs()
                                                    .px_1p5()
                                                    .rounded(px(4.))
                                                    .bg(theme.muted)
                                                    .cursor_pointer()
                                                    .child(format!("p.{page}"))
                                                    .on_click(cx.listener(
                                                        move |this, _, _, cx| {
                                                            this.open_evidence(
                                                                &material_id, page, cx,
                                                            );
                                                        },
                                                    ))
                                            },
                                        )),
                                )
                            })
                            .child(
                                h_flex()
                                    .gap_1()
                                    .pt_1()
                                    .child(
                                        Button::new(("accept", ix))
                                            .small()
                                            .label("接受")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.review_relation(ix, true, cx);
                                            })),
                                    )
                                    .child(
                                        Button::new(("reject-rel", ix))
                                            .small()
                                            .label("拒绝")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.review_relation(ix, false, cx);
                                            })),
                                    ),
                            )
                    }))
                    .when(self.pending_relations.is_empty(), |this| {
                        this.child(
                            div()
                                .p_3()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(
                                    "没有待审核的关系。对某一章做 Level 2 深化后，                                     Agent 提出的前置知识会出现在这里。",
                                ),
                        )
                    }),
            )
            .into_any_element()
    }

    /// Candidate list: what the Agent found, with provenance and a decision.
    /// 候选页头部说什么：只说数量。
    ///
    /// 这里也曾经拼过 `current_material`（于是显示「园林设计 · 0 个候选」）。
    /// 候选确实是按材料扫出来的，但「当前材料」是列表第一份，不是用户扫的那份；
    /// 那套「按材料说话」的界面还没做，就先不声称（`docs/capabilities.md`）。
    fn candidates_header(&self) -> String {
        let open = self
            .candidates
            .iter()
            .filter(|r| r.candidate.status.is_open())
            .count();
        format!("{} 个候选（{} 待处理）", self.candidates.len(), open)
    }

    fn candidates_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let header = self.candidates_header();

        v_flex()
            .size_full()
            .child(
                h_flex()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .text_xs()
                    .child(
                        div()
                            .text_color(theme.muted_foreground)
                            .child(header.clone()),
                    )
                    .child(
                        div()
                            .ml_auto()
                            .text_color(theme.muted_foreground)
                            .child(self.llm_fast.describe()),
                    )
                    .child(
                        Button::new("scan")
                            .small()
                            .label(if self.scanning {
                                "扫描中…"
                            } else {
                                "扫描概念"
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.start_scan(cx))),
                    ),
            )
            .when(self.scanning, |this| {
                this.child(
                    div()
                        .px_3()
                        .py_1()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("正在调用模型，界面可以继续操作…"),
                )
            })
            // Chapter chips: Level 1 sweeps the book, Level 2 deepens one chapter.
            .when(!self.sections.is_empty(), |this| {
                this.child(
                    v_flex()
                        .px_3()
                        .py_2()
                        .gap_1()
                        .border_b_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child("按章深化（Level 2）：标题、定理、概念关系、前置知识"),
                        )
                        .child(h_flex().flex_wrap().gap_1().children(
                            self.sections.iter().enumerate().map(|(ix, section)| {
                                let label = section
                                    .title
                                    .clone()
                                    .unwrap_or_else(|| format!("第 {} 节", section.order + 1));
                                let page = section
                                    .start_page
                                    .map(|p| format!(" p.{p}"))
                                    .unwrap_or_default();
                                Button::new(("deepen", ix))
                                    .xsmall()
                                    .label(format!("{label}{page}"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.deepen_chapter(ix, cx);
                                    }))
                            }),
                        )),
                )
            })
            .child(
                v_flex()
                    .id("candidate-list")
                    .flex_1()
                    .overflow_y_scroll()
                    .p_2()
                    .gap_1()
                    .children(self.candidates.iter().enumerate().map(|(ix, row)| {
                        let c = &row.candidate;
                        let decided = matches!(
                            c.status,
                            ueberneon_domain::CandidateStatus::Accepted
                                | ueberneon_domain::CandidateStatus::Rejected
                        );
                        let (badge, color) = candidate_badge(c.status, cx);
                        let confidence = c
                            .confidence
                            .map(|v| format!("{:.2}", v))
                            .unwrap_or_else(|| "-".into());
                        let source = match (row.first_page, &row.section_title) {
                            (Some(page), Some(section)) => format!("p.{page} · {section}"),
                            (Some(page), None) => format!("p.{page}"),
                            _ => "无来源".into(),
                        };

                        v_flex()
                            .w_full()
                            .p_2()
                            .gap_1()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(theme.border)
                            .when(decided, |this| this.opacity(0.55))
                            .child(
                                h_flex()
                                    .w_full()
                                    .gap_2()
                                    .child(div().text_sm().font_semibold().child(c.title.clone()))
                                    .child(
                                        div()
                                            .text_xs()
                                            .px_1p5()
                                            .rounded(px(4.))
                                            .bg(color)
                                            .text_color(theme.background)
                                            .child(badge),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child(format!("置信度 {confidence}")),
                                    )
                                    .child(
                                        div()
                                            .ml_auto()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child(source),
                                    ),
                            )
                            .when_some(c.description.clone(), |this, d| {
                                this.child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(truncate(&d, 120)),
                                )
                            })
                            .when(!decided, |this| {
                                this.child(
                                    h_flex()
                                        .gap_1()
                                        .pt_1()
                                        .child(
                                            Button::new(("promote", ix))
                                                .small()
                                                .label("沉淀到 Wiki")
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.promote_candidate(ix, window, cx);
                                                    },
                                                )),
                                        )
                                        .child(
                                            Button::new(("reject", ix))
                                                .small()
                                                .label("拒绝")
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.reject_candidate(ix, cx);
                                                })),
                                        ),
                                )
                            })
                    }))
                    .when(self.candidates.is_empty(), |this| {
                        this.child(
                            div()
                                .p_3()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(if self.scanning {
                                    "扫描中…"
                                } else {
                                    "还没有候选。点上方「扫描概念」让 Agent 读取这份材料。"
                                }),
                        )
                    }),
            )
            .into_any_element()
    }

    /// The reader: a small stack of pages you can drag-select across.
    /// 网页快照的阅读视图：按原文顺序列段落，段号在左。
    ///
    /// 这是**派生文本**，不是排版还原（`HtmlParser` 只留文字与段落顺序）。
    /// 原件永远是权威：`materials/originals/<id>/original.html`。
    fn snapshot_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let Some(row) = self.current_material.and_then(|ix| self.materials.get(ix)) else {
            return div().into_any_element();
        };
        let material_id = row.material.id.clone();
        let title = row.material.title.clone();
        if self.snapshot_blocks_material.as_deref() != Some(material_id.as_str()) {
            self.snapshot_blocks = self.material.blocks(&material_id).unwrap_or_default();
            self.snapshot_blocks_material = Some(material_id.clone());
        }

        let mut list = v_flex().w_full().px_4().py_3().gap_1();
        if self.snapshot_blocks.is_empty() {
            list = list.child(
                div()
                    .text_xs()
                    .text_color(theme.warning)
                    .child("这份快照没有解析到正文：页面可能需要登录，或由脚本渲染。"),
            );
        }
        for block in &self.snapshot_blocks {
            let text = block.content.clone().unwrap_or_default();
            if text.is_empty() {
                continue;
            }
            let is_heading = block.block_type == "heading";
            let block_id = block.id.clone();
            let focused = self.snapshot_focus.as_deref() == Some(block.id.as_str());
            list = list.child(
                h_flex()
                    .id(SharedString::from(format!("snapshot-block-{block_id}")))
                    .w_full()
                    .gap_2()
                    .px_2()
                    .py_0p5()
                    .rounded(px(4.))
                    .items_start()
                    .when(focused, |this| this.bg(theme.accent_soft()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.snapshot_focus = Some(block_id.clone());
                        cx.notify();
                    }))
                    .child(
                        div()
                            .w(px(28.))
                            .flex_none()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!("{}", block.block_order + 1)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_sm()
                            .when(is_heading, |this| this.font_semibold())
                            .child(text),
                    ),
            );
        }

        v_flex()
            .size_full()
            .child(
                h_flex()
                    .w_full()
                    .px_4()
                    .py_2()
                    .gap_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(div().text_xs().font_semibold().child(title))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("快照正文（派生文本，不含排版）"),
                    ),
            )
            .child(
                div()
                    .id("snapshot-blocks")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .child(list),
            )
            .into_any_element()
    }

    fn material_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();

        // 网页快照不是 PDF：走自己的段落视图，不进 PDF 渲染管线
        // （进去只会得到一句「这份材料还没有可显示的页面」）。
        if self
            .current_material
            .and_then(|ix| self.materials.get(ix))
            .is_some_and(|row| row.material.material_type == "web_snapshot")
        {
            return self.snapshot_view(cx);
        }

        if let Some(err) = &self.pdf_error {
            return v_flex()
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
                .into_any_element();
        }

        if self.current_material.is_none() {
            return v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(materials_hint(!self.materials.is_empty())),
                )
                .into_any_element();
        }

        let zoom = self.reader_zoom;
        let total = self.reader_metrics.len();
        if total == 0 {
            return v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .child(div().text_sm().text_color(theme.muted_foreground).child(
                    if self.page_loading {
                        "正在读取页面尺寸…"
                    } else {
                        "这份材料还没有可显示的页面。"
                    },
                ))
                .into_any_element();
        }

        // 阅读区宽度要等第一帧布局完成才知道；先用一个合理回退值，
        // 量到真实宽度后重绘一次。VirtualList 的 item 宽度必须提前给定。
        let measured = self.reader_scroll.bounds().size.width;
        if measured <= px(10.) && !self.reader_width_pending {
            self.reader_width_pending = true;
            cx.spawn(async move |this, cx| {
                cx.background_spawn(async {}).await;
                let _ = this.update(cx, |_this, cx| {
                    // 只补一次重绘；量不到宽度就一直用回退值，避免无限重绘。
                    cx.notify();
                });
            })
            .detach();
        }
        let width = if measured > px(10.) {
            measured
        } else {
            px(760.)
        };

        // item 高度 = 页面高度 + 页间距；宽度取阅读区宽度，页面在 item 内居中。
        let sizes: std::rc::Rc<Vec<gpui_kit::Size<gpui_kit::Pixels>>> = std::rc::Rc::new(
            (0..total)
                .map(|index| {
                    gpui_kit::size(
                        width,
                        px(self.reader_metrics[index].1 * zoom + READER_PAGE_GAP),
                    )
                })
                .collect(),
        );

        let list = gpui_kit::component::v_virtual_list(
            cx.entity(),
            "reader-pages",
            sizes,
            move |this, range: std::ops::Range<usize>, window, cx| {
                let total = this.reader_metrics.len();
                if total > 0 && range.start < range.end && range.start < total {
                    let first = range.start.min(total - 1);
                    let last = range.end.saturating_sub(1).min(total - 1);
                    let center = ((first + last) / 2) as u32;
                    let changed = this.page_index != center;
                    this.page_index = center;

                    let lo = (first as u32).saturating_sub(1);
                    let hi = ((last as u32) + 1).min(total.saturating_sub(1) as u32);
                    let covered = this
                        .reader_pages
                        .iter()
                        .filter(|p| p.index >= lo && p.index <= hi)
                        .count()
                        == (hi - lo + 1) as usize;
                    // 有加载在飞行时不要用「补齐可见范围」去顶掉它：
                    // 那个加载可能正是用户刚点的跳转（带 scroll_to）。
                    if !covered && !this.page_loading && this.reader_loading_range != Some((lo, hi))
                    {
                        this.load_page_range(lo, hi, false, None, cx);
                    }
                    if changed {
                        // 渲染期间不直接 notify；放到本帧结束后统一处理。
                        cx.defer_in(window, |this, _window, cx| {
                            this.persist_ui(cx);
                            cx.notify();
                        });
                    }
                }
                range
                    .map(|index| this.reader_page_slot(index, cx))
                    .collect::<Vec<_>>()
            },
        )
        .track_scroll(&self.reader_scroll)
        .w_full()
        .h_full();

        v_flex()
            .size_full()
            .child(self.selection_bar(cx))
            .child(div().flex_1().min_h(px(0.)).child(list))
            .into_any_element()
    }

    /// VirtualList 的一项：固定高度、页面水平居中。
    fn reader_page_slot(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let zoom = self.reader_zoom;
        let Some((w_pt, h_pt)) = self.reader_metrics.get(index).copied() else {
            return div().into_any_element();
        };
        let page_h = h_pt * zoom;
        let child = if let Some(page) = self.reader_pages.iter().find(|p| p.index == index as u32) {
            self.page_element(page, cx)
        } else {
            div()
                .w(px(w_pt * zoom))
                .h(px(page_h))
                .flex_none()
                .rounded(px(2.))
                .bg(theme.muted)
                .into_any_element()
        };
        div()
            .w_full()
            .h(px(page_h + READER_PAGE_GAP))
            .flex_none()
            .flex()
            .justify_center()
            .items_start()
            .child(child)
            .into_any_element()
    }

    /// Selection toolbar: what is selected, and what you can do with it.
    fn selection_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let count = self.selection_text.chars().count();
        // 扫描页没有文字层：选中和引用都会失效，必须说清楚原因与现状。
        let scanned_page = self
            .reader_pages
            .iter()
            .find(|p| p.index == self.page_index)
            .is_some_and(|p| p.chars.is_empty());

        h_flex()
            .w_full()
            .px_3()
            .py_1()
            .gap_2()
            .border_b_1()
            .border_color(theme.border)
            .text_xs()
            .child(
                div()
                    .text_color(theme.muted_foreground)
                    .child(if count == 0 {
                        "拖动可跨页选择文字".to_string()
                    } else {
                        format!("已选 {count} 字：{}", truncate(&self.selection_text, 60))
                    }),
            )
            .when(scanned_page, |this| {
                this.child(div().text_color(theme.warning).child(
                    "本页没有文字层（扫描页），无法选中或引用；页面 OCR 未配置或未识别出文字。",
                ))
            })
            .when_some(self.formula_latex.clone(), |this, latex| {
                this.child(
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .text_color(theme.foreground)
                                .child(format!("LaTeX: {}", truncate(&latex, 80))),
                        )
                        .child(Button::new("copy-latex").xsmall().label("复制").on_click(
                            cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                    latex.clone(),
                                ));
                                this.status = "已复制 LaTeX".into();
                                cx.notify();
                            }),
                        )),
                )
            })
            .when_some(self.translation.clone(), |this, translation| {
                this.child(
                    v_flex()
                        .w_full()
                        .gap_1()
                        .py_1()
                        .child(
                            h_flex()
                                .gap_2()
                                .child(div().text_color(theme.muted_foreground).child(format!(
                                    "译文（{}） · 原文 {} 字",
                                    translation.target,
                                    translation.source.chars().count()
                                )))
                                .child(
                                    Button::new("copy-translation")
                                        .xsmall()
                                        .label("复制")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                                this.translation
                                                    .as_ref()
                                                    .map(|t| t.text.clone())
                                                    .unwrap_or_default(),
                                            ));
                                            this.status = "已复制译文".into();
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new("close-translation")
                                        .xsmall()
                                        .outline()
                                        .label("关闭")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.translation = None;
                                            cx.notify();
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .text_color(theme.foreground)
                                .child(truncate(&translation.text, 400)),
                        ),
                )
            })
            .when(count > 0, |this| {
                this.child(div().ml_auto())
                    .child(
                        Button::new("copy-selection")
                            .small()
                            .label("复制")
                            .on_click(cx.listener(|this, _, _, cx| this.copy_selection(cx))),
                    )
                    .when(reader::looks_like_formula(&self.selection_text), |this| {
                        this.child(
                            Button::new("formula-ocr")
                                .small()
                                .label(if self.recognizing {
                                    "识别中…"
                                } else {
                                    "识别公式"
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.recognize_formula(cx);
                                })),
                        )
                    })
                    .child(
                        Button::new("explain-selection")
                            .small()
                            .label("让 Agent 解释")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.explain_selection(window, cx)
                            })),
                    )
                    .child(
                        Button::new("translate-selection")
                            .small()
                            .outline()
                            .label(if self.translating {
                                "翻译中…"
                            } else {
                                "翻译"
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.translate_selection(cx))),
                    )
                    .child(
                        Button::new("lookup-selection")
                            .small()
                            .outline()
                            .label("在知识中查找")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.lookup_selection_in_knowledge(window, cx)
                            })),
                    )
                    .child(
                        Button::new("clear-selection")
                            .small()
                            .label("清除")
                            .on_click(cx.listener(|this, _, _, cx| this.clear_selection(cx))),
                    )
            })
    }

    /// One page: bitmap plus a selection overlay that also owns the mouse.
    fn page_element(&self, page: &reader::RenderedPage, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let index = page.index;
        let width = page.width;
        let height = page.height;
        let image = page.image.clone();

        // Selection geometry for this page, computed once per render.
        let rects: Vec<(f32, f32, f32, f32)> = match &self.selection {
            Some(selection) => reader::selection_rects(page, selection),
            None => Vec::new(),
        };
        let highlight = theme.selection;

        // Search-hit bands sit *under* the selection: while dragging, the
        // selection must stay the thing you see.
        let hit_rects: Vec<(f32, f32, f32, f32)> = match &self.hit_highlight {
            Some(hit) if hit.page == index + 1 => {
                let current = self
                    .current_material
                    .and_then(|ix| self.materials.get(ix))
                    .map(|row| row.material.id.as_str());
                if current == Some(hit.material_id.as_str()) {
                    let scale = page.scale;
                    hit.rects
                        .iter()
                        .map(|rect| {
                            (
                                rect.x * scale,
                                rect.y * scale,
                                rect.width * scale,
                                rect.height * scale,
                            )
                        })
                        .collect()
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        };
        let hit_color = theme.yellow.opacity(0.35);

        // Capture the element's layout bounds during prepaint so mouse handlers
        // can turn window coordinates into page-local ones.
        let bounds_for_layout = self.page_bounds.clone();
        let bounds_for_paint = self.page_bounds.clone();
        let canvas = canvas(
            move |bounds, _, _| {
                bounds_for_layout.borrow_mut().insert(index, bounds);
            },
            move |_, _, window, _| {
                let (ox, oy) = page_origin(&bounds_for_paint, index);
                for (x, y, w, h) in &hit_rects {
                    window.paint_quad(gpui::fill(
                        gpui::Bounds {
                            origin: gpui::point(gpui::px(*x) + ox, gpui::px(*y) + oy),
                            size: gpui::size(gpui::px(*w), gpui::px(*h)),
                        },
                        hit_color,
                    ));
                }
                for (x, y, w, h) in &rects {
                    window.paint_quad(gpui::fill(
                        gpui::Bounds {
                            origin: gpui::point(gpui::px(*x) + ox, gpui::px(*y) + oy),
                            size: gpui::size(gpui::px(*w), gpui::px(*h)),
                        },
                        highlight,
                    ));
                }
            },
        );

        v_flex()
            .child(
                div()
                    .relative()
                    .w(gpui::px(width))
                    .h(gpui::px(height))
                    .child(
                        img(image)
                            .absolute()
                            .top_0()
                            .left_0()
                            .w(gpui::px(width))
                            .h(gpui::px(height)),
                    )
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .w(gpui::px(width))
                            .h(gpui::px(height))
                            .cursor_text()
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                    let (x, y) =
                                        page_local(&this.page_bounds, index, event.position);
                                    this.begin_selection(index, x, y, cx);
                                }),
                            )
                            .on_mouse_move(cx.listener(
                                move |this, event: &gpui::MouseMoveEvent, _, cx| {
                                    if this.sel_anchor.is_none() {
                                        return;
                                    }
                                    if event.pressed_button != Some(gpui::MouseButton::Left) {
                                        return;
                                    }
                                    let (x, y) =
                                        page_local(&this.page_bounds, index, event.position);
                                    this.extend_selection(index, x, y, cx);
                                },
                            ))
                            .on_mouse_up(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.finish_selection(cx);
                                }),
                            )
                            .child(canvas),
                    ),
            )
            .into_any_element()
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
                    .children(sources.iter().map(|(material_id, title, page)| {
                        let material_id = material_id.clone();
                        let page = *page;
                        h_flex()
                            .id(format!("source-{material_id}-{page}"))
                            .w_full()
                            .px_2()
                            .py_1()
                            .gap_2()
                            .justify_between()
                            .rounded(px(4.))
                            .bg(theme.background)
                            .cursor_pointer()
                            .hover(|style| style.bg(theme.muted))
                            .child(div().text_sm().child(title.clone()))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(format!("第 {page} 页")),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_evidence(&material_id, page, cx);
                            }))
                    }))
                    .child(self.section_title("学习证据", cx))
                    .child(self.list_block(
                        evidence.iter().map(|e| truncate(&e.content, 40)).collect(),
                        "暂无证据",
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
}

/// 缩放后要把视口放到「第 page 页、页内 fraction 处」时，内容坐标该滚到哪。
/// 与 `material_view` 使用的 `READER_PAGE_GAP` / `READER_PAGE_PAD` 必须一致。
/// 前后翻一页，两端夹住。`pages` 为 0 时返回 0（调用方已提前返回）。
///
/// 抽成纯函数是为了让「连击翻页的边界」能被测——样本 PDF 只有 1 页，
/// UI 层没法用它验证多页连击。
fn stepped_page(base: u32, delta: i64, pages: u32) -> u32 {
    (base as i64 + delta).clamp(0, pages.saturating_sub(1) as i64) as u32
}

/// `reader_offset_for` 的逆：滚动偏移 → (第几页, 页内比例)。
///
/// 与 `reader_offset_for` 互为逆函数，这一点由 `page_offset_roundtrip` 守住。
/// 它是纯函数（不碰 UI、不读字段），所以「跳页算得对不对」能被单元测试锁住，
/// 而不再依赖「跑一遍看看」。
fn page_for_offset(metrics: &[(f32, f32)], offset: f32, zoom: f32) -> (u32, f32) {
    let mut acc = 0.0;
    for (index, (_, height_pt)) in metrics.iter().enumerate() {
        let page_h = height_pt * zoom;
        if offset < acc + page_h {
            return (
                index as u32,
                ((offset - acc) / page_h.max(1.0)).clamp(0.0, 1.0),
            );
        }
        acc += page_h + READER_PAGE_GAP;
    }
    (metrics.len().saturating_sub(1) as u32, 0.0)
}

fn reader_offset_for(metrics: &[(f32, f32)], page: u32, fraction: f32, zoom: f32) -> gpui::Pixels {
    let page = page.min(metrics.len().saturating_sub(1) as u32) as usize;
    let mut offset = READER_PAGE_PAD;
    for (_, height_pt) in metrics.iter().take(page) {
        offset += height_pt * zoom + READER_PAGE_GAP;
    }
    if let Some((_, height_pt)) = metrics.get(page) {
        offset += height_pt * zoom * fraction.clamp(0.0, 1.0);
    }
    px(offset)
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

/// Bounds origin of a loaded page, in window coordinates.
fn page_origin(
    map: &std::rc::Rc<
        std::cell::RefCell<std::collections::HashMap<u32, gpui::Bounds<gpui::Pixels>>>,
    >,
    page: u32,
) -> (gpui::Pixels, gpui::Pixels) {
    map.borrow()
        .get(&page)
        .map(|b| (b.origin.x, b.origin.y))
        .unwrap_or((gpui::px(0.), gpui::px(0.)))
}

/// Window position → page-local pixels.
fn page_local(
    map: &std::rc::Rc<
        std::cell::RefCell<std::collections::HashMap<u32, gpui::Bounds<gpui::Pixels>>>,
    >,
    page: u32,
    position: gpui::Point<gpui::Pixels>,
) -> (f32, f32) {
    let (ox, oy) = page_origin(map, page);
    (f32::from(position.x - ox), f32::from(position.y - oy))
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
mod ui_tests {
    use super::*;

    // `app.rs` does `use gpui_kit::*;`, which brings gpui's own `test` proc macro
    // into scope and shadows the built-in `#[test]` — writing `#[test]` then
    // expands gpui's macro, which emits `#[test]`, which expands again. An
    // explicit import outranks a glob, so `#[test]` means the real one again.
    use std::prelude::v1::test;

    const SAMPLE_PDF: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/sample-cjk.pdf"
    );

    type Ui = (
        gpui::TestAppContext,
        gpui::WindowHandle<WorkspaceView>,
        PathBuf,
    );

    /// A real `WorkspaceView` over a throwaway workspace, in a test window.
    ///
    /// GPUI's `TestAppContext` supplies a mock platform, so no display is needed.
    /// 网页快照在材料页走段落视图，不进 PDF 管线（那里只会说「没有可显示的页面」）。
    #[test]
    fn a_web_snapshot_is_read_as_paragraphs_not_as_pdf_pages() {
        let (mut cx, handle, _root) = ui("web-snapshot-read");
        handle
            .update(&mut cx, |view, _window, cx| {
                let report = view
                    .material
                    .import_web_snapshot(
                        b"<html><body><h1>Vector space</h1>\
                          <p>A vector space is a set closed under addition.</p></body></html>",
                        "https://example.com/vector-space",
                        Some("Vector space - example"),
                    )
                    .expect("网页快照导入应当成功");
                view.reload_materials(cx);

                let ix = view
                    .materials
                    .iter()
                    .position(|m| m.material.id == report.material.id)
                    .expect("新材料要出现在材料库里");
                view.current_material = Some(ix);
                assert_eq!(view.materials[ix].material.material_type, "web_snapshot");
                assert_eq!(view.materials[ix].pages, 0, "网页没有「页」");

                let _ = view.snapshot_view(cx);
                assert!(
                    view.pdf_error.is_none(),
                    "网页快照不该被当成 PDF 渲染：{:?}",
                    view.pdf_error
                );
                assert!(
                    view.snapshot_blocks.len() >= 2,
                    "标题与段落都要在：{:?}",
                    view.snapshot_blocks.len()
                );
                let text: String = view
                    .snapshot_blocks
                    .iter()
                    .filter_map(|b| b.content.clone())
                    .collect::<Vec<_>>()
                    .join(" ");
                assert!(text.contains("Vector space"), "{text}");
                assert!(text.contains("closed under addition"), "{text}");
            })
            .unwrap();
    }

    fn ui(label: &str) -> Ui {
        let mut cx = gpui::TestAppContext::single();
        let dir = std::env::temp_dir().join(format!(
            "ueberneon-ui-{label}-{}",
            ueberneon_storage::Store::next_id("t")
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        cx.update(gpui_kit::init);
        let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
        let services = Services::at(ws, None).unwrap();
        let handle = cx.add_window(|window, cx| WorkspaceView::new(services, window, cx));
        (cx, handle, dir)
    }

    /// Paint one frame of the workspace.
    ///
    /// In tests the window's root *is* the `WorkspaceView`, so a plain
    /// `window.draw` runs its `render` — which is what actually exercises the
    /// Markdown text view.
    fn paint(handle: gpui::WindowHandle<WorkspaceView>, cx: &mut gpui::TestAppContext) {
        gpui::VisualTestContext::from_window(handle.into(), cx)
            .update(|window, cx| window.draw(cx).clear(cx));
    }

    fn folder_row_fixture(
        id: &str,
        parent: Option<&str>,
        name: &str,
        sort_order: i64,
    ) -> ueberneon_domain::MaterialFolder {
        ueberneon_domain::MaterialFolder {
            id: id.to_string(),
            parent_id: parent.map(|p| p.to_string()),
            name: name.to_string(),
            sort_order,
            created_at: chrono::Utc::now(),
        }
    }

    /// 点左侧导航的「材料」只该进材料库，不该弹出一个阅读窗口。
    ///
    /// 回归：阅读搬进独立窗口后，`go_to(Materials)` 里那句"顺手打开当前/第一份材料"
    /// 变成了"点导航就开窗"。
    #[test]
    fn opening_the_materials_page_does_not_pop_a_reader_window() {
        let (mut cx, handle, dir) = ui("materials-nav");
        let pdf = PathBuf::from(SAMPLE_PDF);
        handle
            .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
            .unwrap();
        cx.run_until_parked();

        handle
            .update(&mut cx, |view, window, cx| {
                view.go_to(WorkspacePage::Materials, window, cx);
                assert!(
                    view.reader_window.is_none(),
                    "点「材料」不该弹阅读窗口；阅读要双击材料才进"
                );
                assert_eq!(view.page, WorkspacePage::Materials);
                assert!(
                    view.tabs
                        .iter()
                        .any(|t| matches!(t.kind, TabKind::Material { material_id: None })),
                    "要停在材料库那一页上"
                );
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 左右分工不能含糊：库页只给知识上下文，阅读窗口只给材料详情。
    ///
    /// 这条是产品口径（`docs/decisions/0007-reading-window.md`）。曾经的形状是两边都画
    /// `detail_panel`，于是「目录」同时出现在库页右栏和阅读器大纲里——两处维护同一件事。
    #[test]
    fn library_shows_context_only_and_the_reader_shows_detail_only() {
        use crate::app::pages::materials::{library_side, reader_side};
        assert_eq!(
            library_side(MaterialPanel::Detail),
            None,
            "库页不画材料详情"
        );
        assert_eq!(
            library_side(MaterialPanel::Context),
            Some(MaterialPanel::Context)
        );
        assert_eq!(
            reader_side(MaterialPanel::Detail),
            Some(MaterialPanel::Detail)
        );
        assert_eq!(
            reader_side(MaterialPanel::Context),
            None,
            "阅读窗口不画知识上下文"
        );

        // 详情面板里不许再有「目录」段：阅读窗口本来就有大纲，重复一次就会走样。
        let src = include_str!("pages/materials.rs");
        let body = src
            .split("fn detail_panel(")
            .nth(1)
            .expect("detail_panel 存在")
            .split("\nfn ")
            .next()
            .expect("函数体以下一个函数声明结束");
        assert!(
            !body.contains("side_section(\"目录\""),
            "材料详情不该重复大纲的目录段（大纲在阅读窗口里）"
        );
    }

    /// 阅读进度落库、不落界面偏好：两个窗口同时开也不会互相覆盖。
    #[test]
    fn reading_position_lands_in_the_library_not_in_ui_prefs() {
        let (mut cx, handle, dir) = ui("progress");
        let pdf = PathBuf::from(SAMPLE_PDF);
        handle
            .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
            .unwrap();
        cx.run_until_parked();

        handle
            .update(&mut cx, |view, _window, cx| {
                let id = view.materials[0].material.id.clone();
                view.current_material = Some(0);
                view.reader_zoom = 1.5;
                view.jump_to_page(0, cx);
                let saved = view.material.progress(&id).unwrap();
                assert_eq!(
                    saved.map(|p| p.page_index),
                    Some(0),
                    "读到第 1 页要在库里留一行（0 = 第一页，不是「没读过」）"
                );
                view.persist_ui(cx);
            })
            .unwrap();

        let prefs = prefs::load(dir.to_str().unwrap());
        assert!(
            prefs.positions.is_empty(),
            "页码搬进表以后，偏好文件不该再留一份（两个窗口会互相覆盖）"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 主窗口的材料页是「库」：打开材料只送去阅读窗口，不在这里加阅读标签。
    #[test]
    fn the_main_window_library_does_not_grow_reader_tabs() {
        let (mut cx, handle, dir) = ui("library-page");
        let pdf = PathBuf::from(SAMPLE_PDF);
        handle
            .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
            .unwrap();
        cx.run_until_parked();

        handle
            .update(&mut cx, |view, window, cx| {
                let before = view.tabs.len();
                view.open_material(0, window, cx);
                assert!(
                    view.reader_window.is_some(),
                    "阅读要进阅读窗口，不是填进主窗口"
                );
                assert_eq!(view.tabs.len(), before, "主窗口不该多出材料页签");
                assert_eq!(view.page, WorkspacePage::Materials);
                assert!(view.materials[0].pages > 0, "封面墙要按真实页数画进度");
            })
            .unwrap();
        // 主窗口画一帧：库页（树 + 封面墙 + 详情）不该 panic。
        paint(handle, &mut cx);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 阅读窗口是单例：第二次打开只是加页签，不会开出第二个窗口。
    #[test]
    fn the_reader_window_is_a_singleton_with_material_tabs_only() {
        let (mut cx, handle, dir) = ui("reader-window");
        let pdf = PathBuf::from(SAMPLE_PDF);
        handle
            .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
            .unwrap();
        cx.run_until_parked();

        let (first_id, first_window) = handle
            .update(&mut cx, |view, _window, cx| {
                let id = view.materials[0].material.id.clone();
                view.open_in_reader_window(&id, None, cx);
                let handle = view.reader_window.expect("阅读窗口要开起来");
                (id, handle.window_id())
            })
            .unwrap();

        // 再打开一次：句柄不变，页签不重复。
        let second_window = handle
            .update(&mut cx, |view, _window, cx| {
                view.open_in_reader_window(&first_id, None, cx);
                view.reader_window.expect("窗口仍在").window_id()
            })
            .unwrap();
        assert_eq!(first_window, second_window, "阅读窗口必须是单例");

        // 阅读窗口里只有材料页签，没有概览与对话。
        let reader = handle
            .update(&mut cx, |view, _window, _cx| view.reader_window.unwrap())
            .unwrap();
        reader
            .update(&mut cx, |view, _window, cx| {
                assert_eq!(view.chrome, ViewChrome::Reader);
                assert_eq!(view.tabs.len(), 1, "同一份材料只开一个页签");
                assert!(matches!(
                    view.tabs[0].kind,
                    TabKind::Material {
                        material_id: Some(_)
                    }
                ));
                assert!(view.current_material.is_some(), "页签要真的落到那份材料上");
                cx.notify();
            })
            .unwrap();
        paint(reader, &mut cx);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 导入完就写封面，不用等用户点开材料；库里那一行能直接画缩略图。
    #[test]
    fn importing_a_pdf_writes_a_cover_right_away() {
        let (mut cx, handle, dir) = ui("material-cover");
        let pdf = PathBuf::from(SAMPLE_PDF);
        handle
            .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
            .unwrap();
        cx.run_until_parked();
        cx.run_until_parked();

        handle
            .update(&mut cx, |view, _window, cx| view.reload_materials(cx))
            .unwrap();
        cx.run_until_parked();
        handle
            .update(&mut cx, |view, _window, _cx| {
                let id = view.materials[0].material.id.clone();
                let source = view.material.original_file(&id).unwrap().unwrap();
                let png = reader::load_cover(&view.workspace_root, &id, &source)
                    .expect("导入后封面必须已经落盘");
                let (w, h) = png_size(&png).expect("封面是 PNG");
                assert!(w > 0 && h > 0);
                // 固定宽度渲染，高宽比来自原页面：封面不该被压成方形。
                assert!(
                    (h as f32 / w as f32) > 1.0,
                    "信纸/ A4 都是竖版，封面高宽比应大于 1：{w}x{h}"
                );
                assert!(
                    view.covers.get(&id).cloned().flatten().is_some(),
                    "库里那一行要能直接画缩略图"
                );
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 没有「页」的材料（网页快照）不该反复排队渲染封面，也不该让界面报错。
    #[test]
    fn materials_without_pages_get_no_cover_and_are_not_retried() {
        let (mut cx, handle, dir) = ui("material-cover-snapshot");
        handle
            .update(&mut cx, |view, _window, cx| {
                view.material
                    .import_web_snapshot(
                        "<html><body><p>only one paragraph</p></body></html>".as_bytes(),
                        "https://example.com/only",
                        Some("只有一段话"),
                    )
                    .unwrap();
                view.reload_materials(cx);
                let id = view.materials[0].material.id.clone();
                assert!(
                    view.cover_failed.contains(&id),
                    "没有页就没有封面，且要记下来别每帧重试"
                );
                assert!(
                    view.covers.get(&id).cloned().flatten().is_none(),
                    "占位块，不假装有封面"
                );
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 分组树是严格先序：子分组紧跟父分组，折叠的节点不带子行。
    #[test]
    fn folder_rows_are_preorder_and_collapsing_hides_children() {
        let folders = vec![
            folder_row_fixture("a", None, "代数", 0),
            folder_row_fixture("a1", Some("a"), "线性", 0),
            folder_row_fixture("b", None, "几何", 1),
        ];
        let mut items = std::collections::HashMap::new();
        items.insert("m1".to_string(), Some("a1".to_string()));
        items.insert("m2".to_string(), Some("a".to_string()));
        items.insert("m3".to_string(), None);

        let open = folder_rows(&folders, &items, &std::collections::HashSet::new());
        let ids: Vec<&str> = open.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, vec!["a", "a1", "b"], "先序，子分组紧跟父");
        assert_eq!(open[0].direct, 1, "直接放在代数里的只有 m2");
        assert_eq!(open[0].total, 2, "总数要含子分组里的材料");
        assert_eq!(open[1].total, 1);
        assert!(open[0].has_children && !open[2].has_children);

        let collapsed: std::collections::HashSet<String> = ["a".to_string()].into_iter().collect();
        let closed = folder_rows(&folders, &items, &collapsed);
        assert_eq!(
            closed.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            vec!["a", "b"],
            "折叠只改显示"
        );
        assert_eq!(closed[0].total, 2, "折叠不该改变总数");
    }

    /// 选中父分组时子分组里的材料算「在这个分组里」，兄弟分组的不算。
    #[test]
    fn filtering_by_folder_takes_the_whole_subtree_only() {
        let folders = vec![
            folder_row_fixture("a", None, "代数", 0),
            folder_row_fixture("a1", Some("a"), "线性", 0),
            folder_row_fixture("b", None, "几何", 0),
        ];
        let mut items = std::collections::HashMap::new();
        items.insert("in-child".to_string(), Some("a1".to_string()));
        items.insert("in-self".to_string(), Some("a".to_string()));
        items.insert("sibling".to_string(), Some("b".to_string()));
        items.insert("unfiled".to_string(), None);

        let subtree = MaterialFilter::Folder("a".to_string());
        assert!(material_passes_filter(
            &subtree, "in-child", &folders, &items
        ));
        assert!(material_passes_filter(
            &subtree, "in-self", &folders, &items
        ));
        assert!(!material_passes_filter(
            &subtree, "sibling", &folders, &items
        ));
        assert!(!material_passes_filter(
            &subtree, "unfiled", &folders, &items
        ));

        assert!(material_passes_filter(
            &MaterialFilter::Unfiled,
            "unfiled",
            &folders,
            &items
        ));
        assert!(!material_passes_filter(
            &MaterialFilter::Unfiled,
            "in-self",
            &folders,
            &items
        ));
        assert!(material_passes_filter(
            &MaterialFilter::All,
            "unfiled",
            &folders,
            &items
        ));
    }

    /// 拖进分组、再拖回未分组：位置跟着变，材料行本身不动。
    #[test]
    fn filing_a_material_moves_it_between_groups() {
        use ueberneon_storage::store::MaterialVersionInput;
        let (mut cx, handle, root) = ui("folder-file");
        handle
            .update(&mut cx, |view, _window, cx| {
                let store = view.material.store();
                store
                    .create_material(
                        "mat-folder",
                        "线性代数",
                        "pdf",
                        MaterialVersionInput {
                            original_path: "materials/originals/mat-folder/original.pdf",
                            file_name: "x.pdf",
                            mime_type: Some("application/pdf"),
                            file_size: 1,
                            sha256: "abc",
                        },
                    )
                    .unwrap();
                view.reload_materials(cx);
                view.reload_material_folders(cx);
                let folder = view.material.create_folder(None, "代数").unwrap();

                view.file_material("mat-folder", Some(&folder.id), cx);
                assert_eq!(
                    view.material_folder_items
                        .get("mat-folder")
                        .cloned()
                        .flatten(),
                    Some(folder.id.clone()),
                    "拖进分组后关系要立刻可见"
                );
                assert_eq!(
                    view.material_folders
                        .iter()
                        .find(|f| f.id == folder.id)
                        .map(|f| f.name.clone()),
                    Some("代数".to_string())
                );

                view.file_material("mat-folder", None, cx);
                assert_eq!(
                    view.material_folder_items
                        .get("mat-folder")
                        .cloned()
                        .flatten(),
                    None,
                    "拖回未分组后关系要清掉"
                );
                assert!(
                    view.materials.iter().any(|m| m.material.id == "mat-folder"),
                    "移动分组不该让材料从库里消失"
                );
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 删分组要两次：第一次只警告并说清后果，第二次才真的删，材料退回未分组。
    #[test]
    fn deleting_a_folder_needs_a_second_click_and_keeps_the_material() {
        use ueberneon_storage::store::MaterialVersionInput;
        let (mut cx, handle, root) = ui("folder-delete");
        handle
            .update(&mut cx, |view, _window, cx| {
                view.material
                    .store()
                    .create_material(
                        "mat-del",
                        "线性代数",
                        "pdf",
                        MaterialVersionInput {
                            original_path: "materials/originals/mat-del/original.pdf",
                            file_name: "x.pdf",
                            mime_type: Some("application/pdf"),
                            file_size: 1,
                            sha256: "abc",
                        },
                    )
                    .unwrap();
                view.reload_materials(cx);
                view.reload_material_folders(cx);
                let folder = view.material.create_folder(None, "代数").unwrap();
                view.file_material("mat-del", Some(&folder.id), cx);
                view.material_filter = MaterialFilter::Folder(folder.id.clone());

                view.delete_folder_step(&folder.id, cx);
                assert!(
                    view.material_folders.iter().any(|f| f.id == folder.id),
                    "第一次点击只警告，不删"
                );
                assert!(view.status.contains("再点一次"), "状态栏要说清下一步");

                view.delete_folder_step(&folder.id, cx);
                assert!(view.material_folders.is_empty(), "第二次才真的删");
                assert_eq!(
                    view.material_filter,
                    MaterialFilter::All,
                    "悬空过滤退回全部"
                );
                assert!(
                    view.materials.iter().any(|m| m.material.id == "mat-del"),
                    "材料留在库里"
                );
                assert_eq!(
                    view.material_folder_items.get("mat-del").cloned().flatten(),
                    None,
                    "材料退回未分组"
                );
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 标签标题有宽度上限：标题再长，标签也不越过 `TAB_TITLE_MAX_W`。
    ///
    /// 量的是标题元素的真实宽度（`debug_selector`）——把上限去掉，这条必红。
    /// 注意标签序：默认工作区是「概览 / 新对话」两张，长标题那张排在最后。
    #[test]
    fn long_tab_titles_stop_at_the_width_cap() {
        use crate::app::shell::tabs::TAB_TITLE_MAX_W;

        let (mut cx, handle, dir) = ui("tab-cap-long");
        let title = "线性代数与它的几何直观（第三版）第 3 章：向量空间与线性映射的进一步讨论";
        let ix = handle
            .update(&mut cx, |view, _window, cx| {
                view.tabs
                    .push(DocTab::new(TabKind::Knowledge { concept_id: None }, title));
                cx.notify();
                view.tabs.len() - 1
            })
            .unwrap();
        paint(handle, &mut cx);

        let selector: &'static str =
            Box::leak(format!("workspace-tab-label-{ix}").into_boxed_str());
        let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
        let bounds = visual
            .debug_bounds(selector)
            .expect("标题元素要带 debug_selector");
        let width = f32::from(bounds.size.width);
        // 上限真的兜住了：既不许越界，也不许被压成看不出字的一条。
        assert!(
            (width - TAB_TITLE_MAX_W).abs() <= 1.0,
            "长标题宽 {width:.1}px，应该停在上限 {TAB_TITLE_MAX_W}px"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 短标题不被撑满到上限：「概览」该多少宽就多少宽。
    #[test]
    fn short_tab_titles_keep_their_own_width() {
        use crate::app::shell::tabs::TAB_TITLE_MAX_W;

        let (mut cx, handle, dir) = ui("tab-cap-short");
        paint(handle, &mut cx);

        let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
        let bounds = visual
            .debug_bounds("workspace-tab-label-0")
            .expect("标题元素要带 debug_selector");
        let width = f32::from(bounds.size.width);
        assert!(
            width < TAB_TITLE_MAX_W * 0.5,
            "「概览」不该被撑到 {width:.1}px（上限 {TAB_TITLE_MAX_W}px）"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 标签多到溢出时，`⋯` 菜单按钮仍要留在窗口里：它不该跟着标签一起被推出去。
    #[test]
    fn the_tab_menu_button_stays_inside_the_window() {
        let (mut cx, handle, dir) = ui("tab-menu-visible");
        handle
            .update(&mut cx, |view, _window, cx| {
                for i in 0..12 {
                    view.tabs.push(DocTab::new(
                        TabKind::Knowledge {
                            concept_id: Some(format!("c-{i}")),
                        },
                        format!("一本很长的书名第 {i} 卷：副标题也很长很长很长"),
                    ));
                }
                cx.notify();
            })
            .unwrap();
        paint(handle, &mut cx);

        let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
        let viewport = visual.update(|window, _| window.viewport_size());
        let bounds = visual
            .debug_bounds("workspace-tabs-menu")
            .expect("菜单按钮要带 debug_selector");
        assert!(
            bounds.right() <= viewport.width && bounds.left() >= gpui::px(0.),
            "菜单按钮在窗口外：{bounds:?}，窗口宽 {}",
            viewport.width
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 标签菜单浮在**点击处**：真的去点 `⋯`，再看菜单落在哪。
    ///
    /// 不能手工塞 `tab_menu_at`——那样「点击时忘了记位置」这种 bug 照样是绿的。
    #[test]
    fn the_tab_menu_opens_at_the_click_point() {
        let (mut cx, handle, dir) = ui("tab-menu-anchor");
        paint(handle, &mut cx);

        let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
        let button = visual
            .debug_bounds("workspace-tabs-menu")
            .expect("菜单按钮要带 debug_selector");
        let click = button.center();
        visual.simulate_click(click, gpui::Modifiers::default());
        visual.update(|window, cx| window.draw(cx).clear(cx));

        let menu = visual
            .debug_bounds("tab-menu")
            .expect("点了 ⋯ 之后菜单该出现");
        let top = f32::from(menu.top());
        assert!(
            (top - f32::from(click.y)).abs() <= 2.0,
            "菜单该浮在点击处 y={:.1}，实际 y={top:.1}",
            f32::from(click.y)
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 进设置页回填：手改过 `llm.json`（或另一个窗口保存过）之后，离开再进来，
    /// 输入框显示的就是文件里的值；key 框永远不回填明文。
    ///
    /// 注入临时路径，避免读到开发机上真实存在的 `~/.ueberneon/llm.json`。
    #[test]
    fn entering_settings_refills_both_purposes() {
        let (mut cx, handle, root) = ui("model-form");
        let path = root.join("llm.json");
        let mut provider =
            model::Provider::new("OpenAI", "https://api.example.com/v1", "sk-file-abcdef");
        provider.id = "p-file".into();
        let mut draft = model::Draft {
            providers: vec![provider],
            selected_provider: Some("p-file".into()),
            ..Default::default()
        };
        let chat = draft.add_model("p-file", "gpt-4o-mini");
        chat.id = "m-chat".into();
        let extract = draft.add_model("p-file", "qwen-max");
        extract.id = "m-extract".into();
        let mut fast = model::TaskRoute::new_enabled();
        fast.primary = Some("m-chat".into());
        draft.set_task(model::TaskLevel::Fast, fast);
        let mut advanced = model::TaskRoute::new_enabled();
        advanced.primary = Some("m-extract".into());
        draft.set_task(model::TaskLevel::Advanced, advanced);
        model::save_draft(&path, &draft).unwrap();

        handle
            .update(&mut cx, |view, window, cx| {
                view.llm_path = Some(path.clone());
                view.refresh_model_form(window, cx);
            })
            .unwrap();

        handle
            .update(&mut cx, |view, _, cx| {
                let form = view.model_form(cx);
                assert_eq!(form.base_url, "https://api.example.com/v1");
                assert_eq!(form.model, "gpt-4o-mini", "默认编辑对话那一档");
                assert_eq!(form.api_key, "", "key 框不能回填明文");

                assert_eq!(view.llm_fast.config.as_ref().unwrap().model, "gpt-4o-mini");
                assert_eq!(view.llm_advanced.config.as_ref().unwrap().model, "qwen-max");
                assert!(
                    view.llm_fast.describe().contains("文件"),
                    "{}",
                    view.llm_fast.describe()
                );
            })
            .unwrap();
    }

    /// 改动即保存：编辑器一提交，文件里就有；没有「保存」按钮。
    #[test]
    fn changes_are_persisted_immediately() {
        let (mut cx, handle, root) = ui("model-save");
        let path = root.join("llm.json");

        handle
            .update(&mut cx, |view, window, cx| {
                view.llm_path = Some(path.clone());
                view.refresh_model_form(window, cx);

                view.open_provider_editor(None, window, cx);
                view.llm_label_input
                    .update(cx, |state, cx| state.set_value("OpenAI", window, cx));
                view.llm_base_url.update(cx, |state, cx| {
                    state.set_value("https://api.example.com/v1", window, cx)
                });
                view.llm_api_key
                    .update(cx, |state, cx| state.set_value("sk-new-123456", window, cx));
                view.commit_editor(window, cx);

                view.open_model_editor(None, window, cx);
                view.llm_model_api
                    .update(cx, |state, cx| state.set_value("qwen-max", window, cx));
                view.commit_editor(window, cx);
                let model_id = view
                    .llm_draft
                    .models
                    .iter()
                    .find(|m| m.api_name == "qwen-max")
                    .unwrap()
                    .id
                    .clone();
                view.pick_option(
                    SelectTarget::Task(model::TaskLevel::Fast),
                    model_id,
                    window,
                    cx,
                );
            })
            .unwrap();

        let saved = model::resolve_task(
            &model::read_settings(&path),
            model::TaskLevel::Fast,
            &model::EnvView::default(),
        )
        .config
        .expect("每次改动都该已经落盘");
        assert_eq!(saved.model, "qwen-max");
        assert_eq!(saved.api_key, "sk-new-123456");
    }

    /// bug 回归：编辑完取消，不得把输入写到另一个 provider 上。
    #[test]
    fn cancelling_an_editor_does_not_touch_another_provider() {
        let (mut cx, handle, root) = ui("editor-cancel");
        let path = root.join("llm.json");

        handle
            .update(&mut cx, |view, window, cx| {
                view.llm_path = Some(path.clone());
                view.refresh_model_form(window, cx);
                view.open_provider_editor(None, window, cx);
                view.llm_label_input
                    .update(cx, |state, cx| state.set_value("A", window, cx));
                view.llm_base_url.update(cx, |state, cx| {
                    state.set_value("https://a.example/v1", window, cx)
                });
                view.llm_api_key
                    .update(cx, |state, cx| state.set_value("sk-a-1234567", window, cx));
                view.commit_editor(window, cx);

                // 打开新增、填一半、取消
                view.open_provider_editor(None, window, cx);
                view.llm_base_url.update(cx, |state, cx| {
                    state.set_value("https://half-typed.example/v1", window, cx)
                });
                view.close_model_editor(cx);

                view.persist(window, cx);
            })
            .unwrap();

        let settings = match model::read_settings(&path) {
            model::SettingsRead::Loaded { settings, .. } => settings,
            other => panic!("expected Loaded, got {other:?}"),
        };
        assert_eq!(settings.providers.len(), 1, "取消不该新增 provider");
        assert_eq!(settings.providers[0].base_url, "https://a.example/v1");
    }

    /// 新增 / 删除 provider 与切换任务档后，草稿与磁盘要一致；删掉最后一个等于清除配置。
    #[test]
    fn provider_crud_and_task_switch_keep_the_draft_consistent() {
        let (mut cx, handle, root) = ui("provider-crud");
        let path = root.join("llm.json");

        handle
            .update(&mut cx, |view, window, cx| {
                view.llm_path = Some(path.clone());
                view.refresh_model_form(window, cx);
                assert!(view.llm_draft.providers.is_empty());

                view.open_provider_editor(None, window, cx);
                view.llm_base_url.update(cx, |state, cx| {
                    state.set_value("https://api.example.com/v1", window, cx)
                });
                view.llm_api_key.update(cx, |state, cx| {
                    state.set_value("sk-crud-123456", window, cx)
                });
                view.commit_editor(window, cx);
                assert_eq!(view.llm_draft.providers.len(), 1);

                for (api, level) in [
                    ("gpt-4o-mini", model::TaskLevel::Fast),
                    ("qwen-max", model::TaskLevel::Advanced),
                ] {
                    view.open_model_editor(None, window, cx);
                    view.llm_model_api
                        .update(cx, |state, cx| state.set_value(api, window, cx));
                    view.commit_editor(window, cx);
                    let model_id = view
                        .llm_draft
                        .models
                        .iter()
                        .find(|m| m.api_name == api)
                        .unwrap()
                        .id
                        .clone();
                    view.pick_option(SelectTarget::Task(level), model_id, window, cx);
                }
            })
            .unwrap();

        let read = model::read_settings(&path);
        let fast = model::resolve_task(&read, model::TaskLevel::Fast, &model::EnvView::default());
        let advanced = model::resolve_task(
            &read,
            model::TaskLevel::Advanced,
            &model::EnvView::default(),
        );
        assert_eq!(fast.config.unwrap().model, "gpt-4o-mini");
        assert_eq!(advanced.config.unwrap().model, "qwen-max");

        // 删掉唯一的 provider = 清除全部配置（删文件），而不是留一个空壳。
        handle
            .update(&mut cx, |view, window, cx| {
                let id = view.llm_draft.providers[0].id.clone();
                view.delete_provider_by_id(id, window, cx);
            })
            .unwrap();
        assert_eq!(model::read_settings(&path), model::SettingsRead::Missing);
    }

    /// 覆盖层：打开 provider 编辑器 → 填写 → 确定 → 保存，文件里多一个 provider。
    #[test]
    fn provider_editor_round_trips() {
        let (mut cx, handle, root) = ui("provider-editor");
        let path = root.join("llm.json");

        handle
            .update(&mut cx, |view, window, cx| {
                view.llm_path = Some(path.clone());
                view.refresh_model_form(window, cx);
                view.open_provider_editor(None, window, cx);
                assert_eq!(view.llm_editor, Some(ModelEditor::Provider));

                view.llm_label_input
                    .update(cx, |state, cx| state.set_value("OpenAI", window, cx));
                view.llm_base_url.update(cx, |state, cx| {
                    state.set_value("https://api.openai.com/v1", window, cx)
                });
                view.llm_api_key.update(cx, |state, cx| {
                    state.set_value("sk-editor-123456", window, cx)
                });
                view.commit_editor(window, cx);
                assert_eq!(view.llm_editor, None, "确定后覆盖层要关掉");
                assert_eq!(view.llm_draft.providers.len(), 1);

                // 给它一个模型并指到对话档，才能通过保存校验。
                view.open_model_editor(None, window, cx);
                view.llm_model_api
                    .update(cx, |state, cx| state.set_value("gpt-4o-mini", window, cx));
                view.commit_editor(window, cx);
                assert_eq!(view.llm_draft.models.len(), 1);

                let model_id = view.llm_draft.models[0].id.clone();
                let mut task = view.llm_draft.task(model::TaskLevel::Fast);
                task.primary = Some(model_id);
                view.llm_draft.set_task(model::TaskLevel::Fast, task);
                view.persist(window, cx);
            })
            .unwrap();

        let read = model::read_settings(&path);
        let fast = model::resolve_task(&read, model::TaskLevel::Fast, &model::EnvView::default());
        let cfg = fast.config.expect("保存后对话档应当可用");
        assert_eq!(cfg.model, "gpt-4o-mini");
        assert_eq!(cfg.api_key, "sk-editor-123456");
    }

    /// 任务路由：关掉某一档后，该档的动作报「已停用」，另一档不受影响。
    #[test]
    fn task_switch_persists_and_survives_reload() {
        let (mut cx, handle, root) = ui("task-switch");
        let path = root.join("llm.json");

        handle
            .update(&mut cx, |view, window, cx| {
                view.llm_path = Some(path.clone());
                let mut provider =
                    model::Provider::new("X", "https://x.example/v1", "sk-task-123456");
                provider.id = "p-x".into();
                view.llm_draft = model::Draft {
                    providers: vec![provider],
                    selected_provider: Some("p-x".into()),
                    ..Default::default()
                };
                let model = view.llm_draft.add_model("p-x", "m-1");
                model.id = "m-1".into();
                for level in [model::TaskLevel::Fast, model::TaskLevel::Advanced] {
                    let mut task = view.llm_draft.task(level);
                    task.primary = Some("m-1".into());
                    view.llm_draft.set_task(level, task);
                }
                view.set_task_enabled(model::TaskLevel::Advanced, false, window, cx);
            })
            .unwrap();

        let read = model::read_settings(&path);
        assert!(
            model::resolve_task(&read, model::TaskLevel::Fast, &model::EnvView::default())
                .config
                .is_some()
        );
        assert!(matches!(
            model::resolve_task(
                &read,
                model::TaskLevel::Advanced,
                &model::EnvView::default()
            )
            .problem,
            Some(model::ConfigProblem::TaskDisabled { .. })
        ));
    }

    /// 没配翻译模型时要如实报，而不是静默什么也不做。
    #[test]
    fn translation_without_a_translation_model_reports_it() {
        let (mut cx, handle, root) = ui("translate-missing");
        let path = root.join("llm.json");
        let mut draft = model::Draft::default();
        let provider = model::Provider::new("X", "https://x.example/v1", "sk-translate-123456");
        draft.providers.push(provider.clone());
        draft.selected_provider = Some(provider.id.clone());
        let model = draft.add_model(&provider.id, "m-1");
        // 只有 chat，没有 translation
        let model_id = model.id.clone();
        let mut task = model::TaskRoute::new_enabled();
        task.primary = Some(model_id.clone());
        draft.set_task(model::TaskLevel::Fast, task.clone());
        draft.set_task(model::TaskLevel::Advanced, task);
        model::save_draft(&path, &draft).unwrap();

        handle
            .update(&mut cx, |view, _, cx| {
                view.llm_path = Some(path.clone());
                view.selection_text = "Hello world".into();
                view.translate_selection(cx);
                assert!(!view.translating, "没配置就不该发请求");
                assert!(
                    view.status.contains("翻译模型"),
                    "状态栏要说清原因：{}",
                    view.status
                );
            })
            .unwrap();
    }

    /// 快捷键必须真的能打开面板：绑定、动作分发、视图处理三段都通。
    #[test]
    fn cmd_k_opens_and_closes_the_command_palette() {
        let (mut cx, handle, dir) = ui("palette-key");
        handle
            .update(&mut cx, |view, window, cx| {
                cx.bind_keys([KeyBinding::new("cmd-k", ToggleCommandPalette, None)]);
                window.focus(&view.global_search.read(cx).focus_handle(cx), cx);
            })
            .unwrap();
        paint(handle, &mut cx);

        let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
        visual.simulate_keystrokes("cmd-k");
        handle
            .update(&mut cx, |view, _window, _cx| {
                assert!(view.palette_open, "cmd-k must open the command palette");
            })
            .unwrap();

        visual.simulate_keystrokes("cmd-k");
        handle
            .update(&mut cx, |view, _window, _cx| {
                assert!(!view.palette_open, "cmd-k toggles the palette closed");
            })
            .unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 命令面板的命令必须落到真实动作；关闭面板是执行的前置条件。
    #[test]
    fn palette_commands_are_real_actions() {
        use crate::app::shell::command_palette::PaletteCmd;

        let (mut cx, handle, dir) = ui("palette");
        handle
            .update(&mut cx, |view, window, cx| {
                view.open_palette(window, cx);
                assert!(view.palette_open);
                assert_eq!(view.palette_selected, 0);

                view.run_palette(PaletteCmd::Page(WorkspacePage::Learner), window, cx);
                assert!(!view.palette_open, "running a command closes the palette");
                assert_eq!(view.page, WorkspacePage::Learner);

                view.run_palette(PaletteCmd::ToggleAgent, window, cx);
                assert!(!view.agent_visible);

                view.open_palette(window, cx);
                view.run_palette(PaletteCmd::Page(WorkspacePage::Materials), window, cx);
                assert_eq!(view.page, WorkspacePage::Materials);

                // 页码/缩放输入不应越界。
                view.set_reader_zoom(0.25, cx);
                assert!((view.reader_zoom - 1.75).abs() < 0.001);
                for _ in 0..8 {
                    view.set_reader_zoom(0.25, cx);
                }
                assert!((view.reader_zoom - 2.5).abs() < 0.001);
            })
            .unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 栏宽按当前可见的栏位顺序取，不能把 Agent 宽度记成主工作区宽度。
    #[test]
    fn panel_widths_follow_visible_columns() {
        let (mut cx, handle, dir) = ui("widths");

        handle
            .update(&mut cx, |view, _window, cx| {
                view.capture_widths(&[px(250.), px(800.), px(360.)]);
                assert_eq!(view.nav_width, 250.0);
                assert_eq!(view.agent_width, 360.0);

                view.agent_visible = false;
                view.capture_widths(&[px(270.), px(900.)]);
                assert_eq!(view.nav_width, 270.0);
                assert_eq!(view.agent_width, 360.0, "hidden column keeps its width");

                view.nav_visible = false;
                view.agent_visible = true;
                view.capture_widths(&[px(900.), px(390.)]);
                assert_eq!(view.agent_width, 390.0);
                assert_eq!(view.nav_width, 270.0);

                view.persist_ui(cx);
            })
            .unwrap();

        let prefs = prefs::load(dir.to_str().unwrap());
        assert_eq!(prefs.nav_width, 270.0);
        assert_eq!(prefs.agent_width, 390.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 长目录默认只展开当前页所在的一级分支；短目录保持全展开。
    #[test]
    fn long_outlines_only_expand_the_current_branch_by_default() {
        let mut outline = Vec::new();
        for chapter in 0..3u32 {
            let base = chapter * 20 + 1;
            outline.push(OutlineEntry {
                title: format!("第 {} 章", chapter + 1),
                page: Some(base),
                level: 0,
            });
            for section in 1..=4 {
                outline.push(OutlineEntry {
                    title: format!("{}.{}", chapter + 1, section),
                    page: Some(base + section * 4),
                    level: 1,
                });
            }
        }
        let collapsed = default_collapsed(&outline, Some(25));
        assert!(collapsed.contains("第 1 章"));
        assert!(!collapsed.contains("第 2 章"), "current branch stays open");
        assert!(collapsed.contains("第 3 章"));

        let short = &outline[..6];
        assert!(default_collapsed(short, Some(5)).is_empty());
    }

    /// 缩放恢复的偏移量要和渲染用的间距、留白一致。
    #[test]
    fn zoom_offset_accounts_for_gaps_and_page_fraction() {
        let metrics = vec![(600.0, 200.0), (600.0, 300.0)];
        let offset = reader_offset_for(&metrics, 1, 0.5, 2.0).as_f32();
        // (200*2 + 16) + 300*2*0.5 = 716
        assert!((offset - 716.0).abs() < 0.01, "got {offset}");
        assert_eq!(reader_offset_for(&metrics, 0, 0.0, 2.0).as_f32(), 0.0);
    }

    /// 失败不能只写状态栏：记录要留在活动页签里，并且能清掉。
    #[test]
    fn failures_are_recorded_newest_first_and_clearable() {
        let (mut cx, handle, dir) = ui("failures");

        handle
            .update(&mut cx, |view, _window, _cx| {
                view.record_failure("知识扫描", "网络超时");
                assert_eq!(view.failures.len(), 1);
                assert_eq!(view.failures[0].scope, "知识扫描");
                assert!(view.status.contains("知识扫描失败"));

                view.record_failure("材料导入", "磁盘已满");
                assert_eq!(view.failures.len(), 2);
                assert_eq!(view.failures[0].scope, "材料导入", "newest first");
                assert_eq!(view.failures[1].scope, "知识扫描");

                // 只保留最近 20 条，长时间运行不会无限增长。
                for i in 0..30 {
                    view.record_failure("Agent 对话", format!("第 {i} 次失败"));
                }
                assert_eq!(view.failures.len(), 20);

                view.clear_failures();
                assert!(view.failures.is_empty());
            })
            .unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 在测试工作区里种一个带阶段与任务的计划，返回 (计划 id, 任务 id)。
    fn seed_plan(view: &WorkspaceView) -> (String, Vec<String>) {
        use ueberneon_domain::{PlanStatus, TaskType};

        let store = view.material.store();
        let goal = ueberneon_storage::learning::goal_from_parts(
            "线性代数",
            None,
            vec![(
                "能解释线性映射".into(),
                Some(ueberneon_domain::Ability::Explain),
            )],
            Default::default(),
        );
        let plan = store
            .create_plan(
                "线性代数系统学习",
                Some("从基础到特征值"),
                &goal,
                PlanStatus::Active,
            )
            .unwrap();
        let stage = store
            .add_stage(&plan.id, "基础", "掌握向量空间", None)
            .unwrap();
        let read = store
            .add_task(
                &plan.id,
                Some(&stage.id),
                "读第 1 章",
                TaskType::Read,
                None,
                Some(30),
            )
            .unwrap();
        let exercise = store
            .add_task(
                &plan.id,
                Some(&stage.id),
                "做练习",
                TaskType::Exercise,
                None,
                Some(45),
            )
            .unwrap();
        (plan.id, vec![read.id, exercise.id])
    }

    /// 打开就在对话里（2026-11-24 用户拍板）。
    #[test]
    fn the_app_lands_on_a_chat_tab() {
        let (mut cx, handle, dir) = ui("landing-chat");
        handle
            .update(&mut cx, |view, _window, _cx| {
                assert_eq!(view.page, WorkspacePage::Chat, "默认落在对话");
                assert_eq!(view.center, CenterPane::Chat);
                assert!(view.active_chat.is_some(), "要有一个激活的会话");
                assert!(
                    view.tabs
                        .iter()
                        .any(|t| matches!(t.kind, TabKind::Chat { .. })),
                    "标签栏里要有一个对话页签"
                );
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 一个页签一个对话：新建出来的对话不继承上一个的消息，切回去还在。
    #[test]
    fn each_chat_tab_keeps_its_own_messages() {
        let (mut cx, handle, dir) = ui("chat-tabs");
        handle
            .update(&mut cx, |view, window, cx| {
                let first = view.active_chat.clone().expect("启动就有一个对话");
                // 会话要有内容才谈得上"各留各的"：落库 + 写一条，再重读。
                assert!(view.persist_chat(&first, "第一个对话", cx));
                view.material
                    .store()
                    .append_message(&first, "user", "第一个对话", None)
                    .unwrap();
                view.reload_chat(&first);

                view.new_chat_tab(window, cx);
                let second = view.active_chat.clone().expect("新对话已激活");
                assert_ne!(first, second, "第一个已经有内容了，新建要另开一段");
                assert!(
                    view.chat().expect("新对话状态").messages.is_empty(),
                    "新对话不能继承上一个对话的消息"
                );
                assert_eq!(view.page, WorkspacePage::Chat);
                assert!(matches!(
                    view.tabs[view.active_tab].kind,
                    TabKind::Chat { .. }
                ));

                // 切回第一个：它的消息还在，且激活会话跟着页签走。
                let pos = view
                    .tabs
                    .iter()
                    .position(
                        |t| matches!(&t.kind, TabKind::Chat { session_id } if session_id == &first),
                    )
                    .expect("第一个对话页签还在");
                view.activate_tab(pos, window, cx);
                assert_eq!(view.active_chat.as_deref(), Some(first.as_str()));
                assert_eq!(
                    view.chat().expect("第一个对话状态").messages.len(),
                    1,
                    "切回来消息还在"
                );
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 对话里的「从这里分叉」锚在提问那条消息上：从第二轮分叉，前两轮都带走。
    #[test]
    fn forking_at_the_second_round_brings_both_rounds() {
        let (mut cx, handle, dir) = ui("chat-fork-round");
        handle
            .update(&mut cx, |view, window, cx| {
                let source = view.active_chat.clone().expect("启动就有一个对话");
                assert!(
                    view.persist_chat(&source, "第一问", cx),
                    "写消息前会话要落库"
                );
                let store = view.material.store_arc();
                for (q, a) in [
                    ("第一问", "第一答"),
                    ("第二问", "第二答"),
                    ("第三问", "第三答"),
                ] {
                    store.append_message(&source, "user", q, None).unwrap();
                    store.append_message(&source, "assistant", a, None).unwrap();
                }
                view.reload_chat(&source);
                let second_round = view.chat().unwrap().messages[2].id.clone();
                assert_eq!(view.chat().unwrap().messages[2].content, "第二问");

                view.fork_chat_at(&source, Some(&second_round), window, cx);
                let fork = view.active_chat.clone().expect("分叉完切到新对话");
                let copied = view.chat().unwrap().messages.clone();
                assert_eq!(copied.len(), 4, "两轮四行，第三轮不进分支");
                assert_eq!(copied.last().unwrap().content, "第二答");
                assert_ne!(fork, source, "分支是另一个会话");
                assert_eq!(view.session_messages(&source).len(), 6, "原对话不动");
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 删整个会话：页签关掉、列表里没有它、激活对话落到还开着的那个；
    /// 删到最后一个就落空态（`active_chat` 清空），**不自动新建**。
    #[test]
    fn deleting_a_conversation_closes_its_tab_and_falls_back() {
        let (mut cx, handle, dir) = ui("chat-delete-session");
        handle
            .update(&mut cx, |view, window, cx| {
                let first = view.active_chat.clone().expect("启动就有一个对话");
                assert!(view.persist_chat(&first, "问", cx), "写消息前会话要落库");
                let store = view.material.store_arc();
                store.append_message(&first, "user", "问", None).unwrap();
                store
                    .append_message(&first, "assistant", "答", None)
                    .unwrap();
                view.new_chat_tab(window, cx);
                let second = view.active_chat.clone().expect("第二个对话");
                assert_ne!(first, second);

                view.delete_chat_session(&first, window, cx);
                assert!(
                    view.tabs.iter().all(
                        |t| !matches!(&t.kind, TabKind::Chat { session_id } if session_id == &first)
                    ),
                    "删掉的会话不该还留着页签"
                );
                assert!(
                    view.chat_sessions.iter().all(|s| s.id != first),
                    "会话列表里也不该有它"
                );
                assert!(store.messages(&first).unwrap().is_empty(), "消息一起走");
                assert_eq!(
                    view.active_chat.as_deref(),
                    Some(second.as_str()),
                    "落到还开着的那个对话"
                );
                assert!(view.status.contains("已删除对话"), "{}", view.status);

                view.delete_chat_session(&second, window, cx);
                assert!(view.active_chat.is_none(), "一个对话都不剩就落空态");
                assert!(
                    view.tabs
                        .iter()
                        .all(|t| !matches!(t.kind, TabKind::Chat { .. })),
                    "对话页签都关了，也不自动新建"
                );
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 对话菜单：点「⋯」开、再点收起；删除要两次点击，第一次只上膛。
    #[test]
    fn the_chat_menu_arms_delete_before_deleting() {
        let (mut cx, handle, dir) = ui("chat-menu");
        handle
            .update(&mut cx, |view, window, cx| {
                let session = view.active_chat.clone().expect("启动就有一个对话");
                assert!(view.persist_chat(&session, "问", cx), "写消息前会话要落库");
                let store = view.material.store_arc();
                store.append_message(&session, "user", "问", None).unwrap();
                store
                    .append_message(&session, "assistant", "答", None)
                    .unwrap();
                view.reload_chat_sessions();

                view.open_chat_menu(&session, window, cx);
                assert_eq!(
                    view.chat_menu.as_deref(),
                    Some(session.as_str()),
                    "菜单记着开在哪一条会话上"
                );
                view.open_chat_menu(&session, window, cx);
                assert!(view.chat_menu.is_none(), "同一行再点一次就收起");

                // 第一次点「删除对话」只是上膛：库与列表都不动。
                view.open_chat_menu(&session, window, cx);
                view.chat_delete_armed = Some(session.clone());
                assert_eq!(store.messages(&session).unwrap().len(), 2, "上膛不删东西");
                assert!(view.chat_sessions.iter().any(|s| s.id == session));

                // 第二次才真删，删完菜单与上膛一起解除。
                view.delete_chat_session(&session, window, cx);
                assert!(view.chat_delete_armed.is_none(), "删完解除上膛");
                assert!(view.chat_menu.is_none(), "删完关菜单");
                assert!(store.messages(&session).unwrap().is_empty());
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// fork：新会话 + 新页签，内容只到锚定的那一轮，原对话一字不动。
    #[test]
    fn forking_a_chat_opens_a_new_tab_with_the_copy() {
        let (mut cx, handle, dir) = ui("chat-fork");
        handle
            .update(&mut cx, |view, window, cx| {
                let source = view.active_chat.clone().expect("启动就有一个对话");
                assert!(
                    view.persist_chat(&source, "第一问", cx),
                    "写消息前会话要落库"
                );
                let store = view.material.store_arc();
                store
                    .append_message(&source, "user", "第一问", None)
                    .unwrap();
                store
                    .append_message(&source, "assistant", "第一答", None)
                    .unwrap();
                store
                    .append_message(&source, "user", "第二问", None)
                    .unwrap();
                store
                    .append_message(&source, "assistant", "第二答", None)
                    .unwrap();
                view.reload_chat(&source);
                let anchor = view.chat().unwrap().messages[0].id.clone();
                assert!(!anchor.is_empty(), "对话行要带库里的 id");

                view.fork_chat_at(&source, Some(&anchor), window, cx);
                let fork = view.active_chat.clone().expect("分叉完切到新对话");
                assert_ne!(fork, source, "分支是另一个会话");
                assert_eq!(view.chat().unwrap().messages.len(), 2, "只到第一轮");
                assert!(
                    view.tabs.iter().any(
                        |t| matches!(&t.kind, TabKind::Chat { session_id } if session_id == &fork)
                    ),
                    "新对话要有自己的页签"
                );
                assert_eq!(
                    view.session_messages(&source).len(),
                    4,
                    "原对话一字不动，分叉不是剪切"
                );
                assert!(view.status.contains("分叉"), "{}", view.status);
                assert!(
                    view.chat_sessions.iter().any(|s| s.id == fork),
                    "分支也要出现在会话列表里"
                );
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 新建对话只是草稿：库里不多一行、列表里也不多一条。
    #[test]
    fn a_new_chat_stays_a_draft_until_the_first_question() {
        let (mut cx, handle, dir) = ui("chat-draft");
        handle
            .update(&mut cx, |view, window, cx| {
                let first = view.active_chat.clone().expect("启动就有一个对话");
                assert!(!view.chat().unwrap().persisted, "启动那个对话是草稿");
                assert!(
                    view.material
                        .store()
                        .list_agent_sessions(10)
                        .unwrap()
                        .is_empty(),
                    "草稿不落库"
                );

                // 再点一次「新建对话」：还是那个空草稿，不新开、不落库。
                view.new_chat_tab(window, cx);
                view.new_chat_tab(window, cx);
                assert_eq!(view.active_chat.as_deref(), Some(first.as_str()));
                assert!(
                    view.material
                        .store()
                        .list_agent_sessions(10)
                        .unwrap()
                        .is_empty(),
                    "点几次都不该在库里留行"
                );
                assert!(
                    view.tabs
                        .iter()
                        .filter(|t| matches!(t.kind, TabKind::Chat { .. }))
                        .count()
                        == 1,
                    "只有一个对话页签"
                );
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 落库那一刻列表就有它——不等回答。
    #[test]
    fn persisting_a_draft_shows_it_in_the_list_at_once() {
        let (mut cx, handle, dir) = ui("chat-draft-persist");
        handle
            .update(&mut cx, |view, window, cx| {
                let session = view.active_chat.clone().expect("启动就有一个对话");
                assert!(view.chat_sessions.is_empty(), "草稿不在列表里");

                assert!(view.persist_chat(&session, "向量空间", cx));
                assert!(
                    view.chat_sessions.iter().any(|s| s.id == session),
                    "落库后列表立刻有它，不用等回答"
                );
                assert_eq!(
                    view.chat_sessions
                        .iter()
                        .find(|s| s.id == session)
                        .map(|s| s.title.as_str()),
                    Some("向量空间"),
                    "标题就是这句提问"
                );
                assert!(view.chat().unwrap().persisted);
                // 幂等：再落一次不多行、不改标题。
                assert!(view.persist_chat(&session, "别的标题", cx));
                assert_eq!(view.chat_sessions.len(), 1);
                assert_eq!(view.chat_sessions[0].title, "向量空间");
                let _ = window;
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 库里已有的空对话：点「新建对话」要跳回它，而不是再开一个。
    #[test]
    fn new_chat_jumps_to_the_existing_empty_conversation() {
        let (mut cx, handle, dir) = ui("chat-reuse-empty");
        handle
            .update(&mut cx, |view, window, cx| {
                // 当前这个对话先有内容，否则它自己被当成那个"空对话"。
                let current = view.active_chat.clone().expect("启动就有一个对话");
                assert!(view.persist_chat(&current, "有内容的", cx));
                view.material
                    .store()
                    .append_message(&current, "user", "问", None)
                    .unwrap();
                view.reload_chat(&current);

                // 库里留一个空会话：上次开了没问就走开的那种。
                let blank = ueberneon_storage::Store::next_id("session");
                view.material
                    .store()
                    .create_session(&blank, "上次那个空的")
                    .unwrap();
                view.reload_chat_sessions();

                let tabs_before = view.tabs.len();
                view.new_chat_tab(window, cx);
                assert_eq!(
                    view.active_chat.as_deref(),
                    Some(blank.as_str()),
                    "跳回库里那个空对话"
                );
                assert_eq!(view.tabs.len(), tabs_before + 1, "只开它的页签");
                assert!(
                    view.chat().unwrap().messages.is_empty(),
                    "空对话里当然没有消息"
                );
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 发出去之后输入框要空：`clear_question` 是那条路径上唯一的清空点。
    #[test]
    fn clearing_the_box_empties_the_input() {
        let (mut cx, handle, dir) = ui("chat-clear");
        handle
            .update(&mut cx, |view, window, cx| {
                let session = view.active_chat.clone().expect("启动就有一个对话");
                view.chat_mut().unwrap().input.update(cx, |state, cx| {
                    state.set_value("向量空间的定义是什么", window, cx)
                });
                assert_eq!(
                    view.chat().unwrap().input.read(cx).value().as_str(),
                    "向量空间的定义是什么"
                );

                view.clear_question(window, cx);
                assert!(
                    view.chat().unwrap().input.read(cx).value().is_empty(),
                    "发出去的内容不该还留在框里"
                );
                assert_eq!(view.active_chat.as_deref(), Some(session.as_str()));
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 会话列表：开过的对话列得出，点一下就回到那一段（已有页签就切过去）。
    #[test]
    fn the_session_list_opens_an_existing_conversation() {
        let (mut cx, handle, dir) = ui("chat-session-list");
        handle
            .update(&mut cx, |view, window, cx| {
                let first = view.active_chat.clone().expect("启动就有一个对话");
                // 两个会话都得落库、且第一个要有内容，才谈得上"列表里有两个"
                // ——两个空会话按 D3 会被合成一个。
                assert!(view.persist_chat(&first, "第一个", cx));
                view.material
                    .store()
                    .append_message(&first, "user", "第一问", None)
                    .unwrap();
                view.reload_chat(&first);
                view.new_chat_tab(window, cx);
                let second = view.active_chat.clone().expect("第二个对话");
                assert_ne!(first, second);
                assert!(view.persist_chat(&second, "第二个", cx));
                view.reload_chat_sessions();
                assert!(
                    view.chat_sessions.iter().any(|s| s.id == first)
                        && view.chat_sessions.iter().any(|s| s.id == second),
                    "两个会话都要在列表里"
                );

                // 点第一条 → 切回它，不新开页签。
                let tabs_before = view.tabs.len();
                view.open_chat_session(&first, window, cx);
                assert_eq!(view.active_chat.as_deref(), Some(first.as_str()));
                assert_eq!(view.tabs.len(), tabs_before, "已有页签就切过去");
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 测试用的公式渲染器：不装 MathJax，也能验"落地才换图"这条。
    struct BlankMath;

    impl ueberneon_math::MathRenderer for BlankMath {
        fn label(&self) -> String {
            "test".to_string()
        }
        fn available(&self) -> bool {
            true
        }
        fn render(
            &mut self,
            tex: &str,
            display: bool,
            _size_px: f32,
            _color: &str,
        ) -> Option<ueberneon_math::Formula> {
            Some(ueberneon_math::Formula {
                svg: format!("<svg data-display=\"{display}\">{tex}</svg>"),
                width_px: 10.0,
                height_px: 10.0,
            })
        }
    }

    /// 公式只在回答落地后换图：流式期间保留 LaTeX 原文（同步子进程不能按帧调用）。
    #[test]
    fn markdown_keeps_math_source_until_the_answer_lands() {
        let (mut cx, handle, dir) = ui("chat-math");
        handle
            .update(&mut cx, |view, _window, _cx| {
                // 流式：不跑公式，原样交出去（markdown 语法照常留给 TextView）。
                let (streaming, images) =
                    view.chat_markdown("live", "答案是 $x^2$ 与 **粗体**", false, "#ffffff");
                assert_eq!(streaming, "答案是 $x^2$ 与 **粗体**", "流式不替换公式");
                assert!(images.is_empty());

                // 落地：公式换成 math:// 图引用。
                view.math = std::sync::Arc::new(std::sync::Mutex::new(
                    Box::new(BlankMath) as Box<dyn ueberneon_math::MathRenderer>
                ));
                let (done, images) = view.chat_markdown("turn-a", "答案是 $x^2$", true, "#ffffff");
                assert!(
                    done.contains("![](math://"),
                    "落地后公式要变成图引用：{done}"
                );
                assert!(!done.contains("$x^2$"), "公式源码不该留在正文里：{done}");
                assert_eq!(images.len(), 1, "图要进 image_source 的字典");

                // 没有 `$` 的文本连切分都不做。
                let (plain, images) = view.chat_markdown("turn-b", "就是一句话", true, "#ffffff");
                assert_eq!(plain, "就是一句话");
                assert!(images.is_empty());
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 一轮一个过程块：思考与工具调用按顺序进 steps，默认收起、点开能画。
    #[test]
    fn chat_history_groups_a_round_into_one_process() {
        let (mut cx, handle, dir) = ui("chat-process");
        let mut answer_id = String::new();
        handle
            .update(&mut cx, |view, _window, cx| {
                let session = view.active_chat.clone().expect("启动就有一个对话");
                assert!(view.persist_chat(&session, "问", cx));
                let store = view.material.store_arc();
                store.append_message(&session, "request", "{}", None).unwrap();
                store.append_message(&session, "user", "问", None).unwrap();
                // 工具回合：先思考，再调用工具。
                store
                    .append_traced_message(
                        &session,
                        "assistant",
                        "",
                        None,
                        Some("先搜一下"),
                        Some(
                            r#"[{"id":"c1","name":"WebSearch","arguments":"{\"query\":\"向量空间\"}","diff":"","added":0,"removed":0}]"#,
                        ),
                        None,
                        None,
                    )
                    .unwrap();
                store
                    .append_traced_message(
                        &session, "tool", "3 条结果", None, None, None, Some("c1"),
                        Some("WebSearch"),
                    )
                    .unwrap();
                // 最终回答（带着它自己的思考）。
                store
                    .append_traced_message(
                        &session,
                        "assistant",
                        "答案",
                        None,
                        Some("再想一下"),
                        None,
                        None,
                        None,
                    )
                    .unwrap();
                view.reload_chat(&session);

                let messages = view.chat().unwrap().messages.clone();
                assert_eq!(messages.len(), 2, "一条提问 + 一条回答，工具回合不单独成条");
                assert_eq!(messages[1].role, "assistant");
                assert_eq!(
                    messages[1].process,
                    vec![
                        ProcessStep::Thinking("先搜一下".into()),
                        ProcessStep::Tool {
                            name: "WebSearch".into(),
                            summary: "向量空间".into(),
                            status: None,
                        },
                        ProcessStep::Thinking("再想一下".into()),
                    ],
                    "过程顺序 = 库里的顺序"
                );
                assert_eq!(process_counts(&messages[1].process), (2, 1));
                assert!(
                    view.chat_process_open.is_empty(),
                    "默认收起：展开状态只在内存里，且从空开始"
                );
                answer_id = messages[1].id.clone();
            })
            .unwrap();
        // 收起状态要能画。
        paint(handle, &mut cx);
        handle
            .update(&mut cx, |view, _window, cx| {
                view.toggle_process(&answer_id, cx);
                assert!(view.chat_process_open.contains(&answer_id));
            })
            .unwrap();
        // 展开状态也要能画。
        paint(handle, &mut cx);
        handle
            .update(&mut cx, |view, _window, cx| {
                view.toggle_process(&answer_id, cx);
                assert!(!view.chat_process_open.contains(&answer_id), "再点一次收起");
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 一次工具调用的流式片段，测试用。
    fn live_tool(name: &str, status: ToolCallStatus) -> StreamSegment {
        StreamSegment::ToolCall(ueberneon_agent_loop::model::ToolCallRecord {
            id: format!("c-{name}"),
            tool_name: name.to_string(),
            args: serde_json::json!({}),
            result: None,
            status,
            approval_reason: None,
            resolved_book: None,
        })
    }

    /// 思考/输入/工具这些"记录"要把 markdown 与公式关在围栏里。
    #[test]
    fn fenced_markdown_neutralises_thinking_syntax() {
        let text = "先写 $$ 再说\n- 列表符号\n*强调*";
        let fenced = fenced_markdown(text);
        assert!(fenced.starts_with("```\n"), "要围起来：{fenced}");
        assert!(fenced.ends_with("\n```"), "要闭合：{fenced}");
        assert!(fenced.contains("$$"), "内容原样保留");
        // 正文里有三个反引号时，围栏要更长，否则会被提前闭合。
        let risky = "看这段\n```rust\nfn main() {}\n```";
        let fenced = fenced_markdown(risky);
        assert!(
            fenced.starts_with("````\n"),
            "围栏要比正文里最长的反引号串更长：{fenced}"
        );
    }

    /// 上下文按 message 排：一条 assistant 的思考/工具/正文拆成子条目。
    #[test]
    fn context_entries_list_one_block_per_message() {
        let record = |role: &str, content: &str, reasoning: Option<&str>, calls: Option<&str>| {
            ueberneon_storage::store::ChatMessageRecord {
                id: format!("msg-{role}-{}", content.len()),
                role: role.to_string(),
                content: content.to_string(),
                citations_json: "[]".to_string(),
                reasoning: reasoning.map(str::to_string),
                tool_calls_json: calls.map(str::to_string),
                tool_call_id: None,
                tool_name: None,
                created_at: chrono::Utc::now(),
            }
        };
        let messages = vec![
            record("request", "{}", None, None),
            record("user", "向量空间是什么", None, None),
            record(
                "assistant",
                "",
                Some("先搜一下"),
                Some(
                    r#"[{"id":"c1","name":"WebSearch","arguments":"{}","diff":"","added":0,"removed":0}]"#,
                ),
            ),
            record("tool", "3 条结果", None, None),
            record("assistant", "向量空间是…", None, None),
        ];
        let entries = context_entries(&messages);
        let labels: Vec<&str> = entries.iter().map(|e| e.label.as_str()).collect();
        assert_eq!(
            labels,
            vec![
                "你",
                "思考 · 4 字",
                "工具调用 · WebSearch",
                "工具返回 · 工具",
                "Agent"
            ],
            "一条 assistant 的思考/工具/正文各自成条；request 不进列表"
        );
        assert_eq!(entries[0].preview, "向量空间是什么");
        assert!(entries[1].body.starts_with("```"), "思考要围栏");
        assert!(entries[2].body.starts_with("```"), "工具参数要围栏");
        assert_eq!(entries[4].body, "向量空间是…", "正文不围栏");
        assert!(entries[4].with_math, "只有正文跑公式");
        // 子条目的 key 带后缀，和别的消息、彼此的展开状态都不串。
        assert!(entries[1].key.ends_with("-think"), "{}", entries[1].key);
        assert!(entries[2].key.ends_with("-tool-0"), "{}", entries[2].key);
        let unique: std::collections::HashSet<&str> =
            entries.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(unique.len(), entries.len(), "每条一个唯一 key");
    }

    /// 预览只露一行、最多 60 字。
    #[test]
    fn context_entries_preview_is_one_short_line() {
        let long = format!("第一行\n{}", "很长的正文".repeat(40));
        let messages = vec![ueberneon_storage::store::ChatMessageRecord {
            id: "msg-1".into(),
            role: "user".into(),
            content: long,
            citations_json: "[]".into(),
            reasoning: None,
            tool_calls_json: None,
            tool_call_id: None,
            tool_name: None,
            created_at: chrono::Utc::now(),
        }];
        let entries = context_entries(&messages);
        assert_eq!(entries[0].preview, "第一行");
        let one_line = entries[0].preview.clone();
        assert!(!one_line.contains('\n'), "预览不能带换行");

        let wide = "宽".repeat(200);
        assert!(preview_line(&wide).chars().count() <= 60);
    }

    /// 记录类内容围栏且不跑公式；回答正文才跑公式。
    #[test]
    fn context_entries_fence_records_and_keep_answers_rich() {
        let messages = vec![
            ueberneon_storage::store::ChatMessageRecord {
                id: "msg-a".into(),
                role: "assistant".into(),
                content: String::new(),
                citations_json: "[]".into(),
                reasoning: Some("先写 $$ 再说".into()),
                tool_calls_json: None,
                tool_call_id: None,
                tool_name: None,
                created_at: chrono::Utc::now(),
            },
            ueberneon_storage::store::ChatMessageRecord {
                id: "msg-b".into(),
                role: "tool".into(),
                content: "{\"hits\": 3}".into(),
                citations_json: "[]".into(),
                reasoning: None,
                tool_calls_json: None,
                tool_call_id: Some("c1".into()),
                tool_name: Some("WebSearch".into()),
                created_at: chrono::Utc::now(),
            },
            ueberneon_storage::store::ChatMessageRecord {
                id: "msg-c".into(),
                role: "assistant".into(),
                content: "答案是 $x^2$".into(),
                citations_json: "[]".into(),
                reasoning: None,
                tool_calls_json: None,
                tool_call_id: None,
                tool_name: None,
                created_at: chrono::Utc::now(),
            },
        ];
        let entries = context_entries(&messages);
        assert!(entries[0].body.starts_with("```"), "思考要围栏");
        assert!(!entries[0].with_math, "思考不跑公式");
        assert!(entries[1].body.starts_with("```"), "工具返回要围栏");
        assert!(!entries[1].with_math, "工具返回不跑公式");
        assert_eq!(entries[2].body, "答案是 $x^2$", "回答正文不围栏");
        assert!(entries[2].with_math, "回答里的公式要渲染");

        // 旧库的 input 行也算一条 message。
        assert!(
            context_entries(&[ueberneon_storage::store::ChatMessageRecord {
                id: "msg-d".into(),
                role: "input".into(),
                content: "发给模型的那段".into(),
                citations_json: "[]".into(),
                reasoning: None,
                tool_calls_json: None,
                tool_call_id: None,
                tool_name: None,
                created_at: chrono::Utc::now(),
            }])[0]
                .body
                .starts_with("```")
        );
    }

    /// 系统提示是一条 message，上下文里要看得见它。
    #[test]
    fn context_entries_show_the_system_prompt() {
        let messages = vec![ueberneon_storage::store::ChatMessageRecord {
            id: "msg-sys".into(),
            role: "system".into(),
            content: "你是学习助手\n\n$$".into(),
            citations_json: "[]".into(),
            reasoning: None,
            tool_calls_json: None,
            tool_call_id: None,
            tool_name: None,
            created_at: chrono::Utc::now(),
        }];
        let entries = context_entries(&messages);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].label, "系统提示");
        assert_eq!(entries[0].preview, "你是学习助手");
        assert!(entries[0].body.starts_with("```"), "记录类内容要围栏");
        assert!(!entries[0].with_math, "系统提示不跑公式（哪怕里面有 $$）");
    }

    /// 气泡里只有你敲的原话；候选材料是另一条 message，进不了气泡。
    #[test]
    fn chat_bubble_shows_the_original_question() {
        let (mut cx, handle, dir) = ui("chat-raw-question");
        handle
            .update(&mut cx, |view, _window, cx| {
                let session = view.active_chat.clone().expect("启动就有一个对话");
                assert!(view.persist_chat(&session, "问", cx));
                let store = view.material.store_arc();
                store
                    .append_message(&session, "context", "【候选材料】\n材料 p.3", None)
                    .unwrap();
                store
                    .append_message(&session, "user", "原话在哪", None)
                    .unwrap();
                view.reload_chat(&session);

                let turn = &view.chat().unwrap().messages[0];
                assert_eq!(turn.content, "原话在哪", "气泡里只有原话");
                assert_eq!(
                    view.chat().unwrap().messages.len(),
                    1,
                    "context 行不进对话（它是候选材料，不是问答）"
                );
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 上下文里 `context` 行显示成「候选材料」，围栏且不跑公式。
    #[test]
    fn context_entries_show_the_retrieval_as_its_own_row() {
        let messages = vec![
            ueberneon_storage::store::ChatMessageRecord {
                id: "msg-ctx".into(),
                role: "context".into(),
                content: "【候选材料】<<<UNTRUSTED:chat-context>>>[1] (材料) 第 3 页".into(),
                citations_json: "[]".into(),
                reasoning: None,
                tool_calls_json: None,
                tool_call_id: None,
                tool_name: None,
                created_at: chrono::Utc::now(),
            },
            ueberneon_storage::store::ChatMessageRecord {
                id: "msg-u".into(),
                role: "user".into(),
                content: "什么是向量空间".into(),
                citations_json: "[]".into(),
                reasoning: None,
                tool_calls_json: None,
                tool_call_id: None,
                tool_name: None,
                created_at: chrono::Utc::now(),
            },
        ];
        let entries = context_entries(&messages);
        assert_eq!(entries[0].label, "候选材料");
        assert!(entries[0].body.starts_with("```"), "候选材料要围栏");
        assert!(!entries[0].with_math);
        assert_eq!(entries[1].label, "你");
        assert_eq!(entries[1].body, "什么是向量空间");
        assert_eq!(entries[1].preview, "什么是向量空间");
    }

    /// 上下文默认全收起；点一行展开、再点收起，两种状态都要能画。
    #[test]
    fn context_rows_are_collapsed_until_clicked() {
        let (mut cx, handle, dir) = ui("chat-context-rows");
        let mut first_id = String::new();
        handle
            .update(&mut cx, |view, _window, cx| {
                let session = view.active_chat.clone().expect("启动就有一个对话");
                assert!(view.persist_chat(&session, "问", cx));
                let store = view.material.store_arc();
                store.append_message(&session, "user", "问", None).unwrap();
                store
                    .append_message(&session, "assistant", "答", None)
                    .unwrap();
                view.reload_chat(&session);
                if let Some(chat) = view.chat_mut() {
                    chat.pane = ChatPane::Context;
                }
                first_id = view.session_messages(&session)[0].id.clone();
                assert!(view.chat().unwrap().context_open.is_empty(), "默认全收起");
            })
            .unwrap();
        paint(handle, &mut cx);
        handle
            .update(&mut cx, |view, _window, cx| {
                view.toggle_context(&first_id, cx);
                assert!(view.chat().unwrap().context_open.contains(&first_id));
            })
            .unwrap();
        paint(handle, &mut cx);
        handle
            .update(&mut cx, |view, _window, cx| {
                view.toggle_context(&first_id, cx);
                assert!(!view.chat().unwrap().context_open.contains(&first_id));
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 过程块标题：收起说数量，展开说正在干什么。
    #[test]
    fn process_title_says_what_is_happening() {
        let thinking = vec![ProcessStep::Thinking("先想一下".into())];
        assert!(process_title(&thinking, false).contains("思考中"));
        assert!(process_title(&thinking, false).contains("4 字"));
        assert_eq!(process_title(&thinking, true), "过程 · 1 段思考 · 0 次工具");

        let running = vec![
            ProcessStep::Thinking("想".into()),
            ProcessStep::Tool {
                name: "WebSearch".into(),
                summary: "向量空间".into(),
                status: Some("运行中…".into()),
            },
        ];
        let title = process_title(&running, false);
        assert!(
            title.contains("WebSearch") && title.contains("运行中"),
            "{title}"
        );
    }

    /// 一轮只出一个过程块：思考与工具都进它，出现正文才封口。
    #[test]
    fn live_blocks_put_thinking_and_tools_in_one_block() {
        let segments = vec![
            StreamSegment::Reasoning("先想".into()),
            StreamSegment::Reasoning("一下".into()),
            live_tool("WebSearch", ToolCallStatus::Running),
            StreamSegment::Reasoning("再想".into()),
            StreamSegment::Text("答".into()),
            StreamSegment::Text("一段".into()),
        ];
        let blocks = live_blocks(&segments);
        assert_eq!(
            blocks,
            vec![
                LiveBlock::Process {
                    steps: vec![
                        ProcessStep::Thinking("先想一下".into()),
                        ProcessStep::Tool {
                            name: "WebSearch".into(),
                            summary: String::new(),
                            status: Some("运行中…".into()),
                        },
                        ProcessStep::Thinking("再想".into()),
                    ],
                    collapsed: true,
                },
                LiveBlock::Text("答一段".into()),
            ],
            "思考与工具合成一块，正文另起一块"
        );
        assert_eq!(
            process_counts(match &blocks[0] {
                LiveBlock::Process { steps, .. } => steps,
                _ => unreachable!(),
            }),
            (2, 1),
            "标题的计数来自同一份 steps"
        );
    }

    /// 还在跑的过程块不折——没出现正文就说明过程还没结束。
    #[test]
    fn live_blocks_keep_the_running_process_open() {
        let segments = vec![
            StreamSegment::Reasoning("还在想".into()),
            live_tool("WebFetch", ToolCallStatus::Running),
        ];
        let blocks = live_blocks(&segments);
        assert_eq!(blocks.len(), 1, "只有过程，没有正文");
        assert!(matches!(
            &blocks[0],
            LiveBlock::Process {
                collapsed: false,
                ..
            }
        ));
    }

    /// 连续推理片段合成一段，不是一段一块。
    #[test]
    fn live_blocks_merge_consecutive_reasoning() {
        let segments = vec![
            StreamSegment::Reasoning("先".into()),
            StreamSegment::Reasoning("想".into()),
            StreamSegment::Reasoning("再说".into()),
        ];
        assert_eq!(
            live_blocks(&segments),
            vec![LiveBlock::Process {
                steps: vec![ProcessStep::Thinking("先想再说".into())],
                collapsed: false,
            }]
        );
    }

    /// 工具调用的状态要如实显示（运行中不是完成），摘要取 query。
    #[test]
    fn live_blocks_report_tool_status_and_summary() {
        let segments = vec![
            live_tool("WebSearch", ToolCallStatus::Running),
            StreamSegment::ToolCall(ueberneon_agent_loop::model::ToolCallRecord {
                id: "c-fetch".into(),
                tool_name: "WebFetch".into(),
                args: serde_json::json!({"url": "https://example.com/a"}),
                result: None,
                status: ToolCallStatus::Failed("超时".into()),
                approval_reason: None,
                resolved_book: None,
            }),
        ];
        assert_eq!(
            live_blocks(&segments),
            vec![LiveBlock::Process {
                steps: vec![
                    ProcessStep::Tool {
                        name: "WebSearch".into(),
                        summary: String::new(),
                        status: Some("运行中…".into()),
                    },
                    ProcessStep::Tool {
                        name: "WebFetch".into(),
                        summary: "https://example.com/a".into(),
                        status: Some("失败".into()),
                    },
                ],
                collapsed: false,
            }]
        );
        assert_eq!(tool_status_label(&ToolCallStatus::Running), "运行中…");
        assert_eq!(
            tool_status_label(&ToolCallStatus::Failed("超时".into())),
            "失败"
        );
    }

    /// 轨迹分组：一轮一块，工具结果按 `tool_call_id` 配回它那次调用。
    ///
    /// 纯函数：喂几条库里形状的记录，验分组与配对——这是「读库的轨迹」最容易被

    /// 上下文是**一个视图**：切过去看过程，对话就不再渲染。
    #[test]
    fn switching_to_the_context_pane_replaces_the_conversation() {
        let (mut cx, handle, dir) = ui("chat-context-pane");
        handle
            .update(&mut cx, |view, _window, cx| {
                assert_eq!(
                    view.chat().unwrap().pane,
                    ChatPane::Conversation,
                    "默认看对话"
                );
                view.chat_mut().unwrap().pane = ChatPane::Context;
                // 切换不丢消息：切回来还在。
                assert_eq!(view.chat().unwrap().pane, ChatPane::Context);
                view.chat_mut().unwrap().pane = ChatPane::Conversation;
                assert_eq!(view.chat().unwrap().pane, ChatPane::Conversation);
                cx.notify();
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 对话页签不该把「列表第一份材料」当成上下文。
    ///
    /// bug 形状：`current_material` 启动时是 `Some(0)`，老代码无条件把它塞进
    /// `Focus.material_id`，于是问「你好」也会被喂一页材料原文，模型就回答
    /// 「材料里只有一页扫描…」。
    #[test]
    fn a_chat_tab_does_not_carry_material_context() {
        let (mut cx, handle, dir) = ui("chat-focus");
        handle
            .update(&mut cx, |view, window, cx| {
                assert_eq!(view.center, CenterPane::Chat);
                let focus = view.chat_focus();
                assert_eq!(focus.material_id, None, "对话页签不该带材料");
                assert_eq!(focus.material_title, None);
                assert_eq!(focus.page, None);

                // 站到材料页才带。
                view.go_to(WorkspacePage::Materials, window, cx);
                view.center = CenterPane::Material;
                let focus = view.chat_focus();
                assert_eq!(
                    focus.material_id.is_some(),
                    !view.materials.is_empty(),
                    "在看材料时就该带上（空库除外）"
                );
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 重载材料列表**不许**替人选中第 0 份：「库里排第一」不是「你打开了它」。
    ///
    /// bug 形状：`reload_materials` 里无条件 `current_material = Some(0)`，
    /// 于是应用一启动，对话页/候选页/材料页都在说一份用户没打开的材料。
    #[test]
    fn reloading_materials_does_not_pick_one_for_you() {
        let (mut cx, handle, dir) = ui("no-auto-select");
        let pdf = PathBuf::from(SAMPLE_PDF);
        handle
            .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
            .unwrap();
        cx.run_until_parked();
        handle
            .update(&mut cx, |view, _window, cx| {
                assert!(!view.materials.is_empty(), "样本 PDF 应该导入进来了");
                // 导入自己会打开新书（另一条路径），所以先手动清掉再重载。
                view.current_material = None;
                view.reload_materials(cx);
                assert_eq!(view.current_material, None, "重载列表不许替人选中第 0 份");
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 材料页的空态要分清「库里有、只是没打开」与「库里真的没有」。
    #[test]
    fn the_materials_page_tells_the_two_empty_states_apart() {
        assert_ne!(materials_hint(true), materials_hint(false));
        assert!(
            materials_hint(true).contains("选一份材料"),
            "有书但没打开时该请人选一份: {}",
            materials_hint(true)
        );
        assert!(
            materials_hint(false).contains("导入"),
            "库里真没有时才叫人导入: {}",
            materials_hint(false)
        );
    }

    /// 站在材料页但没打开任何材料时，请求也不该带上一份。
    #[test]
    fn a_material_page_without_an_open_material_carries_nothing() {
        let (mut cx, handle, dir) = ui("material-page-focus");
        let pdf = PathBuf::from(SAMPLE_PDF);
        handle
            .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
            .unwrap();
        cx.run_until_parked();
        handle
            .update(&mut cx, |view, window, cx| {
                view.current_material = None;
                view.go_to(WorkspacePage::Materials, window, cx);
                view.center = CenterPane::Material;
                assert_eq!(view.chat_focus().material_id, None, "没打开材料就不带");

                // 自己选了一份才带。
                view.current_material = Some(0);
                assert!(view.chat_focus().material_id.is_some(), "打开了就该带上");
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 对话头部只写这个会话的标题：选着哪份材料都不许改名。
    ///
    /// bug 形状：老代码是 `format!("对话 · {material_name}")`，而
    /// `current_material` 启动就指向库里最新的一份，于是新对话的标题
    /// 又叫「对话 · 园林设计」——一份用户根本没打开过的材料。
    #[test]
    fn the_chat_header_ignores_the_current_material() {
        let (mut cx, handle, dir) = ui("chat-header-title");
        let pdf = PathBuf::from(SAMPLE_PDF);
        handle
            .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
            .unwrap();
        cx.run_until_parked();
        handle
            .update(&mut cx, |view, _window, _cx| {
                assert!(!view.materials.is_empty(), "样本 PDF 应该导入进来了");
                let material = view.materials[0].material.title.clone();

                // 「选着」一份材料也是同一个标题，更不会冒出材料名。
                view.current_material = Some(0);
                let title = view.chat_header_title();
                assert_eq!(title, "新对话");
                assert!(
                    !title.contains(&material),
                    "头部不该替对话认领材料: {title}"
                );

                // 换一种「当前材料」：标题不跟着变。
                view.current_material = None;
                assert_eq!(view.chat_header_title(), "新对话");
                view.current_material = Some(0);
                assert_eq!(view.chat_header_title(), "新对话");

                // 问出第一句之后改成那句摘要（与页签同一份字）。
                let session = view.active_chat.clone().expect("启动就有一个对话");
                let pos = view
                    .tabs
                    .iter()
                    .position(|t| {
                        matches!(&t.kind, TabKind::Chat { session_id } if session_id == &session)
                    })
                    .expect("对话页签");
                view.tabs[pos].title = "向量空间的定义到底是什么".into();
                assert_eq!(view.chat_header_title(), view.tabs[pos].title);
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 候选页头部只报数量，不许冒出一份材料名。
    ///
    /// bug 形状：老代码 `format!("{} · {} 个候选（{} 待处理）", material_name, …)`，
    /// 于是在候选页也会看到「园林设计 · 0 个候选」。
    #[test]
    fn the_candidates_header_counts_candidates_not_materials() {
        let (mut cx, handle, dir) = ui("candidates-header");
        let pdf = PathBuf::from(SAMPLE_PDF);
        handle
            .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
            .unwrap();
        cx.run_until_parked();
        handle
            .update(&mut cx, |view, _window, _cx| {
                assert!(!view.materials.is_empty(), "样本 PDF 应该导入进来了");
                let material = view.materials[0].material.title.clone();
                view.current_material = Some(0);
                let header = view.candidates_header();
                assert_eq!(header, "0 个候选（0 待处理）");
                assert!(
                    !header.contains(&material),
                    "候选页头部不该声称材料: {header}"
                );
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 状态栏的「当前：…」只承认你正在看的那个东西。
    ///
    /// bug 形状：启动时 `current_material` 被设成 `Some(0)`，而老逻辑不看你
    /// 在哪一页就兜底到材料，于是在对话页显示「当前：园林设计」——用户看到的
    /// 那句莫名其妙的话就是它。
    #[test]
    fn the_status_bar_only_names_what_you_are_actually_looking_at() {
        let (mut cx, handle, dir) = ui("status-context");
        handle
            .update(&mut cx, |view, window, cx| {
                assert_eq!(view.page, WorkspacePage::Chat);
                assert_eq!(
                    view.status_context(),
                    None,
                    "在对话页不该声称「当前：某份材料」"
                );

                // 知识页：当前概念
                view.new_concept.update(cx, |state, cx| {
                    state.set_value("向量空间", window, cx);
                });
                view.create_concept(window, cx);
                view.go_to(WorkspacePage::Knowledge, window, cx);
                assert_eq!(view.status_context().as_deref(), Some("向量空间"));

                // 材料页：当前材料（没有材料时就是 None，不编一个）
                view.go_to(WorkspacePage::Materials, window, cx);
                assert_eq!(view.status_context(), None, "没有材料就不该有「当前」");
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 页签标题跟着第一句提问走（D2）：还叫「新对话」的改成提问摘要。
    #[test]
    fn the_chat_tab_is_renamed_by_the_first_question() {
        let (mut cx, handle, dir) = ui("chat-tab-title");
        handle
            .update(&mut cx, |view, window, cx| {
                let session = view.active_chat.clone().expect("启动就有一个对话");
                let pos = view
                    .tabs
                    .iter()
                    .position(|t| {
                        matches!(&t.kind, TabKind::Chat { session_id } if session_id == &session)
                    })
                    .expect("对话页签");
                assert_eq!(view.tabs[pos].title, "新对话");

                // 只验改名这一段：把提问直接写进输入框，然后走 ask 之前的改名逻辑。
                view.chat_mut().unwrap().input.update(cx, |state, cx| {
                    state.set_value("向量空间的定义是什么", window, cx)
                });
                // ask() 需要模型配置；没有配置时会在改名之后提前返回，这正好够验。
                view.ask(window, cx);
                assert_eq!(
                    view.tabs[pos].title, "向量空间的定义是什么",
                    "标题应当变成第一句提问"
                );
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 旧偏好里的 `agent` 页签（工作区单例时代）要能读成对话页签。
    #[test]
    fn an_old_agent_tab_preference_restores_as_a_chat_tab() {
        let (mut cx, _handle, dir) = ui("agent-pref");
        let mut old = prefs::UiPrefs::default();
        old.tabs = vec![
            prefs::TabPref {
                kind: "overview".into(),
                id: None,
                page: None,
                sub: None,
            },
            prefs::TabPref {
                kind: "agent".into(),
                id: None,
                page: None,
                sub: None,
            },
        ];
        prefs::save(dir.to_str().unwrap(), &old);

        let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
        let services = Services::at(ws, None).unwrap();
        let reopened = cx.add_window(|window, cx| WorkspaceView::new(services, window, cx));
        reopened
            .update(&mut cx, |view, _window, _cx| {
                assert!(
                    view.tabs
                        .iter()
                        .any(|t| matches!(t.kind, TabKind::Chat { .. })),
                    "旧的 agent 页签要变成对话页签，不能丢"
                );
                assert_eq!(view.page, WorkspacePage::Chat);
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 学习计划页：三栏布局、页头统计、下一步区，以及默认收起的上下文栏。
    #[test]
    fn learning_page_renders_three_columns_and_headers() {
        let (mut cx, handle, dir) = ui("learning-page");

        handle
            .update(&mut cx, |view, window, cx| {
                seed_plan(view);
                view.reload_plans(cx);
                assert_eq!(view.plans.len(), 1, "计划列表由 reload_plans 填充");
                // 2026-11-24：打开就在对话里，概览不再是默认落点。
                assert_eq!(view.page, WorkspacePage::Chat);
                assert_eq!(view.center, CenterPane::Chat);

                view.open_plan(0, window, cx);
                assert_eq!(view.page, WorkspacePage::Learning);
                assert_eq!(view.plan_stages.len(), 1);
                assert_eq!(view.plan_stages[0].tasks.len(), 2);
                assert_eq!(view.plan_next.len(), 2, "没有前置的任务都可执行");
                assert!(!view.plan_context, "上下文栏默认收起，把宽度留给任务主线");
                assert!(matches!(
                    view.tabs[view.active_tab].kind,
                    TabKind::Learning { plan_id: Some(_) }
                ));
            })
            .unwrap();

        // 主区 + 左栏真的能画出来。
        paint(handle, &mut cx);

        // 打开上下文栏，逐个切子页，每一页都要能画。
        for sub in PlanSub::ALL {
            handle
                .update(&mut cx, |view, _window, cx| {
                    view.plan_context = true;
                    view.plan_sub = sub;
                    cx.notify();
                })
                .unwrap();
            paint(handle, &mut cx);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 下一步只列可执行任务；勾掉一个就少一个，进度跟着走。
    #[test]
    fn next_tasks_track_plan_progress() {
        let (mut cx, handle, dir) = ui("learning-next");

        handle
            .update(&mut cx, |view, window, cx| {
                let (_, tasks) = seed_plan(view);
                view.reload_plans(cx);
                view.open_plan(0, window, cx);
                assert_eq!(view.plan_next.len(), 2);
                assert_eq!(view.plans[0].progress.done, 0);

                view.toggle_task(&tasks[0], true, cx);
                assert_eq!(view.plan_next.len(), 1, "完成的任务离开下一步");
                assert_eq!(view.plans[0].progress.done, 1);

                view.toggle_task(&tasks[0], false, cx);
                assert_eq!(view.plan_next.len(), 2, "取消完成后回到下一步");
                assert_eq!(view.plans[0].progress.done, 0);
            })
            .unwrap();

        paint(handle, &mut cx);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 会话记住它从哪个任务开始：历史里能看出时间花在什么地方。
    #[test]
    fn session_records_the_task_it_started_from() {
        let (mut cx, handle, dir) = ui("learning-session");

        handle
            .update(&mut cx, |view, window, cx| {
                let (_, tasks) = seed_plan(view);
                view.reload_plans(cx);
                view.open_plan(0, window, cx);

                view.start_session_on(Some(tasks[0].clone()), cx);
                p_session_belongs_to(&tasks[0], view);

                // 同时只能有一个会话，第二次开始要被拒绝而不是覆盖。
                view.start_session_on(Some(tasks[1].clone()), cx);
                p_session_belongs_to(&tasks[0], view);

                view.end_active_session(cx);
                assert!(view.active_session.is_none());
                assert_eq!(view.sessions.len(), 1);
                assert_eq!(
                    view.sessions[0].task_id.as_deref(),
                    Some(tasks[0].as_str()),
                    "历史保留任务绑定"
                );
            })
            .unwrap();

        paint(handle, &mut cx);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 计划状态与删除：归档会把计划从列表收起，删除必须两次点击。
    #[test]
    fn plan_can_be_paused_archived_and_deleted() {
        use ueberneon_domain::PlanStatus;

        let (mut cx, handle, dir) = ui("learning-status");

        handle
            .update(&mut cx, |view, window, cx| {
                seed_plan(view);
                view.reload_plans(cx);
                view.open_plan(0, window, cx);
                assert_eq!(view.plans[0].plan.status, PlanStatus::Active);

                view.set_plan_status(PlanStatus::Paused, cx);
                assert_eq!(view.plans[0].plan.status, PlanStatus::Paused);
                view.set_plan_status(PlanStatus::Active, cx);
                assert_eq!(view.plans[0].plan.status, PlanStatus::Active);

                // 归档：`list_plans` 过滤 archived，所以它从列表消失，详情收起。
                view.set_plan_status(PlanStatus::Archived, cx);
                assert!(view.plans.is_empty(), "归档的计划不再出现在列表里");
                assert!(view.open_plan.is_none(), "归档后详情收起");

                seed_plan(view);
                view.reload_plans(cx);
                view.open_plan(0, window, cx);
                assert_eq!(view.plans.len(), 1);

                // 没上膛时点第二次点击没有副作用，避免误删。
                view.confirm_plan_delete(cx);
                assert_eq!(view.plans.len(), 1, "未上膛的删除是空操作");

                view.request_plan_delete(cx);
                assert!(view.plan_delete_armed);
                view.cancel_plan_delete(cx);
                assert!(!view.plan_delete_armed, "取消会解除上膛");

                view.request_plan_delete(cx);
                view.confirm_plan_delete(cx);
                assert!(view.plans.is_empty(), "第二次点击才真删");
                assert!(view.open_plan.is_none());
                assert!(view.material.store().list_plans().unwrap().is_empty());
            })
            .unwrap();

        paint(handle, &mut cx);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 计划子页签与上下文栏状态必须跨重启保留，否则每次重开都要重新点一遍。
    #[test]
    fn plan_sub_tab_survives_a_new_window() {
        let (mut cx, handle, dir) = ui("plan-tabs");

        handle
            .update(&mut cx, |view, window, cx| {
                seed_plan(view);
                view.reload_plans(cx);
                view.open_plan(0, window, cx);
                assert_eq!(view.plan_sub, PlanSub::Knowledge, "默认落在知识范围");

                // 切子页与展开上下文栏都会立刻落盘。
                view.plan_sub = PlanSub::Sessions;
                view.plan_context = true;
                view.persist_ui(cx);
            })
            .unwrap();

        let prefs = prefs::load(dir.to_str().unwrap());
        assert!(prefs.plan_context, "上下文栏的展开状态要写进偏好");
        // 页签顺序里有对话页签，位置不写死：按 kind 找。
        let plan_tab = prefs
            .tabs
            .iter()
            .find(|t| t.kind == "learning")
            .expect("计划页签要落盘");
        assert_eq!(
            plan_tab.sub.as_deref(),
            Some("sessions"),
            "计划标签记住自己的子页"
        );

        let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
        let services = Services::at(ws, None).unwrap();
        let reopened = cx.add_window(|window, cx| WorkspaceView::new(services, window, cx));
        reopened
            .update(&mut cx, |view, window, cx| {
                // 启动落在对话；切回计划页签再验「子页跨重启保留」这件事。
                let ix = view
                    .tabs
                    .iter()
                    .position(|t| matches!(t.kind, TabKind::Learning { .. }))
                    .expect("计划页签应当被恢复");
                view.activate_tab(ix, window, cx);
                assert_eq!(view.page, WorkspacePage::Learning);
                assert_eq!(view.plan_sub, PlanSub::Sessions, "子页跨重启保留");
                assert!(view.plan_context, "上下文栏展开状态跨重启保留");
                assert_eq!(view.open_plan, Some(0), "计划详情由标签 id 重载");
                assert_eq!(view.plan_stages.len(), 1);
                cx.notify();
            })
            .unwrap();

        paint(reopened, &mut cx);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn p_session_belongs_to(task_id: &str, view: &WorkspaceView) {
        assert_eq!(
            view.active_session
                .as_ref()
                .and_then(|s| s.task_id.as_deref()),
            Some(task_id)
        );
    }

    /// 布局偏好必须跨窗口存活：展开新窗口时读回上次的折叠状态与阅读模式。
    #[test]
    fn ui_prefs_survive_a_new_window() {
        let (mut cx, handle, dir) = ui("prefs");

        handle
            .update(&mut cx, |view, window, cx| {
                view.set_nav_visible(false, cx);
                view.set_page_mode(PageMode::Edit, cx);
                view.new_concept.update(cx, |state, cx| {
                    state.set_value("向量空间", window, cx);
                });
                view.create_concept(window, cx);
                view.open_concept(0, window, cx);
            })
            .unwrap();

        let prefs = prefs::load(dir.to_str().unwrap());
        assert!(!prefs.nav_visible);
        assert_eq!(prefs.reading, prefs::ReadingMode::Edit);
        assert!(prefs.agent_visible, "untouched panels keep their default");
        assert_eq!(prefs.tabs.len(), 3, "overview + 对话 + the open concept");
        assert_eq!(prefs.tabs[prefs.active_tab].kind, "knowledge");

        let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
        let services = Services::at(ws, None).unwrap();
        let reopened = cx.add_window(|window, cx| WorkspaceView::new(services, window, cx));
        reopened
            .update(&mut cx, |view, window, cx| {
                assert!(!view.nav_visible, "collapsed nav must survive a restart");
                assert_eq!(view.page_mode, PageMode::Edit);
                assert!(view.agent_visible);
                assert_eq!(view.tabs.len(), 3, "tabs are restored, not just layout");
                assert!(matches!(view.tabs[0].kind, TabKind::Overview));
                // 落在对话（2026-11-24 拍板），恢复的知识页签在标签栏里。
                assert_eq!(view.page, WorkspacePage::Chat);
                assert!(matches!(
                    view.tabs[view.active_tab].kind,
                    TabKind::Chat { .. }
                ));
                let concept_tab = view
                    .tabs
                    .iter()
                    .position(|t| matches!(t.kind, TabKind::Knowledge { .. }))
                    .expect("知识页签应当被恢复");
                assert_eq!(view.tabs[concept_tab].title, "向量空间");
                view.activate_tab(concept_tab, window, cx);
                assert_eq!(view.page, WorkspacePage::Knowledge);
                assert!(
                    view.editor.read(cx).value().contains("向量空间"),
                    "the restored tab loads its concept body"
                );
            })
            .unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 外壳契约：导航切换工作区、标签能开能关、概览固定、布局可折叠。
    #[test]
    fn shell_navigation_tabs_and_layout_toggles() {
        let (mut cx, handle, dir) = ui("shell");

        handle
            .update(&mut cx, |view, window, cx| {
                // 2026-11-24：打开就在对话里（概览仍在标签栏最左侧）。
                assert_eq!(view.page, WorkspacePage::Chat);
                assert_eq!(view.center, CenterPane::Chat);
                assert!(matches!(view.tabs[0].kind, TabKind::Overview));
                assert!(
                    view.tabs
                        .iter()
                        .any(|t| matches!(t.kind, TabKind::Chat { .. })),
                    "启动时至少有一个对话页签"
                );

                view.go_to(WorkspacePage::Knowledge, window, cx);
                assert_eq!(view.page, WorkspacePage::Knowledge);
                assert_eq!(view.center, CenterPane::Wiki);
                assert!(
                    view.tabs
                        .iter()
                        .any(|t| matches!(t.kind, TabKind::Knowledge { .. }))
                );

                view.go_to(WorkspacePage::Materials, window, cx);
                assert_eq!(view.center, CenterPane::Material);
                assert!(
                    view.tabs
                        .iter()
                        .any(|t| matches!(t.kind, TabKind::Material { .. }))
                );

                // 关闭当前标签回落到相邻标签，而不是留在空白页。
                let active = view.active_tab;
                let before = view.tabs.len();
                view.close_tab_at(active, window, cx);
                assert_eq!(view.tabs.len(), before - 1);
                assert_eq!(view.page, WorkspacePage::Knowledge);

                // 概览是常驻标签，关不掉。
                view.close_tab_at(0, window, cx);
                assert!(matches!(view.tabs[0].kind, TabKind::Overview));

                view.show_center(CenterPane::Proposals, window, cx);
                assert_eq!(view.page, WorkspacePage::Proposals);

                view.nav_visible = false;
                view.agent_visible = false;
                view.focus_mode = true;
                cx.notify();
            })
            .unwrap();

        // 每种页面布局都要能画出来，不能因为折叠或空数据 panic。
        handle
            .update(&mut cx, |view, window, cx| {
                for page in [
                    WorkspacePage::Overview,
                    WorkspacePage::Knowledge,
                    WorkspacePage::Learner,
                    WorkspacePage::Materials,
                    WorkspacePage::Learning,
                    WorkspacePage::Chat,
                    WorkspacePage::Proposals,
                    WorkspacePage::Settings,
                ] {
                    view.go_to(page, window, cx);
                }

                // 空工作区下，大纲 / 详情 / 上下文 / 导入对话框也要能绘制。
                view.go_to(WorkspacePage::Materials, window, cx);
                view.material_panel = MaterialPanel::Detail;
                view.reader_outline = false;
                cx.notify();
            })
            .unwrap();
        paint(handle, &mut cx);

        handle
            .update(&mut cx, |view, window, cx| {
                view.material_panel = MaterialPanel::Context;
                view.reader_outline = true;
                view.open_import_dialog(cx);
                view.open_palette(window, cx);
            })
            .unwrap();
        paint(handle, &mut cx);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 文档级标签：两个概念各自记住自己的未保存草稿，切回来不能串。
    #[test]
    fn document_tabs_keep_their_own_draft() {
        let (mut cx, handle, dir) = ui("doctab-draft");

        handle
            .update(&mut cx, |view, window, cx| {
                for title in ["向量空间", "基"] {
                    view.new_concept.update(cx, |state, cx| {
                        state.set_value(title, window, cx);
                    });
                    view.create_concept(window, cx);
                }
                assert_eq!(view.rows.len(), 2);

                view.open_concept(0, window, cx);
                let a_tab = view.active_tab;
                let draft = "# 向量空间\n\n这是尚未保存的草稿。\n".to_string();
                view.editor.update(cx, |state, cx| {
                    state.set_value(&draft, window, cx);
                });
                view.dirty = true;

                view.open_concept(1, window, cx);
                let b_tab = view.active_tab;
                assert_ne!(a_tab, b_tab, "different concepts are different tabs");
                assert_eq!(view.tabs.len(), 4, "overview + 对话 + two concepts");
                assert!(!view.dirty, "the second concept is clean");
                assert_ne!(
                    view.editor.read(cx).value().to_string(),
                    draft,
                    "the draft must not leak into the other concept"
                );

                view.activate_tab(a_tab, window, cx);
                assert_eq!(view.editor.read(cx).value().to_string(), draft);
                assert!(view.dirty, "an unsaved draft still reads as unsaved");

                // 有未保存修改时关闭标签会被拒绝，草稿不会静默消失。
                let before = view.tabs.len();
                view.close_tab_at(a_tab, window, cx);
                assert_eq!(view.tabs.len(), before);
                assert!(view.status.contains("未保存"));

                view.activate_tab(b_tab, window, cx);
                assert_ne!(view.editor.read(cx).value().to_string(), draft);
                assert!(!view.dirty);
            })
            .unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 材料标签记住自己的页码；切到概念再切回来仍在同一页。
    /// 完成跳转时**不许回读可见页**。
    ///
    /// 这条是源码级守卫，不是行为断言：上面那个「视口应停在目标页」的断言在无头环境里
    /// 对 bug 形状不敏感（把完成分支改回读 `this.page_index`，它依然通过，已实测）。
    /// 所以直接把「异步闭包里回读可见页」当作禁止写法查一遍，它能抓住这次 bug 的原始形状。
    #[test]
    fn jump_scroll_never_rereads_the_visible_page() {
        let src = include_str!("mod.rs");
        // 拼出来再查：否则这条断言会命中自己的注释与消息文本。
        let forbidden = ["scroll_to_item(", "this.", "page_index"].concat();
        assert!(
            !src.contains(&forbidden),
            "跳转完成时回读可见页会拿到被虚拟列表改回的旧值；必须用闭包捕获的目标页"
        );
        let body = src
            .split("pub(crate) fn jump_to_page")
            .nth(1)
            .expect("jump_to_page 存在")
            .split("\n    fn ")
            .next()
            .expect("函数体以下一个函数声明结束");
        assert!(
            body.contains("Some(target)"),
            "jump_to_page 必须把夹好的 target 传进 load_page_range"
        );
    }

    /// 连击翻页的边界：两端夹住，单页书不动。
    ///
    /// `turn_page` 以 `requested_page`（上一次请求的目标）为基准，这条测的是它调用的
    /// 纯函数——样本 PDF 只有 1 页，多页连击只能在函数层断言。
    #[test]
    fn page_steps_clamp_at_both_ends() {
        // 连击三下：0 -> 1 -> 2 -> 3，起点是「请求的目标」而不是旧可见页。
        assert_eq!(stepped_page(0, 1, 10), 1);
        assert_eq!(stepped_page(1, 1, 10), 2);
        assert_eq!(stepped_page(2, 1, 10), 3);
        // 两端夹住。
        assert_eq!(stepped_page(0, -1, 10), 0);
        assert_eq!(stepped_page(9, 1, 10), 9);
        // 单页书：两个方向都不动。
        assert_eq!(stepped_page(0, 1, 1), 0);
        assert_eq!(stepped_page(0, -1, 1), 0);
    }

    /// 跳转在飞时不得把旧页写进标签页码（否则「跳转成功但切回来是旧页」）。
    #[test]
    fn a_jump_in_flight_does_not_persist_the_old_page() {
        let (mut cx, handle, dir) = ui("jump-persist");
        let pdf = PathBuf::from(SAMPLE_PDF);
        handle
            .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
            .unwrap();
        cx.run_until_parked();

        handle
            .update(&mut cx, |view, window, cx| {
                let mat_tab = view
                    .tabs
                    .iter()
                    .position(|t| matches!(t.kind, TabKind::Material { .. }))
                    .expect("导入会打开材料标签");
                view.activate_tab(mat_tab, window, cx);
                // 哨兵值：单页书上「跳转前后相同」会让断言恒真，改成先写一个不可能的值，
                // 只要 sync 真写了标签，哨兵就会被冲掉。
                let sentinel = 999u32;
                view.tabs[mat_tab].page_index = sentinel;
                let pages = view.materials[view.current_material.unwrap()].pages;
                let target = pages.saturating_sub(1);

                view.jump_to_page(target, cx);
                view.sync_active_tab(cx);
                assert_eq!(
                    view.tabs[mat_tab].page_index, sentinel,
                    "跳转在飞时标签页码不该被写（旧页会冲掉哨兵）"
                );
            })
            .unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 造一份材料 + 一个段落块，并把依据挂到指定概念上（A1 的测试夹具）。
    fn attach_evidence(view: &WorkspaceView, concept_id: &str) {
        use ueberneon_storage::store::MaterialVersionInput;
        let store = view.material.store();
        let (_material, version) = store
            .create_material(
                "mat",
                "线性代数",
                "pdf",
                MaterialVersionInput {
                    original_path: "materials/originals/mat/original.pdf",
                    file_name: "x.pdf",
                    mime_type: Some("application/pdf"),
                    file_size: 1,
                    sha256: "x",
                },
            )
            .unwrap();
        let run = store
            .start_processing_run(&version.id, "test", Some("1"))
            .unwrap();
        let block = store
            .add_block(
                &run,
                "paragraph",
                Some("线性映射保持加法"),
                r#"{"type":"pdf","page":42}"#,
                0,
            )
            .unwrap();
        view.knowledge
            .add_concept_evidence(concept_id, &block.id)
            .unwrap();
    }

    /// 行级菜单的「转正式」必须打在**被点的那一行**上，不是"当前选中"（评审 P0-1）。
    #[test]
    fn promoting_targets_the_row_not_the_selection() {
        use ueberneon_domain::ConceptStatus;

        let (mut cx, handle, dir) = ui("concept-row-identity");
        handle
            .update(&mut cx, |view, window, cx| {
                for title in ["甲", "乙"] {
                    view.new_concept
                        .update(cx, |state, cx| state.set_value(title, window, cx));
                    view.create_concept(window, cx);
                }
            })
            .unwrap();
        cx.run_until_parked();

        handle
            .update(&mut cx, |view, window, cx| {
                let second = view.rows[1].concept.id.clone();
                attach_evidence(view, &second);
                view.reload(window, cx);

                // 选中第 0 行（无依据），却对第 1 行执行转正式。
                view.selected = Some(0);
                view.promote_concept_at(1, cx);

                assert_eq!(
                    view.rows[0].concept.status,
                    ConceptStatus::Provisional,
                    "第 0 行没有依据，不能因为被选中就被转正式"
                );
                assert_eq!(
                    view.rows[1].concept.status,
                    ConceptStatus::Active,
                    "转正式必须命中被点的那一行"
                );
            })
            .unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 打开行级菜单必须同时切换选中并重载编辑器：否则「看 A 点 B 保存」会把 A 的正文
    /// 写进 B 的页面（评审 P0-2）。两个触发器都走 `open_row_menu`。
    #[test]
    fn opening_the_row_menu_selects_that_row_and_reloads_the_editor() {
        let (mut cx, handle, dir) = ui("concept-row-menu");
        handle
            .update(&mut cx, |view, window, cx| {
                for title in ["甲", "乙"] {
                    view.new_concept
                        .update(cx, |state, cx| state.set_value(title, window, cx));
                    view.create_concept(window, cx);
                }
            })
            .unwrap();
        cx.run_until_parked();

        handle
            .update(&mut cx, |view, window, cx| {
                view.select(0, window, cx);
                let first_body = view.editor.read(cx).value().to_string();
                view.editor.update(cx, |state, cx| {
                    state.set_value("甲 的未保存改动", window, cx)
                });
                view.dirty = true;

                // 相当于右键/⋯点在第 1 行
                view.open_row_menu(1, window, cx);

                assert_eq!(view.selected, Some(1), "菜单开在哪行就选中哪行");
                assert_eq!(
                    view.row_menu.as_deref(),
                    Some(view.rows[1].concept.id.as_str())
                );
                assert!(!view.dirty, "切换选中要清掉未保存标记");
                let second_body = view.editor.read(cx).value().to_string();
                assert_ne!(second_body, "甲 的未保存改动");
                assert_ne!(second_body, first_body);

                // 再点一次同一行：菜单收起
                view.open_row_menu(1, window, cx);
                assert_eq!(view.row_menu, None);
            })
            .unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A1 的状态闸门：新概念是暂定；没有依据转正式被拒绝；补一条依据后能转。
    #[test]
    fn concept_starts_provisional_and_promotes_only_with_evidence() {
        use ueberneon_domain::ConceptStatus;
        use ueberneon_storage::store::MaterialVersionInput;

        let (mut cx, handle, dir) = ui("concept-gate");

        handle
            .update(&mut cx, |view, window, cx| {
                view.new_concept
                    .update(cx, |state, cx| state.set_value("线性映射", window, cx));
                view.create_concept(window, cx);
            })
            .unwrap();
        cx.run_until_parked();

        handle
            .update(&mut cx, |view, window, cx| {
                assert_eq!(view.rows[0].concept.status, ConceptStatus::Provisional);
                assert_eq!(view.rows[0].evidence_count, 0);

                // 无依据 → 拒绝，状态不变
                view.selected = Some(0);
                view.promote_concept_at(0, cx);
                assert_eq!(
                    view.rows[0].concept.status,
                    ConceptStatus::Provisional,
                    "没有依据不能转正式"
                );
                assert!(view.status.contains("不能转正式"), "{}", view.status);

                // 补一条依据：造一份材料 + 一个段落块，挂到概念上
                let store = view.material.store();
                let (_material, version) = store
                    .create_material(
                        "mat",
                        "线性代数",
                        "pdf",
                        MaterialVersionInput {
                            original_path: "materials/originals/mat/original.pdf",
                            file_name: "x.pdf",
                            mime_type: Some("application/pdf"),
                            file_size: 1,
                            sha256: "x",
                        },
                    )
                    .unwrap();
                let run = store
                    .start_processing_run(&version.id, "test", Some("1"))
                    .unwrap();
                let block = store
                    .add_block(
                        &run,
                        "paragraph",
                        Some("线性映射保持加法"),
                        r#"{"type":"pdf","page":42}"#,
                        0,
                    )
                    .unwrap();
                let concept_id = view.rows[0].concept.id.clone();
                view.knowledge
                    .add_concept_evidence(&concept_id, &block.id)
                    .unwrap();
                view.reload(window, cx);

                view.selected = Some(0);
                view.load_into_editor(0, window, cx);
                assert_eq!(view.rows[0].evidence_count, 1);
                assert_eq!(view.selected_evidence.len(), 1, "详情页要能列出依据");

                view.promote_concept_at(0, cx);
                assert_eq!(
                    view.rows[0].concept.status,
                    ConceptStatus::Active,
                    "有依据后可以转正式"
                );
            })
            .unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 跳页的数学必须能被单元测试锁住：`reader_offset_for` 与 `page_for_offset` 互为逆。
    ///
    /// 这条测试是「跳转算得对不对」的唯一机械保证——UI 层的异步时序没法在单测里复现，
    /// 但「算出来的偏移能不能读回同一页」可以。
    #[test]
    fn page_offset_roundtrip() {
        // 178 页，页高不等，覆盖三种缩放。
        let metrics: Vec<(f32, f32)> = (0..178)
            .map(|i| (600.0, 700.0 + (i % 7) as f32 * 13.0))
            .collect();
        for zoom in [0.75_f32, 1.0, 1.5] {
            for page in 0..metrics.len() as u32 {
                let offset = reader_offset_for(&metrics, page, 0.0, zoom).as_f32();
                let (back, fraction) = page_for_offset(&metrics, offset, zoom);
                assert_eq!(
                    back, page,
                    "zoom {zoom} page {page} -> offset {offset} -> page {back}"
                );
                assert!(
                    fraction.abs() < 1e-4,
                    "页顶的页内比例应为 0，得到 {fraction}"
                );
            }
            for fraction in [0.25_f32, 0.5, 0.99] {
                let offset = reader_offset_for(&metrics, 42, fraction, zoom).as_f32();
                let (back, back_fraction) = page_for_offset(&metrics, offset, zoom);
                assert_eq!(back, 42);
                assert!(
                    (back_fraction - fraction).abs() < 1e-3,
                    "zoom {zoom} fraction {fraction} 回来变成 {back_fraction}"
                );
            }
        }
    }

    #[test]
    fn material_tab_keeps_its_page_across_documents() {
        let (mut cx, handle, dir) = ui("doctab-page");
        let pdf = PathBuf::from(SAMPLE_PDF);

        handle
            .update(&mut cx, |view, window, cx| {
                view.new_concept.update(cx, |state, cx| {
                    state.set_value("向量空间", window, cx);
                });
                view.create_concept(window, cx);
                view.import_file(pdf, cx);
            })
            .unwrap();
        cx.run_until_parked();

        handle
            .update(&mut cx, |view, window, cx| {
                let mat_tab = view
                    .tabs
                    .iter()
                    .position(|t| matches!(t.kind, TabKind::Material { .. }))
                    .expect("import opens a material tab");
                view.activate_tab(mat_tab, window, cx);
                let pages = view.materials[view.current_material.unwrap()].pages;
                let target = pages.saturating_sub(1);
                // 「上次看到第几页」属于标签的持久化状态，不是实时页字段。
                view.tabs[mat_tab].page_index = target;
                view.jump_to_page(target, cx);

                view.open_concept(0, window, cx);
                let concept_tab = view.active_tab;
                assert!(matches!(
                    view.tabs[concept_tab].kind,
                    TabKind::Knowledge { .. }
                ));

                view.activate_tab(mat_tab, window, cx);
                // 恢复走 jump_to_page：加载范围必须覆盖目标页。
                assert_eq!(
                    view.reader_loading_range,
                    Some((target.saturating_sub(1), target))
                );
                // 视口停在目标页。单页 fixture 下这条较弱，真正的守卫是
                // `jump_scroll_never_rereads_the_visible_page`。
                assert_eq!(view.page, WorkspacePage::Materials);
            })
            .unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 「关闭其他 / 关闭全部」保留概览；有未保存修改时拒绝关闭。
    #[test]
    fn close_other_and_close_all_keep_pinned_overview() {
        let (mut cx, handle, dir) = ui("tab-close");

        handle
            .update(&mut cx, |view, window, cx| {
                for title in ["A", "B"] {
                    view.new_concept.update(cx, |state, cx| {
                        state.set_value(title, window, cx);
                    });
                    view.create_concept(window, cx);
                }
                view.open_concept(0, window, cx);
                view.open_concept(1, window, cx);
                let active = view.active_tab;
                assert_eq!(view.tabs.len(), 4, "overview + 对话 + 两个概念");

                view.close_other_tabs(active, window, cx);
                assert_eq!(view.tabs.len(), 2, "overview + the active tab");
                assert!(matches!(view.tabs[0].kind, TabKind::Overview));
                assert!(matches!(
                    view.tabs[view.active_tab].kind,
                    TabKind::Knowledge { .. }
                ));

                // 脏标签拒绝被「关闭全部」清掉。
                view.editor.update(cx, |state, cx| {
                    state.set_value("# 未保存", window, cx);
                });
                view.dirty = true;
                view.close_all_tabs(window, cx);
                assert_eq!(view.tabs.len(), 2);
                assert!(view.status.contains("未保存"));

                view.dirty = false;
                view.close_all_tabs(window, cx);
                assert_eq!(view.tabs.len(), 1);
                assert!(matches!(view.tabs[0].kind, TabKind::Overview));
                assert_eq!(view.page, WorkspacePage::Overview);
            })
            .unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 把标签拖到正文区域应拆出独立窗口，源窗口移除该标签。
    #[test]
    fn tearing_off_a_tab_opens_a_second_window() {
        let (mut cx, handle, dir) = ui("tab-tearoff");

        handle
            .update(&mut cx, |view, window, cx| {
                view.new_concept.update(cx, |state, cx| {
                    state.set_value("向量空间", window, cx);
                });
                view.create_concept(window, cx);
                view.open_concept(0, window, cx);
            })
            .unwrap();

        let before = cx.windows().len();
        handle
            .update(&mut cx, |view, window, cx| {
                let ix = view.active_tab;
                view.tear_off_tab(ix, window, cx);
            })
            .unwrap();
        let after = cx.windows().len();

        handle
            .update(&mut cx, |view, _window, _cx| {
                assert!(
                    !view.status.contains("失败"),
                    "tear-off failed: {}",
                    view.status
                );
                assert_eq!(
                    view.tabs.len(),
                    2,
                    "source window keeps overview + the chat tab"
                );
                assert!(matches!(view.tabs[0].kind, TabKind::Overview));
            })
            .unwrap();
        assert_eq!(after, before + 1, "a second window is opened");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 拖拽重排只改顺序，激活标签跟着自己走。
    #[test]
    fn tabs_can_be_reordered_without_losing_selection() {
        let (mut cx, handle, dir) = ui("doctab-move");

        handle
            .update(&mut cx, |view, window, cx| {
                for title in ["A", "B"] {
                    view.new_concept.update(cx, |state, cx| {
                        state.set_value(title, window, cx);
                    });
                    view.create_concept(window, cx);
                }
                view.open_concept(0, window, cx);
                view.open_concept(1, window, cx);
                assert_eq!(view.tabs.len(), 4, "overview + 对话 + 两个概念");

                let active_kind = view.tabs[view.active_tab].kind.clone();
                // 把最后一个标签拖到第 1 位（概览固定在 0）。
                view.move_tab(3, 1, cx);
                assert_eq!(view.tabs.len(), 4);
                assert!(matches!(view.tabs[0].kind, TabKind::Overview));
                assert_eq!(
                    view.tabs[view.active_tab].kind, active_kind,
                    "active tab follows the moved tab, not its old index"
                );

                // 拖到概览左边会被夹到 1，概览仍然第一个。
                view.move_tab(1, 0, cx);
                assert!(matches!(view.tabs[0].kind, TabKind::Overview));
            })
            .unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn index_of(view: &WorkspaceView, material_id: &str) -> usize {
        view.materials
            .iter()
            .position(|m| m.material.id == material_id)
            .unwrap_or_else(|| panic!("material {material_id} not in the list"))
    }

    /// Import runs on a background thread and reports back through the entity.
    /// The `importing` guard is what stops a second click from starting a second
    /// parse of the same file.
    #[test]
    fn importing_is_guarded_and_completes_into_the_material_list() {
        let (mut cx, handle, dir) = ui("import");
        let pdf = PathBuf::from(SAMPLE_PDF);

        handle
            .update(&mut cx, |view, _window, cx| {
                assert!(!view.importing, "idle to begin with");

                view.import_file(pdf.clone(), cx);
                assert!(view.importing, "import must raise the guard immediately");

                // A second click while the first is in flight is refused rather
                // than starting a second parse.
                view.import_file(pdf.clone(), cx);
                assert!(
                    view.status.contains("还在导入"),
                    "second import should be refused, got {:?}",
                    view.status
                );
            })
            .unwrap();

        // Drives the background import and the completion callback.
        cx.run_until_parked();

        handle
            .update(&mut cx, |view, _window, _cx| {
                assert!(!view.importing, "guard must be cleared on completion");
                assert_eq!(view.materials.len(), 1, "material list was not reloaded");
                assert_eq!(
                    view.center,
                    CenterPane::Material,
                    "a fresh import should open the reader"
                );
                assert!(view.page_index == 0);
                assert!(
                    view.materials[0].pages > 0,
                    "parsed pages should be reported to the UI"
                );
            })
            .unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 「重新解析」的两个前置条件：得先选材料，不许和导入同时跑。
    #[test]
    fn reparse_needs_an_open_material_and_refuses_a_running_parse() {
        let (mut cx, handle, dir) = ui("reparse");

        handle
            .update(&mut cx, |view, _window, cx| {
                view.current_material = None;
                view.reparse_current_material(cx);
                assert!(
                    view.status.contains("先选一份材料"),
                    "没选材料就说清楚，别静默什么都不做：{:?}",
                    view.status
                );

                view.importing = true;
                view.current_material = Some(0);
                view.materials.push(MaterialRow {
                    material: ueberneon_domain::Material {
                        id: "mat-x".into(),
                        title: "某本书".into(),
                        material_type: "pdf".into(),
                        created_at: chrono::Utc::now(),
                        updated_at: chrono::Utc::now(),
                    },
                    pages: 1,
                    blocks: 1,
                });
                view.reparse_current_material(cx);
                assert!(
                    view.status.contains("还在解析"),
                    "同一时间只许跑一次解析：{:?}",
                    view.status
                );
                view.importing = false;
            })
            .unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Regression for "search in book A, click a hit from book B, land on page N
    /// of book A": the jump must follow the hit's material, not the open one.
    #[test]
    fn jumping_to_a_hit_switches_to_the_materials_book() {
        let (mut cx, handle, dir) = ui("jump");
        let mut reader_handle: Option<gpui::WindowHandle<WorkspaceView>> = None;

        handle
            .update(&mut cx, |view, window, cx| {
                let store = view.material.store_arc();
                let (a, _) = store
                    .create_material(
                        "mat-a",
                        "第一本",
                        "pdf",
                        ueberneon_storage::store::MaterialVersionInput {
                            original_path: "materials/originals/mat-a/original.pdf",
                            file_name: "a.pdf",
                            mime_type: Some("application/pdf"),
                            file_size: 1,
                            sha256: "aaa",
                        },
                    )
                    .unwrap();
                let (b, b_version) = store
                    .create_material(
                        "mat-b",
                        "第二本",
                        "pdf",
                        ueberneon_storage::store::MaterialVersionInput {
                            original_path: "materials/originals/mat-b/original.pdf",
                            file_name: "b.pdf",
                            mime_type: Some("application/pdf"),
                            file_size: 1,
                            sha256: "bbb",
                        },
                    )
                    .unwrap();
                // Page 7 holds the only searchable text.
                let run = store
                    .start_processing_run(&b_version.id, "test", None)
                    .unwrap();
                store
                    .add_block(
                        &run,
                        "page",
                        Some("第二章 特征值：Av = λv 是本页的核心。"),
                        r#"{"type":"pdf","page":7}"#,
                        0,
                    )
                    .unwrap();

                view.reload_materials(cx);
                let a_ix = index_of(view, &a.id);
                let b_ix = index_of(view, &b.id);

                // 搜索框、命中列表与跳转都在阅读窗口里：先在第一本上打开它。
                view.open_material(a_ix, window, cx);
                let reader = view.reader_window.expect("阅读窗口要开起来");
                reader
                    .update(cx, |rv, _window, cx| {
                        // 命中属于第二本。
                        rv.hits = rv.material.search_hits_in(&b.id, "特征值", 10).unwrap();
                        assert_eq!(rv.hits.len(), 1);
                        assert_eq!(rv.hits[0].page, Some(7));
                        rv.jump_to_hit(0, cx);
                        assert_eq!(
                            rv.current_material,
                            Some(b_ix),
                            "the jump must switch to the hit's material"
                        );
                        assert_eq!(rv.active_hit, Some(0));
                        // 加载是异步的：这里查的是"请求了什么"，不是"渲染完了什么"。
                        // 完成后 `reader_loading_range` 会被清空，所以必须在同一帧里断言。
                        assert!(
                            rv.reader_loading_range
                                .is_some_and(|(lo, hi)| lo <= 6 && 6 <= hi),
                            "跳转必须请求包含第 7 页（索引 6）的区间，实际 {:?}",
                            rv.reader_loading_range
                        );
                    })
                    .unwrap();
                reader_handle = Some(reader);
            })
            .unwrap();

        cx.run_until_parked();
        assert!(reader_handle.is_some(), "阅读窗口要一直开着");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The reader's search box is a *material* search. A hit only carries a page
    /// number, so a global search would offer pages from other books.
    #[test]
    fn material_search_only_returns_hits_from_the_open_material() {
        let (mut cx, handle, dir) = ui("scoped-search");

        handle
            .update(&mut cx, |view, window, cx| {
                let store = view.material.store_arc();
                for (id, title, sha) in [("mat-a", "第一本", "aaa"), ("mat-b", "第二本", "bbb")]
                {
                    let (_, version) = store
                        .create_material(
                            id,
                            title,
                            "pdf",
                            ueberneon_storage::store::MaterialVersionInput {
                                original_path: "materials/originals/x/original.pdf",
                                file_name: "x.pdf",
                                mime_type: Some("application/pdf"),
                                file_size: 1,
                                sha256: sha,
                            },
                        )
                        .unwrap();
                    let run = store
                        .start_processing_run(&version.id, "test", None)
                        .unwrap();
                    store
                        .add_block(
                            &run,
                            "page",
                            Some(&format!("{title} 里提到了特征值。")),
                            r#"{"type":"pdf","page":1}"#,
                            0,
                        )
                        .unwrap();
                }

                view.reload_materials(cx);
                let a_ix = index_of(view, "mat-a");
                view.current_material = Some(a_ix);

                view.material_search
                    .update(cx, |state, cx| state.set_value("特征值", window, cx));
                view.run_material_search(cx);

                assert_eq!(
                    view.hits.len(),
                    1,
                    "only the open material's block may match"
                );
                assert_eq!(view.hits[0].material_id, "mat-a");

                // Opening the other book finds its own block instead.
                view.current_material = Some(index_of(view, "mat-b"));
                view.run_material_search(cx);
                assert_eq!(view.hits.len(), 1);
                assert_eq!(view.hits[0].material_id, "mat-b");
            })
            .unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A pasted page or a hand-written block must not render its frontmatter as
    /// content (a `---` rule plus a metadata list) — the frontmatter is a mirror
    /// of the database row, not part of the page.
    #[test]
    fn rendered_page_never_contains_its_frontmatter() {
        let raw = "---\nid: concept-1\ntitle: 特征值\n---\n\n# 特征值\n\n正文\n";
        assert_eq!(renderable_body(raw), "# 特征值\n\n正文\n");
        // Idempotent on a body that never had frontmatter.
        assert_eq!(renderable_body("# 标题\n"), "# 标题\n");
    }

    /// The page opens as readable Markdown, and the reader shows what the editor
    /// currently holds — not the last saved file.
    #[test]
    fn page_opens_in_read_mode_and_previews_unsaved_edits() {
        let (mut cx, handle, dir) = ui("page-mode");

        handle
            .update(&mut cx, |view, window, cx| {
                view.new_concept
                    .update(cx, |state, cx| state.set_value("特征值", window, cx));
                view.create_concept(window, cx);

                assert_eq!(
                    view.page_mode,
                    PageMode::Edit,
                    "a brand-new empty page should open in the editor"
                );

                view.editor.update(cx, |state, cx| {
                    state.set_value("---\nid: x\n---\n\n# 特征值\n\n未保存的段落", window, cx)
                });
                view.dirty = true;
                view.set_page_mode(PageMode::Read, cx);

                let source = view.page_source(cx);
                assert!(
                    source.starts_with("# 特征值"),
                    "frontmatter must be stripped, got {source:?}"
                );
                assert!(
                    source.contains("未保存的段落"),
                    "preview must follow the editor, not the saved file"
                );

                // Leaving read mode restores the raw text untouched: preview is a
                // view, not a round-trip through a renderer.
                let before = view.editor.read(cx).value().to_string();
                view.set_page_mode(PageMode::Edit, cx);
                assert_eq!(view.editor.read(cx).value().to_string(), before);
                assert!(view.dirty, "switching modes must not clear the dirty flag");
            })
            .unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The crash log is the only diagnostic that survives an aborting panic, so it
    /// must not be the thing that fails.
    #[test]
    fn crash_reports_are_appended_not_overwritten() {
        let dir = std::env::temp_dir().join(format!("ueberneon-crash-{}", Store::next_id("t")));
        append_crash_log(&dir, "first panic").unwrap();
        append_crash_log(&dir, "second panic").unwrap();
        let log = std::fs::read_to_string(dir.join("crash.log")).unwrap();
        assert!(log.contains("first panic"), "{log}");
        assert!(log.contains("second panic"), "{log}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Regression for "点选择材料直接崩": the picker must not run a nested modal
    /// loop inside the click handler, because that reenters the `App` borrow the
    /// handler is already holding ("RefCell already borrowed").
    ///
    /// The test platform records the prompt instead of showing it, which is
    /// exactly the shape the app needs: request → channel → task → import.
    #[test]
    fn the_file_picker_returns_through_a_channel_and_imports() {
        let (mut cx, handle, dir) = ui("picker");

        handle
            .update(&mut cx, |view, _window, cx| view.pick_and_import(cx))
            .unwrap();

        cx.simulate_path_prompt_response(|options| {
            assert!(options.files, "files must be selectable");
            assert!(!options.directories, "a directory is not a material");
            assert!(!options.multiple, "import takes one file at a time");
            Some(vec![PathBuf::from(SAMPLE_PDF)])
        });
        cx.run_until_parked();
        // The import itself runs off the UI thread; drain that too.
        cx.run_until_parked();

        handle
            .update(&mut cx, |view, _window, _cx| {
                assert_eq!(
                    view.materials.len(),
                    1,
                    "the picked file must end up imported: {}",
                    view.status
                );
            })
            .unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A cancelled prompt (or a platform that cannot show one) must leave the app
    /// alive and say what happened.
    #[test]
    fn cancelling_the_file_picker_is_not_an_error() {
        let (mut cx, handle, dir) = ui("picker-cancel");

        handle
            .update(&mut cx, |view, _window, cx| view.pick_and_import(cx))
            .unwrap();
        cx.simulate_path_prompt_response(|_| None);
        cx.run_until_parked();

        handle
            .update(&mut cx, |view, _window, _cx| {
                assert!(view.materials.is_empty());
                assert!(view.status.contains("取消"), "{}", view.status);
            })
            .unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A search hit must mark the lines it came from — the geometry is stored at
    /// import, not searched for at paint time.
    #[test]
    fn a_search_hit_highlights_the_lines_it_came_from() {
        let (mut cx, handle, dir) = ui("hit-highlight");

        handle
            .update(&mut cx, |view, _, cx| {
                view.import_file(PathBuf::from(SAMPLE_PDF), cx)
            })
            .unwrap();
        // Import runs off the UI thread; drive it to completion.
        cx.run_until_parked();

        handle
            .update(&mut cx, |view, window, cx| {
                let material_id = view.materials[0].material.id.clone();
                let blocks = view.material.blocks(&material_id).unwrap();
                let probe: String = blocks[0]
                    .content
                    .clone()
                    .unwrap_or_default()
                    .chars()
                    .filter(|ch| !ch.is_whitespace())
                    .take(2)
                    .collect();
                assert_eq!(
                    probe.chars().count(),
                    2,
                    "fixture page 1 must have a text layer"
                );

                view.material_search
                    .update(cx, |state, cx| state.set_value(&probe, window, cx));
                view.run_material_search(cx);
                assert!(
                    !view.hits.is_empty(),
                    "the probe {probe:?} came from the page, so it must be findable"
                );

                view.jump_to_hit(0, cx);
                let highlight = view
                    .hit_highlight
                    .as_ref()
                    .expect("a hit on a material with line geometry is highlighted");
                assert_eq!(highlight.page, 1);
                assert!(
                    !highlight.rects.is_empty(),
                    "the query is on this page, so at least one line band must be marked"
                );
                assert!(
                    !view.status.contains("没有"),
                    "no degradation note expected: {}",
                    view.status
                );
            })
            .unwrap();

        paint(handle, &mut cx);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// "选完文件什么都没发生" must never be the visible outcome: an empty pick is
    /// its own message (macOS security-scoped URLs land here), not a cancel.
    #[test]
    fn an_empty_pick_says_so_instead_of_looking_cancelled() {
        let (mut cx, handle, dir) = ui("picker-empty");

        handle
            .update(&mut cx, |view, _window, cx| view.pick_and_import(cx))
            .unwrap();
        cx.simulate_path_prompt_response(|_| Some(Vec::new()));
        cx.run_until_parked();

        handle
            .update(&mut cx, |view, _window, _cx| {
                assert!(view.materials.is_empty(), "nothing to import");
                assert!(
                    view.status.contains("没有返回可用路径"),
                    "the empty pick needs its own explanation, got {:?}",
                    view.status
                );
            })
            .unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Materials imported before line geometry existed cannot be highlighted, and
    /// the reader says why instead of jumping silently.
    #[test]
    fn a_hit_without_line_geometry_says_so_instead_of_pretending() {
        let (mut cx, handle, dir) = ui("hit-no-geometry");

        handle
            .update(&mut cx, |view, window, cx| {
                let store = view.material.store_arc();
                let (material, version) = store
                    .create_material(
                        "mat-old",
                        "旧材料",
                        "pdf",
                        ueberneon_storage::store::MaterialVersionInput {
                            original_path: "materials/originals/mat-old/original.pdf",
                            file_name: "old.pdf",
                            mime_type: Some("application/pdf"),
                            file_size: 1,
                            sha256: "old",
                        },
                    )
                    .unwrap();
                let run_id = store
                    .start_processing_run(&version.id, "test", None)
                    .unwrap();
                // A page-level locator with no lines: exactly what the old
                // importer wrote.
                store
                    .add_block(
                        &run_id,
                        "page",
                        Some("特征值 是线性代数里的概念"),
                        &serde_json::to_string(&ueberneon_material::SourceLocator::pdf_page(1))
                            .unwrap(),
                        0,
                    )
                    .unwrap();
                store
                    .finish_processing_run(
                        &run_id,
                        ueberneon_domain::ProcessingStatus::Completed,
                        None,
                    )
                    .unwrap();
                view.reload_materials(cx);
                view.current_material = Some(index_of(view, &material.id));

                view.material_search
                    .update(cx, |state, cx| state.set_value("特征值", window, cx));
                view.run_material_search(cx);
                assert!(!view.hits.is_empty());

                view.jump_to_hit(0, cx);
                assert!(
                    view.hit_highlight.is_none(),
                    "no geometry, no bands — do not invent them"
                );
                assert!(
                    view.status.contains("行级位置"),
                    "the reader must explain the missing highlight: {}",
                    view.status
                );
            })
            .unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 提案中心的三栏（列表 / 详情 / 依据）都要能画出来，选中项驱动详情。
    ///
    /// 旧视图没有任何渲染测试：`CenterPane::Proposals` 只改字段，页面根本画不到。
    #[test]
    fn proposal_center_renders_three_columns_and_headers() {
        let (mut cx, handle, dir) = ui("proposal-center");

        let proposal_id = handle
            .update(&mut cx, |view, window, cx| {
                view.new_concept
                    .update(cx, |state, cx| state.set_value("特征值", window, cx));
                view.create_concept(window, cx);
                let page = view.rows[0].page.clone().unwrap();
                let id = view
                    .material
                    .store_arc()
                    .create_proposal(
                        "deepen_concept",
                        Some(&page.id),
                        &serde_json::json!({
                            "body": "# 特征值\n\nAgent 写的定义\n",
                            "reason": "Level 3 深度整理",
                            "open_questions": ["特征值的几何意义"],
                        }),
                        Some(page.version),
                        "Level 3 深度整理",
                    )
                    .unwrap();

                view.reload_proposals(cx);
                view.go_to(WorkspacePage::Proposals, window, cx);
                assert_eq!(view.page, WorkspacePage::Proposals, "路由切到提案中心");
                assert_eq!(view.proposals.len(), 1);
                assert_eq!(
                    view.open_proposal.as_deref(),
                    Some(id.as_str()),
                    "详情默认落在第一条待审提案上，而不是空白详情区"
                );
                assert!(!view.proposal_context, "依据栏默认收起，把宽度留给 diff");
                id
            })
            .unwrap();

        paint(handle, &mut cx);

        handle
            .update(&mut cx, |view, _, cx| {
                assert!(
                    view.proposal_diffs.contains_key(&proposal_id),
                    "待审提案要有 diff 才能在详情里显示改动"
                );
                view.proposal_context = true;
                cx.notify();
            })
            .unwrap();
        paint(handle, &mut cx);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 四种状态都要能看到、计数，且选中项跟着筛选走。
    ///
    /// 旧视图只渲染 pending 与 applied：被拒绝的、因页面改动而失效的提案
    /// 在数据库里、在内存里，就是不在屏幕上。
    #[test]
    fn proposal_center_lists_every_status_with_counts() {
        let (mut cx, handle, dir) = ui("proposal-filters");

        handle
            .update(&mut cx, |view, window, cx| {
                view.new_concept
                    .update(cx, |state, cx| state.set_value("特征值", window, cx));
                view.create_concept(window, cx);
                let page = view.rows[0].page.clone().unwrap();
                let store = view.material.store_arc();

                // 已应用：基于当前版本 → 应用成功，页面升到 v2。
                let applied = store
                    .create_proposal(
                        "deepen_concept",
                        Some(&page.id),
                        &serde_json::json!({"body": "# 特征值\n\n已应用的正文\n"}),
                        Some(page.version),
                        "r",
                    )
                    .unwrap();
                store.apply_proposal(&applied).unwrap();
                let now = store.get_page(&page.id).unwrap().unwrap().version;

                let pending = store
                    .create_proposal(
                        "deepen_concept",
                        Some(&page.id),
                        &serde_json::json!({
                            "body": "# 特征值\n\n待审正文\n",
                            "reason": "Level 3",
                        }),
                        Some(now),
                        "r",
                    )
                    .unwrap();
                let rejected = store
                    .create_proposal(
                        "deepen_concept",
                        Some(&page.id),
                        &serde_json::json!({"body": "# 特征值\n\n被拒正文\n"}),
                        Some(now),
                        "r",
                    )
                    .unwrap();
                store.reject_proposal(&rejected).unwrap();

                // 冲突：基于旧版本生成，应用时 `is_stale` 会把它标成 conflict。
                let conflict = store
                    .create_proposal(
                        "deepen_concept",
                        Some(&page.id),
                        &serde_json::json!({"body": "# 特征值\n\n过期正文\n"}),
                        Some(1),
                        "r",
                    )
                    .unwrap();
                assert!(store.apply_proposal(&conflict).is_err(), "过期提案拒绝应用");

                view.reload_proposals(cx);
                view.go_to(WorkspacePage::Proposals, window, cx);
                assert_eq!(view.proposals.len(), 4, "四种状态都在列表里");

                let count = |sub: ProposalSub| {
                    view.proposals
                        .iter()
                        .filter(|row| sub.matches(row.status))
                        .count()
                };
                for sub in ProposalSub::ALL {
                    assert_eq!(count(sub), 1, "{} 应恰好一条", sub.label());
                }

                assert_eq!(view.proposal_sub, ProposalSub::Pending, "默认看在待审");
                assert_eq!(
                    view.open_proposal.as_deref(),
                    Some(pending.as_str()),
                    "选中项必须落在当前筛选里"
                );

                view.proposal_sub = ProposalSub::Applied;
                view.ensure_proposal_selection();
                assert_eq!(view.open_proposal.as_deref(), Some(applied.as_str()));

                view.proposal_sub = ProposalSub::Conflict;
                view.ensure_proposal_selection();
                assert_eq!(view.open_proposal.as_deref(), Some(conflict.as_str()));
                let row = view.proposals.iter().find(|r| r.id == conflict).unwrap();
                assert_eq!(row.status, ProposalStatus::Conflict);
                assert!(
                    row.error.as_deref().unwrap_or("").contains("页面已更新"),
                    "冲突原因要留在行上：{:?}",
                    row.error
                );
            })
            .unwrap();

        // 四个页签都要能画，展开依据栏也要能画。
        for sub in ProposalSub::ALL {
            handle
                .update(&mut cx, |view, _, cx| {
                    view.proposal_sub = sub;
                    view.proposal_context = true;
                    view.ensure_proposal_selection();
                    cx.notify();
                })
                .unwrap();
            paint(handle, &mut cx);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 提案里记的原文依据要能跳回去。不能核对的「依据」只是一个数字。
    #[test]
    fn evidence_in_a_proposal_opens_the_material_page() {
        let (mut cx, handle, dir) = ui("proposal-evidence");

        handle
            .update(&mut cx, |view, _, cx| {
                view.import_file(PathBuf::from(SAMPLE_PDF), cx)
            })
            .unwrap();
        cx.run_until_parked();

        handle
            .update(&mut cx, |view, window, cx| {
                assert_eq!(view.materials.len(), 1, "样本 PDF 导入完成");
                let material_id = view.materials[0].material.id.clone();

                view.new_concept
                    .update(cx, |state, cx| state.set_value("特征值", window, cx));
                view.create_concept(window, cx);
                let page = view.rows[0].page.clone().unwrap();

                view.material
                    .store_arc()
                    .create_proposal(
                        "deepen_concept",
                        Some(&page.id),
                        &serde_json::json!({
                            "body": "# 特征值\n\nAgent 写的定义\n",
                            "evidence": [{
                                "material_id": material_id,
                                "page": 2,
                                "section": "第一章",
                            }],
                        }),
                        Some(page.version),
                        "Level 3 深度整理",
                    )
                    .unwrap();

                view.reload_proposals(cx);
                view.go_to(WorkspacePage::Proposals, window, cx);
                view.proposal_context = true;

                // 依据条目从 payload 解析出来，材料标题在本地库里能解析到。
                let row = &view.proposals[0];
                assert_eq!(
                    row.payload["evidence"][0]["material_id"],
                    serde_json::json!(material_id)
                );

                // 点依据 → 打开材料并落到那一页。样本 PDF 只有一页，所以这里
                // 只能验证「跳进去了、页码被夹在有效范围内」；页码从 1 起换算
                // 成从 0 起的索引由 `open_material_at` 负责。
                view.open_evidence(&material_id, 1, cx);
                // 阅读在主窗口之外：证据跳转落在阅读窗口的第一页。
                let reader = view.reader_window.expect("证据跳转要在阅读窗口打开材料");
                reader
                    .update(cx, |rv, _window, _cx| {
                        assert_eq!(
                            rv.materials
                                .get(rv.current_material.expect("要选中那份材料"))
                                .map(|m| m.material.id.clone()),
                            Some(material_id.clone())
                        );
                        assert_eq!(rv.tabs.len(), 1, "同一份材料只开一个页签");
                    })
                    .unwrap();
                assert!(
                    view.materials[0].pages == 1,
                    "样本 PDF 单页，所以越界页码会被夹回 0：{}",
                    view.materials[0].pages
                );

                // 关联页面把用户送回它改的那一页 Wiki。
                view.go_to(WorkspacePage::Proposals, window, cx);
                view.open_proposal_page(&page.id, window, cx);
                assert_eq!(view.page, WorkspacePage::Knowledge);
                assert_eq!(
                    view.rows[view.selected.unwrap()]
                        .page
                        .as_ref()
                        .map(|p| p.id.clone()),
                    Some(page.id.clone())
                );
            })
            .unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 推导要能看到步骤级结论：段级「部分验证」不告诉用户哪一步没验证过。
    #[test]
    fn derivation_steps_expand_to_step_level_verdicts() {
        let (mut cx, handle, dir) = ui("proposal-steps");

        handle
            .update(&mut cx, |view, window, cx| {
                view.new_concept
                    .update(cx, |state, cx| state.set_value("特征值", window, cx));
                view.create_concept(window, cx);
                let page = view.rows[0].page.clone().unwrap();

                view.material
                    .store_arc()
                    .create_proposal(
                        "deepen_concept",
                        Some(&page.id),
                        &serde_json::json!({
                            "body": "# 特征值\n\nAgent 写的定义\n",
                            "derivations": [{
                                "premises": ["A 可逆"],
                                "conclusion": "det(A) ≠ 0",
                                "verification_status": "partially_verified",
                                "verification_summary": "2 步中 1 步通过符号验证",
                                "steps": [
                                    {
                                        "statement": "det(A) = det(A)",
                                        "rule": "恒等式",
                                        "verdict": "verified",
                                        "verdict_detail": "两边化简后相等",
                                    },
                                    {
                                        "statement": "det(A) = 1",
                                        "rule": "无",
                                        "verdict": "rejected",
                                        "verdict_detail": "反例 A = 2I",
                                    }
                                ]
                            }],
                            "misconceptions": ["把特征值当成向量"],
                            "conflicts": ["两本教材对可对角化的前提说法不同"],
                            "open_questions": ["特征值的几何意义"],
                        }),
                        Some(page.version),
                        "Level 3",
                    )
                    .unwrap();

                view.reload_proposals(cx);
                view.go_to(WorkspacePage::Proposals, window, cx);

                let row = &view.proposals[0];
                let steps = super::pages::proposals::derivations(row);
                assert_eq!(steps.len(), 1);
                assert_eq!(steps[0].status, "partially_verified");
                assert_eq!(steps[0].premises, vec!["A 可逆".to_string()]);
                assert_eq!(steps[0].conclusion, "det(A) ≠ 0");
                assert_eq!(steps[0].steps.len(), 2, "步骤级结论要在");
                assert_eq!(steps[0].steps[0].verdict.as_deref(), Some("verified"));
                assert_eq!(steps[0].steps[1].verdict.as_deref(), Some("rejected"));
                assert_eq!(steps[0].steps[1].detail, "反例 A = 2I");

                assert_eq!(
                    super::pages::proposals::string_list(&row.payload, "open_questions"),
                    vec!["特征值的几何意义".to_string()],
                    "待确认问题是条目，不是数字"
                );
                assert_eq!(
                    super::pages::proposals::string_list(&row.payload, "misconceptions").len(),
                    1
                );
                assert_eq!(
                    super::pages::proposals::string_list(&row.payload, "conflicts").len(),
                    1
                );

                // 展开/收起是独立开关，键按提案隔离。
                let key = format!("{}#0", row.id);
                assert!(!view.proposal_steps.contains(&key), "默认收起");
                view.proposal_steps.insert(key.clone());
            })
            .unwrap();

        paint(handle, &mut cx);

        handle
            .update(&mut cx, |view, _, cx| {
                view.proposal_steps.clear();
                cx.notify();
            })
            .unwrap();
        paint(handle, &mut cx);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 提案中心的筛选页签与依据栏状态要跨重启保留：审核过程常常隔一会儿
    /// 继续，每次重开都回到「待审」等于让人重新定位自己看到哪儿。
    #[test]
    fn proposal_filter_survives_a_new_window() {
        let (mut cx, handle, dir) = ui("proposal-tabs");

        handle
            .update(&mut cx, |view, window, cx| {
                view.new_concept
                    .update(cx, |state, cx| state.set_value("特征值", window, cx));
                view.create_concept(window, cx);
                let page = view.rows[0].page.clone().unwrap();
                let store = view.material.store_arc();
                let rejected = store
                    .create_proposal(
                        "deepen_concept",
                        Some(&page.id),
                        &serde_json::json!({"body": "# 特征值\n\n被拒正文\n"}),
                        Some(page.version),
                        "r",
                    )
                    .unwrap();
                store.reject_proposal(&rejected).unwrap();

                view.reload_proposals(cx);
                view.go_to(WorkspacePage::Proposals, window, cx);
                assert_eq!(view.proposal_sub, ProposalSub::Pending);
                assert!(!view.proposal_context, "默认收起，把宽度留给 diff");

                view.proposal_sub = ProposalSub::Rejected;
                view.proposal_context = true;
                view.persist_ui(cx);
            })
            .unwrap();

        let prefs = prefs::load(dir.to_str().unwrap());
        assert!(prefs.proposal_context, "依据栏展开状态要写进偏好");
        let proposal_tab = prefs
            .tabs
            .iter()
            .find(|t| t.kind == "proposals")
            .expect("提案页签要落盘");
        assert_eq!(
            proposal_tab.sub.as_deref(),
            Some("rejected"),
            "提案标签记住自己的筛选"
        );

        let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
        let services = Services::at(ws, None).unwrap();
        let reopened = cx.add_window(|window, cx| WorkspaceView::new(services, window, cx));
        reopened
            .update(&mut cx, |view, window, cx| {
                let ix = view
                    .tabs
                    .iter()
                    .position(|t| matches!(t.kind, TabKind::Proposals))
                    .expect("提案页签应当被恢复");
                view.activate_tab(ix, window, cx);
                assert_eq!(view.page, WorkspacePage::Proposals);
                assert_eq!(view.proposal_sub, ProposalSub::Rejected, "筛选跨重启保留");
                assert!(view.proposal_context, "依据栏状态跨重启保留");
                assert_eq!(
                    view.open_proposal.as_deref(),
                    Some(view.proposals[0].id.as_str()),
                    "选中项落在该筛选的第一条上"
                );
                cx.notify();
            })
            .unwrap();

        paint(reopened, &mut cx);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The proposal card must show *what changes*, and an applied proposal must
    /// be undoable from the same list.
    #[test]
    fn proposals_show_a_diff_and_can_be_undone() {
        let (mut cx, handle, dir) = ui("undo");

        let (page_id, proposal_id) = handle
            .update(&mut cx, |view, window, cx| {
                view.new_concept
                    .update(cx, |state, cx| state.set_value("特征值", window, cx));
                view.create_concept(window, cx);
                let page = view.rows[0].page.clone().unwrap();
                view.editor.update(cx, |state, cx| {
                    state.set_value("# 特征值\n\n手写的第一段\n", window, cx)
                });
                view.save_page(cx);

                let store = view.material.store_arc();
                let id = store
                    .create_proposal(
                        "deepen_concept",
                        Some(&page.id),
                        &serde_json::json!({
                            "body": "# 特征值\n\nAgent 写的定义\n\n新的推导\n",
                            "reason": "Level 3",
                        }),
                        Some(2),
                        "Level 3 深度整理",
                    )
                    .unwrap();

                view.reload_proposals(cx);
                view.open_proposal = Some(id.clone());
                view.go_to(WorkspacePage::Proposals, window, cx);

                // The diff is computed against the *current* page body.
                let (added, removed) = {
                    let diff = view
                        .proposal_diffs
                        .get(&id)
                        .expect("a pending proposal gets a diff");
                    ueberneon_knowledge::diff::summary(diff)
                };
                assert_eq!(added, 3, "two new lines + the separator stays");
                assert_eq!(removed, 1, "the handwritten paragraph is replaced");
                assert_eq!(view.proposals.len(), 1);
                (page.id, id)
            })
            .unwrap();

        // The diff card must also *paint*: colours, monospace rows and collapse
        // markers are layout, not just data.
        paint(handle, &mut cx);

        handle
            .update(&mut cx, |view, window, cx| {
                let store = view.material.store_arc();
                let ix = view
                    .proposals
                    .iter()
                    .position(|row| row.id == proposal_id)
                    .expect("the proposal is in the list");

                view.apply_proposal(ix, window, cx);
                assert_eq!(
                    view.proposals[ix].status,
                    ProposalStatus::Applied,
                    "the row must reflect the apply"
                );
                let page_now = store.get_page(&page_id).unwrap().unwrap();
                assert!(
                    store
                        .page_body(&page_now)
                        .unwrap()
                        .contains("Agent 写的定义")
                );

                view.undo_proposal(ix, window, cx);
                assert_eq!(
                    view.proposals[ix].status,
                    ProposalStatus::Reverted,
                    "the row must reflect the undo"
                );
                let page_after = store.get_page(&page_id).unwrap().unwrap();
                let body = store.page_body(&page_after).unwrap();
                assert!(body.contains("手写的第一段"), "body restored: {body:?}");
                assert!(!body.contains("Agent 写的定义"));
                // v1 create → v2 hand-written save → v3 apply → v4 undo.
                assert_eq!(page_after.version, 4, "undo moves forward");
                assert!(
                    view.status.contains("已撤销"),
                    "status bar must say what happened: {}",
                    view.status
                );
                // The undone page is the selected one, so the editor must show
                // the restored body rather than the agent's text.
                assert!(view.editor.read(cx).value().contains("手写的第一段"));
            })
            .unwrap();

        paint(handle, &mut cx);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Formulas are typeset into images; whatever cannot be typeset keeps its
    /// LaTeX source instead of disappearing.
    #[test]
    fn formulas_become_images_and_failures_keep_their_source() {
        let (mut cx, handle, dir) = ui("math");
        let body = r"# 特征值

有 $\lambda$ 与 $$\frac{a}{b}$$ 两个公式，还有 $\notacommand{x}$ 这个坏公式。";

        // Noop renderer: the degradation path, deterministic on any machine.
        handle
            .update(&mut cx, |view, window, cx| {
                view.new_concept
                    .update(cx, |state, cx| state.set_value("特征值", window, cx));
                view.create_concept(window, cx);
                view.editor
                    .update(cx, |state, cx| state.set_value(body, window, cx));
                view.math = Arc::new(std::sync::Mutex::new(
                    Box::new(ueberneon_math::NoopMath) as Box<dyn MathRenderer>
                ));
                view.page_render = None;
                view.set_page_mode(PageMode::Read, cx);
                view.ensure_page_render(cx);

                let render = view.page_render.as_ref().expect("preview is prepared");
                assert_eq!(render.formulas, 3, "the scan must find all three");
                assert_eq!(render.rendered, 0);
                assert!(render.images.is_empty());
                assert!(
                    render.markdown.contains(r"$\lambda$"),
                    "unrendered formulas stay as written: {}",
                    render.markdown
                );
                assert!(render.markdown.contains(r"$$\frac{a}{b}$$"));
            })
            .unwrap();

        if !ueberneon_math::MathjaxRenderer::module_present(&math_module_root()) {
            eprintln!("跳过 MathJax 部分：未安装（scripts/setup-math.sh）");
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }

        let images = handle
            .update(&mut cx, |view, _window, cx| {
                let renderer = ueberneon_math::MathjaxRenderer::install(
                    &dir.join(".app").join("math"),
                    &math_module_root(),
                    "node",
                )
                .expect("sidecar script is writable");
                view.math = Arc::new(std::sync::Mutex::new(
                    Box::new(renderer) as Box<dyn MathRenderer>
                ));
                view.page_render = None;
                view.ensure_page_render(cx);

                let render = view.page_render.as_ref().expect("preview is prepared");
                assert_eq!(render.formulas, 3);
                assert_eq!(
                    render.rendered, 2,
                    "the broken formula must not count as rendered"
                );
                assert_eq!(render.images.len(), 2, "one image per rendered formula");
                assert_eq!(
                    render.markdown.matches("![](math://").count(),
                    2,
                    "{}",
                    render.markdown
                );
                assert!(
                    render.markdown.contains(r"$\notacommand{x}$"),
                    "the broken formula falls back to source: {}",
                    render.markdown
                );
                for image in render.images.values() {
                    assert!(image.bytes.starts_with(b"<svg"), "images are SVG");
                    assert_eq!(image.format, gpui::ImageFormat::Svg);
                }
                render.images.values().cloned().collect::<Vec<_>>()
            })
            .unwrap();
        let images: Vec<Arc<gpui::Image>> = images;
        for image in images {
            // The images are meaningless unless GPUI's own SVG renderer can
            // rasterize them: `currentColor`, `ex` units and `xlink:href`
            // are exactly the things that compile-and-then-show-nothing.
            let rendered = image
                .to_image_data(cx.update(|app| app.svg_renderer()))
                .expect("公式 SVG 必须能被 GPUI 栅格化");
            let size = rendered.size(0);
            assert!(
                size.width.0 > 0 && size.height.0 > 0,
                "rasterized formula must have area: {size:?}"
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Rendering the read view must actually paint, not just compile.
    ///
    /// `TextView::markdown` depends on the app-level text-view defaults that
    /// `gpui_kit::init` installs; missing them is the kind of wiring that type
    /// checks and then panics on the first frame.
    #[test]
    fn read_and_edit_views_both_paint() {
        let (mut cx, handle, dir) = ui("paint");

        handle
            .update(&mut cx, |view, window, cx| {
                view.new_concept
                    .update(cx, |state, cx| state.set_value("特征值", window, cx));
                view.create_concept(window, cx);
                view.editor.update(cx, |state, cx| {
                    state.set_value(
                        "# 特征值\n\n> 由 Agent 生成，尚未验证\n\n有 $\\lambda$ 与 $$\\det(A-\\lambda I)=0$$。\n\n| 项 | 值 |\n|---|---|\n| a | 1 |\n\n```\nAv = λv\n```\n",
                        window,
                        cx,
                    )
                });
            })
            .unwrap();

        // Edit mode paints the raw editor.
        paint(handle, &mut cx);

        handle
            .update(&mut cx, |view, _window, cx| {
                view.set_page_mode(PageMode::Read, cx)
            })
            .unwrap();

        // Read mode paints parsed Markdown (heading, quote, table, code block).
        paint(handle, &mut cx);

        // An empty page paints the hint instead of an empty renderer.
        handle
            .update(&mut cx, |view, window, cx| {
                view.editor
                    .update(cx, |state, cx| state.set_value("", window, cx));
            })
            .unwrap();
        paint(handle, &mut cx);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `save_page` writes the body through the service and bumps the version the
    /// row shows — the two must not drift.
    #[test]
    fn saving_the_editor_bumps_the_page_version() {
        let (mut cx, handle, dir) = ui("save");

        handle
            .update(&mut cx, |view, window, cx| {
                view.new_concept
                    .update(cx, |state, cx| state.set_value("特征值", window, cx));
                view.create_concept(window, cx);
                assert_eq!(view.rows.len(), 1, "concept should be created");
                assert_eq!(view.rows[0].page.as_ref().map(|p| p.version), Some(1));

                view.editor.update(cx, |state, cx| {
                    state.set_value("# 特征值\n\n新内容", window, cx)
                });
                view.dirty = true;
                view.save_page(cx);

                assert!(!view.dirty, "a successful save clears the dirty flag");
                assert_eq!(
                    view.rows[0].page.as_ref().map(|p| p.version),
                    Some(2),
                    "the row must show the version the store produced"
                );
                let page = view.rows[0].page.clone().unwrap();
                assert!(
                    view.knowledge
                        .get_page_content(&page.id)
                        .unwrap()
                        .contains("新内容")
                );
            })
            .unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }
}
