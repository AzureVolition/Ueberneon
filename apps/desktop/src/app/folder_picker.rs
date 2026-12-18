//! 项目与材料共用路径选择器。项目只选文件夹并校验嵌套，材料只选单份 PDF。
//! 两种模式共用收藏、面包屑、目录导航与确认栏。
use gpui_kit::assets::IconName;
use std::path::{Path, PathBuf};

use gpui_kit::base::Disableable as _;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, button::Button, button::ButtonCustomVariant,
    button::ButtonVariants as _, h_flex, input::Input, v_flex,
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
            Blocked::Inside(_) => "在项目里",
            Blocked::Contains(_) => "包含项目",
        }
    }

    pub fn why(&self) -> String {
        match self {
            Blocked::IsProject(name) => format!("「{name}」已经是一个项目了，换一个文件夹"),
            Blocked::Inside(name) => format!("它在项目「{name}」里面，项目不能嵌套"),
            Blocked::Contains(name) => format!("它里面已经有项目「{name}」，项目不能嵌套"),
        }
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

    // 光标可以落在仅能进入的目录上，此时不启用导入。
    fn adjacent_row(&self, down: bool) -> Option<(usize, PathBuf, bool)> {
        let rows: Vec<_> = self.visible().collect();
        let last = rows.len().checked_sub(1)?;
        let current = self
            .cursor
            .as_deref()
            .and_then(|path| path.strip_prefix(&self.cwd).ok())
            .and_then(|name| rows.iter().position(|row| Path::new(&row.name) == name));
        let index = match (current, down) {
            (Some(i), true) => (i + 1).min(last),
            (Some(i), false) => i.saturating_sub(1),
            (None, true) => 0,
            (None, false) => last,
        };
        let entry = rows[index];
        Some((
            index,
            self.cwd.join(&entry.name),
            self.target == PickerTarget::ImportPath && !entry.is_file,
        ))
    }

    fn refresh(&mut self) {
        let cwd = self.cwd.clone();
        self.load(&cwd);
    }

    // 读成功才提交路径和历史位置，失效的历史项不能把用户困在空列表。
    fn load(&mut self, dir: &Path) -> bool {
        self.apply_listing(dir, read_entries(dir, self.target))
    }

    fn apply_listing(&mut self, dir: &Path, listing: std::io::Result<Vec<DirEntry>>) -> bool {
        match listing {
            Ok(entries) => {
                self.cwd = dir.to_owned();
                self.entries = entries;
                self.filter("");
                self.naming = false;
                true
            }
            Err(error) => {
                self.selected = None;
                self.cursor = None;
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
        out.push(DirEntry {
            name,
            is_file,
            bytes: if is_file {
                path.metadata().ok().map(|m| m.len())
            } else {
                None
            },
        });
    }
    out.sort_by_cached_key(|entry| (entry.is_file, entry.name.to_lowercase()));
    Ok(out)
}

// 画列表只比对已加载的项目。提交前仍向 Store 复核规范路径与工作区限制。
fn project_conflict(path: &Path, view: &WorkspaceView) -> Option<Blocked> {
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
    for project in projects {
        if Path::new(&project.root_path).starts_with(path) {
            return Some(Blocked::Contains(project.name.clone()));
        }
    }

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
        self.picker_return_focus = window.focused(cx);
        window.focus(&self.picker_focus, cx);
        self.picker = Some(FolderPicker::open(target, start));
        self.reset_picker_search(window, cx);
        self.picker_name
            .update(cx, |state, cx| state.set_value("", window, cx));
        cx.notify();
    }

    fn reset_picker_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.picker_scroll.set_offset(point(px(0.), px(0.)));
        self.picker_search
            .update(cx, |s, cx| s.set_value("", window, cx));
    }

    pub(super) fn picker_search_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.picker.as_mut() {
            p.filter(&self.picker_search.read(cx).value());
            self.picker_scroll.set_offset(point(px(0.), px(0.)));
            cx.notify();
        }
    }

    pub(super) fn picker_navigate(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        move_to: impl FnOnce(&mut FolderPicker),
    ) {
        if let Some(p) = self.picker.as_mut() {
            move_to(p);
            if p.notice.is_none() {
                window.focus(&self.picker_focus, cx);
                self.reset_picker_search(window, cx);
            }
            cx.notify();
        }
    }

    pub(super) fn picker_enter(
        &mut self,
        dir: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.picker_navigate(window, cx, |p| p.enter(&dir));
    }

    pub(in crate::app) fn picker_select(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(target) = self.picker.as_ref().map(|picker| picker.target) else {
            return;
        };
        let problem = match target {
            PickerTarget::ProjectRoot if !path.is_dir() => Some("请选择有效的文件夹".into()),
            PickerTarget::ProjectRoot => match self.material.store().project_root_problem(&path) {
                Ok(Some(message)) => Some(
                    project_conflict(&path, self)
                        .map(|reason| reason.why())
                        .unwrap_or(message),
                ),
                Ok(None) => None,
                Err(error) => Some(format!("无法校验项目目录：{error}")),
            },
            PickerTarget::ImportPath if !is_pdf(&path) => Some("请选择有效的 PDF 文件".into()),
            PickerTarget::ImportPath => None,
        };
        if let Some(picker) = self.picker.as_mut() {
            picker.cursor = Some(path.clone());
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
        self.picker_close(window, cx);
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

    pub(in crate::app) fn picker_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.picker = None;
        if let Some(focus) = self.picker_return_focus.take() {
            window.focus(&focus, cx);
        } else {
            window.blur(cx);
        }
        cx.notify();
    }

    fn picker_move(&mut self, down: bool, cx: &mut Context<Self>) {
        let Some(p) = self.picker.as_mut() else {
            return;
        };
        let Some((index, path, directory)) = p.adjacent_row(down) else {
            return;
        };
        if directory {
            p.cursor = Some(path);
            p.selected = None;
            p.notice = None;
        } else {
            self.picker_select(path, cx);
        }
        self.picker_scroll.scroll_to_item(index);
        cx.notify();
    }

    fn picker_cancel_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.picker.as_mut() {
            p.naming = false;
            p.notice = None;
        }
        window.focus(&self.picker_focus, cx);
        cx.notify();
    }

    fn picker_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.picker.as_ref() else {
            return;
        };
        if [&self.picker_name, &self.picker_search]
            .iter()
            .any(|input| {
                let state = input.read(cx);
                state.focus_handle(cx).is_focused(window) && state.is_composing()
            })
        {
            return;
        }
        let key = &event.keystroke;
        let name_focused = self
            .picker_name
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        match key.key.as_str() {
            "escape" if p.naming => self.picker_cancel_name(window, cx),
            "escape" if !self.picker_search.read(cx).value().is_empty() => {
                self.reset_picker_search(window, cx);
                self.picker_search_changed(cx);
            }
            "escape" => self.picker_close(window, cx),
            "enter" if p.naming && name_focused => self.picker_new_folder(window, cx),
            _ if p.naming => return,
            "f" if key.modifiers.platform || key.modifiers.control => {
                self.picker_search_changed(cx);
                window.focus(&self.picker_search.read(cx).focus_handle(cx), cx);
            }
            "up" | "down" if !key.modifiers.modified() => {
                window.focus(&self.picker_focus, cx);
                self.picker_move(key.key == "down", cx);
            }
            // 输入框中的回车不提交，方向键或点击列表会先把焦点交回选择器。
            "enter"
                if self
                    .picker_search
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window) => {}
            "enter" if !key.modifiers.modified() => {
                if p.selected.is_some() {
                    self.picker_choose(window, cx);
                } else if let Some(path) = p.cursor.clone()
                    && path.is_dir()
                {
                    self.picker_enter(path, window, cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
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
        if !picker.naming || picker.target != PickerTarget::ProjectRoot {
            return;
        }
        match picker.new_folder(&name) {
            Ok(path) => {
                picker.naming = false;
                window.focus(&self.picker_focus, cx);
                self.reset_picker_search(window, cx);
                self.picker_select(path, cx);
            }
            Err(error) => {
                picker.notice = Some(format!("建文件夹失败：{error}"));
                cx.notify();
                return;
            }
        }
        self.picker_name
            .update(cx, |state, cx| state.set_value("", window, cx));
        cx.notify();
    }
}

fn glyph(name: IconName, color: Hsla, size: f32) -> impl IntoElement {
    svg()
        .path(name.path())
        .size(px(size))
        .flex_none()
        .text_color(color)
}

fn toolbar(
    view: &WorkspaceView,
    picker: &FolderPicker,
    width: f32,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let theme = cx.theme().clone();
    let mut controls = h_flex().gap_0p5().flex_none();
    for (id, label, icon, delta, enabled) in [
        (
            "picker-back",
            "后退",
            IconName::ChevronLeft,
            -1,
            picker.position > 0,
        ),
        (
            "picker-forward",
            "前进",
            IconName::ChevronRight,
            1,
            picker.position + 1 < picker.history.len(),
        ),
        (
            "picker-up",
            "上一级",
            IconName::ArrowUp,
            0,
            picker.cwd.parent().is_some(),
        ),
    ] {
        controls = controls.child(
            Button::new(id)
                .debug_selector(move || id.to_string())
                .small()
                .ghost()
                .icon(icon)
                .tooltip(label)
                .disabled(!enabled)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.picker_navigate(window, cx, |p| {
                        if delta == 0 { p.up() } else { p.travel(delta) }
                    });
                })),
        );
    }
    let crumbs = crumbs_for(&picker.cwd);
    let count = crumbs.len();
    let mut path = h_flex().flex_1().min_w_0().overflow_hidden();
    let limit = if width < 620. {
        1
    } else if width < 765. {
        2
    } else {
        3
    };
    for (ix, (label, dir)) in crumbs
        .into_iter()
        .enumerate()
        .skip(count.saturating_sub(limit))
    {
        if ix > 0 {
            path = path.child(glyph(IconName::ChevronRight, theme.text_muted(), 12.));
        }
        path = path.child(
            div()
                .id(("picker-crumb", ix))
                .min_w_0()
                .max_w(px(145.))
                .px_1p5()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .hover(|s| s.bg(theme.surface_hover()))
                .text_size(px(13.))
                .text_color(if ix + 1 == count {
                    theme.foreground
                } else {
                    theme.text_muted()
                })
                .tooltip(super::theme::title_tooltip(shorten(&dir)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.picker_enter(dir.clone(), window, cx)
                }))
                .child(div().truncate().child(label)),
        );
    }
    h_flex()
        .flex_none()
        .px_4()
        .pb_3()
        .gap_2()
        .child(controls)
        .child(path)
        .child(
            div()
                .debug_selector(|| "picker-search".into())
                .w(px((width * 0.25).clamp(108., 195.)))
                .flex_none()
                .child(
                    Input::new(&view.picker_search)
                        .small()
                        .prefix(glyph(IconName::Search, theme.text_muted(), 15.))
                        .cleanable(true),
                ),
        )
        .into_any_element()
}

