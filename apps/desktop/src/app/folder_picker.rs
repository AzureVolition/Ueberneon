//! 项目与材料共用路径选择器。项目只选文件夹并校验嵌套，材料只选单份 PDF。
//! 两种模式共用收藏、面包屑、目录导航与确认栏。
//! 视觉（2026-12-10 原型定稿）：背景是纯色（`sky` 页面 / `canvas` 面板），
//! 霓虹只给主按钮与选中标记，焦点是星光蓝，冲突用暖色。

use std::path::{Path, PathBuf};

use gpui_kit::base::Disableable as _;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, button::Button, button::ButtonVariants as _,
    h_flex, input::Input, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{WorkspaceView, theme::DesignTokens as _};

/// 选中的路径交给谁。加一种用法就在这里加一个变体。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum PickerTarget {
    /// 「新建项目」对话框的「真实目录」。
    ProjectRoot,
    /// 选中一份 PDF 后直接导入。
    ImportPath,
}

/// 当前目录的一行。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app) struct DirEntry {
    pub name: String,
    pub is_file: bool,
    bytes: Option<u64>,
    /// 里面还有没有子文件夹（只为了显示「N 个文件夹 / 空」）。
    pub has_children: bool,
}

/// 这个目录为什么不能当项目。`None` 之外的三态对应三种不同的理由。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app) enum Blocked {
    /// 它已经是一个项目。
    IsProject(String),
    /// 它在某个项目里面。
    Inside(String),
    /// 它里面已经有项目（会把项目包进来）。
    Contains(String),
}

impl Blocked {
    pub fn label(&self) -> &'static str {
        match self {
            Blocked::IsProject(_) => "已登记",
            Blocked::Inside(_) | Blocked::Contains(_) => "在项目里",
        }
    }

    pub fn why(&self) -> String {
        match self {
            Blocked::IsProject(name) => format!("「{name}」已经是一个项目了，换一个文件夹"),
            Blocked::Inside(name) => format!("它在项目「{name}」里面，项目不能嵌套"),
            Blocked::Contains(name) => format!("它里面已经有项目「{name}」，项目不能嵌套"),
        }
    }

    pub fn is_warning(&self) -> bool {
        !matches!(self, Blocked::IsProject(_))
    }
}

/// 目录选择器的状态。纯数据 + 文件系统操作，能单独测。
#[derive(Clone, Debug)]
pub(in crate::app) struct FolderPicker {
    pub target: PickerTarget,
    pub cwd: PathBuf,
    pub entries: Vec<DirEntry>,
    pub selected: Option<PathBuf>,
    /// 底栏那行提示（点错、路径不存在…）。
    pub notice: Option<String>,
    /// 「新建文件夹」输入框开着。
    pub naming: bool,
    history: Vec<PathBuf>,
    position: usize,
    query: String,
    cursor: Option<PathBuf>,
}

impl FolderPicker {
    pub fn open(target: PickerTarget, start: Option<PathBuf>) -> Self {
        let cwd = start
            .filter(|path| path.is_dir())
            .or_else(home_dir)
            .unwrap_or_else(|| PathBuf::from("/"));
        let mut picker = Self {
            target,
            history: vec![cwd.clone()],
            position: 0,
            query: String::new(),
            cursor: None,
            cwd,
            entries: Vec::new(),
            selected: None,
            notice: None,
            naming: false,
        };
        picker.refresh();
        picker
    }

    fn filter(&mut self, query: &str) {
        self.query = query.trim().to_lowercase();
        self.cursor = None;
        self.selected = None;
        self.notice = None;
    }

    fn visible(&self) -> impl Iterator<Item = &DirEntry> {
        self.entries.iter().filter(|entry| {
            self.query.is_empty() || entry.name.to_lowercase().contains(&self.query)
        })
    }

    fn refresh(&mut self) {
        let cwd = self.cwd.clone();
        self.load(&cwd);
    }

    // 读成功才提交路径和历史位置，失效的历史项不能把用户困在空列表。
    fn load(&mut self, dir: &Path) -> bool {
        match read_entries(dir, self.target) {
            Ok(entries) => {
                self.cwd = dir.to_owned();
                self.entries = entries;
                self.filter("");
                self.naming = false;
                true
            }
            Err(error) => {
                self.notice = Some(format!("无法读取 {}：{error}", shorten(dir)));
                false
            }
        }
    }

