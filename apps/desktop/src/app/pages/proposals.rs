//! 提案中心页面。
//!
//! 左栏是提案列表，中间是选中提案的「改了什么 + 凭什么 + 验证到哪一步」，
//! 右侧是可收起的证据栏。提案是 Agent 与用户之间唯一的一道闸门，所以这一页
//! 要回答的不是「Agent 写了什么」，而是「我凭什么同意」。
//!
//! 旧视图只渲染 `Pending` 与 `Applied` 两种状态，`rejected / conflict /
//! reverted` 三种在数据库里、在内存里，就是不在屏幕上。用户拒绝了什么、
//! 哪条因为页面改动而失效，都查不到。

use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, button::Button, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::{ProposalSub, WorkspaceView};
use crate::app::theme::DesignTokens as _;

use ueberneon_domain::ProposalStatus;
use ueberneon_storage::store::ProposalRow;

/// 提案种类的人类可读名。未知类型原样显示，不猜测。
fn type_label(proposal_type: &str) -> String {
    match proposal_type {
        "deepen_concept" => "深度整理".into(),
        "create_concept" => "新建概念".into(),
        other => other.to_string(),
    }
}

/// 提案在列表与详情里显示的名字。
///
/// `create_concept` 没有页面，标题在 payload 里；页面类提案取页面当前标题
/// （`ProposalRow` 用 LEFT JOIN 取的，页面被删了就是 `None`）。
fn proposal_title(row: &ProposalRow) -> String {
    if row.proposal_type == "create_concept" {
        row.payload
            .get("title")
            .and_then(|t| t.as_str())
            .unwrap_or("新概念")
            .to_string()
    } else {
        row.page_title
            .clone()
            .unwrap_or_else(|| "（无页面）".into())
    }
}

/// 状态徽标的文字与颜色。`Reverted` 与 `Conflict` 都是「结束了」，
/// 但结束的方式不同，颜色必须能区分。
fn status_badge(
    status: ProposalStatus,
    theme: &gpui_kit::component::Theme,
) -> (&'static str, gpui::Hsla) {
    match status {
        ProposalStatus::Pending => ("待审", theme.yellow),
        ProposalStatus::Approved => ("已通过", theme.blue),
        ProposalStatus::Applied => ("已应用", theme.green),
        ProposalStatus::Rejected => ("已拒绝", theme.muted_foreground),
        ProposalStatus::Conflict => ("已冲突", theme.red),
        ProposalStatus::Reverted => ("已撤销", theme.info),
    }
}

fn muted(text: impl Into<String>, theme: &gpui_kit::component::Theme) -> AnyElement {
    div()
        .text_xs()
        .text_color(theme.text_muted())
        .child(text.into())
        .into_any_element()
}

pub(in crate::app) fn render(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    let pending = view
        .proposals
        .iter()
        .filter(|row| row.status == ProposalStatus::Pending)
        .count();

    h_flex()
        .size_full()
        .child(
            div()
                .w(px(264.))
                .h_full()
                .flex_none()
                .child(list_pane(view, &theme, cx)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w(px(0.))
                .h_full()
                .child(head(view, pending, &theme, cx))
                .child(
                    h_flex()
                        .flex_1()
                        .min_h(px(0.))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .h_full()
                                .child(detail(view, &theme, cx)),
                        )
                        .when(view.proposal_context, |this| {
                            this.child(evidence_rail(view, &theme, cx))
                        }),
                ),
        )
        .into_any_element()
}

// ── 左栏：提案列表 ────────────────────────────────────────────────────────

