//! 一份模型原文，两种展开策略。只在顶层二级标题处切分。
use super::*;
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum BubbleMode {
    #[default]
    Reading,
    Preview,
    Talking,
}

impl BubbleMode {
    fn opacity(self) -> f32 {
        match self {
            Self::Reading => 0.25,
            Self::Preview => 0.60,
            Self::Talking => 1.,
        }
    }
}

#[derive(Default)]
pub(super) struct BubbleFade {
    pub mode: BubbleMode,
    transition: Option<(Instant, f32)>,
}

impl BubbleFade {
    const DURATION: Duration = Duration::from_millis(200);

    fn sample(&self, now: Instant) -> (f32, bool) {
        let target = self.mode.opacity();
        if let Some((start, from)) = self.transition {
            let t = now.duration_since(start).as_secs_f32() / Self::DURATION.as_secs_f32();
            if t < 1. {
                let eased = t * t * (3. - 2. * t);
                return (from + (target - from) * eased, true);
            }
        }
        (target, false)
    }

    // 反向时从当前亮度起步，重复滚轮事件和流式重绘不延长动画。
    fn change(&mut self, mode: BubbleMode, now: Instant, reduce_motion: bool) -> bool {
        if mode == self.mode {
            return false;
        }
        let (from, _) = self.sample(now);
        self.transition = (!reduce_motion && from != mode.opacity()).then_some((now, from));
        self.mode = mode;
        true
    }

    pub fn opacity(&self, window: &Window, cx: &gpui::App) -> f32 {
        if cx.reduce_motion() {
            return self.mode.opacity();
        }
        let (opacity, animating) = self.sample(Instant::now());
        if animating {
            window.request_animation_frame();
        }
        opacity
    }
}

impl WorkspaceView {
    pub(super) fn set_bubble_mode(&mut self, mode: BubbleMode, cx: &mut Context<Self>) {
        if let Some(chat) = self.chat_mut()
            && !chat.reader_collapsed
            && chat
                .dialogue
                .fade
                .change(mode, Instant::now(), cx.reduce_motion())
        {
            cx.notify();
        }
    }
}

#[derive(Default)]
pub(in crate::app) struct Dialogue {
    // 只保存用户对各个视图默认值的改变。
    pub toggles: HashMap<String, bool>,
    pub discussion: ScrollHandle,
    pub bubble: ScrollHandle,
    pub log: Rows,
    pub turns: Rows,
    pub past: Rows,
    pub history: bool,
    pub hidden: bool,
    pub left: bool,
    pub large: bool,
    pub fade: BubbleFade,
    pub unread: bool,
}

pub(super) struct Rows(pub gpui::ListState);

impl Default for Rows {
    fn default() -> Self {
        Self(gpui::ListState::new(0, gpui::ListAlignment::Top, px(240.)))
    }
}

impl Rows {
    pub fn view(
        &self,
        count: usize,
        cx: &Context<WorkspaceView>,
        mut draw: impl FnMut(usize, &WorkspaceView, &mut Context<WorkspaceView>) -> AnyElement + 'static,
    ) -> gpui::List {
        let old = self.0.item_count();
        if old != count {
            let shared = old.min(count);
            self.0.splice(shared..old, count - shared);
        }
        let weak = cx.entity().downgrade();
        gpui::list(self.0.clone(), move |ix, _, cx| {
            weak.update(cx, |view, cx| draw(ix, view, cx))
                .unwrap_or_else(|_| div().into_any_element())
        })
        .w_full()
    }
}

