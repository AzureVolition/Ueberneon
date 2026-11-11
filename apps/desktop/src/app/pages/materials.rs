//! 材料空间页面。
//!
//! 左侧是材料库与导入入口，右侧是阅读器。材料是原文，不是 Wiki 页面：
//! 这里的操作只影响阅读位置与检索，不会改写知识。

use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, button::Button, h_flex, v_flex,
};
use gpui_kit::*;

use super::super::WorkspaceView;
use crate::app::theme::DesignTokens as _;

pub(in crate::app) fn render(
    view: &mut WorkspaceView,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let theme = cx.theme().clone();
    let current = view.current_material.and_then(|ix| view.materials.get(ix));
    let title = current
        .map(|m| m.material.title.clone())
        .unwrap_or_else(|| "未选择材料".to_string());
    let pages = current.map(|m| m.pages).unwrap_or(0);

    h_flex()
        .size_full()
        .child(
            div()
                .w(px(264.))
                .h_full()
                .flex_none()
                .child(view.materials_pane(cx)),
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
                        .px_3()
                        .gap_2()
                        .border_b_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(theme.muted_foreground)
                                .child(title),
                        )
                        .child(div().text_xs().text_color(theme.text_muted()).child(
                            if pages == 0 {
                                "0 / 0".to_string()
                            } else {
                                format!("{} / {}", view.page_index + 1, pages)
                            },
                        ))
                        .child(
                            h_flex()
                                .ml_auto()
                                .gap_1()
                                .child(
                                    Button::new("material-prev")
                                        .small()
                                        .outline()
                                        .label("◀")
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.turn_page(-1, cx)),
                                        ),
                                )
                                .child(
                                    Button::new("material-next")
                                        .small()
                                        .outline()
                                        .label("▶")
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.turn_page(1, cx)),
                                        ),
                                )
                                .child(
                                    Button::new("material-store")
                                        .small()
                                        .outline()
                                        .label(if view.reader_pages.is_empty() {
                                            "重新加载"
                                        } else {
                                            "刷新页面"
                                        })
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.load_current_page(cx)
                                            }),
                                        ),
                                ),
                        ),
                )
                .child(view.material_search_bar(cx))
                .child(view.material_view(cx)),
        )
        .into_any_element()
}