fn list_pane(
    view: &WorkspaceView,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let rows: Vec<&ProposalRow> = view
        .proposals
        .iter()
        .filter(|row| view.proposal_sub.matches(row.status))
        .collect();

    v_flex()
        .size_full()
        .bg(theme.sidebar)
        .border_r_1()
        .border_color(theme.border)
        .child(
            h_flex().px_2().pt_2().gap_1().children(
                ProposalSub::ALL
                    .into_iter()
                    .map(|sub| filter_tab(view, sub, theme, cx)),
            ),
        )
        .child(
            h_flex()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(theme.border)
                .child(
                    div()
                        .text_size(px(10.))
                        .font_semibold()
                        .text_color(theme.text_muted())
                        .child(format!("{} · {}", view.proposal_sub.label(), rows.len())),
                ),
        )
        .child(
            v_flex()
                .id("proposal-list")
                .flex_1()
                .overflow_y_scroll()
                .p_2()
                .gap_1()
                .when(rows.is_empty(), |this| {
                    this.child(
                        div()
                            .p_2()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(empty_list_hint(view.proposal_sub)),
                    )
                })
                .children(rows.into_iter().map(|row| list_row(view, row, theme, cx))),
        )
        .into_any_element()
}

/// 空列表按筛选分别给话：四种「空」是四件不同的事。
fn empty_list_hint(sub: ProposalSub) -> &'static str {
    match sub {
        ProposalSub::Pending => {
            "没有待审提案。Agent 的改动不会自动写进正式 Wiki —— 在知识空间选中一个概念，点「深度整理当前概念」才会生成提案。"
        }
        ProposalSub::Applied => "还没有应用过提案。应用会把 Agent 的正文写进正式 Wiki 并抬版本号。",
        ProposalSub::Rejected => "没有拒绝过提案。拒绝不改任何数据，只是把这条提案归档。",
        ProposalSub::Conflict => {
            "没有冲突或已撤销的提案。页面在提案生成后被改过时，旧提案会落到这里，而不会被强行覆盖。"
        }
    }
}

/// 状态页签。计数与列表读同一份 `proposals`，不另存一份计数。
fn filter_tab(
    view: &WorkspaceView,
    sub: ProposalSub,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let count = view
        .proposals
        .iter()
        .filter(|row| sub.matches(row.status))
        .count();
    let active = view.proposal_sub == sub;

    h_flex()
        .id(ElementId::Name(format!("proposal-sub-{}", sub.id()).into()))
        .gap_1()
        .px_2()
        .py_1()
        .rounded(px(4.))
        .text_xs()
        .cursor_pointer()
        .when(active, |this| {
            this.bg(theme.selection_fill()).font_semibold()
        })
        .child(sub.label())
        .when(count > 0, |this| {
            this.child(
                div()
                    .text_color(theme.text_muted())
                    .child(format!("{count}")),
            )
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            this.proposal_sub = sub;
            this.ensure_proposal_selection();
            this.persist_ui(cx);
            cx.notify();
        }))
        .into_any_element()
}

fn list_row(
    view: &WorkspaceView,
    row: &ProposalRow,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let selected = view.open_proposal.as_deref() == Some(row.id.as_str());
    let title = proposal_title(row);
    let kind = type_label(&row.proposal_type);
    let stale = row.is_stale();
    let is_create = row.proposal_type == "create_concept";
    let id = row.id.clone();
    let meta = if is_create {
        let body = row
            .payload
            .get("body")
            .and_then(|b| b.as_str())
            .unwrap_or("")
            .chars()
            .count();
        format!("{} · {} 字", kind, body)
    } else {
        let derivations = row
            .payload
            .get("derivations")
            .and_then(|d| d.as_array())
            .map(|a| a.len())
            .unwrap_or(0);
        let questions = row
            .payload
            .get("open_questions")
            .and_then(|q| q.as_array())
            .map(|a| a.len())
            .unwrap_or(0);
        format!("{} · {} 段推导 · {} 个待确认", kind, derivations, questions)
    };

    v_flex()
        .id(ElementId::Name(format!("proposal-row-{id}").into()))
        .w_full()
        .px_2()
        .py_2()
        .gap_1()
        .rounded(px(5.))
        .cursor_pointer()
        .when(selected, |this| this.bg(theme.selection_fill()))
        .when(!selected, |this| {
            this.hover(|style| style.bg(theme.surface_hover()))
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            this.open_proposal = Some(id.clone());
            cx.notify();
        }))
        .child(
            h_flex()
                .gap_2()
                .child(div().flex_1().min_w(px(0.)).text_sm().child(title))
                .when(stale, |this| {
                    this.child(
                        div()
                            .text_size(px(10.))
                            .px_1p5()
                            .rounded(px(4.))
                            .bg(theme.yellow)
                            .text_color(theme.background)
                            .child("页面已变更"),
                    )
                }),
        )
        .child(
            h_flex()
                .gap_1()
                .text_size(px(10.))
                .text_color(theme.text_muted())
                // 待审列表里不带状态徽标：整列都是待审，重复四遍没有意义。
                .when(view.proposal_sub != ProposalSub::Pending, |this| {
                    let (label, color) = status_badge(row.status, theme);
                    this.child(
                        div()
                            .px_1p5()
                            .rounded(px(4.))
                            .bg(color)
                            .text_color(theme.background)
                            .child(label),
                    )
                })
                .child(meta)
                .when_some(row.reviewed_at, |this, at| {
                    this.child(div().child(format!(
                        "处理于 {}",
                        at.with_timezone(&chrono::Local).format("%m-%d %H:%M")
                    )))
                }),
        )
        .into_any_element()
}

