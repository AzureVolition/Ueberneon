//! 命令面板的网页快照导入窗口。

use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, button::Button, h_flex, input::Input, v_flex,
};
use gpui_kit::*;

use super::WorkspaceView;
use crate::app::theme::DesignTokens as _;

pub(super) fn render(
    view: &WorkspaceView,
    _window: &mut Window,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    if !view.import_dialog_open {
        return div().into_any_element();
    }
    let theme = cx.theme().clone();

    let panel = v_flex()
        .w(px(520.))
        .rounded(px(10.))
        .bg(theme.sidebar)
        .border_1()
        .border_color(theme.border)
        .shadow_lg()
        .overflow_hidden()
        .child(
            h_flex()
                .px_4()
                .py_3()
                .justify_between()
                .border_b_1()
                .border_color(theme.border)
                .child(div().text_base().font_semibold().child("导入网页"))
                .child(
                    Button::new("import-close")
                        .xsmall()
                        .outline()
                        .label("关闭")
                        .on_click(cx.listener(|this, _, _, cx| this.close_import_dialog(cx))),
                ),
        )
        .child(
            h_flex()
                .p_4()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&view.web_url).small()),
                )
                .child(
                    Button::new("import-url")
                        .small()
                        .outline()
                        .label("抓取并导入")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_import_dialog(cx);
                            this.import_web_url(cx);
                        })),
                ),
        );

    div()
        .id("import-backdrop")
        .absolute()
        .inset_0()
        .flex()
        .justify_center()
        .items_start()
        .pt(px(96.))
        .bg(theme.scrim(0.40))
        .occlude()
        .on_click(cx.listener(|this, _, _, cx| this.close_import_dialog(cx)))
        .child(
            div()
                .id("import-panel")
                .occlude()
                .on_click(|_, _, _| {})
                .child(panel),
        )
        .into_any_element()
}

impl WorkspaceView {
    pub(crate) fn open_import_dialog(&mut self, cx: &mut Context<Self>) {
        self.import_dialog_open = true;
        cx.notify();
    }

    pub(crate) fn close_import_dialog(&mut self, cx: &mut Context<Self>) {
        self.import_dialog_open = false;
        cx.notify();
    }
}
