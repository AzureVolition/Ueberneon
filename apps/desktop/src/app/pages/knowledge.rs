//! 知识空间页面。
//!
//! 左侧是概念浏览器，中间是选中概念的 Wiki 正文，右侧是可折叠的属性检查器
//! （前置知识、前置链、学习证据）。候选知识与关系审核作为同一空间的子页，
//! 它们都属于「知识」，只是置信度不同。

use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, Theme, button::Button,
    h_flex, input::Input, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::{CenterPane, PageMode, WorkspaceView};
use crate::app::theme::DesignTokens as _;

pub(in crate::app) fn render(
    view: &mut WorkspaceView,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let theme = cx.theme().clone();
    let title = view
        .selected_row()
        .map(|r| match &r.page {
            Some(p) => format!("{} · v{}", p.title, p.version),
            None => r.concept.title.clone(),
        })
        .unwrap_or_else(|| "未选择概念".to_string());
    let is_wiki = view.center == CenterPane::Wiki;
    let pending = view.pending_relations.len();

    let body: AnyElement = match view.center {
        CenterPane::Candidates => view.candidates_view(cx),
        CenterPane::Relations => view.relations_view(cx),
        // 「找依据」开着时整块换成面板：搜索 / 快照段落就在正文的位置上，
        // 不另开窗口——挂完依据回到正文，上下文没断。
        CenterPane::Wiki if view.web_pick.is_some() => web_pick_view(view, cx),
        _ => v_flex()
            .size_full()
            .child(
                h_flex()
                    .px_4()
                    .py_2()
                    .gap_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(div().text_sm().font_semibold().child(title))
                    .when_some(
                        view.selected_row().map(|r| r.concept.status),
                        |this, status| {
                            let (label, color) = match status {
                                ueberneon_domain::ConceptStatus::Provisional => {
                                    ("暂定", theme.warning)
                                }
                                ueberneon_domain::ConceptStatus::Active => ("正式", theme.accent),
                                ueberneon_domain::ConceptStatus::Deprecated => {
                                    ("废弃", theme.muted_foreground)
                                }
                            };
                            this.child(
                                div()
                                    .text_xs()
                                    .px_1p5()
                                    .rounded(px(4.))
                                    .bg(color)
                                    .text_color(theme.background)
                                    .child(label),
                            )
                        },
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!(
                                "依据 {}",
                                view.selected_row().map(|r| r.evidence_count).unwrap_or(0)
                            )),
                    )
                    .when(view.dirty, |this| {
                        this.child(div().text_xs().text_color(theme.warning).child("未保存"))
                    })
                    .child(
                        h_flex()
                            .ml_auto()
                            .gap_1()
                            .child(
                                Button::new("concept-find-evidence")
                                    .small()
                                    .outline()
                                    .label("找依据")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_web_pick(window, cx)
                                    })),
                            )
                            .child(
                                Button::new("knowledge-read")
                                    .small()
                                    .label("阅读")
                                    .when(view.page_mode == PageMode::Read, |b| b.outline())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_page_mode(PageMode::Read, cx)
                                    })),
                            )
                            .child(
                                Button::new("knowledge-edit")
                                    .small()
                                    .label("编辑")
                                    .when(view.page_mode == PageMode::Edit, |b| b.outline())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_page_mode(PageMode::Edit, cx)
                                    })),
                            )
                            .when(view.dirty || view.page_mode == PageMode::Edit, |this| {
                                this.child(
                                    Button::new("knowledge-save")
                                        .small()
                                        .label("保存")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.save_page(cx);
                                        })),
                                )
                            }),
                    ),
            )
            .child(view.page_body_view(cx))
            .when(!view.selected_evidence.is_empty(), |this| {
                this.child(evidence_section(view, cx, &theme))
            })
            .into_any_element(),
    };

    h_flex()
        .size_full()
        .child(
            div()
                .w(px(264.))
                .h_full()
                .flex_none()
                .child(view.knowledge_pane(cx)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w(px(0.))
                .h_full()
                .child(
                    h_flex()
                        .w_full()
                        .h(px(34.))
                        .flex_none()
                        .px_2()
                        .gap_1()
                        .border_b_1()
                        .border_color(theme.border)
                        .child(sub_tab(
                            "wiki",
                            "概念页面",
                            is_wiki,
                            CenterPane::Wiki,
                            &theme,
                            cx,
                        ))
                        .child(sub_tab(
                            "candidates",
                            "候选知识",
                            view.center == CenterPane::Candidates,
                            CenterPane::Candidates,
                            &theme,
                            cx,
                        ))
                        .child(sub_tab(
                            "relations",
                            if pending == 0 {
                                "关系审核".to_string()
                            } else {
                                format!("关系审核 ({pending})")
                            },
                            view.center == CenterPane::Relations,
                            CenterPane::Relations,
                            &theme,
                            cx,
                        ))
                        .child(
                            h_flex().ml_auto().gap_1().child(
                                Button::new("knowledge-inspector")
                                    .small()
                                    .label(if view.knowledge_inspector {
                                        "隐藏详情"
                                    } else {
                                        "详情"
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.knowledge_inspector = !this.knowledge_inspector;
                                        cx.notify();
                                    })),
                            ),
                        ),
                )
                .child(div().flex_1().min_h(px(0.)).child(body)),
        )
        .when(view.knowledge_inspector, |this| {
            this.child(
                div()
                    .w(px(300.))
                    .h_full()
                    .flex_none()
                    .child(view.attributes_pane(cx)),
            )
        })
        .into_any_element()
}