    pub fn enter(&mut self, dir: &Path) {
        if self.load(dir) && self.history[self.position] != dir {
            self.history.truncate(self.position + 1);
            self.history.push(dir.to_owned());
            self.position += 1;
        }
    }

    fn travel(&mut self, delta: isize) {
        let Some(index) = self.position.checked_add_signed(delta) else {
            return;
        };
        if let Some(dir) = self.history.get(index).cloned()
            && self.load(&dir)
        {
            self.position = index;
        }
    }

    pub fn up(&mut self) {
        if let Some(parent) = self.cwd.parent() {
            let parent = parent.to_path_buf();
            self.enter(&parent);
        }
    }

    /// 在当前位置建一个文件夹并选中它。重名就加序号。
    pub fn new_folder(&mut self, name: &str) -> std::io::Result<PathBuf> {
        let name = sanitize_name(name);
        let mut candidate = name.clone();
        let mut index = 2;
        while self.cwd.join(&candidate).exists() {
            candidate = format!("{name} {index}");
            index += 1;
        }
        let path = self.cwd.join(&candidate);
        std::fs::create_dir(&path)?;
        self.refresh();
        self.selected = Some(path.clone());
        Ok(path)
    }
}

fn is_pdf(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
        && path.is_file()
}

fn read_entries(dir: &Path, target: PickerTarget) -> std::io::Result<Vec<DirEntry>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let is_file = !path.is_dir();
        if is_file && (target != PickerTarget::ImportPath || !is_pdf(&path)) {
            continue;
        }
        let has_children = target == PickerTarget::ProjectRoot
            && std::fs::read_dir(&path).is_ok_and(|children| {
                children.flatten().any(|child| {
                    child.path().is_dir() && !child.file_name().to_string_lossy().starts_with('.')
                })
            });
        out.push(DirEntry {
            name,
            is_file,
            bytes: if is_file {
                path.metadata().ok().map(|m| m.len())
            } else {
                None
            },
            has_children,
        });
    }
    out.sort_by_cached_key(|entry| (entry.is_file, entry.name.to_lowercase()));
    Ok(out)
}

/// 这个目录为什么不能当项目；`None` = 能选。
///
/// 规则来自 `Store::project_root_problem`（创建时强制执行的那一份），
/// 这里只把它翻译成选择器认识的三态，**不重复写规则**。
pub(in crate::app) fn blocked(path: &Path, view: &WorkspaceView) -> Option<Blocked> {
    let problem = view
        .material
        .store()
        .project_root_problem(path)
        .ok()
        .flatten()?;
    let projects = view.projects.iter();
    if let Some(project) = projects
        .clone()
        .find(|p| p.root_path == path.display().to_string())
    {
        return Some(Blocked::IsProject(project.name.clone()));
    }
    if let Some(project) = projects.clone().find(|p| path.starts_with(&p.root_path)) {
        return Some(Blocked::Inside(project.name.clone()));
    }
    // 剩下的只能是"包进来"或"工作区"，后者不当项目选择器处理（页面外面就别选了）。
    for project in projects {
        if Path::new(&project.root_path).starts_with(path) {
            return Some(Blocked::Contains(project.name.clone()));
        }
    }
    let _ = problem;
    None
}

