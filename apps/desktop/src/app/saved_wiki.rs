//! 知识页阅读使用编辑器正文，同项目关联只从已保存的 Markdown 派生。
use super::*;
use ueberneon_domain::WikiKind;
use ueberneon_storage::{markdown, wiki::wiki_links};

struct Card {
    page: WikiPage,
    kind: WikiKind,
    summary: String,
    body: String,
    discussions: Vec<(String, String)>,
}

#[derive(Default)]
pub(super) struct Comparison {
    source: String,
    loading: Option<Task<()>>,
    cards: Vec<Card>,
    discussions: Vec<(String, String)>,
    selected: Option<usize>,
    filter: Option<WikiKind>,
    error: Option<String>,
}

impl Comparison {
    fn load(store: &Store, main: &WikiPage, body: &str) -> anyhow::Result<Self> {
        let mut result = Self {
            source: main.id.clone(),
            discussions: store.wiki_discussions(&main.id)?,
            ..Self::default()
        };
        let Some(project) = main.project_id.as_deref() else {
            return Ok(result);
        };
        let outgoing = wiki_links(body);
        for page in store.pages_for_project(project)? {
            if page.id == main.id {
                continue;
            }
            let raw = match store.saved_markdown(&page) {
                Ok(Some(raw)) => raw,
                Ok(None) => continue,
                Err(e) => {
                    result.error = Some(format!("无法读取 {} · {e}", page.path));
                    continue;
                }
            };
            let (front, body) = markdown::split_frontmatter(&raw);
            if !outgoing.contains(&page.id) && !wiki_links(body).contains(&main.id) {
                continue;
            }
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
                page,
                kind,
                summary,
                body: body.trim().to_owned(),
            });
        }
        result.cards.sort_by_key(|c| match c.kind {
            WikiKind::Insight => 0,
            WikiKind::Question => 1,
            WikiKind::Relation => 2,
            WikiKind::Concept => 3,
        });
        Ok(result)
    }
}

impl WorkspaceView {
    fn load_comparison(&mut self, page: WikiPage, cx: &mut Context<Self>) {
        let source = page.id.clone();
        let material = self.material.clone();
        let body = self.page_source(cx);
        let task = cx.spawn(async move |view, cx| {
            let id = page.id.clone();
            let result = cx
                .background_spawn(async move { Comparison::load(material.store(), &page, &body) })
                .await;
            let _ = view.update(cx, |view, cx| {
                if view
                    .wiki_comparison
                    .as_ref()
                    .is_some_and(|c| c.source == id)
                {
                    view.wiki_comparison = Some(result.unwrap_or_else(|e| Comparison {
                        source: id,
                        error: Some(format!("读取关联失败 · {e}")),
                        ..Default::default()
                    }));
                    cx.notify();
                }
            });
        });
        self.wiki_comparison = Some(Comparison {
            source,
            loading: Some(task),
            ..Default::default()
        });
    }

    pub(super) fn open_wiki_target(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.selected_id();
        if current.as_deref() == Some(id) {
            return;
        }
        if !self.rows.iter().any(|r| r.concept.id == id) {
            self.stash_knowledge_draft(cx);
            self.search.update(cx, |s, cx| s.set_value("", window, cx));
            self.reload(window, cx);
            // reload 已把原稿装进编辑器。再次收起会删掉刚暂存的未保存修改。
            if self.rows.iter().any(|r| r.concept.id == id) {
                self.knowledge_active = None;
            }
        }
        let Some(ix) = self.rows.iter().position(|r| r.concept.id == id) else {
            self.status = "当前项目找不到链接的目标文件".into();
            return;
        };
        let mut back = std::mem::take(&mut self.wiki_back);
        if back.last().is_some_and(|prev| prev == id) {
            back.pop();
        } else if let Some(current) = current {
            back.push(current)
        }
        self.open_concept(ix, window, cx);
        self.set_page_mode(PageMode::Read, cx);
        self.wiki_back = back;
        cx.notify();
    }