// ── 页头 ─────────────────────────────────────────────────────────────────

fn head(
    view: &WorkspaceView,
    pending: usize,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let selected = selected_row(view);
    let title = selected.map(proposal_title);
    let kind = selected.map(|row| type_label(&row.proposal_type));
    let (label, color) = match selected {
        Some(row) => status_badge(row.status, theme),
        None => ("", theme.muted_foreground),
    };
    let versions = selected.and_then(|row| {
        row.page_id.as_ref()?;
        Some(format!(
            "v{} → v{}",
            row.base_version.unwrap_or(0),
            row.current_version.unwrap_or(0)
        ))
    });

    h_flex()
        .flex_none()
        .px_4()
        .py_2()
        .gap_2()
        .border_b_1()
        .border_color(theme.border)
        .when_some(title, |this, title| {
            this.child(div().text_base().font_semibold().child(title))
        })
        .when(selected.is_none(), |this| {
            this.child(div().text_base().font_semibold().child("提案审核"))
        })
        .when_some(kind, |this, kind| {
            this.child(
                div()
                    .text_xs()
                    .px_1p5()
                    .rounded(px(4.))
                    .bg(theme.muted)
                    .child(kind),
            )
        })
        .when(!label.is_empty(), |this| {
            this.child(
                div()
                    .text_xs()
                    .px_1p5()
                    .rounded(px(4.))
                    .bg(color)
                    .text_color(theme.background)
                    .child(label),
            )
        })
        .when_some(versions, |this, versions| {
            this.child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted())
                    .child(versions),
            )
        })
        .child(
            div()
                .ml_auto()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(format!("{} 条待审 · 应用后才会写入 Wiki", pending)),
        )
        .child(
            Button::new("deep-curate")
                .small()
                .label(if view.deepening {
                    "整理中…"
                } else {
                    "深度整理当前概念"
                })
                .on_click(cx.listener(|this, _, _, cx| this.deep_curate(cx))),
        )
        .child(
            Button::new("proposal-context-toggle")
                .small()
                .label(if view.proposal_context {
                    "隐藏依据"
                } else {
                    "依据"
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.proposal_context = !this.proposal_context;
                    this.persist_ui(cx);
                    cx.notify();
                })),
        )
        .child(
            Button::new("reload-proposals")
                .small()
                .label("刷新")
                .on_click(cx.listener(|this, _, _, cx| this.reload_proposals(cx))),
        )
        .into_any_element()
}

// ── 中间：选中提案的详情 ───────────────────────────────────────────────────

fn selected_row(view: &WorkspaceView) -> Option<&ProposalRow> {
    let id = view.open_proposal.as_deref()?;
    view.proposals.iter().find(|row| row.id == id)
}