impl Dialogue {
    // 持久化后消息会获得数据库 id。只迁移这一轮、对应文本块的交互状态。
    pub(super) fn finish_stream(
        &mut self,
        session: &str,
        round: usize,
        blocks: &[LiveBlock],
        history: &[RenderedTurn],
    ) {
        let Some(last) = history.iter().rposition(|m| m.role == "user") else {
            return;
        };
        let mut replies = history[last + 1..]
            .iter()
            .filter(|m| m.role == "assistant" && !m.content.is_empty());
        for (ix, block) in blocks.iter().enumerate() {
            let LiveBlock::Text(text) = block else {
                continue;
            };
            let Some(saved) = replies.find(|m| m.content.trim() == text.trim()) else {
                continue;
            };
            for mode in ["mini", "full"] {
                let from = format!("reply-{mode}-live-{session}-{round}-text-{ix}");
                let to = format!("reply-{mode}-{}", saved.id);
                let keys = self
                    .toggles
                    .keys()
                    .filter(|k| {
                        *k == &from
                            || k.strip_prefix(&from)
                                .is_some_and(|rest| rest.starts_with("-section-"))
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                for k in keys {
                    if let Some(value) = self.toggles.remove(&k) {
                        self.toggles.insert(k.replacen(&from, &to, 1), value);
                    }
                }
            }
        }
    }
}

struct Section<'a> {
    title: &'a str,
    body: &'a str,
    body_offset: usize,
    offset: usize,
}

fn split_reply(text: &str) -> (&str, Vec<Section<'_>>) {
    let mut headings = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    let mut math = false;
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let offset = start;
        start += line.len();
        let trimmed = line.trim();
        if let Some((marker, len)) = fence {
            if trimmed.len() >= len && trimmed.chars().all(|ch| ch == marker) {
                fence = None;
            }
            continue;
        }
        if !math && let Some(marker @ ('`' | '~')) = trimmed.chars().next() {
            let n = trimmed.chars().take_while(|&ch| ch == marker).count();
            if n >= 3 {
                fence = Some((marker, n));
                continue;
            }
        }
        if trimmed.matches("$$").count() % 2 == 1
            || (trimmed.starts_with("\\[") != trimmed.ends_with("\\]"))
        {
            math = !math;
            continue;
        }
        if !math
            && let Some(label) = line.strip_prefix("## ")
            && !label.trim().is_empty()
        {
            headings.push((offset, start, label.trim()));
        }
    }
    let lead = &text[..headings.first().map_or(text.len(), |h| h.0)];
    let parts = headings
        .iter()
        .enumerate()
        .map(|(i, &(offset, begin, title))| {
            let end = headings.get(i + 1).map_or(text.len(), |h| h.0);
            Section {
                title,
                body: &text[begin..end],
                body_offset: begin,
                offset,
            }
        })
        .collect();
    (lead, parts)
}

fn long_lead(lead: &str) -> bool {
    lead.chars().nth(160).is_some() || lead.lines().nth(5).is_some()
}

fn preview(lead: &str) -> String {
    // 预览作为普通文本，绝不把不完整的公式或代码送入 Markdown 渲染器。
    let end = ["$$", "$", "\u{60}", "~~~", "\\[", "\\("]
        .iter()
        .filter_map(|pat| lead.find(pat))
        .min()
        .unwrap_or(lead.len());
    let line = lead[..end].lines().take(3).collect::<Vec<_>>().join(" ");
    if line.trim().is_empty() {
        "展开查看完整回答".into()
    } else {
        format!("{}…", line.chars().take(135).collect::<String>().trim_end())
    }
}

impl WorkspaceView {
    fn toggle_reply(&mut self, key: &str, open: bool, cx: &mut Context<Self>) {
        if let Some(chat) = self.chat_mut() {
            let toggles = &mut chat.dialogue.toggles;
            toggles.insert(key.to_owned(), open);
            cx.notify();
        }
    }

