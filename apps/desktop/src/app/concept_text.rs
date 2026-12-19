//! 两个编辑入口共享同一份文件字段与冲突判断。草稿与打开时的原文成对保存。
use super::*;

#[derive(serde::Serialize, serde::Deserialize, Clone, Default)]
pub(super) struct ConceptText {
    #[serde(default)]
    pub raw: Option<String>,
    pub body: String,
    pub description: String,
    pub english: String,
}

#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub(super) struct ConceptDraft {
    pub original: ConceptText,
    pub text: ConceptText,
    pub editing: bool,
    pub mtime: u64,
}

// 输入控件只比较可编辑字段。raw 是冲突检测的基线。
impl PartialEq for ConceptText {
    fn eq(&self, other: &Self) -> bool {
        self.body == other.body
            && self.description == other.description
            && self.english == other.english
    }
}

impl ConceptText {
    pub fn read(
        store: &ueberneon_storage::Store,
        page: &ueberneon_domain::WikiPage,
    ) -> anyhow::Result<Self> {
        use ueberneon_storage::markdown;
        let raw = store.page_raw(page)?;
        let (header, body) = markdown::split_frontmatter(&raw);
        let field = |key| {
            header
                .and_then(|h| markdown::frontmatter_field(h, key))
                .unwrap_or_default()
        };
        Ok(Self {
            body: body.trim_start_matches('\n').to_owned(),
            description: field("description"),
            english: field("english_name"),
            raw: Some(raw),
        })
    }

    pub fn focused(
        body: &Entity<TextareaState>,
        description: &Entity<InputState>,
        english: &Entity<InputState>,
        window: &Window,
        cx: &App,
    ) -> bool {
        body.read(cx).focus_handle(cx).is_focused(window)
            || description.read(cx).focus_handle(cx).is_focused(window)
            || english.read(cx).focus_handle(cx).is_focused(window)
    }

    pub fn capture(
        body: &Entity<TextareaState>,
        description: &Entity<InputState>,
        english: &Entity<InputState>,
        cx: &App,
    ) -> Self {
        Self {
            raw: None,
            body: body.read(cx).value().to_string(),
            description: description.read(cx).value().trim().to_owned(),
            english: english.read(cx).value().trim().to_owned(),
        }
    }

    pub fn fill(
        &self,
        body: &Entity<TextareaState>,
        description: &Entity<InputState>,
        english: &Entity<InputState>,
        window: &mut Window,
        cx: &mut App,
    ) {
        body.update(cx, |s, cx| s.set_value(&self.body, window, cx));
        description.update(cx, |s, cx| s.set_value(&self.description, window, cx));
        english.update(cx, |s, cx| s.set_value(&self.english, window, cx));
    }

    pub fn save(
        &mut self,
        store: &ueberneon_storage::Store,
        id: &str,
        concept_id: &str,
        original: &Self,
        publish: bool,
    ) -> anyhow::Result<i64> {
        use ueberneon_domain::ConceptStatus;
        let (version, raw) = store.write_wiki_revision(
            id,
            ueberneon_storage::wiki::WikiEdit {
                original: original
                    .raw
                    .as_deref()
                    .ok_or_else(|| anyhow::anyhow!("缺少原文件，已保留草稿，请重新载入"))?,
                concept_id,
                body: &self.body,
                description: Some(&self.description),
                english: Some(&self.english),
                status: if publish {
                    ConceptStatus::Saved
                } else {
                    ConceptStatus::Editing
                },
            },
        )?;
        self.raw = Some(raw);
        Ok(version)
    }

    pub fn for_dialogue(&self) -> String {
        let mut text = String::new();
        if !self.english.is_empty() {
            text.push_str(&format!("英文名：{}\n", self.english));
        }
        if !self.description.is_empty() {
            text.push_str(&format!("摘要：{}\n", self.description));
        }
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&self.body);
        text
    }
}

pub(super) fn heading(title: String, english: &Entity<InputState>, cx: &App) -> impl IntoElement {
    let name = english.read(cx).value().trim().to_owned();
    v_flex()
        .min_w(px(0.))
        .when(!name.is_empty(), |el| {
            el.child(
                theme::ellipsis_line()
                    .text_xs()
                    .text_color(cx.theme().primary)
                    .child(name),
            )
        })
        .child(
            theme::ellipsis_line()
                .text_lg()
                .font_semibold()
                .child(title),
        )
}

pub(super) fn fields(
    description: &Entity<InputState>,
    english: &Entity<InputState>,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    h_flex()
        .px_4()
        .py_1()
        .gap_2()
        .items_center()
        .border_b_1()
        .border_color(theme.border)
        .child(div().text_xs().text_color(theme.primary).child("英文名"))
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .debug_selector(|| "concept-english".to_string())
                .child(Input::new(english).small()),
        )
        .child(div().text_xs().text_color(theme.text_muted()).child("摘要"))
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .debug_selector(|| "concept-description".to_string())
                .child(Input::new(description).small()),
        )
}