fn detail(
    view: &WorkspaceView,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let Some(row) = selected_row(view) else {
        return v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child("从左侧选一条提案，看它改了什么、凭什么改。"),
            )
            .child(muted("应用之前，Wiki 正文没有任何变化。", theme))
            .into_any_element();
    };

    let reason = row
        .payload
        .get("reason")
        .and_then(|r| r.as_str())
        .unwrap_or("")
        .to_string();

    v_flex()
        .size_full()
        .child(
            v_flex()
                .id("proposal-detail")
                .flex_1()
                .overflow_y_scroll()
                .p_4()
                .gap_3()
                .when(!reason.is_empty(), |this| {
                    this.child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(reason),
                    )
                })
                .child(content(view, row, theme))
                .child(derivations_section(view, row, theme, cx))
                .child(notes_section(row, theme)),
        )
        .child(action_bar(view, row, theme, cx))
        .into_any_element()
}

/// 已处理的提案没有 diff 可算（页面已经是提案写的那一版，或者根本没有页面），
/// 但仍要能看到它当时打算写什么 —— 否则「我当初为什么拒绝这条」无从回顾。
fn content(
    view: &WorkspaceView,
    row: &ProposalRow,
    theme: &gpui_kit::component::Theme,
) -> AnyElement {
    let is_create = row.proposal_type == "create_concept";
    if is_create {
        return body_preview(row, theme, "将要写入的正文");
    }
    if row.status == ProposalStatus::Pending {
        return diff_block(view, row, theme);
    }
    let (label, _) = status_badge(row.status, theme);
    v_flex()
        .gap_2()
        .child(muted(
            format!("这条提案{label}，以下是它当时建议的正文（不再与当前页面比对）。"),
            theme,
        ))
        .child(body_preview(row, theme, "提案建议的正文"))
        .into_any_element()
}

/// 把提案里的正文原样显示出来。
fn body_preview(row: &ProposalRow, theme: &gpui_kit::component::Theme, label: &str) -> AnyElement {
    let body = row
        .payload
        .get("body")
        .and_then(|b| b.as_str())
        .unwrap_or("")
        .to_string();

    v_flex()
        .gap_1()
        .child(muted(label.to_string(), theme))
        .child(
            div()
                .p_2()
                .rounded(px(4.))
                .bg(theme.background)
                .font_family("Menlo")
                .text_xs()
                .child(body),
        )
        .into_any_element()
}

/// Line-level view of what a proposal would change.
///
/// Unchanged runs are collapsed to a few lines of context: approving a
/// 200-line page because one line changed should not require reading 200.
fn diff_block(
    view: &WorkspaceView,
    row: &ProposalRow,
    theme: &gpui_kit::component::Theme,
) -> AnyElement {
    let Some(diff) = view.proposal_diffs.get(&row.id) else {
        // 已处理过的提案没有 diff：页面已经是提案写的那一版，或者根本没有页面。
        return muted(
            "（没有可显示的改动：这条提案不是待审状态，或页面已不存在）",
            theme,
        );
    };
    let (added, removed) = ueberneon_knowledge::diff::summary(diff);
    if added == 0 && removed == 0 {
        return muted("与当前页面相同，应用不会改变内容", theme);
    }
    // A hard cap: the detail scrolls, and a 120-line diff still reads while a
    // 2000-line one is just noise.
    const MAX_ROWS: usize = 120;
    let visible = ueberneon_knowledge::diff::collapsed(diff, 3);
    let hidden = visible.len().saturating_sub(MAX_ROWS);

    v_flex()
        .gap_1()
        .child(muted(
            format!("相对当前页面的改动 · +{added} 行 / −{removed} 行"),
            theme,
        ))
        .child(
            v_flex()
                .gap(px(1.))
                .p_2()
                .rounded(px(4.))
                .bg(theme.background)
                .children(visible.into_iter().take(MAX_ROWS).map(|(elided, line)| {
                    let (marker, color) = match line.kind {
                        ueberneon_knowledge::diff::DiffKind::Added => ("+", theme.green),
                        ueberneon_knowledge::diff::DiffKind::Removed => ("−", theme.red),
                        ueberneon_knowledge::diff::DiffKind::Equal => (" ", theme.muted_foreground),
                    };
                    v_flex()
                        .when(elided, |this| {
                            this.child(div().text_xs().text_color(theme.text_muted()).child("⋯"))
                        })
                        .child(
                            div()
                                .text_xs()
                                .font_family("Menlo")
                                .text_color(color)
                                .child(format!("{marker} {}", line.text)),
                        )
                }))
                .when(hidden > 0, |this| {
                    this.child(muted(format!("⋯ 还有 {hidden} 行未显示"), theme))
                }),
        )
        .into_any_element()
}