fn sub_tab(
    id: &'static str,
    label: impl Into<SharedString>,
    active: bool,
    target: CenterPane,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    div()
        .id(id)
        .px_2()
        .py_1()
        .rounded(px(4.))
        .text_xs()
        .cursor_pointer()
        .when(active, |this| this.bg(theme.accent_soft()).font_semibold())
        .child(label.into())
        .on_click(cx.listener(move |this, _, _, cx| {
            this.center = target;
            match target {
                CenterPane::Candidates => this.reload_candidates(cx),
                CenterPane::Relations => this.reload_pending_relations(cx),
                _ => {}
            }
            cx.notify();
        }))
        .into_any_element()
}

/// 选中概念的依据列表：材料标题 + 页码 + 原文片段，点一条跳到材料那一页。
fn evidence_section(
    view: &WorkspaceView,
    cx: &mut Context<WorkspaceView>,
    theme: &Theme,
) -> AnyElement {
    v_flex()
        .flex_none()
        .border_t_1()
        .border_color(theme.border)
        .p_3()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(format!("依据 · {}", view.selected_evidence.len())),
        )
        .children(view.selected_evidence.iter().enumerate().map(|(ix, ev)| {
            let label = match ev.page {
                Some(page) => format!("{} · p.{page}", ev.material_title),
                None => ev.material_title.clone(),
            };
            let snippet = ev
                .content
                .clone()
                .unwrap_or_else(|| "页级依据（原文未解析）".to_string());
            let material_id = ev.material_id.clone();
            let page = ev.page;
            h_flex()
                .id(("concept-evidence", ix))
                .w_full()
                .gap_2()
                .px_2()
                .py_1()
                .rounded(px(4.))
                .cursor_pointer()
                .hover(|style| style.bg(theme.surface_hover()))
                .child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(theme.accent)
                        .child(format!("[{}]", ix + 1)),
                )
                .child(
                    div()
                        .flex_none()
                        .max_w(px(160.))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(label),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .overflow_hidden()
                        .text_xs()
                        .child(snippet),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    match page {
                        // 有页码就落到那一页
                        Some(page) => this.open_material_at(&material_id, page, cx),
                        // 没页码（非 PDF / 原文未解析）就只打开材料，不假装是第 1 页
                        None => {
                            if let Some(ix) = this
                                .materials
                                .iter()
                                .position(|m| m.material.id == material_id)
                            {
                                this.open_material(ix, window, cx);
                            }
                        }
                    }
                }))
        }))
        .into_any_element()
}

/// 行级菜单的**顶层浮层**。
///
/// 挂在 `render_shell` 的 relative 根容器上（与设置页的 modal 同一套做法），而不是
/// 挂在列表行里：行在 `overflow_y_scroll` 容器内，绝对定位会被裁剪、也会被后面的行盖住。
///
/// 另外铺一层全窗透明捕获层：点菜单外任意处即关闭——菜单开着时也应该能"点外面就消失"。
pub(in crate::app) fn row_menu_overlay(
    view: &WorkspaceView,
    window: &gpui::Window,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let Some(id) = view.row_menu.clone() else {
        return div().into_any_element();
    };
    let Some(ix) = view.rows.iter().position(|r| r.concept.id == id) else {
        return div().into_any_element();
    };
    let theme = cx.theme().clone();
    let evidence = view.rows[ix].evidence_count;
    let title = view.rows[ix].concept.title.clone();

    // 靠边向内翻转：菜单宽 200、高约 96。
    let size = window.viewport_size();
    let x = view.row_menu_at.x.min(size.width - px(208.)).max(px(4.));
    let y = view.row_menu_at.y.min(size.height - px(104.)).max(px(4.));

    div()
        .absolute()
        .inset_0()
        .child(
            // 捕获层：点菜单外就关。放在菜单之前，所以菜单的点击不会被它吃掉。
            div()
                .id("row-menu-dismiss")
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.row_menu = None;
                        cx.notify();
                    }),
                ),
        )
        .child(
            v_flex()
                .id("row-menu")
                .absolute()
                .left(x)
                .top(y)
                .w(px(200.))
                .p_1()
                .gap_0p5()
                .rounded(px(6.))
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
                .occlude()
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!("{title} · 依据 {evidence}")),
                )
                .child(if evidence == 0 {
                    div()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .text_color(theme.warning)
                        .child("转正式（缺依据，先补一条）")
                        .into_any_element()
                } else {
                    Button::new("promote-concept-menu")
                        .small()
                        .label("转正式")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.promote_concept_at(ix, cx);
                        }))
                        .into_any_element()
                }),
        )
        .into_any_element()
}

