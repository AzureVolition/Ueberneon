//! 两个入口共用一份阅读器。目录按项目路径或材料分组组织，不改变会话的检索范围。
use super::*;
use gpui_kit::component::{button::ButtonCustomVariant, popover::Popover};
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Concept,
    Material,
}

#[derive(Default)]
pub(super) struct Directory {
    pub open: Option<Kind>,
    pub all: bool,
    collapsed: HashSet<String>,
    chapters: Option<String>,
    cursor: usize,
    scroll: ScrollHandle,
    rows: dialogue::Rows,
    related: Option<HashSet<String>>,
    focus: Option<FocusHandle>,
}

#[derive(Clone)]
enum Target {
    Branch(String),
    Concept(String),
    Material(String, Option<u32>),
}

#[derive(Clone)]
struct Entry {
    label: String,
    target: Target,
    indent: usize,
    tab: Option<usize>,
}

#[derive(Default)]
struct Folder {
    groups: BTreeMap<String, Folder>,
    files: Vec<Entry>,
}

impl Folder {
    fn add(&mut self, path: Vec<String>, label: String, target: Target, tab: Option<usize>) {
        let mut group = self;
        for part in path {
            group = group.groups.entry(part).or_default();
        }
        group.files.push(Entry {
            label,
            target,
            indent: 0,
            tab,
        });
    }

    fn flatten(self, parent: &str, depth: usize, closed: &HashSet<String>, rows: &mut Vec<Entry>) {
        for (label, group) in self.groups {
            let key = format!("{parent}/{label}");
            rows.push(Entry {
                label,
                target: Target::Branch(key.clone()),
                indent: depth,
                tab: None,
            });
            if !closed.contains(&key) {
                group.flatten(&key, depth + 1, closed, rows);
            }
        }
        for mut file in self.files {
            file.indent = depth;
            rows.push(file);
        }
    }
}

impl Directory {
    pub(super) fn reset_search(&mut self) {
        self.collapsed.retain(|key| !key.starts_with("search/"));
        self.reset_cursor();
    }
    fn reset_cursor(&mut self) {
        self.cursor = 0;
        self.scroll.set_offset(Default::default());
        self.rows.0.scroll_to(gpui::ListOffset::default());
    }
}

impl WorkspaceView {
    // 目录、计数、选文和实际打开共用同一份范围。旧记录优先采用精确页面 ID。
    pub(super) fn edited_concepts(
        &self,
        session: &str,
        cx: &App,
    ) -> BTreeMap<String, (String, Option<WikiPage>)> {
        let mut files = BTreeMap::new();
        let chat = self.chat_tabs.get(session);
        let saved_scope;
        let scope = if let Some(chat) = chat {
            &chat.project_ids
        } else {
            let Ok(ids) = self.material.store().session_projects(session) else {
                return files;
            };
            saved_scope = ids;
            &saved_scope
        };
        let recent = self
            .material
            .store()
            .session_concepts(session)
            .unwrap_or_default();
        let recorded = recent
            .into_iter()
            .map(|r| (r.page_id.unwrap_or(r.concept_id), r.title));
        let mut drafts = Vec::new();
        if let Some(chat) = chat {
            let pane = chat.reader_pane.read(cx);
            for (ix, tab) in pane.state.tabs.iter().enumerate() {
                if tab.is_concept() && pane.tab_has_draft(ix, cx) {
                    drafts.push((tab.material_id.clone(), tab.title.clone()));
                }
            }
        }
        for (id, title) in recorded.chain(drafts) {
            let Ok(pages) = self.knowledge.pages_for_concept(&id) else {
                continue;
            };
            if pages.is_empty()
                && scope.is_empty()
                && self
                    .material
                    .store()
                    .get_concept(&id)
                    .ok()
                    .flatten()
                    .is_some()
            {
                files.insert(id, (title, None));
                continue;
            }
            // 旧记录若无法确定编辑的是哪个文件，不把所有同名候选都当作编辑过。
            if pages.len() > 1 {
                continue;
            }
            for page in pages {
                if !scope.is_empty()
                    && !page
                        .project_id
                        .as_ref()
                        .is_some_and(|id| scope.contains(id))
                {
                    continue;
                }
                let key = if page.project_id.is_some() {
                    page.id.clone()
                } else {
                    id.clone()
                };
                files.insert(key, (page.title.clone(), Some(page)));
            }
        }
        files
    }