// ── 推导与明细 ────────────────────────────────────────────────────────────

/// 提案里一段推导的可读视图。
pub(in crate::app) struct DerivationView {
    pub status: String,
    pub summary: String,
    pub premises: Vec<String>,
    pub conclusion: String,
    pub steps: Vec<StepView>,
}

pub(in crate::app) struct StepView {
    pub statement: String,
    pub rule: String,
    /// `verified` / `rejected` / `unverified` / `error`；没有断言时为 `None`。
    pub verdict: Option<String>,
    pub detail: String,
}

/// 从 payload 解析推导。
///
/// payload 是模型与旧版本写下的 JSON，字段可能缺失或类型不对，所以全程
/// 逐字段取值，缺什么就当空 —— 解析一条坏数据不该让整页画不出来。
pub(in crate::app) fn derivations(row: &ProposalRow) -> Vec<DerivationView> {
    let items = row
        .payload
        .get("derivations")
        .and_then(|d| d.as_array())
        .map(Vec::as_slice)
        .unwrap_or_default();

    items
        .iter()
        .map(|d| DerivationView {
            status: str_field(d, "verification_status").unwrap_or_else(|| "unverified".into()),
            summary: str_field(d, "verification_summary").unwrap_or_default(),
            premises: string_list(d, "premises"),
            conclusion: str_field(d, "conclusion").unwrap_or_default(),
            steps: d
                .get("steps")
                .and_then(|s| s.as_array())
                .map(Vec::as_slice)
                .unwrap_or_default()
                .iter()
                .map(|step| StepView {
                    statement: str_field(step, "statement").unwrap_or_default(),
                    rule: str_field(step, "rule").unwrap_or_default(),
                    verdict: str_field(step, "verdict"),
                    detail: str_field(step, "verdict_detail").unwrap_or_default(),
                })
                .collect(),
        })
        .collect()
}

/// payload 里的字符串数组（误区 / 冲突 / 待确认问题）。
pub(in crate::app) fn string_list(value: &serde_json::Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(|v| v.as_array())
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|item| item.as_str().map(str::to_string))
        .collect()
}

fn str_field(value: &serde_json::Value, key: &str) -> Option<String> {
    value.get(key).and_then(|v| v.as_str()).map(str::to_string)
}

fn derivation_badge(status: &str, theme: &gpui_kit::component::Theme) -> (&'static str, Hsla) {
    match status {
        "verified_algebraic" => ("代数验证通过", theme.green),
        "partially_verified" => ("部分验证（不算证明）", theme.yellow),
        "rejected" => ("被证伪", theme.red),
        _ => ("未验证", theme.muted_foreground),
    }
}

fn step_badge(verdict: Option<&str>, theme: &gpui_kit::component::Theme) -> (&'static str, Hsla) {
    match verdict {
        Some("verified") => ("✓ 通过", theme.green),
        Some("rejected") => ("✗ 被证伪", theme.red),
        Some("error") => ("! 验证器出错", theme.yellow),
        Some(_) => ("? 未能判定", theme.muted_foreground),
        None => ("— 无断言", theme.muted_foreground),
    }
}

