//! 材料里的只读 Wiki。关联从已保存的 Markdown 本地派生，不打开编辑页签。
use super::*;
use std::collections::BTreeSet;
use ueberneon_domain::WikiKind;
use ueberneon_storage::{markdown, wiki::wiki_links};

struct Card {
    page: WikiPage,
    project: String,
    kind: WikiKind,
    summary: String,
    body: String,
    links: BTreeSet<String>,
    discussions: Vec<(String, String)>,
}

#[derive(Default)]
pub(super) struct Library {
    loading: Option<Task<()>>,
    cards: Vec<Card>,
    current: Option<usize>,
    history: Vec<(usize, Option<usize>, Option<WikiKind>)>,
    selected: Option<usize>,
    filter: Option<WikiKind>,
    error: Option<String>,
}

impl Library {
    pub(super) fn load(store: &Store) -> anyhow::Result<Self> {
        let mut result = Self::default();
        for project in store.list_projects()? {
            for page in store.pages_for_project(&project.id)? {
                let raw = match store.saved_markdown(&page) {
                    Ok(Some(raw)) => raw,
                    Ok(None) => continue,
                    Err(e) => {
                        result.error = Some(format!("无法读取 {} · {e}", page.path));
                        continue;
                    }
                };
                let (front, body) = markdown::split_frontmatter(&raw);
                let field = |key| front.and_then(|header| markdown::frontmatter_field(header, key));
                let kind = WikiKind::from_header(field("type").as_deref().unwrap_or("concept"));
                let summary = field("description").unwrap_or_else(|| {
                    truncate(
                        body.lines()
                            .map(str::trim)
                            .find(|s| !s.is_empty() && !s.starts_with('#'))
                            .unwrap_or(""),
                        80,
                    )
                });
                result.cards.push(Card {
                    discussions: store.wiki_discussions(&page.id)?,
                    links: wiki_links(body),
                    page,
                    kind,
                    project: project.name.clone(),
                    summary,
                    body: body.trim().to_owned(),
                });
            }
        }
        Ok(result)
    }
    fn related(&self, index: usize) -> Vec<usize> {
        let main = &self.cards[index];
        let mut matches: Vec<_> = self
            .cards
            .iter()
            .enumerate()
            .filter(|(i, c)| {
                *i != index
                    && c.page.project_id == main.page.project_id
                    && (main.links.contains(&c.page.id) || c.links.contains(&main.page.id))
            })
            .map(|(i, _)| i)
            .collect();
        matches.sort_by_key(|&i| match self.cards[i].kind {
            WikiKind::Insight => 0,
            WikiKind::Question => 1,
            WikiKind::Relation => 2,
            WikiKind::Concept => 3,
        });
        matches
    }
    fn navigate(&mut self, index: usize) {
        if self.current == Some(index) {
            return;
        }
        if let Some(i) = self.current {
            self.history.push((i, self.selected, self.filter))
        }
        self.current = Some(index);
        self.selected = None;
        self.filter = None;
        self.error = None;
    }
    fn back(&mut self) {
        if let Some((i, selected, filter)) = self.history.pop() {
            self.current = Some(i);
            self.selected = selected;
            self.filter = filter;
        } else {
            self.current = None;
        }
        self.error = None;
    }
    fn follow(&mut self, store: &Store, source: &str, url: &str) {
        match wiki_link::target(store, source, url) {
            Ok(page) => {
                if let Some(i) = self.cards.iter().position(|c| c.page.id == page.id) {
                    self.navigate(i)
                } else {
                    self.error = Some("目标还没有保存版，请先保存或刷新目录".into())
                }
            }
            Err(e) => self.error = Some(format!("链接无法打开 · {e}")),
        }
    }
}