fn sidebar(picker: &FolderPicker, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    let mut side = v_flex()
        .id("picker-places")
        .debug_selector(|| "picker-places".into())
        .flex_none()
        .w(px(177.))
        .h_full()
        .bg(theme.sidebar)
        .px_3()
        .py_4()
        .gap_1()
        .overflow_y_scroll()
        .child(
            div()
                .px_2()
                .pb_1()
                .text_xs()
                .text_color(theme.text_muted())
                .child("常用位置"),
        );
    for (label, dir, icon) in favorite_dirs() {
        let active = dir == picker.cwd;
        let color = if active {
            theme.ice()
        } else {
            theme.text_body()
        };
        side = side.child(
            h_flex()
                .id(label)
                .h(px(36.))
                .flex_none()
                .px_3()
                .gap_2p5()
                .rounded_md()
                .cursor_pointer()
                .text_size(px(13.))
                .text_color(color)
                .when(active, |s| s.bg(theme.selection_fill()))
                .when(!active, |s| s.hover(|s| s.bg(theme.surface_hover())))
                .child(glyph(icon, color, 16.))
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.picker_enter(dir.clone(), window, cx)
                })),
        );
    }
    side.into_any_element()
}

fn file_size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1048576 => format!("{:.1} KB", bytes as f64 / 1024.),
        1048576..1073741824 => format!("{:.1} MB", bytes as f64 / 1048576.),
        _ => format!("{:.1} GB", bytes as f64 / 1073741824.),
    }
}

