//! 顶部应用栏：品牌、工作区身份、全局搜索、后台任务、布局开关。
//!
//! 搜索框是全局入口：回车把关键词交给知识空间的概念搜索并跳转过去。
//! 没有结果的搜索会留在原页面并给出提示，而不是假装成功。

use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, button::Button, button::ButtonVariants as _,
    h_flex, input::Input,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::WorkspaceView;

/// 小号图标按钮。`Button` 的图标字体依赖资源，这里用字符按钮保证离线可用。
pub(super) fn shell_icon_button(id: impl Into<ElementId>, label: &'static str) -> Button {
    Button::new(id).small().outline().label(label)
}

/// 面包屑的两段：`(空间名, 当前对象)`。
///
/// 对象段取 `status_context()`——它是"你正在看的那个东西"（材料页是书名、
/// 知识页是概念名、计划页是计划名），对话/设置/学习者没有这一个，于是只显示空间名。
///
/// 为什么不拿页签标题：页签条已经回答"打开了什么"，面包屑回答"我在哪"。
/// 两者重复的时候，中间那一段就白占了顶栏的位置。
fn breadcrumb_segments(
    page: super::WorkspacePage,
    leaf: Option<String>,
) -> (&'static str, Option<String>) {
    (page.label(), leaf.filter(|text| !text.trim().is_empty()))
}

/// 面包屑：中间那块原来空着的区域。
fn breadcrumb(
    space: &'static str,
    leaf: Option<String>,
    theme: &gpui_kit::component::Theme,
) -> impl IntoElement {
    use crate::app::theme::DesignTokens as _;

    h_flex()
        .debug_selector(|| "app-bar-crumb".to_string())
        .flex_1()
        .min_w(px(0.))
        .items_center()
        .justify_center()
        .gap_2()
        .text_size(px(13.))
        .child(
            div()
                .flex_none()
                .text_color(theme.text_muted())
                .child(space),
        )
        .when_some(leaf, |this, leaf| {
            this.child(
                div()
                    .flex_none()
                    .text_color(theme.border_strong())
                    .child("/"),
            )
            // 对象段最亮，长了就省略——不能把右边的按钮挤出去。
            .child(
                crate::app::theme::ellipsis_line()
                    .max_w(px(320.))
                    .text_color(theme.foreground)
                    .font_semibold()
                    .child(leaf),
            )
        })
}

pub(super) fn app_bar(
    view: &WorkspaceView,
    _window: &mut Window,
    cx: &mut Context<WorkspaceView>,
) -> impl IntoElement {
    let theme = cx.theme().clone();

    let jobs = [
        (view.importing, "导入中"),
        (view.planning, "规划中"),
        (view.chat_busy(), "思考中"),
    ];
    let running: Vec<&str> = jobs
        .iter()
        .filter(|(on, _)| *on)
        .map(|(_, label)| *label)
        .collect();

    h_flex()
        .debug_selector(|| "app-bar".to_string())
        .w_full()
        .h(crate::app::geometry::app_bar_height())
        .flex_none()
        .pr_3()
        // 系统标题栏是透明的，三个红绿灯浮在左上角：左边要给它们让出位置。
        // 这条写在 `pr_3` 旁边、不用 `px_3`——`px_3` 会把左内边距改回 12。
        .pl(px(super::super::TRAFFIC_LIGHTS_W))
        .gap_2()
        // 顶栏透明：夜空与地平线是整窗的背景，顶栏不再自己铺一块色（2026-12-08）。
        // 顶栏只放"现在要用的"：搜索、新对话、导入。
        // 品牌与工作区名挪进侧栏（它们是"我在哪"，不是"我要做什么"）；
        // 布局开关只在命令面板里；设置走侧栏底部——同一个入口不出两个地方。
        .child(
            div()
                .debug_selector(|| "global-search".to_string())
                .flex_1()
                .max_w(px(420.))
                .min_w(px(160.))
                .child(Input::new(&view.global_search).small()),
        )
        // 面包屑：空间 / 当前对象（原型 §6.1 的顶栏中部）。
        .child({
            let (space, leaf) = breadcrumb_segments(view.page, view.status_context());
            breadcrumb(space, leaf, &theme)
        })
        // 后台任务只在忙的时候占位；空闲时整块消失，顶栏就少一个元素。
        .when(!running.is_empty() || !view.failures.is_empty(), |this| {
            this.child(
                h_flex()
                    .flex_none()
                    .text_xs()
                    .text_color(if !view.failures.is_empty() {
                        theme.danger
                    } else {
                        theme.warning
                    })
                    .child(if !view.failures.is_empty() {
                        format!("● {} 个任务失败", view.failures.len())
                    } else {
                        format!("● {}", running.join(" · "))
                    }),
            )
        })
        // 知识页不摆「新对话 / 导入材料」：它们属于别的空间的动作，
        // 摆在知识页顶栏会让人以为是在给当前项目导入（用户 2026-12-09）。
        .when(view.page != crate::app::WorkspacePage::Knowledge, |this| {
            this.child(
                h_flex()
                    .ml_auto()
                    .gap_1()
                    .flex_none()
                    .child(
                        Button::new("app-new-chat")
                            .small()
                            .outline()
                            .label("新对话")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.new_chat_tab(window, cx)),
                            ),
                    )
                    .child(
                        // 顶栏唯一的主动作：填充星光色，和另外两个描边按钮分开
                        // （原型 §6.3 主操作）。
                        Button::new("app-import")
                            .debug_selector(|| "app-import".to_string())
                            .small()
                            .primary()
                            .label("导入材料")
                            .on_click(cx.listener(|this, _, _, cx| this.pick_and_import(cx))),
                    ),
            )
        })
}

#[cfg(test)]
mod tests {
    // `gpui_kit::*` 把 GPUI 的 `test` 过程宏带进了作用域；显式导入优先于 glob。
    use std::prelude::v1::test;

    use super::*;

    /// 每个空间都有名字，且不是空串——面包屑左段就是它。
    #[test]
    fn every_space_has_a_name() {
        for page in [
            super::super::WorkspacePage::Knowledge,
            super::super::WorkspacePage::Materials,
            super::super::WorkspacePage::Learning,
            super::super::WorkspacePage::Chat,
            super::super::WorkspacePage::Settings,
        ] {
            let (space, _) = breadcrumb_segments(page, None);
            assert!(!space.trim().is_empty(), "{page:?} 的空间名是空的");
        }
    }

    /// 没有当前对象时**只显示空间名**，不能留一个孤零零的 `/`。
    #[test]
    fn no_leaf_means_no_separator() {
        let (space, leaf) = breadcrumb_segments(super::super::WorkspacePage::Chat, None);
        assert_eq!(space, "对话");
        assert!(leaf.is_none());
    }

    /// 空白叶子当没有处理：`Some("  ")` 不该画出分隔线和一对空格。
    #[test]
    fn a_blank_leaf_is_treated_as_missing() {
        let (_, leaf) = breadcrumb_segments(
            super::super::WorkspacePage::Materials,
            Some("   ".to_string()),
        );
        assert!(leaf.is_none());
    }

    /// 有对象时两段都在。
    #[test]
    fn a_leaf_comes_with_its_space() {
        let (space, leaf) = breadcrumb_segments(
            super::super::WorkspacePage::Materials,
            Some("线性代数应该这样学".to_string()),
        );
        assert_eq!(space, "材料库");
        assert_eq!(leaf.as_deref(), Some("线性代数应该这样学"));
    }
}