impl WorkspaceView {
    pub(super) fn show_wiki_library(&mut self, cx: &mut Context<Self>) {
        // 将任务挂在本次目录上。退出或重新刷新时一并取消，旧结果不能重新打开目录。
        let previous = self
            .saved_wiki
            .as_ref()
            .and_then(|lib| lib.current.map(|i| lib.cards[i].page.id.clone()));
        let material = self.material.clone();
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_spawn(async move { Library::load(material.store()) })
                .await;
            let _ = view.update(cx, |view, cx| {
                if view.saved_wiki.is_none() {
                    return;
                }
                let mut list = result.unwrap_or_else(|e| Library {
                    error: Some(format!("读取 Wiki 失败 · {e}")),
                    ..Default::default()
                });
                if let Some(id) = previous {
                    list.current = list.cards.iter().position(|card| card.page.id == id);
                }
                view.saved_wiki = Some(list);
                cx.notify();
            });
        });
        self.saved_wiki = Some(Library {
            loading: Some(task),
            ..Default::default()
        });
        cx.notify()
    }

    pub(super) fn saved_wiki_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let lib = self.saved_wiki.as_ref().unwrap();
        let theme = cx.theme().clone();
        let header = h_flex()
            .gap_2()
            .px_3()
            .py_2()
            .items_center()
            .border_b_1()
            .border_color(theme.border)
            .child(
                Button::new("wiki-exit")
                    .small()
                    .ghost()
                    .label("材料库")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.saved_wiki = None;
                        cx.notify()
                    })),
            )
            .when(lib.current.is_some(), |row| {
                row.child(
                    Button::new("wiki-back")
                        .small()
                        .outline()
                        .label("返回")
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(lib) = this.saved_wiki.as_mut() {
                                lib.back()
                            }
                            cx.notify()
                        })),
                )
            })
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .child(format!("已保存 Wiki · {}", lib.cards.len())),
            )
            .child(div().flex_1())
            .child(
                Button::new("wiki-refresh")
                    .small()
                    .ghost()
                    .label("刷新目录")
                    .on_click(cx.listener(|this, _, _, cx| this.show_wiki_library(cx))),
            );
        let mut root = v_flex().size_full().child(header);
        if lib.loading.is_some() {
            return root
                .child(div().p_4().child("读取已保存的 Wiki…"))
                .into_any_element();
        }
        if let Some(msg) = lib.error.clone() {
            root = root.child(div().px_3().text_sm().text_color(theme.warning).child(msg))
        }
        let Some(index) = lib.current else {
            let mut list = v_flex()
                .id("wiki-catalog")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p_4()
                .gap_1();
            if lib.cards.is_empty() {
                list = list.child(
                    div()
                        .p_4()
                        .child("在知识或对话中保存 Wiki 后，就能在这里阅读。"),
                )
            }
            for (i, c) in lib.cards.iter().enumerate() {
                list = list.child(
                    v_flex()
                        .id(("saved-wiki", i))
                        .p_3()
                        .gap_1()
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.muted))
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.text_muted())
                                .child(format!(
                                    "{}   /   {}   ·   {}",
                                    c.project,
                                    c.page.path,
                                    c.kind.label()
                                )),
                        )
                        .child(div().font_semibold().child(c.page.title.clone()))
                        .child(theme::ellipsis_line().text_sm().child(c.summary.clone()))
                        .on_click(cx.listener(move |this, _, _, cx| this.read_saved_card(i, cx))),
                );
            }
            return root.child(list).into_any_element();
        };
        let related = lib.related(index);
        let filtered: Vec<_> = related
            .iter()
            .copied()
            .filter(|&i| lib.filter.is_none_or(|k| lib.cards[i].kind == k))
            .collect();
        let selected = lib
            .selected
            .filter(|i| filtered.contains(i))
            .or_else(|| filtered.first().copied());
        let mut tabs = h_flex().gap_1().flex_wrap().items_center();
        for (n, kind) in [
            None,
            Some(WikiKind::Insight),
            Some(WikiKind::Question),
            Some(WikiKind::Relation),
            Some(WikiKind::Concept),
        ]
        .into_iter()
        .enumerate()
        {
            let count = related
                .iter()
                .filter(|&&i| kind.is_none_or(|k| k == lib.cards[i].kind))
                .count();
            if count == 0 && kind.is_some() {
                continue;
            }
            tabs = tabs.child(
                Button::new(("wiki-filter", n))
                    .xsmall()
                    .when(lib.filter == kind, |b| b.primary())
                    .label(format!(
                        "{} {count}",
                        kind.map(WikiKind::label).unwrap_or("全部")
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(lib) = this.saved_wiki.as_mut() {
                            lib.filter = kind;
                            lib.selected = None;
                        }
                        cx.notify()
                    })),
            );
        }
        let mut right = v_flex()
            .id(("wiki-related", index))
            .debug_selector(|| "wiki-related".into())
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .p_3()
            .gap_2()
            .border_l_1()
            .border_color(theme.border)
            .child(div().font_semibold().child("对照阅读"))
            .child(tabs);
        if filtered.is_empty() {
            right = right.child(
                div()
                    .text_sm()
                    .text_color(theme.text_muted())
                    .child("暂无关联。可在其他页面粘贴本页的 Wiki 链接。"),
            )
        }
        for i in filtered {
            let c = &lib.cards[i];
            let active = selected == Some(i);
            right = right.child(
                v_flex()
                    .id(("wiki-preview", i))
                    .cursor_pointer()
                    .rounded_md()
                    .p_2()
                    .gap_1()
                    .when(active, |el| el.bg(theme.muted))
                    .hover(|s| s.bg(theme.muted))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.primary)
                            .child(c.kind.label()),
                    )
                    .child(div().text_sm().font_semibold().child(c.page.title.clone()))
                    .when(!active, |el| {
                        el.child(
                            div()
                                .text_sm()
                                .text_color(theme.text_muted())
                                .child(truncate(&c.summary, 96)),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(lib) = this.saved_wiki.as_mut() {
                            lib.selected = Some(i)
                        }
                        cx.notify()
                    })),
            );
            if active {
                right = right.child(self.saved_article(c, i, true, cx))
            }
        }
        let left = v_flex()
            .id(("wiki-main", index))
            .debug_selector(|| "wiki-main".into())
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .p_4()
            .child(self.saved_article(&lib.cards[index], index, false, cx));
        root.child(
            h_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(left)
                .child(right),
        )
        .into_any_element()
    }
    pub(super) fn read_saved_card(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(lib) = self.saved_wiki.as_mut()
            && i < lib.cards.len()
        {
            lib.navigate(i)
        }
        cx.notify()
    }
    fn saved_article(
        &self,
        c: &Card,
        i: usize,
        preview: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let (body, images, _, _) = markdown_with_formulas(
            &mut **self.math.lock().unwrap_or_else(|e| e.into_inner()),
            &c.body,
            &color_hex(theme.foreground),
        );
        let owner = cx.entity().downgrade();
        let id = c.page.id.clone();
        let article = markdown_view(format!("saved-{}", c.page.id), body, Arc::new(images))
            .on_link_click(move |url, _, _, cx| {
                if url.starts_with("https://")
                    || url.starts_with("http://")
                    || url.starts_with("mailto:")
                {
                    cx.open_url(url);
                    return;
                }
                let _ = owner.update(cx, |view, cx| {
                    if let Some(lib) = view.saved_wiki.as_mut() {
                        lib.follow(view.material.store(), &id, url)
                    }
                    cx.notify()
                });
            });
        let text = format!("[{}](wiki:{})", c.page.title.replace(']', "\\]"), c.page.id);
        let mut actions = h_flex().flex_wrap().gap_1().child(
            Button::new(("wiki-copy", i))
                .xsmall()
                .ghost()
                .label("复制链接")
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.clone()));
                    this.status = "已复制 Wiki 链接".into();
                    cx.notify()
                })),
        );
        if preview {
            actions = actions.child(
                Button::new(("wiki-expand", i))
                    .xsmall()
                    .outline()
                    .label("独立阅读")
                    .on_click(cx.listener(move |this, _, _, cx| this.read_saved_card(i, cx))),
            )
        }
        let page = c.page.clone();
        actions = actions.child(
            Button::new(("wiki-edit", i))
                .xsmall()
                .outline()
                .label("在对话中编辑")
                .on_click(cx.listener(move |this, _, w, cx| this.edit_saved_wiki(&page, w, cx))),
        );
        let mut view = v_flex()
            .w_full()
            .gap_2()
            .child(actions)
            .when(!preview, |v| {
                v.child(
                    div()
                        .text_xs()
                        .text_color(theme.text_muted())
                        .child(format!(
                            "{} / {} · {}",
                            c.project,
                            c.page.path,
                            c.kind.label()
                        )),
                )
            })
            .when(!c.body.starts_with("# ") && !preview, |v| {
                v.child(div().text_xl().font_semibold().child(c.page.title.clone()))
            })
            .child(
                div()
                    .font_family(theme::READING_FONT)
                    .line_height(relative(1.85))
                    .child(article),
            );
        for (session, title) in &c.discussions {
            let session = session.clone();
            view = view.child(
                Button::new(ElementId::Name(format!("wiki-{i}-{session}").into()))
                    .small()
                    .ghost()
                    .label(format!("回看讨论 · {}", truncate(title, 25)))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.open_chat_session(&session, w, cx);
                        if let Some(chat) = this.chat_mut() {
                            chat.reader_collapsed = true;
                            chat.pane = ChatPane::Conversation
                        }
                        cx.notify();
                    })),
            );
        }
        view.into_any_element()
    }
}