fn entry_row(
    view: &WorkspaceView,
    picker: &FolderPicker,
    entry: &DirEntry,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let theme = cx.theme().clone();
    let path = picker.cwd.join(&entry.name);
    let selected = picker.selected.as_ref() == Some(&path);
    let importing = picker.target == PickerTarget::ImportPath;
    let problem = if importing {
        None
    } else {
        project_conflict(&path, view)
    };
    let cursor = picker.cursor.as_ref() == Some(&path);
    let file = entry.is_file;
    let name = entry.name.clone();
    let icon = if file {
        IconName::FileText
    } else {
        IconName::Folder
    };
    let color = if problem.is_some() {
        theme.text_muted()
    } else if file {
        theme.danger
    } else {
        theme.ice()
    };
    h_flex()
        .id(SharedString::from(format!("picker-row-{name}")))
        .debug_selector({
            let name = name.clone();
            move || format!("picker-row-{name}")
        })
        .h(px(39.))
        .flex_none()
        .px_3()
        .gap_3()
        .rounded_md()
        .cursor_pointer()
        .when(cursor, |s| s.bg(theme.selection_fill()))
        .when(!cursor, |s| s.hover(|s| s.bg(theme.surface_hover())))
        .tooltip(super::theme::title_tooltip(name.clone()))
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            window.focus(&this.picker_focus, cx);
            if !file && (importing || event.click_count() >= 2) {
                this.picker_enter(path.clone(), window, cx)
            } else {
                this.picker_select(path.clone(), cx)
            }
        }))
        .child(glyph(icon, color, 19.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(14.))
                .text_color(if problem.is_some() {
                    theme.text_muted()
                } else {
                    theme.text_body()
                })
                .child(name),
        )
        .when_some(problem, |s, reason| {
            s.child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(theme.learner())
                    .child(reason.label()),
            )
        })
        .when_some(entry.bytes, |s, n| {
            s.child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(theme.text_muted())
                    .child(file_size(n)),
            )
        })
        .when(selected, |s| {
            s.child(glyph(IconName::Check, theme.ice(), 16.))
        })
        .when(!file && !selected, |s| {
            s.child(glyph(IconName::ChevronRight, theme.text_muted(), 14.))
        })
        .into_any_element()
}