fn sanitize_name(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .map(|ch| {
            if ch == '/' || ch == '\\' || ch.is_control() {
                '-'
            } else {
                ch
            }
        })
        .collect();
    let cleaned = cleaned.trim().to_string();
    if cleaned.is_empty() {
        "新建文件夹".to_string()
    } else {
        cleaned
    }
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// 把绝对路径缩成 `~` 开头的写法（只用于显示）。
pub(in crate::app) fn shorten(path: &Path) -> String {
    match home_dir() {
        Some(home) => {
            let text = path.to_string_lossy().to_string();
            let home_text = home.to_string_lossy().to_string();
            if text == home_text {
                "~".to_string()
            } else if let Some(rest) = text.strip_prefix(&format!("{home_text}/")) {
                format!("~/{rest}")
            } else {
                text
            }
        }
        None => path.to_string_lossy().to_string(),
    }
}

impl WorkspaceView {
    pub(in crate::app) fn open_picker(
        &mut self,
        target: PickerTarget,
        start: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.picker = Some(FolderPicker::open(target, start));
        self.picker_name
            .update(cx, |state, cx| state.set_value("", window, cx));
        cx.notify();
    }

    pub(in crate::app) fn picker_enter(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        if let Some(picker) = self.picker.as_mut() {
            picker.enter(&dir);
        }
        cx.notify();
    }

    pub(in crate::app) fn picker_up(&mut self, cx: &mut Context<Self>) {
        if let Some(picker) = self.picker.as_mut() {
            picker.up();
        }
        cx.notify();
    }

    pub(in crate::app) fn picker_select(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(target) = self.picker.as_ref().map(|picker| picker.target) else {
            return;
        };
        let problem = match target {
            PickerTarget::ProjectRoot if !path.is_dir() => Some("请选择有效的文件夹".into()),
            PickerTarget::ProjectRoot => blocked(&path, self).map(|reason| reason.why()),
            PickerTarget::ImportPath if !is_pdf(&path) => Some("请选择有效的 PDF 文件".into()),
            PickerTarget::ImportPath => None,
        };
        if let Some(picker) = self.picker.as_mut() {
            picker.selected = problem.is_none().then_some(path);
            picker.notice = problem;
        }
        cx.notify();
    }

    /// 确认：把选中的路径交给 `target` 指定的地方。
    pub(in crate::app) fn picker_choose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self.picker.as_ref() else {
            return;
        };
        let Some(path) = picker.selected.clone() else {
            return;
        };
        let target = picker.target;
        // 选择与确认之间文件可能被移动，项目也可能发生变化。
        self.picker_select(path.clone(), cx);
        if self.picker.as_ref().is_none_or(|p| p.selected.is_none()) {
            return;
        }
        self.picker = None;
        match target {
            PickerTarget::ProjectRoot => {
                let text = path.to_string_lossy().to_string();
                self.project_root
                    .update(cx, |state, cx| state.set_value(&text, window, cx));
            }
            PickerTarget::ImportPath => self.import_file(path, cx),
        }
        cx.notify();
    }

    pub(in crate::app) fn picker_close(&mut self, cx: &mut Context<Self>) {
        self.picker = None;
        cx.notify();
    }

    /// 「新建文件夹」：建完立刻选中（名字已经在输入框里确认过）。
    pub(in crate::app) fn picker_new_folder(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self.picker_name.read(cx).value().trim().to_string();
        let Some(picker) = self.picker.as_mut() else {
            return;
        };
        match picker.new_folder(&name) {
            Ok(path) => {
                picker.naming = false;
                picker.selected = Some(path);
            }
            Err(error) => picker.notice = Some(format!("建文件夹失败：{error}")),
        }
        self.picker_name
            .update(cx, |state, cx| state.set_value("", window, cx));
        cx.notify();
    }
}