impl WorkspaceView {
    /// 只有显式点编辑才从材料切换到工作副本。没有合适的会话时开独立草稿，不改变原会话范围。
    pub(super) fn edit_saved_wiki(
        &mut self,
        page: &WikiPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = page.project_id.as_ref() else {
            return;
        };
        if self.chat_projects().contains(project) {
            self.resume_discussion(window, cx);
        } else {
            let id = Store::next_id("session");
            self.open_chat_session(&id, window, cx);
            let scope = vec![project.clone()];
            if let Some(chat) = self.chat_mut() {
                chat.project_ids = scope.clone();
                chat.reader_pane
                    .update(cx, |pane, _| pane.project_scope = scope);
            }
        }
        let Some(session) = self.active_chat.clone() else {
            return;
        };
        if self.show_chat_wiki(&session, &page.id, cx)
            && let Some(chat) = self.chat()
        {
            chat.reader_pane.update(cx, |pane, cx| {
                pane.ensure_concept_loaded(window, cx);
                pane.concept_edit = true;
                cx.notify()
            });
        }
    }
}

impl WorkspaceView {
    pub(super) fn create_related_wiki(
        &mut self,
        source: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let store = self.material.store();
        let page = store
            .get_page(source)?
            .ok_or_else(|| anyhow::anyhow!("找不到原页面"))?;
        let project = page
            .project_id
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("请先选择项目"))?;
        anyhow::ensure!(
            self.chat_projects().contains(project),
            "当前对话未绑定原项目"
        );
        let dir = std::path::Path::new(&page.path)
            .parent()
            .and_then(|p| p.to_str())
            .unwrap_or("");
        let title = self.new_concept.read(cx).value().trim().to_owned();
        let created = self
            .knowledge
            .create_wiki_in(project, dir, &title, self.wiki_kind)?;
        let session = self
            .active_chat
            .clone()
            .ok_or_else(|| anyhow::anyhow!("没有当前会话"))?;
        let body = format!(
            "# {title}\n\n[{}](wiki:{source})\n",
            page.title.replace(']', "\\]")
        );
        self.knowledge.save_page_content(&created.id, &body, None)?;
        store.touch_session_concept(&session, &created.id, Some(&created.id), &title)?;
        self.knowledge_dialog = None;
        if let Some(created) = store.get_page(&created.id)? {
            self.edit_saved_wiki(&created, window, cx);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;
    #[test]
    fn saved_wiki_groups_distinct_cards_without_following_cycles() -> anyhow::Result<()> {
        let s = Store::open_in_memory()?;
        let project = s.create_project(
            "图形学",
            &s.workspace().root().join("math").to_string_lossy(),
        )?;
        let add = |name: &str, kind: &str, body: &str| -> anyhow::Result<WikiPage> {
            let page = s.create_page_in(&project.id, "", name, body, kind)?;
            s.mark_file_state(&page.id, ueberneon_domain::ConceptStatus::Saved)?;
            Ok(page)
        };
        let a = add("甲", "concept", "正文")?;
        let b = add("乙", "concept", "正文")?;
        let link = format!("[甲](wiki:{}) [甲](wiki:{})", a.id, a.id);
        let q = add("一问", "question", &link)?;
        add("二问", "question", &link)?;
        add("比较", "relation", &format!("{link} [乙](wiki:{})", b.id))?;
        add("直觉", "insight", &link)?;
        s.save_page_body(&a, &format!("[一问](wiki:{})", q.id), None)?;
        s.mark_file_state(&a.id, ueberneon_domain::ConceptStatus::Saved)?;
        s.save_page_body(&q, "不应展示工作副本", None)?;
        let mut lib = Library::load(&s)?;
        let index = |id: &str| lib.cards.iter().position(|c| c.page.id == id).unwrap();
        let (ai, bi, qi) = (index(&a.id), index(&b.id), index(&q.id));
        assert_eq!(
            lib.related(ai)
                .iter()
                .map(|&i| lib.cards[i].kind)
                .collect::<Vec<_>>(),
            [
                WikiKind::Insight,
                WikiKind::Question,
                WikiKind::Question,
                WikiKind::Relation
            ]
        );
        assert_eq!(lib.related(bi).len(), 1);
        assert_eq!(lib.related(qi), [ai]);
        lib.navigate(ai);
        lib.follow(&s, &a.id, &format!("wiki:{}", q.id));
        assert_eq!(lib.current, Some(qi));
        lib.back();
        assert_eq!(lib.current, Some(ai));
        lib.follow(&s, &a.id, "wiki:not-found");
        assert!(lib.error.is_some());
        Ok(())
    }
}