    pub(super) fn resume_discussion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(session) = self.active_chat.clone() {
            self.open_chat_session(&session, window, cx);
        } else {
            self.new_chat_tab(window, cx);
        }
        if let Some(chat) = self.chat_mut() {
            chat.pane = ChatPane::Conversation;
        }
    }

    pub(super) fn read_from_library(
        &mut self,
        material: &str,
        page: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.resume_discussion(window, cx);
        if let Some(session) = self.active_chat.clone() {
            self.open_in_chat_reader(&session, material, page, cx);
        }
    }

    fn directory_entries(&self, kind: Kind, cx: &App) -> Vec<Entry> {
        let Some(chat) = self.chat() else {
            return vec![];
        };
        let pane = chat.reader_pane.read(cx);
        let d = &chat.directory;
        let open = |id: &str| pane.state.tabs.iter().position(|t| t.material_id == id);
        let mut root = Folder::default();
        let mut searching = false;
        if kind == Kind::Material {
            if let Some(book) = &d.chapters {
                let sections = self.material.sections(book).unwrap_or_default();
                let levels = reading::load::section_levels(&sections);
                let mut rows = sections
                    .into_iter()
                    .zip(levels)
                    .map(|(s, level)| Entry {
                        label: s.title.unwrap_or_else(|| format!("第 {} 节", s.order + 1)),
                        target: Target::Material(
                            book.clone(),
                            s.start_page.map(|n| n.saturating_sub(1)),
                        ),
                        indent: level as usize,
                        tab: None,
                    })
                    .collect::<Vec<_>>();
                if rows.is_empty() && pane.state.active_material_id() == Some(book) {
                    rows.extend(pane.state.outline.iter().map(|s| Entry {
                        label: s.title.clone(),
                        indent: s.level as usize,
                        target: Target::Material(book.clone(), s.page.map(|p| p.saturating_sub(1))),
                        tab: None,
                    }));
                }
                return rows;
            }
            let query = if d.all {
                chat.library_search.read(cx).value().trim().to_lowercase()
            } else {
                String::new()
            };
            searching = !query.is_empty();
            for m in &self.materials {
                if !query.is_empty() && !m.material.title.to_lowercase().contains(&query) {
                    continue;
                }
                let id = &m.material.id;
                let tab = open(id);
                if !d.all && tab.is_none() {
                    continue;
                }
                let mut path = vec![];
                let mut parent = self
                    .material_folder_items
                    .get(id)
                    .and_then(Option::as_deref);
                while let Some(fid) = parent
                    && path.len() < self.material_folders.len()
                {
                    let Some(group) = self.material_folders.iter().find(|g| g.id == fid) else {
                        break;
                    };
                    path.push(group.name.clone());
                    parent = group.parent_id.as_deref();
                }
                path.reverse();
                if path.is_empty() {
                    path.push("未分组".into());
                }
                root.add(
                    path,
                    m.material.title.clone(),
                    Target::Material(id.clone(), None),
                    tab,
                );
            }
        } else {
            let session = self.active_chat.as_deref().unwrap_or_default();
            for (id, (title, page)) in self.edited_concepts(session, cx) {
                if d.related
                    .as_ref()
                    .is_some_and(|matches| !matches.contains(&id))
                {
                    continue;
                }
                let mut path = vec![];
                if let Some(page) = page {
                    if let Some(p) = self
                        .projects
                        .iter()
                        .find(|p| Some(&p.id) == page.project_id.as_ref())
                    {
                        path.push(p.name.clone());
                    }
                    if let Some((dir, _)) = page.path.rsplit_once('/') {
                        path.extend(dir.split('/').map(str::to_string));
                    }
                }
                let tab = open(&id);
                root.add(path, title, Target::Concept(id), tab);
            }
        }
        let mut rows = vec![];
        root.flatten(
            if kind == Kind::Concept {
                "wiki"
            } else if searching {
                "search"
            } else {
                "library"
            },
            0,
            &d.collapsed,
            &mut rows,
        );
        rows
    }

    fn choose_entry(&mut self, entry: &Entry, cx: &mut Context<Self>) {
        let Some(session) = self.active_chat.clone() else {
            return;
        };
        let Some(chat) = self.chat_mut() else { return };
        match &entry.target {
            Target::Branch(key) => {
                if !chat.directory.collapsed.remove(key) {
                    chat.directory.collapsed.insert(key.clone());
                }
            }
            Target::Concept(id) => {
                chat.directory.open = None;
                self.open_concept_in_chat_reader(&session, id, cx);
            }
            Target::Material(id, page) => {
                chat.directory.open = None;
                if let Some(ix) = entry.tab {
                    self.activate_chat_reader_tab(&session, ix, cx);
                } else {
                    self.open_in_chat_reader(&session, id, *page, cx);
                }
            }
        }
        cx.notify();
    }

    pub(super) fn related_concepts(
        &mut self,
        session: &str,
        selection: &str,
        cx: &mut Context<Self>,
    ) {
        if self.active_chat.as_deref() != Some(session) {
            return;
        }
        let query = selection
            .lines()
            .next()
            .unwrap_or_default()
            .trim()
            .chars()
            .take(80)
            .collect::<String>();
        let query = query.to_lowercase();
        let ids: HashSet<_> = self
            .edited_concepts(session, cx)
            .into_iter()
            .filter_map(|(id, (title, page))| {
                if query.is_empty() {
                    return None;
                }
                let matched = title.to_lowercase().contains(&query)
                    || page.is_some_and(|p| p.path.to_lowercase().contains(&query))
                    || self
                        .knowledge
                        .get_concept(&id)
                        .ok()
                        .flatten()
                        .is_some_and(|c| {
                            [c.english_name, c.description]
                                .into_iter()
                                .flatten()
                                .any(|s| s.to_lowercase().contains(&query))
                        });
                matched.then_some(id)
            })
            .collect();
        if ids.len() == 1
            && let Some(id) = ids.iter().next()
        {
            self.open_concept_in_chat_reader(session, id, cx);
            return;
        }
        self.open_directory(Kind::Concept, false, cx);
        if !ids.is_empty()
            && let Some(chat) = self.chat_mut()
        {
            chat.directory.related = Some(ids);
            chat.directory
                .collapsed
                .retain(|path| !path.starts_with("wiki/"));
        } else if !query.is_empty() {
            self.status = "本次对话编辑过的概念中没有匹配项".into();
        }
    }

    pub(super) fn open_directory(&mut self, kind: Kind, all: bool, cx: &mut Context<Self>) {
        if let Some(chat) = self.chat_mut() {
            let d = &mut chat.directory;
            d.open = Some(kind);
            d.focus.get_or_insert_with(|| cx.focus_handle());
            d.related = None;
            d.all = all && kind == Kind::Material;
            d.chapters = None;
            d.reset_cursor();
        }
        cx.notify();
    }

    fn directory_list(&self, kind: Kind, cx: &mut Context<Self>) -> AnyElement {
        let chat = self.chat().unwrap();
        let theme = cx.theme().clone();
        let d = &chat.directory;
        let concept = kind == Kind::Concept;
        let color = if concept {
            theme.accent
        } else {
            theme.material_ink()
        };
        let all = d.all;
        let toc = d.chapters.is_some();
        let related = d.related.is_some();
        let rows = std::rc::Rc::new(self.directory_entries(kind, cx));
        let keys = rows.clone();
        let session = self.active_chat.clone().unwrap_or_default();
        let active = chat.reader_pane.read(cx).state.active;
        let draw =
            move |ix: usize, row: &Entry, view: &WorkspaceView, cx: &mut Context<WorkspaceView>| {
                let Some(chat) = view.chat() else {
                    return div().into_any_element();
                };
                let d = &chat.directory;
                let theme = cx.theme().clone();
                let click = row.clone();
                let level = row.indent.min(7) as f32;
                let mut line = h_flex()
                    .w_full()
                    .h_8()
                    .flex_none()
                    .min_w_0()
                    .pl(rems(level * 0.8))
                    .gap_1()
                    .rounded_md()
                    .when(ix == d.cursor || row.tab == Some(active), |el| {
                        el.bg(theme.selection_fill())
                    })
                    .hover(|el| el.bg(theme.surface_hover()));
                let (id, prefix) = match &row.target {
                    Target::Branch(key) => (
                        format!("branch-{key}"),
                        if d.collapsed.contains(key) {
                            "▸"
                        } else {
                            "▾"
                        },
                    ),
                    Target::Concept(id) => (format!("chat-concept-lane:{id}"), "✎"),
                    Target::Material(id, _) => {
                        if !toc {
                            let id = id.clone();
                            line = line.child(
                                Button::new(SharedString::from(format!("toc-{id}")))
                                    .xsmall()
                                    .ghost()
                                    .label("目录")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(chat) = this.chat_mut() {
                                            chat.directory.chapters = Some(id.clone());
                                            chat.directory.reset_cursor();
                                        }
                                        cx.notify();
                                    })),
                            );
                        }
                        (format!("material-{id}-{ix}"), if toc { "§" } else { "▤" })
                    }
                };
                let selector = id.clone();
                let name = row.label.clone();
                line = line.child(
                    h_flex()
                        .id(SharedString::from(id))
                        .debug_selector(move || selector.clone())
                        .h_full()
                        .flex_1()
                        .min_w_0()
                        .cursor_pointer()
                        .gap_2()
                        .tooltip(theme::title_tooltip(name.clone()))
                        .child(div().text_color(color).child(prefix))
                        .child(theme::ellipsis_line().text_sm().child(name))
                        .on_click(cx.listener(move |this, _, _, cx| this.choose_entry(&click, cx))),
                );
                if !concept && let Some(tab) = row.tab {
                    let session = session.clone();
                    line = line.child(
                        Button::new(("close-material", tab))
                            .debug_selector(move || format!("chat-dock-tab-{tab}"))
                            .xsmall()
                            .ghost()
                            .label("×")
                            .tooltip("关闭这份材料")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.close_chat_reader_tab(&session, tab, cx)
                            })),
                    );
                }
                line.into_any_element()
            };
        let list =
            if rows.len() > 16 {
                d.rows
                    .view(rows.len(), cx, move |ix, view, cx| {
                        draw(ix, &rows[ix], view, cx)
                    })
                    .h(rems(17.))
                    .into_any_element()
            } else {
                v_flex()
                    .id("directory-list")
                    .w_full()
                    .max_h(rems(17.))
                    .min_h_0()
                    .track_scroll(&d.scroll)
                    .overflow_y_scroll()
                    .when(rows.is_empty(), |el| {
                        el.child(div().p_3().text_sm().text_color(theme.text_muted()).child(
                            if toc {
                                "这份材料暂无章节。"
                            } else if all {
                                "没有匹配的材料。"
                            } else {
                                if concept {
                                    "本次对话还没有编辑过的概念。"
                                } else {
                                    "本次对话还没有打开材料。"
                                }
                            },
                        ))
                    })
                    .children(
                        rows.iter()
                            .enumerate()
                            .map(|(ix, row)| draw(ix, row, self, cx)),
                    )
                    .into_any_element()
            };
        let panel = v_flex()
            .w(rems(20.))
            .max_h(rems(28.))
            .gap_2()
            .debug_selector(move || {
                if concept {
                    "dock-concept-picker".into()
                } else {
                    "dock-material-picker".into()
                }
            })
            .when_some(d.focus.as_ref(), |el, f| el.track_focus(f))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                let Some(chat) = this.chat_mut() else { return };
                let d = &mut chat.directory;
                match event.keystroke.key.as_str() {
                    "up" => d.cursor = d.cursor.saturating_sub(1),
                    "down" => d.cursor = (d.cursor + 1).min(keys.len().saturating_sub(1)),
                    "enter" => {
                        if let Some(row) = keys.get(d.cursor) {
                            this.choose_entry(row, cx);
                        }
                        cx.stop_propagation();
                        return;
                    }
                    "escape" => {
                        if d.chapters.take().is_none() {
                            d.open = None;
                            window.focus(&chat.input.read(cx).focus_handle(cx), cx);
                        }
                        cx.stop_propagation();
                        cx.notify();
                        return;
                    }
                    _ => return,
                }
                if keys.len() > 16 {
                    d.rows.0.scroll_to_reveal_item(d.cursor);
                } else {
                    d.scroll.scroll_to_item(d.cursor);
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .child(
                h_flex()
                    .justify_between()
                    .child(div().text_color(color).child(if toc {
                        "章节目录"
                    } else if concept {
                        "概念目录"
                    } else {
                        "材料目录"
                    }))
                    .child(
                        Button::new("close-directory")
                            .xsmall()
                            .ghost()
                            .label("关闭")
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(chat) = this.chat_mut() {
                                    chat.directory.open = None;
                                }
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted())
                    .child(if toc {
                        "选择章节，在本次对话中阅读"
                    } else if concept {
                        if related {
                            "匹配的已编辑概念"
                        } else {
                            "本次对话编辑过的概念"
                        }
                    } else if all {
                        "全部材料"
                    } else {
                        "本次对话打开的材料"
                    }),
            )
            .when(all && !toc, |el| {
                el.child(
                    div()
                        .debug_selector(|| "library-query".into())
                        .child(Input::new(&chat.library_search).small()),
                )
            })
            .child(list)
            .when(!concept || related, |el| {
                el.child(
                    Button::new("directory-scope")
                        .debug_selector(|| "directory-scope".into())
                        .small()
                        .ghost()
                        .label(if toc {
                            "返回材料目录"
                        } else if related {
                            "返回已编辑概念"
                        } else if all {
                            "返回本次对话"
                        } else {
                            "搜索全部材料"
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_directory(kind, if toc { all } else { !all }, cx);
                            if !concept
                                && !toc
                                && !all
                                && let Some(chat) = this.chat()
                            {
                                window.focus(&chat.library_search.read(cx).focus_handle(cx), cx);
                            }
                        })),
                )
            });
        if self.focus_mode || cx.reduce_motion() {
            return panel.into_any_element();
        }
        panel
            .with_animation(
                "appear",
                Animation::new(std::time::Duration::from_millis(160)),
                |el, t| el.opacity(0.65 + 0.35 * t),
            )
            .into_any_element()
    }

    fn directory_trigger(&self, kind: Kind, count: usize, cx: &mut Context<Self>) -> AnyElement {
        let concept = kind == Kind::Concept;
        let chat = self.chat().unwrap();
        let open = chat.directory.open == Some(kind);
        let color = if concept {
            cx.theme().accent
        } else {
            cx.theme().material_ink()
        };
        let id = if concept {
            "wiki-directory"
        } else {
            "material-directory"
        };
        let label = if concept {
            "✎  概念"
        } else {
            "▤  材料"
        };
        let variant = ButtonCustomVariant::new(cx)
            .color(cx.theme().overlay_fill())
            .hover(cx.theme().surface_hover())
            .foreground(color);
        let trigger = Button::new(id)
            .small()
            .custom(variant)
            .label(format!("{label}  {count}  ﹀"))
            .debug_selector(move || {
                if concept {
                    "chat-concept-open".into()
                } else {
                    "chat-dock-open".into()
                }
            });
        Popover::new(if concept {
            "concept-popover"
        } else {
            "material-popover"
        })
        .anchor(Anchor::BottomCenter)
        .open(open)
        .when_some(
            self.chat()
                .and_then(|chat| chat.directory.focus.as_ref())
                .filter(|_| open),
            |el, f| el.track_focus(f),
        )
        .arrow(true)
        .trigger(trigger)
        .on_open_change(cx.listener(move |this, show: &bool, _, cx| {
            if *show {
                this.open_directory(kind, false, cx);
            } else if let Some(chat) = this.chat_mut()
                && chat.directory.open == Some(kind)
            {
                chat.directory.open = None;
                cx.notify();
            }
        }))
        .when(open, |popover| popover.child(self.directory_list(kind, cx)))
        .into_any_element()
    }

    pub(super) fn reading_switch(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(chat) = self.chat() else {
            return div().into_any_element();
        };
        let theme = cx.theme().clone();
        let session = self.active_chat.as_deref().unwrap_or_default();
        let pane = chat.reader_pane.read(cx);
        let concepts = self.edited_concepts(session, cx);
        let materials = self.dock_tab_count(session, cx);
        let dirty = pane
            .state
            .active_concept_id()
            .filter(|_| pane.concept_dirty(cx))
            .map(str::to_owned);
        let reading = !chat.reader_collapsed;
        let start = pane.state.tabs.is_empty();
        h_flex()
            .justify_center()
            .gap_2()
            .py_2()
            .flex_none()
            .child(
                h_flex()
                    .p_1()
                    .gap_1()
                    .rounded_xl()
                    .border_1()
                    .border_color(theme.border_strong())
                    .bg(theme.overlay_fill())
                    .shadow_md()
                    .child(
                        div()
                            .when(!concepts.is_empty(), |el| {
                                el.debug_selector(|| "chat-concept-strip".into())
                            })
                            .child(self.directory_trigger(Kind::Concept, concepts.len(), cx)),
                    )
                    .when_some(dirty, |el, id| {
                        el.child(
                            div()
                                .debug_selector(move || format!("chat-concept-dirty:{id}"))
                                .size_1p5()
                                .rounded_full()
                                .bg(theme.warning),
                        )
                    })
                    .child(div().w_px().h_4().bg(theme.border_strong()))
                    .child(
                        div()
                            .when(materials > 0, |el| {
                                el.debug_selector(|| "chat-dock-strip".into())
                            })
                            .child(self.directory_trigger(Kind::Material, materials, cx)),
                    ),
            )
            .child(
                Button::new("switch-reading")
                    .small()
                    .outline()
                    .debug_selector(move || {
                        if reading {
                            "chat-dock-collapse".into()
                        } else {
                            "chat-resume".into()
                        }
                    })
                    .label(if reading {
                        "回到讨论"
                    } else if start {
                        "开始阅读"
                    } else {
                        "继续阅读"
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if start && !reading {
                            this.open_directory(Kind::Material, true, cx);
                            return;
                        }
                        if let Some(chat) = this.chat_mut() {
                            chat.directory.open = None;
                            chat.reader_collapsed = reading;
                            chat.dialogue.unread = false;
                        }
                        cx.notify();
                    })),
            )
            .into_any_element()
    }
}