/// 画出来。盖在窗口根上，和导入对话框同一套外壳（两层都 `.occlude()`）。
pub(in crate::app) fn render(
    view: &mut WorkspaceView,
    _window: &mut Window,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let Some(picker) = view.picker.as_ref() else {
        return div().into_any_element();
    };
    let theme = cx.theme().clone();
    let cwd = picker.cwd.clone();
    let selected = picker.selected.clone();
    let notice = picker.notice.clone();
    let naming = picker.naming;
    let importing = picker.target == PickerTarget::ImportPath;

    // 面包屑：`~` 之后逐级。在 HOME 里面时**从 `~` 开始**，不再显示 /Users。
    let crumbs = crumbs_for(&cwd);

    let rows: Vec<AnyElement> = picker
        .visible()
        .map(|entry| {
            let path = cwd.join(&entry.name);
            let is_file = entry.is_file;
            let blocked_here = if importing {
                None
            } else {
                blocked(&path, view)
            };
            let is_selected = selected.as_deref() == Some(path.as_path());
            let name = entry.name.clone();
            let meta = if is_file {
                "PDF"
            } else if importing {
                "文件夹"
            } else if entry.has_children {
                "有子文件夹"
            } else {
                "空"
            };
            let row_path = path.clone();
            h_flex()
                .id(SharedString::from(format!("picker-row-{name}")))
                .debug_selector({
                    let name = name.clone();
                    move || format!("picker-row-{name}")
                })
                .h(px(30.))
                .flex_none()
                .px_2p5()
                .gap_2p5()
                .rounded(px(7.))
                .cursor_pointer()
                .when(is_selected, |this| this.bg(theme.muted))
                .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                    let path = row_path.clone();
                    // 双击**一律进目录**：它是不是能选（当项目）跟"能不能进去看看"是两件事。
                    // 父目录里有项目，正是要进去挑别的子目录的入口。
                    if !is_file && (importing || event.click_count() >= 2) {
                        this.picker_enter(path, cx);
                    } else {
                        this.picker_select(path, cx);
                    }
                }))
                .child(
                    svg()
                        .path(if is_file {
                            "icons/materials.svg"
                        } else {
                            "icons/folder.svg"
                        })
                        .size(px(15.))
                        .text_color(if blocked_here.is_some() {
                            theme.text_muted()
                        } else if is_selected {
                            theme.accent
                        } else {
                            theme.text_muted()
                        }),
                )
                .child(
                    div()
                        .min_w(px(0.))
                        .truncate()
                        .text_xs()
                        .text_color(if blocked_here.is_some() {
                            theme.text_muted()
                        } else if is_selected {
                            theme.foreground
                        } else {
                            theme.text_body()
                        })
                        .child(name),
                )
                .when_some(blocked_here, |this, blocked| {
                    this.child(
                        div()
                            .text_size(px(10.))
                            .px_1p5()
                            .rounded(px(4.))
                            .border_1()
                            .border_color(if blocked.is_warning() {
                                theme.learner()
                            } else {
                                theme.border_strong()
                            })
                            .text_color(if blocked.is_warning() {
                                theme.learner()
                            } else {
                                theme.text_muted()
                            })
                            .child(blocked.label()),
                    )
                })
                .child(div().flex_1())
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(theme.text_muted())
                        .child(meta),
                )
                .into_any_element()
        })
        .collect();

    // 空目录：没有子项可选，那就把**当前文件夹自己**摆成一行——用户要的正是"选这个空文件夹"。
    let current_row: Option<AnyElement> = picker.entries.is_empty().then(|| {
        if importing {
            return div()
                .p_3()
                .text_xs()
                .text_color(theme.text_muted())
                .child(if notice.is_some() {
                    "无法列出文件"
                } else {
                    "此处没有可选的 PDF 或子文件夹"
                })
                .into_any_element();
        }
        let is_selected = selected.as_deref() == Some(cwd.as_path());
        let here = cwd.clone();
        let label = if cwd == PathBuf::from("/") {
            "根目录".to_string()
        } else {
            cwd.file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_else(|| shorten(&cwd))
        };
        h_flex()
            .id("picker-current")
            .debug_selector(|| "picker-current".to_string())
            .h(px(30.))
            .px_2p5()
            .gap_2p5()
            .rounded(px(7.))
            .cursor_pointer()
            .when(is_selected, |this| this.bg(theme.muted))
            .child(
                svg()
                    .path("icons/folder.svg")
                    .size(px(15.))
                    .text_color(if is_selected {
                        theme.accent
                    } else {
                        theme.text_muted()
                    }),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(if is_selected {
                        theme.foreground
                    } else {
                        theme.text_body()
                    })
                    .child(label),
            )
            .child(
                div()
                    .text_size(px(10.))
                    .text_color(theme.text_muted())
                    .child("空"),
            )
            .child(div().flex_1())
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(theme.text_muted())
                    .child("选中这个文件夹"),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.picker_select(here.clone(), cx);
            }))
            .into_any_element()
    });

    let shortcuts: Vec<AnyElement> = favorite_dirs()
        .into_iter()
        .map(|(label, path)| {
            let here = cwd == path;
            let target = path.clone();
            h_flex()
                .id(SharedString::from(format!("picker-shortcut-{label}")))
                .h(px(27.))
                .px_2()
                .gap_2()
                .rounded(px(7.))
                .cursor_pointer()
                .text_xs()
                .text_color(if here {
                    theme.foreground
                } else {
                    theme.text_muted()
                })
                .when(here, |this| this.bg(theme.muted))
                .hover(|style| style.bg(theme.surface_hover()))
                .child(div().text_color(theme.text_muted()).child("▸"))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.picker_enter(target.clone(), cx);
                }))
                .into_any_element()
        })
        .collect();

    let footer_left: AnyElement = match (notice.clone(), selected.as_deref()) {
        (Some(text), _) => div()
            .text_size(px(11.))
            .text_color(theme.danger)
            .child(text)
            .into_any_element(),
        (None, Some(path)) => h_flex()
            .gap_1p5()
            .text_size(px(11.))
            .text_color(theme.text_muted())
            .child("已选")
            .child(
                div()
                    .font_family("Menlo")
                    .text_size(px(11.))
                    .text_color(theme.text_body())
                    .child(shorten(path)),
            )
            .into_any_element(),
        (None, None) => div()
            .text_size(px(11.))
            .text_color(theme.text_muted())
            .child("未选择")
            .into_any_element(),
    };

    div()
        .id("folder-picker-backdrop")
        .absolute()
        .inset_0()
        .flex()
        .justify_center()
        .items_start()
        .pt(px(50.))
        .bg(theme.scrim(0.40))
        .occlude()
        .on_click(cx.listener(|this, _, _, cx| this.picker_close(cx)))
        .child(
            v_flex()
                .id("folder-picker")
                .debug_selector(|| "folder-picker".to_string())
                .occlude()
                .on_click(|_, _, _| {})
                .w(px(672.))
                .rounded(px(14.))
                .border_1()
                .border_color(theme.border_strong())
                .bg(theme.background)
                .shadow_lg()
                .overflow_hidden()
                // 标题
                .child(
                    h_flex()
                        .px_5()
                        .pt_4()
                        .pb_3()
                        .gap_2p5()
                        .child(div().text_base().font_semibold().child(if importing {
                            "选择文件"
                        } else {
                            "选择文件夹"
                        }))
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(theme.text_muted())
                                .child(if importing {
                                    "仅支持 PDF"
                                } else {
                                    "只显示文件夹"
                                }),
                        ),
                )
                // 面包屑（左边一个「‹ 上一级」）
                .child(
                    h_flex()
                        .px_4()
                        .pb_3()
                        .gap_0p5()
                        .items_center()
                        .flex_wrap()
                        .child(
                            div()
                                .id("picker-up")
                                .debug_selector(|| "picker-up".to_string())
                                .size(px(22.))
                                .mr_1()
                                .rounded(px(6.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .text_size(px(13.))
                                .text_color(theme.text_muted())
                                .hover(|style| style.bg(theme.surface_hover()))
                                .child("‹")
                                .on_click(cx.listener(|this, _, _, cx| this.picker_up(cx))),
                        )
                        .children(crumbs.iter().enumerate().map(|(ix, (label, path))| {
                            let path = path.clone();
                            let last = ix + 1 == crumbs.len();
                            h_flex()
                                .child(
                                    div()
                                        .id(("picker-crumb", ix))
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded(px(6.))
                                        .cursor_pointer()
                                        .font_family("Menlo")
                                        .text_size(px(12.))
                                        .text_color(if last {
                                            theme.foreground
                                        } else {
                                            theme.text_muted()
                                        })
                                        .hover(|style| style.bg(theme.surface_hover()))
                                        .child(label.clone())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.picker_enter(path.clone(), cx);
                                        })),
                                )
                                .when(!last, |this| {
                                    this.child(
                                        div()
                                            .px_0p5()
                                            .text_size(px(11.))
                                            .text_color(theme.text_muted())
                                            .child("/"),
                                    )
                                })
                        })),
                )
                .child(div().h(px(1.)).bg(theme.border).mx_5())
                // 主体：收藏 + 列表
                .child(
                    h_flex()
                        .h(px(272.))
                        .flex_none()
                        .overflow_hidden()
                        .child(
                            v_flex()
                                .w(px(132.))
                                .h_full()
                                .px_2()
                                .pt_2()
                                .gap_0p5()
                                .child(
                                    div()
                                        .px_2()
                                        .pb_1p5()
                                        .text_size(px(10.))
                                        .text_color(theme.text_muted())
                                        .child("个人收藏"),
                                )
                                .children(shortcuts),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w(px(0.))
                                .h_full()
                                .border_l_1()
                                .border_color(theme.border)
                                .child(
                                    // 列标头：名称 / 内容
                                    h_flex()
                                        .h(px(24.))
                                        .px_3()
                                        .pb_1()
                                        .text_size(px(10.))
                                        .text_color(theme.text_muted())
                                        .child(div().flex_1().child("名称"))
                                        .child("内容"),
                                )
                                .child(
                                    v_flex()
                                        .id("picker-list")
                                        .debug_selector(|| "picker-list".to_string())
                                        .flex_1()
                                        .min_h(px(0.))
                                        .overflow_y_scroll()
                                        .px_2()
                                        .pb_2()
                                        .children(rows)
                                        .children(current_row),
                                ),
                        ),
                )
                // 底栏
                .child(
                    v_flex()
                        .debug_selector(|| "picker-footer".to_string())
                        .px_5()
                        .py_3()
                        .gap_2()
                        .border_t_1()
                        .border_color(theme.border)
                        .child(
                            h_flex()
                                .items_center()
                                .gap_3()
                                .when(!importing, |row| {
                                    row.child(
                                        Button::new("picker-new-folder")
                                            .debug_selector(|| "picker-new-folder".to_string())
                                            .xsmall()
                                            .ghost()
                                            .label("新建文件夹")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if let Some(picker) = this.picker.as_mut() {
                                                    picker.naming = !picker.naming;
                                                }
                                                cx.notify();
                                            })),
                                    )
                                })
                                .child(div().flex_1())
                                .child(footer_left),
                        )
                        .when(naming, |this| {
                            this.child(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        div().flex_1().child(Input::new(&view.picker_name).small()),
                                    )
                                    .child(
                                        Button::new("picker-new-folder-ok")
                                            .small()
                                            .primary()
                                            .label("创建")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.picker_new_folder(window, cx);
                                            })),
                                    ),
                            )
                        })
                        .child(
                            h_flex()
                                .justify_end()
                                .gap_2()
                                .child(
                                    Button::new("picker-cancel")
                                        .small()
                                        .outline()
                                        .label("取消")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.picker_close(cx);
                                        })),
                                )
                                .child(
                                    Button::new("picker-choose")
                                        .debug_selector(|| "picker-choose".to_string())
                                        .small()
                                        .primary()
                                        .label(if importing {
                                            "导入"
                                        } else {
                                            "选择文件夹"
                                        })
                                        .disabled(selected.is_none())
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.picker_choose(window, cx);
                                        })),
                                ),
                        ),
                ),
        )
        .into_any_element()
}

