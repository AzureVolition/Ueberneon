//! 仅在对话中显示的会话历史。按本地日历分组，草稿不写入数据库。
use super::*;
use chrono::{Datelike, Local, NaiveDate};
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct History {
    pub collapsed: bool,
    pub overlay: bool,
    query: String,
    matched: HashSet<String>,
    error: Option<String>,
    rows: dialogue::Rows,
}

#[derive(Clone, Copy)]
enum Item {
    Heading(&'static str),
    Draft(usize),
    Saved(usize),
}

fn day_label(today: NaiveDate, day: NaiveDate) -> &'static str {
    let days = (today - day).num_days();
    let weekday = today.weekday().num_days_from_monday() as i64;
    match days {
        ..=0 => "今天",
        1 => "昨天",
        n if n <= weekday => "本周早些时候",
        n if n <= weekday + 7 => "上周",
        _ => "更早",
    }
}

impl WorkspaceView {
    pub(super) fn narrow_history(&self) -> bool {
        self.viewport_width <= 960.
    }
    pub(super) fn shows_history(&self) -> bool {
        !self.focus_mode
            && if self.narrow_history() {
                self.history.overlay
            } else {
                !self.history.collapsed
            }
    }
    pub(super) fn history_width(&self) -> f32 {
        (self.viewport_width * 0.24).clamp(290., 348.)
    }
    pub(super) fn conversation_width(&self) -> f32 {
        if self.shows_history() && !self.narrow_history() {
            self.viewport_width - self.history_width()
        } else {
            self.viewport_width
        }
    }
    pub(super) fn set_history(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.narrow_history() {
            self.history.overlay = open;
        } else {
            self.history.collapsed = !open;
        }
        cx.notify();
    }
    pub(super) fn refresh_history_matches(&mut self) {
        self.history.error = None;
        if self.history.query.is_empty() {
            self.history.matched.clear();
            return;
        }
        match self
            .material
            .store()
            .matching_session_ids(&self.history.query)
        {
            Ok(ids) => self.history.matched = ids,
            Err(e) => self.history.error = Some(format!("搜索失败 · {e}")),
        }
    }
    pub(super) fn reset_history_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.history_search
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.search_history(cx);
    }
    pub(super) fn search_history(&mut self, cx: &mut Context<Self>) {
        self.history.query = self.history_search.read(cx).value().trim().to_lowercase();
        self.refresh_history_matches();
        self.history.rows.0.scroll_to(gpui::ListOffset::default());
        cx.notify();
    }
    fn history_items(&self, cx: &App) -> Vec<Item> {
        let mut items = vec![];
        let today = Local::now().date_naive();
        let mut last = "";
        let mut push = |heading, item| {
            if last != heading {
                items.push(Item::Heading(heading));
                last = heading;
            }
            items.push(item);
        };
        let matches = |id: &str, title: &str| {
            let q = &self.history.query;
            q.is_empty()
                || self.history.matched.contains(id)
                || title.to_lowercase().contains(q)
                || self
                    .chat_tabs
                    .get(id)
                    .is_some_and(|c| c.input.read(cx).value().to_lowercase().contains(q))
        };
        for (ix, t) in self.tabs.iter().enumerate().rev() {
            if let TabKind::Chat { session_id } = &t.kind
                && !self.chat_sessions.iter().any(|s| &s.id == session_id)
                && matches(session_id, &t.title)
            {
                push("今天", Item::Draft(ix));
            }
        }
        for (ix, s) in self.chat_sessions.iter().enumerate() {
            if matches(&s.id, &s.title) {
                push(
                    day_label(today, s.updated_at.with_timezone(&Local).date_naive()),
                    Item::Saved(ix),
                );
            }
        }
        items
    }
    fn history_item(&self, item: Item, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let (id, title, saved) = match item {
            Item::Heading(label) => {
                return h_flex()
                    .w_full()
                    .px_3()
                    .pt_4()
                    .pb_2()
                    .gap_3()
                    .text_xs()
                    .text_color(theme.text_muted())
                    .child(label)
                    .child(div().flex_1().h_px().bg(theme.border))
                    .into_any_element();
            }
            Item::Draft(ix) => {
                let t = &self.tabs[ix];
                let TabKind::Chat { session_id } = &t.kind else {
                    return div().into_any_element();
                };
                (session_id, t.title.as_str(), None)
            }
            Item::Saved(ix) => {
                let s = &self.chat_sessions[ix];
                (&s.id, s.title.as_str(), Some(s))
            }
        };
        let chat = self.chat_tabs.get(id);
        let active = self.active_chat.as_ref() == Some(id);
        let draft = chat
            .map(|chat| chat.input.read(cx).value().trim().to_owned())
            .unwrap_or_default();
        let mut rounds = saved.map_or(0, |s| s.rounds);
        let mut preview = saved
            .map(|s| {
                if s.latest_question == title && !s.latest_answer.is_empty() {
                    &s.latest_answer
                } else {
                    &s.latest_question
                }
            })
            .map(String::as_str)
            .unwrap_or("");
        if let Some(c) = chat.filter(|c| c.asking) {
            rounds = rounds.max(c.messages.iter().filter(|m| m.role == "user").count() as i64);
            if let Some(question) = c.messages.iter().rfind(|m| m.role == "user") {
                preview = &question.content;
            }
        }
        let has_draft = !draft.is_empty();
        let preview = if has_draft {
            format!("草稿 · {draft}")
        } else if preview.is_empty() {
            "还没有提问".to_owned()
        } else {
            preview.to_owned()
        };
        let materials = self.dock_tab_count(id, cx);
        // 原始计数只用来跳过没有编辑记录的历史行，展示值与概念目录共用范围。
        let concepts = if chat.is_some() || saved.is_some_and(|s| s.edited_count > 0) {
            self.edited_concepts(id, cx).len()
        } else {
            0
        };
        let mut facts = vec![format!("{rounds} 轮")];
        if materials > 0 {
            facts.push(format!("{materials} 份材料"));
        }
        if concepts > 0 {
            facts.push(format!("{concepts} 个概念"));
        }
        let time = saved.map_or_else(
            || "未发送".to_string(),
            |s| {
                let when = s.updated_at.with_timezone(&Local);
                let fmt = if (Local::now().date_naive() - when.date_naive()).num_days() > 1 {
                    "%m/%d %H:%M"
                } else {
                    "%H:%M"
                };
                when.format(fmt).to_string()
            },
        );
        let key = id.clone();
        let menu = id.clone();
        let selector = id.clone();
        let label = if title.trim().is_empty() {
            "新对话"
        } else {
            title
        };
        let draft_tag = format!("history-draft-{id}");
        let facts = facts.join(" · ");
        let summary = format!("{label}　{facts}　{time}");
        let meta_selector = format!("history-info-{id}-{rounds}-{materials}-{concepts}");
        v_flex()
            .id(SharedString::from(format!("nav-session-{id}")))
            .debug_selector(move || format!("history-row-{selector}"))
            .w_full()
            .gap_1()
            .px_3()
            .py_2()
            .rounded_md()
            .cursor_pointer()
            .border_l_2()
            .border_color(if active {
                theme.neon()
            } else {
                gpui::transparent_black()
            })
            .when(active, |el| el.bg(theme.selection_fill()))
            .when(!active, |el| el.hover(|s| s.bg(theme.surface_hover())))
            .tooltip(theme::title_tooltip(summary))
            .child(
                h_flex()
                    .w_full()
                    .gap_1()
                    .child(
                        theme::ellipsis_line()
                            .min_w_0()
                            .flex_1()
                            .font_family(theme::READING_FONT)
                            .font_semibold()
                            .text_color(if active {
                                theme.neon()
                            } else {
                                theme.foreground
                            })
                            .child(label.to_owned()),
                    )
                    .when(saved.is_some(), |row| {
                        row.child(
                            Button::new(SharedString::from(format!("nav-session-menu-{id}")))
                                .xsmall()
                                .ghost()
                                .label("⋯")
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    cx.stop_propagation();
                                    this.open_chat_menu(&menu, w, cx)
                                })),
                        )
                    }),
            )
            .child(
                theme::ellipsis_line()
                    .text_sm()
                    .text_color(theme.text_muted())
                    .when(has_draft, |el| el.debug_selector(move || draft_tag.clone()))
                    .child(preview.split_whitespace().collect::<Vec<_>>().join(" ")),
            )
            .child(
                h_flex()
                    .debug_selector(move || meta_selector.clone())
                    .w_full()
                    .gap_1()
                    .mt_1()
                    .text_size(rems(0.72))
                    .text_color(theme.text_muted())
                    .child(theme::ellipsis_line().min_w_0().flex_1().child(facts))
                    .child(div().flex_none().child(time)),
            )
            .when(saved.is_some(), |el| {
                let menu = id.clone();
                el.on_mouse_down(
                    gpui::MouseButton::Right,
                    cx.listener(move |this, _, w, cx| {
                        cx.stop_propagation();
                        this.open_chat_menu(&menu, w, cx)
                    }),
                )
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.history.overlay = false;
                this.open_chat_session(&key, window, cx);
                if let Some(chat) = this.chat() {
                    window.focus(&chat.input.read(cx).focus_handle(cx), cx);
                }
            }))
            .into_any_element()
    }
    fn history_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let items = self.history_items(cx);
        let content = if items.is_empty() || self.history.error.is_some() {
            div()
                .p_3()
                .text_sm()
                .text_color(theme.text_muted())
                .child(
                    self.history
                        .error
                        .clone()
                        .unwrap_or_else(|| "没有找到相关对话".into()),
                )
                .into_any_element()
        } else {
            self.history
                .rows
                .view(items.len(), cx, move |ix, v, cx| {
                    v.history_item(items[ix], cx)
                })
                .flex_1()
                .min_h_0()
                .into_any_element()
        };
        v_flex()
            .debug_selector(|| "nav-sessions".into())
            .h_full()
            .w(px(self.history_width()))
            .flex_none()
            .px_3()
            .border_l_1()
            .border_color(theme.border)
            .when(self.narrow_history(), |el| {
                el.bg(theme.background).shadow_lg()
            })
            .child(
                h_flex()
                    .w_full()
                    .h(rems(3.25))
                    .flex_none()
                    .justify_between()
                    .child(
                        div()
                            .font_family(theme::READING_FONT)
                            .font_semibold()
                            .child("对话历史"),
                    )
                    .child(
                        Button::new("hide-history")
                            .debug_selector(|| "hide-history".into())
                            .small()
                            .ghost()
                            .label("收起 ›")
                            .on_click(cx.listener(|this, _, _, cx| this.set_history(false, cx))),
                    ),
            )
            .child(
                div()
                    .debug_selector(|| "history-search".into())
                    .flex_none()
                    .child(Input::new(&self.history_search).small()),
            )
            .child(content)
            .into_any_element()
    }
    pub(super) fn chat_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let body = self.chat_body(window, cx);
        let open = self.shows_history();
        let narrow = self.narrow_history();
        h_flex()
            .relative()
            .size_full()
            .min_w_0()
            .child(
                div()
                    .debug_selector(|| "conversation-area".into())
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(body),
            )
            .when(open && !narrow, |el| el.child(self.history_panel(cx)))
            .when(open && narrow, |el| {
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .occlude()
                        .child(div().absolute().inset_0().on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| this.set_history(false, cx)),
                        ))
                        .child(
                            div()
                                .absolute()
                                .right_0()
                                .top_0()
                                .h_full()
                                .w(px(self.history_width()))
                                .occlude()
                                .child(self.history_panel(cx)),
                        ),
                )
            })
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                if e.keystroke.key == "escape"
                    && this.shows_history()
                    && (this.narrow_history()
                        || this
                            .history_search
                            .read(cx)
                            .focus_handle(cx)
                            .is_focused(window))
                {
                    this.set_history(false, cx);
                    if let Some(c) = this.chat() {
                        window.focus(&c.input.read(cx).focus_handle(cx), cx);
                    }
                    cx.stop_propagation();
                }
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::day_label;
    use chrono::NaiveDate;
    #[test]
    fn calendar_groups_respect_mondays_and_month_boundaries() {
        let today = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        for (days, expected) in [
            (0, "今天"),
            (1, "昨天"),
            (3, "本周早些时候"),
            (4, "上周"),
            (10, "上周"),
            (11, "更早"),
        ] {
            assert_eq!(day_label(today, today - chrono::Days::new(days)), expected);
        }
    }
}