    fn disclosure(&self, key: String, label: String, next: bool, cx: &mut Context<Self>) -> Button {
        let selector = key.clone();
        Button::new(SharedString::from(key.clone()))
            .debug_selector(move || selector.clone())
            .xsmall()
            .ghost()
            .label(label)
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_reply(&key, next, cx)))
    }

    pub(super) fn citation_disclosure(
        &self,
        turn: &RenderedTurn,
        mini: bool,
        cx: &mut Context<Self>,
    ) -> (Button, bool) {
        let mode = if mini { "mini" } else { "full" };
        let key = format!("citations-{mode}-{}", turn.id);
        let expanded = self
            .chat()
            .and_then(|chat| chat.dialogue.toggles.get(&key))
            .copied()
            .unwrap_or(false);
        let arrow = if expanded { "▾" } else { "▸" };
        let label = format!("{arrow} 引用（{}）", turn.citations.len());
        (self.disclosure(key, label, !expanded, cx).small(), expanded)
    }

    pub(super) fn reply(
        &self,
        id: &str,
        content: &str,
        mini: bool,
        turn: Option<&RenderedTurn>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let live = turn.is_none();
        let theme = cx.theme().clone();
        let chat = self.chat().expect("对话中的回答");
        let open =
            |key: &str, default: bool| chat.dialogue.toggles.get(key).copied().unwrap_or(default);
        let key = format!("reply-{}-{id}", if mini { "mini" } else { "full" });
        let (lead, parts) = split_reply(content);
        let long = long_lead(lead);
        let collapsed = !open(&key, !(mini && long));
        let shell = cx.weak_entity();
        let render = |suffix: usize, text: &str, offset: usize| {
            let k = format!("{key}-{suffix}");
            let Some(turn) = turn.filter(|t| t.links.has_markers()) else {
                let (md, images) =
                    self.chat_markdown(&k, text, !live, &color_hex(theme.text_body()));
                return chat_markdown_element(k, md, images);
            };
            let linked = turn.links.markdown(text, offset);
            let (md, images) = self.chat_markdown(&k, &linked, true, &color_hex(theme.text_body()));
            let view = shell.clone();
            let session = self.active_chat.clone();
            let id = id.to_owned();
            markdown_view(k, md, images)
                .on_link_click(move |url, _, _, cx| {
                    if let Some(raw) = url.strip_prefix("ueberneon-cite:") {
                        if let (Ok(index), Some(session)) = (raw.parse(), session.as_deref()) {
                            let _ = view.update(cx, |this, cx| {
                                this.open_inline_citation(session, &id, index, cx)
                            });
                        }
                    } else {
                        cx.open_url(url);
                    }
                })
                .into_any_element()
        };
        let mut block = v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .font_family(theme::READING_FONT)
            .text_size(rems(if mini { 0.95 } else { 1.125 }))
            .line_height(relative(1.85))
            .text_color(theme.text_body())
            .child(
                h_flex()
                    .justify_between()
                    .child(shell::backdrop::glint(
                        div()
                            .font_family("Baskerville")
                            .italic()
                            .text_color(theme.neon())
                            .child("UeberNeon"),
                        format!("glow-{key}"),
                        theme.neon(),
                        0,
                        1550,
                        theme.is_dark() && !cx.reduce_motion() && !self.focus_mode && live,
                    ))
                    .child(self.disclosure(
                        key.clone(),
                        if collapsed {
                            "展开回答".into()
                        } else {
                            "收起回答".into()
                        },
                        collapsed,
                        cx,
                    )),
            );
        if collapsed {
            block = block.child(div().text_sm().child(preview(if lead.trim().is_empty() {
                content
            } else {
                lead
            })));
        } else {
            if !lead.trim().is_empty() {
                block = block.child(render(0, lead, 0));
            }
            for section in parts {
                let part_key = format!("{key}-section-{}", section.offset);
                let expanded = open(&part_key, !mini);
                let selector = part_key.clone();
                let arrow = if expanded { "▾" } else { "▸" };
                block = block.child(
                    div()
                        .id(SharedString::from(part_key.clone()))
                        .debug_selector(move || selector.clone())
                        .w_full()
                        .min_w_0()
                        .mt_2()
                        .text_size(rems(if mini { 1.125 } else { 1.375 }))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .line_height(relative(1.45))
                        .text_color(theme.foreground)
                        .cursor_pointer()
                        .child(format!("{arrow} {}", section.title))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_reply(&part_key, !expanded, cx)
                        })),
                );
                if expanded && !section.body.trim().is_empty() {
                    block = block.child(
                        div()
                            .debug_selector({
                                let ix = section.offset;
                                let key = key.clone();
                                move || format!("{key}-body-{ix}")
                            })
                            .child(render(
                                section.offset + 1,
                                section.body,
                                section.body_offset,
                            )),
                    );
                }
            }
        }
        block.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{long_lead, preview, split_reply};
    #[test]
    fn bubble_fade_reverses_without_jumping_or_restarting() {
        use super::{BubbleFade, BubbleMode::*, Duration, Instant};
        let mut fade = BubbleFade::default();
        let start = Instant::now();
        let mid = start + Duration::from_millis(100);
        assert_eq!(fade.sample(start), (0.25, false));
        assert!(fade.change(Talking, start, false));
        assert_eq!(fade.sample(mid), (0.625, true));
        assert!(fade.change(Reading, mid, false));
        assert_eq!(fade.sample(mid), (0.625, true));
        assert!(!fade.change(Reading, mid + Duration::from_millis(90), false));
        assert_eq!(fade.sample(mid + Duration::from_millis(200)), (0.25, false));
        assert!(fade.change(Preview, mid + Duration::from_secs(1), true));
        assert_eq!(fade.sample(mid + Duration::from_secs(1)), (0.60, false));
        assert!(fade.change(Talking, mid + Duration::from_secs(2), true));
        assert_eq!(fade.sample(mid + Duration::from_secs(2)), (1., false));
    }

    #[test]
    fn folding_survives_stream_completion_without_mixing_rounds() {
        let mut d = super::Dialogue::default();
        d.fade
            .change(super::BubbleMode::Preview, super::Instant::now(), true);
        d.toggles
            .insert("reply-mini-live-s-2-text-0-section-3".into(), true);
        d.toggles.insert("reply-full-live-s-2-text-0".into(), false);
        d.toggles.insert("reply-full-live-s-1-text-0".into(), true);
        let turn = |id: &str, role: &str, text: &str| super::RenderedTurn {
            id: id.into(),
            role: role.into(),
            content: text.into(),
            process: vec![],
            citations: vec![],
            links: Default::default(),
        };
        d.finish_stream(
            "s",
            2,
            &[super::LiveBlock::Text("OK\n## 一".into())],
            &[turn("q", "user", "?"), turn("a", "assistant", "OK\n## 一")],
        );
        assert_eq!(d.fade.mode, super::BubbleMode::Preview);
        assert!(d.toggles["reply-mini-a-section-3"]);
        assert!(!d.toggles["reply-full-a"]);
        assert!(d.toggles["reply-full-live-s-1-text-0"]);
    }

    #[test]
    fn only_real_headings_fold() {
        let text = "先看结论。\n## 例子\n```md\n## 源码\n```\n$$\n## 数学\n$$\n## 例子\n结束";
        let (lead, parts) = split_reply(text);
        assert_eq!(lead, "先看结论。\n");
        assert_eq!(parts.len(), 2);
        assert!(parts[0].body.contains("## 源码"));
        assert!(parts[0].body.contains("## 数学"));
        assert_ne!(parts[0].offset, parts[1].offset);
        assert_eq!(parts[1].body, "结束");
        assert!(split_reply("```rust\n## 仍在生成").1.is_empty());
        assert!(split_reply("$$\n## 还没结束").1.is_empty());
    }

    #[test]
    fn long_unstructured_text_has_a_safe_preview() {
        assert!(long_lead(&"字".repeat(161)));
        assert!(!long_lead("简短回答"));
        assert_eq!(preview("结论。$x+y$"), "结论。…");
        assert!(!preview("```rs\nfn example()").contains("fn"));
    }
}