fn entries(
    view: &WorkspaceView,
    picker: &FolderPicker,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let muted = cx.theme().text_muted();
    let mut list = v_flex()
        .id("picker-list")
        .debug_selector(|| "picker-list".into())
        .flex_1()
        .min_w_0()
        .min_h(px(0.))
        .h_full()
        .px_3()
        .py_2()
        .overflow_y_scroll()
        .track_scroll(&view.picker_scroll);
    let mut visible = picker.visible().peekable();
    if visible.peek().is_none() {
        let hint = if !picker.query.is_empty() {
            "没有匹配项，试试其他关键词"
        } else if picker.notice.is_some() {
            "无法列出内容"
        } else if picker.target == PickerTarget::ProjectRoot {
            "没有子文件夹，可选择当前目录"
        } else {
            "这里没有 PDF 或子文件夹"
        };
        list = list.child(
            div()
                .debug_selector(|| "picker-empty".into())
                .p_4()
                .text_sm()
                .text_color(muted)
                .child(hint),
        );
    }
    for entry in visible {
        list = list.child(entry_row(view, picker, entry, cx));
    }
    list.into_any_element()
}
fn footer(
    view: &WorkspaceView,
    picker: &FolderPicker,
    width: f32,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let theme = cx.theme().clone();
    let project = picker.target == PickerTarget::ProjectRoot;
    let text = picker
        .notice
        .clone()
        .or_else(|| {
            picker.selected.as_deref().map(|p| {
                p.file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| shorten(p))
            })
        })
        .unwrap_or_else(|| {
            if project {
                "单击选择，双击进入".into()
            } else {
                "选择一份 PDF 文件".into()
            }
        });
    let full = picker
        .notice
        .clone()
        .or_else(|| picker.selected.as_deref().map(shorten))
        .unwrap_or_else(|| text.clone());
    let info = div()
        .id("picker-status")
        .min_w_0()
        .flex_1()
        .tooltip(super::theme::title_tooltip(full))
        .text_size(px(13.))
        .text_color(if picker.notice.is_some() {
            theme.danger
        } else if picker.selected.is_some() {
            theme.text_body()
        } else {
            theme.text_muted()
        })
        .child(div().truncate().child(text))
        .into_any_element();
    let narrow = width < 640.;
    let mut actions = h_flex().w_full().gap_2().flex_none();
    if project {
        let cwd = picker.cwd.clone();
        actions = actions
            .child(
                Button::new("picker-new-folder")
                    .debug_selector(|| "picker-new-folder".into())
                    .small()
                    .ghost()
                    .icon(IconName::FolderPlus)
                    .tooltip("新建文件夹")
                    .when(!narrow, |b| b.label("新建文件夹"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        if let Some(p) = this.picker.as_mut() {
                            p.naming = true;
                            p.notice = None;
                        }
                        this.picker_name
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        window.focus(&this.picker_name.read(cx).focus_handle(cx), cx);
                        cx.notify();
                    })),
            )
            .child(
                Button::new("picker-current")
                    .debug_selector(|| "picker-current".into())
                    .small()
                    .ghost()
                    .label("选当前目录")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        window.focus(&this.picker_focus, cx);
                        this.picker_select(cwd.clone(), cx)
                    })),
            );
    }
    let mut bar = v_flex()
        .flex_none()
        .border_t_1()
        .border_color(theme.border)
        .px_4()
        .py_3()
        .gap_2()
        .debug_selector(|| "picker-footer".into());
    if (narrow && !picker.naming) || (picker.naming && picker.notice.is_some()) {
        bar = bar.child(h_flex().child(info));
        actions = actions.child(div().flex_1());
    } else {
        actions = actions.child(info);
    }
    if picker.naming {
        return bar
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&view.picker_name).small()),
                    )
                    .child(
                        Button::new("picker-new-cancel")
                            .small()
                            .ghost()
                            .label("取消")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.picker_cancel_name(window, cx)
                            })),
                    )
                    .child(
                        Button::new("picker-new-folder-ok")
                            .small()
                            .primary()
                            .label("创建")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.picker_new_folder(window, cx)
                            })),
                    ),
            )
            .into_any_element();
    }
    bar.child(
        actions
            .child(
                Button::new("picker-cancel")
                    .debug_selector(|| "picker-cancel".into())
                    .small()
                    .outline()
                    .label("取消")
                    .on_click(cx.listener(|this, _, window, cx| this.picker_close(window, cx))),
            )
            .child(
                Button::new("picker-choose")
                    .debug_selector(|| "picker-choose".into())
                    .small()
                    .primary()
                    .when(picker.selected.is_some(), |button| {
                        // Kit 的 custom 默认仅填充 20% 色调，常态保持主按钮实色。
                        button
                            .custom(picker_confirm_style(cx))
                            .bg(theme.button_primary)
                    })
                    .label(if project { "选择文件夹" } else { "导入" })
                    .disabled(picker.selected.is_none())
                    .on_click(cx.listener(|this, _, window, cx| this.picker_choose(window, cx))),
            ),
    )
    .into_any_element()
}