/// 「找依据」面板：搜索 → 取回一页 → 在快照段落里勾选 → 挂成依据。
///
/// 两栏：左边搜索结果，右边快照段落（**派生文本**，不是排版还原）。段号与原文
/// 顺序一一对应，勾选默认落在命中最多的一段上，人可以改、可以多勾。
fn web_pick_view(view: &mut WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    let Some(pick) = view.web_pick.as_ref() else {
        return div().into_any_element();
    };
    let query_entity = pick.query.clone();
    let busy = pick.busy;
    let pending = pick.pending;
    let hits = pick.hits.clone();
    let message = pick.message.clone();
    let error = pick.error.clone();
    let provider = view.web_source_label();
    let terms: Vec<String> = query_entity
        .read(cx)
        .value()
        .to_lowercase()
        .split_whitespace()
        .map(str::to_string)
        .collect();

    let header = h_flex()
        .w_full()
        .px_4()
        .py_2()
        .gap_2()
        .items_center()
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .text_sm()
                .font_semibold()
                .child(format!("找依据 · {}", pick.concept_title)),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(format!("来源 {provider}")),
        )
        .child(div().ml_auto())
        .child(
            Button::new("web-pick-close")
                .small()
                .outline()
                .label("关闭")
                .on_click(cx.listener(|this, _, _, cx| this.close_web_pick(cx))),
        );

    let search_row = h_flex()
        .w_full()
        .px_4()
        .py_2()
        .gap_2()
        .items_center()
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .child(Input::new(&query_entity)),
        )
        .child(
            Button::new("web-pick-search")
                .small()
                .label("搜索")
                .disabled(busy)
                .on_click(cx.listener(|this, _, _, cx| this.run_web_search(cx))),
        );

    let status = h_flex()
        .w_full()
        .px_4()
        .gap_2()
        .items_center()
        .when_some(message, |this, text| {
            this.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(text),
            )
        })
        .when_some(error, |this, text| {
            this.child(div().text_xs().text_color(theme.danger).child(text))
        });

    // 左栏：搜索结果
    let mut results = v_flex().w(px(300.)).h_full().flex_none().child(
        div()
            .px_3()
            .py_2()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(if hits.is_empty() {
                "还没有结果".to_string()
            } else {
                format!("{} 条结果", hits.len())
            }),
    );
    let mut list = v_flex().w_full().px_2().gap_1();
    for (ix, hit) in hits.iter().enumerate() {
        let is_pending = pending == Some(ix);
        let url = hit.url.clone();
        list = list.child(
            v_flex()
                .id(("web-hit", ix))
                .w_full()
                .px_2()
                .py_1()
                .gap_0p5()
                .rounded(px(4.))
                .when(is_pending, |this| this.bg(theme.accent_soft()))
                .child(div().text_xs().font_semibold().child(if is_pending {
                    format!("{} · 正在取回…", hit.title)
                } else {
                    hit.title.clone()
                }))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(url),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(hit.snippet.clone()),
                )
                .child(
                    h_flex().w_full().gap_1().child(
                        Button::new(SharedString::from(format!("web-hit-{ix}-take")))
                            .xsmall()
                            .outline()
                            .label(if is_pending {
                                "取回中…"
                            } else {
                                "取这一页"
                            })
                            .disabled(busy)
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.fetch_web_hit(ix, cx)),
                            ),
                    ),
                ),
        );
    }
    results = results.child(
        div()
            .id("web-hits")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .child(list),
    );

    // 右栏：快照段落（派生文本）
    let snapshot = pick.snapshot.as_ref();
    let mut right = v_flex().flex_1().min_w(px(0.)).h_full();
    match snapshot {
        None => {
            right = right.child(
                div()
                    .p_4()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("取回一页之后，这里按原文顺序列出它的段落，勾选要当依据的那几段。"),
            );
        }
        Some(snapshot) => {
            let material_id = snapshot.material_id.clone();
            let url = snapshot.url.clone();
            let checked = snapshot.checked.len();
            right = right
                .child(
                    h_flex()
                        .w_full()
                        .px_4()
                        .py_2()
                        .gap_2()
                        .items_center()
                        .border_b_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .child(snapshot.title.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child("快照正文（派生文本，不含排版）"),
                        )
                        .child(
                            Button::new("web-pick-open-url")
                                .small()
                                .outline()
                                .label("打开原网页")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    match crate::app::websearch::open_in_browser(&url) {
                                        Ok(()) => this.status = "已在浏览器打开原网页".into(),
                                        Err(e) => this.status = e,
                                    }
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("web-pick-open-material")
                                .small()
                                .outline()
                                .label("到材料库看")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if let Some(ix) = this
                                        .materials
                                        .iter()
                                        .position(|m| m.material.id == material_id)
                                    {
                                        // 把人送到材料页时，顺手高亮要挂的那一段，
                                        // 别让他自己在长页面里找。
                                        this.snapshot_focus = this
                                            .web_pick
                                            .as_ref()
                                            .and_then(|p| p.snapshot.as_ref())
                                            .and_then(|s| s.checked.iter().next().cloned());
                                        this.open_material(ix, window, cx);
                                    }
                                })),
                        )
                        .child(div().ml_auto())
                        .child(
                            Button::new("web-pick-hang")
                                .small()
                                .label(if checked == 0 {
                                    "勾选段落当依据".to_string()
                                } else {
                                    format!("挂 {checked} 条依据")
                                })
                                .disabled(checked == 0)
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.hang_picked_evidence(cx)),
                                ),
                        ),
                )
                .child(block_list(snapshot, &terms, &theme, cx));
        }
    }

    v_flex()
        .size_full()
        .child(header)
        .child(search_row)
        .child(status)
        .child(
            h_flex()
                .flex_1()
                .min_h(px(0.))
                .child(
                    div()
                        .w(px(300.))
                        .h_full()
                        .flex_none()
                        .border_r_1()
                        .border_color(theme.border)
                        .child(results),
                )
                .child(right),
        )
        .into_any_element()
}