    pub(super) fn knowledge_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let body = self.page_body_view(cx);
        let Some(page) = self
            .selected_row()
            .and_then(|row| row.page.clone())
            .filter(|p| self.page_mode == PageMode::Read && p.project_id.is_some())
        else {
            return body;
        };
        if self
            .wiki_comparison
            .as_ref()
            .is_none_or(|lib| lib.source != page.id)
        {
            self.load_comparison(page.clone(), cx);
        }
        let lib = self.wiki_comparison.as_ref().unwrap();
        let theme = cx.theme().clone();
        let index = lib.cards.len();
        let filtered: Vec<_> = (0..index)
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
            let count = lib
                .cards
                .iter()
                .filter(|card| kind.is_none_or(|k| k == card.kind))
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
                        if let Some(lib) = this.wiki_comparison.as_mut() {
                            lib.filter = kind;
                            lib.selected = None;
                        }
                        cx.notify()
                    })),
            );
        }
        let mut right = v_flex()
            .id(ElementId::Name(format!("wiki-related-{}", page.id).into()))
            .debug_selector(|| "wiki-related".into())
            .w(relative(0.38))
            .max_w(px(450.))
            .flex_none()
            .h_full()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .p_3()
            .gap_2()
            .border_l_1()
            .border_color(theme.border)
            .child(div().font_semibold().child("对照阅读"))
            .child(tabs);
        if lib.loading.is_some() {
            right = right.child("正在读取关联…");
        } else if let Some(error) = &lib.error {
            right = right.child(error.clone());
        } else if filtered.is_empty() {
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
                    .debug_selector({
                        let kind = c.kind.key();
                        move || format!("wiki-preview-{kind}")
                    })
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
                        if let Some(lib) = this.wiki_comparison.as_mut() {
                            lib.selected = Some(i)
                        }
                        cx.notify()
                    })),
            );
            if active {
                right = right.child(self.saved_article(c, i, cx))
            }
        }

        let left = v_flex()
            .id("wiki-main")
            .debug_selector(|| "wiki-main".into())
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .child(self.wiki_actions(&page, index, false, &lib.discussions, cx))
            .child(body);
        h_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(left)
            .child(right)
            .into_any_element()
    }

    fn saved_article(&self, c: &Card, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let (body, images, _, _) = markdown_with_formulas(
            &mut **self.math.lock().unwrap_or_else(|e| e.into_inner()),
            &c.body,
            &color_hex(theme.foreground),
        );

        let article =
            markdown_view(format!("saved-{}", c.page.id), body, Arc::new(images)).on_link_click(
                wiki_link::handler(cx.entity().downgrade(), Some(c.page.id.clone()), None),
            );
        v_flex()
            .w_full()
            .gap_2()
            .child(self.wiki_actions(&c.page, i, true, &c.discussions, cx))
            .child(
                div()
                    .font_family(theme::READING_FONT)
                    .line_height(relative(1.85))
                    .child(article),
            )
            .into_any_element()
    }

    fn wiki_actions(
        &self,
        page: &WikiPage,
        i: usize,
        preview: bool,
        discussions: &[(String, String)],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let text = format!("[{}](wiki:{})", page.title.replace(']', "\\]"), page.id);
        let mut actions = h_flex().px_2().py_1().flex_wrap().gap_1().child(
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
            let id = page.id.clone();
            actions = actions.child(
                Button::new(("wiki-expand", i))
                    .xsmall()
                    .outline()
                    .label("独立阅读")
                    .on_click(cx.listener(move |this, _, w, cx| this.open_wiki_target(&id, w, cx))),
            );
        } else if let Some(id) = self.wiki_back.last().cloned() {
            actions = actions.child(
                Button::new("wiki-back")
                    .xsmall()
                    .outline()
                    .label("返回")
                    .on_click(cx.listener(move |this, _, w, cx| this.open_wiki_target(&id, w, cx))),
            );
        }
        let page = page.clone();
        actions = actions.child(
            Button::new(("wiki-edit", i))
                .xsmall()
                .outline()
                .label("在对话中编辑")
                .on_click(cx.listener(move |this, _, w, cx| this.edit_saved_wiki(&page, w, cx))),
        );
        for (session, title) in discussions {
            let session = session.clone();
            actions = actions.child(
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
        actions.into_any_element()
    }
}

impl WorkspaceView {
    /// 只有显式点编辑才在对话中打开工作副本。没有合适的会话时开独立草稿，不改变原会话范围。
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

        let lib = Comparison::load(&s, &a, &s.page_body(&a)?)?;
        assert_eq!(
            lib.cards.iter().map(|c| c.kind).collect::<Vec<_>>(),
            [
                WikiKind::Insight,
                WikiKind::Question,
                WikiKind::Question,
                WikiKind::Relation
            ]
        );
        assert_eq!(Comparison::load(&s, &b, "正文")?.cards.len(), 1);
        assert_eq!(Comparison::load(&s, &q, &link)?.cards[0].page.id, a.id);
        assert_eq!(
            lib.cards.iter().find(|c| c.page.id == q.id).unwrap().body,
            link
        );
        assert!(wiki_link::target(&s, &a.id, "wiki:not-found").is_err());
        Ok(())
    }
}