fn picker_confirm_style(cx: &App) -> ButtonCustomVariant {
    let theme = cx.theme();
    let base = theme.button_primary.to_rgb();
    // 与 A 版 CSS brightness 一样逐通道调亮，避免切换到近白的全局强调色。
    let brightness = |factor: f32| {
        let scale = |channel: f32| (channel * factor * 255.).round().min(255.) / 255.;
        Rgba {
            r: scale(base.r),
            g: scale(base.g),
            b: scale(base.b),
            a: base.a,
        }
        .into()
    };
    ButtonCustomVariant::new(cx)
        .color(theme.button_primary)
        .foreground(theme.button_primary_foreground)
        .hover(brightness(1.09))
        .active(brightness(0.93))
}

pub(in crate::app) fn render(
    view: &WorkspaceView,
    window: &mut Window,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let Some(picker) = view.picker.as_ref() else {
        return div().into_any_element();
    };
    let theme = cx.theme().clone();
    let size = window.viewport_size();
    let width = (size.width.as_f32() * 0.94).min(846.);
    let height = (size.height.as_f32() * 0.68)
        .clamp(445., 570.)
        .min(size.height.as_f32() * 0.94);
    let (title, hint) = match picker.target {
        PickerTarget::ProjectRoot => ("选择项目文件夹", "项目根目录"),
        PickerTarget::ImportPath => ("选择文件", "仅支持 PDF"),
    };
    let panel = v_flex()
        .id("folder-picker")
        .track_focus(&view.picker_focus)
        .capture_key_down(cx.listener(WorkspaceView::picker_key))
        .debug_selector(|| "folder-picker".into())
        .occlude()
        .on_click(|_, _, cx| cx.stop_propagation())
        .w(px(width))
        .h(px(height))
        .rounded(px(16.))
        .overflow_hidden()
        .border_1()
        .border_color(theme.border_strong())
        .bg(theme.background)
        .shadow_lg()
        .child(
            h_flex()
                .flex_none()
                .px_5()
                .pt_4()
                .pb_2()
                .gap_3()
                .child(div().text_size(px(18.)).font_semibold().child(title))
                .child(div().text_xs().text_color(theme.text_muted()).child(hint))
                .child(div().flex_1())
                .child(
                    Button::new("picker-close")
                        .small()
                        .ghost()
                        .icon(IconName::X)
                        .tooltip("关闭")
                        .on_click(cx.listener(|this, _, window, cx| this.picker_close(window, cx))),
                ),
        )
        .child(toolbar(view, picker, width, cx))
        .child(
            h_flex()
                .flex_1()
                .min_h(px(0.))
                .items_stretch()
                .overflow_hidden()
                .border_t_1()
                .border_color(theme.border)
                .when(width >= 650., |body| body.child(sidebar(picker, cx)))
                .child(entries(view, picker, cx)),
        )
        .child(footer(view, picker, width, cx));
    div()
        .id("folder-picker-backdrop")
        .absolute()
        .inset_0()
        .flex()
        .justify_center()
        .items_center()
        .bg(theme.scrim(0.40))
        .occlude()
        .on_click(cx.listener(|this, _, window, cx| this.picker_close(window, cx)))
        .child(panel)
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

/// 「常用位置」：只列真实存在的目录。
fn favorite_dirs() -> Vec<(&'static str, PathBuf, IconName)> {
    let Some(home) = home_dir() else {
        return Vec::new();
    };
    [
        ("主目录", home.clone(), IconName::House),
        ("桌面", home.join("Desktop"), IconName::Monitor),
        ("文稿", home.join("Documents"), IconName::FolderOpen),
        ("下载", home.join("Downloads"), IconName::Download),
    ]
    .into_iter()
    .filter(|(_, path, _)| path.is_dir())
    .collect()
}

#[cfg(test)]
mod tests {
    // `gpui_kit::*` 把 GPUI 的 `test` 过程宏带进了作用域；显式导入优先于 glob。
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn picker_confirm_keeps_blue_in_both_themes() {
        let cx = gpui::TestAppContext::single();
        cx.update(gpui_kit::init);
        for (dark, base, hover, active) in [
            (true, 0x88ADFF, 0x94BDFF, 0x7EA1ED),
            (false, 0x2457BB, 0x275FCC, 0x2151AE),
        ] {
            cx.update(|cx| {
                super::super::theme::apply_mode(dark, cx);
                let expected = ButtonCustomVariant::new(cx)
                    .color(rgb(base).into())
                    .foreground(cx.theme().button_primary_foreground)
                    .hover(rgb(hover).into())
                    .active(rgb(active).into());
                assert_eq!(picker_confirm_style(cx), expected);
            });
        }
    }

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
        assert!(!entries[0].is_file && entries[0].bytes.is_none());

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
    fn picker_permission_error_keeps_location_and_disarms_confirm() {
        let dir = temp_dir("denied");
        let mut p = FolderPicker::open(PickerTarget::ProjectRoot, Some(dir.clone()));
        p.selected = Some(dir.clone());
        let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        assert!(!p.apply_listing(&dir.join("denied"), Err(denied)));
        assert_eq!(p.cwd, dir);
        assert!(p.selected.is_none());
        assert!(p.notice.as_deref().unwrap().contains("denied"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn home_paths_are_shortened() {
        let home = home_dir().unwrap();
        assert_eq!(shorten(&home), "~");
        assert_eq!(shorten(&home.join("notes")), "~/notes");
    }
}