fn derivations_section(
    view: &WorkspaceView,
    row: &ProposalRow,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let items = derivations(row);
    if items.is_empty() {
        return div().into_any_element();
    }

    v_flex()
        .gap_2()
        .child(muted(format!("推导 · {} 段", items.len()), theme))
        .children(items.into_iter().enumerate().map(|(di, item)| {
            let (label, color) = derivation_badge(&item.status, theme);
            let key = format!("{}#{di}", row.id);
            let open = view.proposal_steps.contains(&key);
            let steps = item.steps.len();

            v_flex()
                .gap_1()
                .p_2()
                .rounded(px(4.))
                .border_1()
                .border_color(theme.border)
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .child(format!("推导 {}", di + 1)),
                        )
                        .child(
                            div()
                                .text_size(px(10.))
                                .px_1p5()
                                .rounded(px(4.))
                                .bg(color)
                                .text_color(theme.background)
                                .child(label),
                        )
                        .when(steps > 0, |this| {
                            this.child(
                                Button::new(ElementId::Name(
                                    format!("proposal-steps-{key}").into(),
                                ))
                                .xsmall()
                                .label(if open {
                                    format!("收起 {steps} 步")
                                } else {
                                    format!("展开 {steps} 步")
                                })
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        if !this.proposal_steps.remove(&key) {
                                            this.proposal_steps.insert(key.clone());
                                        }
                                        cx.notify();
                                    },
                                )),
                            )
                        }),
                )
                .when(!item.summary.is_empty(), |this| {
                    this.child(muted(item.summary, theme))
                })
                .when(!item.premises.is_empty(), |this| {
                    this.child(muted(format!("前提：{}", item.premises.join("；")), theme))
                })
                .when_some(
                    (!item.conclusion.is_empty()).then(|| item.conclusion),
                    |this, conclusion| {
                        this.child(div().text_xs().child(format!("结论：{conclusion}")))
                    },
                )
                .when(open, |this| {
                    this.child(
                        v_flex().gap_1().children(
                            item.steps
                                .iter()
                                .enumerate()
                                .map(|(si, step)| step_row(si, step, theme)),
                        ),
                    )
                })
                .into_any_element()
        }))
        .into_any_element()
}

fn step_row(index: usize, step: &StepView, theme: &gpui_kit::component::Theme) -> AnyElement {
    let (label, color) = step_badge(step.verdict.as_deref(), theme);

    v_flex()
        .gap_0p5()
        .px_2()
        .py_1()
        .rounded(px(3.))
        .bg(theme.background)
        .child(
            h_flex()
                .gap_2()
                .child(
                    div()
                        .text_size(px(10.))
                        .text_color(theme.text_muted())
                        .child(format!("{}.", index + 1)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_xs()
                        .child(step.statement.clone()),
                )
                .child(
                    div()
                        .text_size(px(10.))
                        .flex_none()
                        .text_color(color)
                        .child(label),
                ),
        )
        .when(!step.rule.is_empty(), |this| {
            this.child(muted(format!("规则：{}", step.rule), theme))
        })
        .when(!step.detail.is_empty(), |this| {
            this.child(muted(step.detail.clone(), theme))
        })
        .into_any_element()
}

/// 误区 / 冲突 / 待确认问题。
///
/// 旧视图只显示「N 个待确认」。数字不能让人做决定，条目才能：
/// 「有 3 个待确认问题」和「有 3 个待确认问题，其中一条说这本教材的定义和
/// 另一本冲突」是两件完全不同的事。
fn notes_section(row: &ProposalRow, theme: &gpui_kit::component::Theme) -> AnyElement {
    let groups = [
        (
            "常见误区",
            string_list(&row.payload, "misconceptions"),
            theme.red,
        ),
        (
            "材料间分歧",
            string_list(&row.payload, "conflicts"),
            theme.yellow,
        ),
        (
            "待确认问题",
            string_list(&row.payload, "open_questions"),
            theme.info,
        ),
    ];

    v_flex()
        .gap_2()
        .children(
            groups
                .into_iter()
                .filter(|(_, items, _)| !items.is_empty())
                .map(|(title, items, color)| {
                    v_flex()
                        .gap_1()
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(px(10.))
                                        .font_semibold()
                                        .text_color(color)
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.))
                                        .text_color(theme.text_muted())
                                        .child(format!("{}", items.len())),
                                ),
                        )
                        .children(items.into_iter().map(|item| {
                            h_flex()
                                .gap_2()
                                .text_xs()
                                .child(div().text_color(theme.text_muted()).child("·"))
                                .child(div().flex_1().min_w(px(0.)).child(item))
                        }))
                        .into_any_element()
                }),
        )
        .into_any_element()
}