/// 面包屑：在 HOME 里面时从 `~` 开始（不显示 `/Users/xxx`）。
fn crumbs_for(cwd: &Path) -> Vec<(String, PathBuf)> {
    let home = home_dir();
    let start = match &home {
        Some(home) if cwd.starts_with(home) => home.clone(),
        _ => PathBuf::from("/"),
    };
    let mut crumbs: Vec<(String, PathBuf)> = Vec::new();
    for ancestor in cwd.ancestors() {
        let label = if Some(ancestor) == home.as_deref() {
            "~".to_string()
        } else if *ancestor == start && start != PathBuf::from("/") {
            "~".to_string()
        } else {
            ancestor
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_else(|| "/".to_string())
        };
        crumbs.push((label, ancestor.to_path_buf()));
        if *ancestor == start {
            break;
        }
    }
    crumbs.reverse();
    crumbs
}

/// 「个人收藏」：只列真实存在的目录。
fn favorite_dirs() -> Vec<(&'static str, PathBuf)> {
    let Some(home) = home_dir() else {
        return Vec::new();
    };
    [
        ("主目录", home.clone()),
        ("桌面", home.join("Desktop")),
        ("文稿", home.join("Documents")),
        ("下载", home.join("Downloads")),
    ]
    .into_iter()
    .filter(|(_, path)| path.is_dir())
    .collect()
}