/// 快照段落列表。段号 = 原文顺序；勾过 / 已挂 / 命中查询词各有标记。
fn block_list(
    snapshot: &crate::app::SnapshotPick,
    terms: &[String],
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    // 一页网页可能很长；一次只画前若干段，剩下的如实说「未显示」，
    // 不假装整页都在（也不为了它把每帧成本抬到不可控）。
    const SHOWN: usize = 400;
    let shown = snapshot.blocks.len().min(SHOWN);
    let mut list = v_flex().w_full().px_3().py_2().gap_1();

    for block in snapshot.blocks.iter().take(shown) {
        let id = block.id.clone();
        let already = snapshot.already.contains(&id);
        let checked = snapshot.checked.contains(&id);
        let text = block.content.clone().unwrap_or_default();
        let lowered = text.to_lowercase();
        let hit = !terms.is_empty() && terms.iter().any(|t| lowered.contains(t.as_str()));
        let is_heading = block.block_type == "heading";
        let number = block.block_order + 1;

        list = list.child(
            h_flex()
                .id(SharedString::from(format!("pick-block-{id}")))
                .w_full()
                .gap_2()
                .px_2()
                .py_1()
                .rounded(px(4.))
                .items_start()
                .when(checked, |this| this.bg(theme.accent_soft()))
                .hover(|style| style.bg(theme.surface_hover()))
                .child(
                    div()
                        .w(px(28.))
                        .flex_none()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!("{number}")),
                )
                .child(
                    div()
                        .w(px(44.))
                        .flex_none()
                        .text_xs()
                        .text_color(if already {
                            theme.muted_foreground
                        } else {
                            theme.accent
                        })
                        .child(if already {
                            "已挂".to_string()
                        } else if checked {
                            "☑ 选中".to_string()
                        } else {
                            "☐".to_string()
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_xs()
                        .when(is_heading, |this| this.font_semibold())
                        .when(already, |this| this.text_color(theme.muted_foreground))
                        .child(if text.is_empty() {
                            "（空段）".to_string()
                        } else {
                            text
                        }),
                )
                .when(hit, |this| {
                    this.child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(theme.warning)
                            .child("命中"),
                    )
                })
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_web_pick_block(&id, cx))),
        );
    }

    if snapshot.blocks.len() > shown {
        list = list.child(
            div()
                .px_2()
                .py_1()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(format!(
                    "还有 {} 段未显示（这一页太长；完整内容在材料库里）",
                    snapshot.blocks.len() - shown
                )),
        );
    }
    if snapshot.blocks.is_empty() {
        list =
            list.child(div().p_2().text_xs().text_color(theme.warning).child(
                "没有解析到正文：页面可能需要登录，或由脚本渲染。可以「打开原网页」看原文。",
            ));
    }

    div()
        .id("web-pick-blocks")
        .flex_1()
        .min_h(px(0.))
        .overflow_y_scroll()
        .child(list)
        .into_any_element()
}