/// 决定按钮。放在详情下方而不是列表行上：用户读到哪儿，就在哪儿做决定。
fn action_bar(
    view: &WorkspaceView,
    row: &ProposalRow,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let Some(ix) = view.proposals.iter().position(|p| p.id == row.id) else {
        return div().into_any_element();
    };
    let is_create = row.proposal_type == "create_concept";
    let status = row.status;

    let mut bar = h_flex()
        .flex_none()
        .px_4()
        .py_2()
        .gap_2()
        .border_t_1()
        .border_color(theme.border);

    match status {
        ProposalStatus::Pending => {
            bar = bar
                .child(
                    Button::new("proposal-apply")
                        .small()
                        .label(if is_create { "创建概念" } else { "应用" })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.apply_proposal(ix, window, cx);
                        })),
                )
                .child(
                    Button::new("proposal-reject")
                        .small()
                        .outline()
                        .label("拒绝")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.reject_proposal(ix, cx);
                        })),
                )
                .child(
                    div()
                        .ml_auto()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("应用会写入官方 Wiki 并提升版本号；拒绝不改任何数据。"),
                );
        }
        ProposalStatus::Applied => {
            bar =
                bar.child(Button::new("proposal-undo").small().label("撤销").on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.undo_proposal(ix, window, cx);
                    }),
                ))
                .child(
                    div()
                        .ml_auto()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("撤销会把正文恢复为应用前的版本，并留下一个新的版本号。"),
                );
        }
        other => {
            let (label, _) = status_badge(other, theme);
            // 冲突的提案不能应用：`apply_proposal` 会直接把它标成 conflict 并
            // 拒绕。按钮不出不如说清楚为什么不出。
            let why = match other {
                ProposalStatus::Conflict => {
                    "页面在提案生成之后被改过。强行应用会覆盖手写的内容，所以这里只能重新生成。"
                }
                ProposalStatus::Reverted => {
                    "已经撤回过：正文回到了应用前的版本，并留下了一个新版本号。"
                }
                _ => "这条提案已经结束，不需要再做决定。",
            };
            bar = bar.child(
                div()
                    .text_xs()
                    .when(other == ProposalStatus::Conflict, |this| {
                        this.text_color(theme.red)
                    })
                    .when(other != ProposalStatus::Conflict, |this| {
                        this.text_color(theme.muted_foreground)
                    })
                    .child(format!("{label}：{why}")),
            );
        }
    }
    bar.into_any_element()
}

// ── 右栏：证据与上下文 ─────────────────────────────────────────────────────