#[cfg(test)]
mod tests {
    // `gpui_kit::*` 把 GPUI 的 `test` 过程宏带进了作用域；显式导入优先于 glob。
    use std::prelude::v1::test;

    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ueberneon-picker-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 只列文件夹，隐藏目录不列。
    #[test]
    fn only_visible_folders_are_listed() {
        let dir = temp_dir("list");
        std::fs::create_dir_all(dir.join("math/algebra")).unwrap();
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::write(dir.join("notes.md"), "x").unwrap();

        let entries = read_entries(&dir, PickerTarget::ProjectRoot).unwrap();
        let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(names, vec!["math"], "{entries:?}");
        assert!(entries[0].has_children, "math 里有子文件夹");

        let mut picker = FolderPicker::open(PickerTarget::ProjectRoot, Some(dir.clone()));
        assert_eq!(picker.entries.len(), 1);
        picker.enter(&dir.join("math"));
        assert_eq!(picker.cwd, dir.join("math"));
        picker.up();
        assert_eq!(picker.cwd, dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 新建文件夹：重名加序号，建完被选中。
    #[test]
    fn a_new_folder_gets_a_free_name_and_becomes_selected() {
        let dir = temp_dir("newfolder");
        let mut picker = FolderPicker::open(PickerTarget::ProjectRoot, Some(dir.clone()));
        let first = picker.new_folder("章节").unwrap();
        assert_eq!(first, dir.join("章节"));
        assert_eq!(picker.selected.as_deref(), Some(first.as_path()));

        let second = picker.new_folder("章节").unwrap();
        assert_eq!(second, dir.join("章节 2"), "重名要加序号");
        // 斜杠不许出现在名字里。
        let third = picker.new_folder("a/b").unwrap();
        assert_eq!(third, dir.join("a-b"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn picker_history_commits_only_readable_paths_and_branches_after_back() {
        let dir = temp_dir("history");
        let a = dir.join("a");
        let b = dir.join("b");
        std::fs::create_dir(&a).unwrap();
        std::fs::create_dir(&b).unwrap();
        let mut p = FolderPicker::open(PickerTarget::ProjectRoot, Some(dir.clone()));
        p.enter(&a);
        p.travel(-1);
        assert_eq!(p.cwd, dir);
        p.travel(1);
        assert_eq!(p.cwd, a);
        p.travel(-1);
        std::fs::remove_dir(&a).unwrap();
        p.travel(1);
        assert!(p.notice.is_some());
        assert_eq!(p.position, 0);
        assert_eq!(p.cwd, dir);
        p.enter(&b);
        assert!(p.notice.is_none());
        assert_eq!(p.history, [dir.clone(), b]);
        p.travel(1);
        assert_eq!(p.position, 1);
        p.enter(&dir.join("missing"));
        assert!(p.notice.is_some());
        assert_eq!(p.cwd, dir.join("b"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn picker_filter_clears_selection_and_uses_cached_pdf_size() {
        let dir = temp_dir("filter");
        let file = dir.join("数学ABC.PDF");
        std::fs::write(&file, b"test").unwrap();
        std::fs::create_dir(dir.join("sub")).unwrap();
        let mut p = FolderPicker::open(PickerTarget::ImportPath, Some(dir.clone()));
        p.selected = Some(file.clone());
        p.filter(" 学ab ");
        assert!(p.selected.is_none());
        std::fs::remove_file(file).unwrap();
        assert_eq!(p.visible().count(), 1);
        assert_eq!(p.visible().next().unwrap().bytes, Some(4));
        p.filter("xyz");
        assert_eq!(p.visible().count(), 0);
        p.enter(&dir.join("sub"));
        assert!(p.query.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn home_paths_are_shortened() {
        let home = home_dir().unwrap();
        assert_eq!(shorten(&home), "~");
        assert_eq!(shorten(&home.join("notes")), "~/notes");
    }
}
