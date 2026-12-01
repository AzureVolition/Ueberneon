//! 导入材料对话框。
//!
//! 没有「看起来能选但其实无效」的选项：当前解析链路只接受 PDF，自动完成文本
//! 抽取、扫描页 OCR、公式识别与全文索引。这里如实说明，不摆一排假开关。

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
                .child(div().text_base().font_semibold().child("导入材料"))
                .child(
                    Button::new("import-close")
                        .xsmall()
                        .outline()
                        .label("关闭")
                        .on_click(cx.listener(|this, _, _, cx| this.close_import_dialog(cx))),
                ),
        )
        .child(
            v_flex()
                .p_4()
                .gap_3()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child("选择一份 PDF。原件不会被修改，解析结果写入本地工作区。"),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .child(Input::new(&view.import_path).small()),
                        )
                        .child(
                            Button::new("import-pick")
                                .small()
                                .outline()
                                .label("选择文件…")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_import_dialog(cx);
                                    this.pick_and_import(cx);
                                })),
                        ),
                )
                .child(
                    Button::new("import-start")
                        .small()
                        .label(if view.importing {
                            "导入中…"
                        } else {
                            "开始导入"
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_import_dialog(cx);
                            this.import_from_field(window, cx);
                        })),
                )
                // 网页快照：URL 是用户自己敲的，抓回来的是快照原件（逃生口仍在）。
                .child(
                    v_flex()
                        .pt_2()
                        .gap_2()
                        .border_t_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .text_size(px(10.))
                                .font_semibold()
                                .text_color(theme.text_muted())
                                .child("或者导入一个网页"),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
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
                        ),
                )
                .child(
                    v_flex()
                        .pt_2()
                        .gap_1()
                        .border_t_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .text_size(px(10.))
                                .font_semibold()
                                .text_color(theme.text_muted())
                                .child("导入后自动执行"),
                        )
                        .child(pipeline_line("文本抽取与版面分析", &theme))
                        .child(pipeline_line("扫描页 OCR（仅扫描页）", &theme))
                        .child(pipeline_line("公式识别（UniMERNet）", &theme))
                        .child(pipeline_line("全文索引 + 章节结构", &theme))
                        .child(
                            div()
                                .pt_1()
                                .text_xs()
                                .text_color(theme.text_muted())
                                .child("当前仅支持 PDF；EPUB / Markdown 尚未接入解析器。"),
                        ),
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
        .bg(gpui::rgba(0x00000066))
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

fn pipeline_line(label: &'static str, theme: &gpui_kit::component::Theme) -> AnyElement {
    h_flex()
        .gap_2()
        .text_xs()
        .child(div().text_color(theme.success).child("✓"))
        .child(div().text_color(theme.muted_foreground).child(label))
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