fn evidence_rail(
    view: &WorkspaceView,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let mut rail = v_flex()
        .id("proposal-evidence")
        .w(px(300.))
        .h_full()
        .flex_none()
        .overflow_y_scroll()
        .bg(theme.surface_secondary())
        .border_l_1()
        .border_color(theme.border)
        .p_3()
        .gap_2()
        .child(
            div()
                .text_size(px(10.))
                .font_semibold()
                .text_color(theme.text_muted())
                .child("依据与上下文"),
        );

    let Some(row) = selected_row(view) else {
        return rail
            .child(muted(
                "选中一条提案后，这里显示它的来源、版本与处理时间。",
                theme,
            ))
            .into_any_element();
    };

    rail = rail
        .child(muted(
            format!("类型：{}", type_label(&row.proposal_type)),
            theme,
        ))
        .child(muted(
            format!(
                "生成：{}",
                row.created_at
                    .with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M")
            ),
            theme,
        ));
    if let Some(reviewed) = row.reviewed_at {
        rail = rail.child(muted(
            format!(
                "处理：{}",
                reviewed
                    .with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M")
            ),
            theme,
        ));
    }
    if let Some(error) = row.error.clone() {
        rail = rail.child(
            div()
                .text_xs()
                .text_color(theme.red)
                .child(format!("无法应用：{error}")),
        );
    }

    // 来源依据：提案凭什么这么说。每条都能跳回原文那一页 —— 不能核对的
    // 「依据」只是一个数字。
    let evidence: Vec<EvidenceItem> = row
        .payload
        .get("evidence")
        .and_then(|e| e.as_array())
        .map(|items| items.iter().map(EvidenceItem::parse).collect())
        .unwrap_or_default();

    rail = rail.child(
        div()
            .pt_2()
            .text_size(px(10.))
            .font_semibold()
            .text_color(theme.text_muted())
            .child(format!("来源依据 · {}", evidence.len())),
    );
    if evidence.is_empty() {
        rail = rail.child(muted(
            "这条提案没有记录原文依据。新建概念的提案来自候选知识，不绑定具体页码。",
            theme,
        ));
    } else {
        rail = rail.children(evidence.into_iter().enumerate().map(|(ei, item)| {
            let material = view
                .materials
                .iter()
                .find(|row| row.material.id == item.material_id);
            let (title, missing) = match material {
                Some(row) => (row.material.title.clone(), false),
                None => (format!("（材料已移除：{}）", item.material_id), true),
            };
            let material_id = item.material_id.clone();
            let page = item.page;
            h_flex()
                // 同一条提案可能有多处依据落在同一份材料上，id 必须带下标。
                .id(ElementId::Name(
                    format!("proposal-evidence-{ei}-{}", item.material_id).into(),
                ))
                .gap_2()
                .px_2()
                .py_1()
                .rounded(px(4.))
                .bg(theme.background)
                .text_xs()
                .when(!missing, |this| {
                    this.cursor_pointer()
                        .hover(|style| style.bg(theme.surface_hover()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_evidence(&material_id, page, cx);
                        }))
                })
                .child(div().flex_1().min_w(px(0.)).child(title))
                .child(
                    div()
                        .flex_none()
                        .text_color(theme.text_muted())
                        .child(format!("p.{}", item.page)),
                )
                .when(!item.section.is_empty(), |this| {
                    this.child(
                        div()
                            .flex_none()
                            .max_w(px(110.))
                            .overflow_hidden()
                            .text_color(theme.text_muted())
                            .child(item.section),
                    )
                })
                .into_any_element()
        }));
    }

    // 关联页面：从提案直接回到它改的那一页，而不是让用户自己在树里找。
    if let Some(page_id) = row.page_id.clone() {
        rail = rail.child(
            Button::new("proposal-open-page")
                .small()
                .label("在知识空间打开该页面")
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_proposal_page(&page_id, window, cx);
                })),
        );
    }

    rail.into_any_element()
}

/// 提案 payload 里的一条原文依据。字段缺失时退化成空值，不 panic ——
/// payload 是模型与旧版本写下的 JSON，不能假设它有全部字段。
struct EvidenceItem {
    material_id: String,
    page: u32,
    section: String,
}

impl EvidenceItem {
    fn parse(value: &serde_json::Value) -> Self {
        Self {
            material_id: value
                .get("material_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            page: value
                .get("page")
                .and_then(|v| v.as_u64())
                .unwrap_or(0)
                .min(u32::MAX as u64) as u32,
            section: value
                .get("section")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
        }
    }
}
