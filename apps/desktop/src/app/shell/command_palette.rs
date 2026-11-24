//! 命令面板（⌘K / Ctrl+K）。
//!
//! 命令是「跳到哪里」和「切换什么」的快捷入口，不做隐藏的批量操作。输入即过滤，
//! 回车执行第一项，点击任意项直接执行。没有结果时显示「没有匹配的命令」，
//! 而不是空白面板。

use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, button::Button, h_flex, input::Input, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{WorkspacePage, WorkspaceView};
use crate::app::CenterPane;
use crate::app::theme::{self, DesignTokens as _};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PaletteCmd {
    Page(WorkspacePage),
    ToggleTheme,
    ToggleAgent,
    ToggleFocus,
    NewConcept,
    ImportMaterial,
    /// 新开一个对话页签（没有「智能体工作区」页面了）。
    NewChat,
    /// 直落知识页的候选知识子页。
    Candidates,
    /// 直落知识页的关系审核子页。
    Relations,
}

impl PaletteCmd {
    fn label(self) -> String {
        match self {
            Self::Page(page) => format!("打开 {}", page.label()),
            Self::ToggleTheme => "切换浅色 / 深色主题".into(),
            Self::ToggleAgent => "显示 / 隐藏 Agent 面板".into(),
            Self::ToggleFocus => "切换专注模式".into(),
            Self::NewConcept => "新建知识概念".into(),
            Self::ImportMaterial => "导入材料".into(),
            Self::NewChat => "新建对话".into(),
            Self::Candidates => "打开 候选知识".into(),
            Self::Relations => "打开 关系审核".into(),
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Page(WorkspacePage::Overview) => "工作区",
            Self::Page(WorkspacePage::Knowledge) => "知识",
            Self::Page(WorkspacePage::Learner) => "知识",
            Self::Page(WorkspacePage::Materials) => "资源",
            Self::Page(WorkspacePage::Learning) => "学习",
            Self::Page(WorkspacePage::Chat) => "对话",
            Self::Page(WorkspacePage::Proposals) => "系统",
            Self::Page(WorkspacePage::Settings) => "系统",
            Self::ToggleTheme | Self::ToggleAgent | Self::ToggleFocus => "界面",
            Self::NewConcept => "知识",
            Self::ImportMaterial => "资源",
            Self::NewChat => "对话",
            Self::Candidates | Self::Relations => "知识",
        }
    }

    fn keywords(self) -> &'static str {
        match self {
            Self::Page(WorkspacePage::Overview) => "overview 概览 首页",
            Self::Page(WorkspacePage::Knowledge) => "knowledge 知识 概念 wiki",
            Self::Page(WorkspacePage::Learner) => "learner 学习者 能力 证据",
            Self::Page(WorkspacePage::Materials) => "materials 材料 pdf 书",
            Self::Page(WorkspacePage::Learning) => "learning 学习 计划 任务",
            Self::Page(WorkspacePage::Chat) => "chat 对话 问答",
            Self::Page(WorkspacePage::Proposals) => "proposals 提案 审核 变更",
            Self::Page(WorkspacePage::Settings) => "settings 设置 偏好 主题",
            Self::ToggleTheme => "theme dark light 主题 深色 浅色",
            Self::ToggleAgent => "agent panel 面板 收起",
            Self::ToggleFocus => "focus 专注 阅读",
            Self::NewConcept => "new concept 新建 概念",
            Self::ImportMaterial => "import 导入 pdf",
            Self::NewChat => "new chat 新建 对话 提问",
            Self::Candidates => "candidates 候选 知识 待晋升",
            Self::Relations => "relations 关系 审核 前置",
        }
    }
}

const COMMANDS: [PaletteCmd; 15] = [
    PaletteCmd::Page(WorkspacePage::Overview),
    PaletteCmd::Page(WorkspacePage::Knowledge),
    PaletteCmd::Page(WorkspacePage::Learner),
    PaletteCmd::Page(WorkspacePage::Materials),
    PaletteCmd::Page(WorkspacePage::Learning),
    PaletteCmd::NewChat,
    PaletteCmd::Candidates,
    PaletteCmd::Relations,
    PaletteCmd::Page(WorkspacePage::Proposals),
    PaletteCmd::Page(WorkspacePage::Settings),
    PaletteCmd::ToggleTheme,
    PaletteCmd::ToggleAgent,
    PaletteCmd::ToggleFocus,
    PaletteCmd::NewConcept,
    PaletteCmd::ImportMaterial,
];

fn matches(cmd: PaletteCmd, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    cmd.label().to_lowercase().contains(&q) || cmd.keywords().to_lowercase().contains(&q)
}

pub(super) fn render(
    view: &WorkspaceView,
    _window: &mut Window,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    if !view.palette_open {
        return div().into_any_element();
    }

    let theme = cx.theme().clone();
    let query = view.palette_query.read(cx).value().to_string();
    let visible: Vec<PaletteCmd> = COMMANDS
        .into_iter()
        .filter(|cmd| matches(*cmd, &query))
        .collect();

    let panel = v_flex()
        .w(px(520.))
        .max_h(px(420.))
        .rounded(px(10.))
        .bg(theme.sidebar)
        .border_1()
        .border_color(theme.border)
        .shadow_lg()
        .overflow_hidden()
        .child(
            h_flex()
                .px_3()
                .py_2()
                .gap_2()
                .border_b_1()
                .border_color(theme.border)
                .child(div().text_sm().text_color(theme.text_muted()).child("⌘K"))
                .child(
                    div()
                        .flex_1()
                        .child(Input::new(&view.palette_query).small()),
                ),
        )
        .child(
            v_flex()
                .id("palette-results")
                .flex_1()
                .overflow_y_scroll()
                .p_1()
                .when(visible.is_empty(), |this| {
                    this.child(
                        div()
                            .p_3()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child("没有匹配的命令"),
                    )
                })
                .children(visible.iter().copied().enumerate().map(|(ix, cmd)| {
                    h_flex()
                        .id(("palette-cmd", ix))
                        .w_full()
                        .px_2()
                        .py_2()
                        .gap_3()
                        .justify_between()
                        .rounded(px(5.))
                        .cursor_pointer()
                        .when(ix == view.palette_selected, |this| {
                            this.bg(theme.accent_soft())
                        })
                        .when(ix != view.palette_selected, |this| {
                            this.hover(|style| style.bg(theme.surface_hover()))
                        })
                        .child(div().text_sm().child(cmd.label()))
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.text_muted())
                                .child(cmd.hint()),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.run_palette(cmd, window, cx);
                        }))
                })),
        )
        .child(
            h_flex()
                .px_3()
                .py_1()
                .gap_3()
                .border_t_1()
                .border_color(theme.border)
                .text_xs()
                .text_color(theme.text_muted())
                .child("回车执行第一项")
                .child("·")
                .child("⌘K 关闭")
                .child(
                    h_flex().ml_auto().child(
                        Button::new("palette-close")
                            .xsmall()
                            .outline()
                            .label("关闭")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_palette(window, cx);
                            })),
                    ),
                ),
        );

    div()
        .id("command-palette-backdrop")
        .absolute()
        .inset_0()
        .flex()
        .justify_center()
        .items_start()
        .pt(px(96.))
        .bg(gpui::rgba(0x00000066))
        .occlude()
        .on_click(cx.listener(|this, _, window, cx| {
            this.close_palette(window, cx);
        }))
        .child(
            div()
                .id("palette-panel")
                .occlude()
                .on_click(|_, _, _| {})
                .child(panel),
        )
        .into_any_element()
}

impl WorkspaceView {
    pub(crate) fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette_open = true;
        self.palette_selected = 0;
        self.palette_query
            .update(cx, |state, cx| state.set_value("", window, cx));
        window.focus(&self.palette_query.read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    pub(crate) fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.palette_open {
            return;
        }
        self.palette_open = false;
        window.blur(cx);
        cx.notify();
    }

    pub(crate) fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette_open {
            self.close_palette(window, cx);
        } else {
            self.open_palette(window, cx);
        }
    }

    /// 回车执行当前过滤结果的第一项。
    pub(crate) fn run_selected_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.palette_query.read(cx).value().to_string();
        let visible: Vec<PaletteCmd> = COMMANDS
            .into_iter()
            .filter(|cmd| matches(*cmd, &query))
            .collect();
        match visible.get(self.palette_selected).copied() {
            Some(cmd) => self.run_palette(cmd, window, cx),
            None => {
                self.close_palette(window, cx);
                self.status = "没有匹配的命令".into();
                cx.notify();
            }
        }
    }

    /// 执行命令。每个命令都必须落到一个真实动作上，没有「占位提示」。
    pub(crate) fn run_palette(
        &mut self,
        cmd: PaletteCmd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_palette(window, cx);
        match cmd {
            PaletteCmd::Page(page) => self.go_to(page, window, cx),
            PaletteCmd::NewChat => self.new_chat_tab(window, cx),
            PaletteCmd::Candidates => self.show_center(CenterPane::Candidates, window, cx),
            PaletteCmd::Relations => self.show_center(CenterPane::Relations, window, cx),
            PaletteCmd::ToggleTheme => {
                let dark = theme::toggle(cx);
                self.status = if dark {
                    "已切换到深色主题".into()
                } else {
                    "已切换到浅色主题".into()
                };
                self.persist_ui(cx);
            }
            PaletteCmd::ToggleAgent => {
                self.set_agent_visible(!self.agent_visible, cx);
            }
            PaletteCmd::ToggleFocus => {
                self.focus_mode = !self.focus_mode;
            }
            PaletteCmd::NewConcept => {
                self.go_to(WorkspacePage::Knowledge, window, cx);
                self.center = CenterPane::Wiki;
                window.focus(&self.new_concept.read(cx).focus_handle(cx), cx);
                self.status = "输入概念名称，回车创建".into();
            }
            PaletteCmd::ImportMaterial => {
                self.go_to(WorkspacePage::Materials, window, cx);
                self.open_import_dialog(cx);
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 这两个文件都 `use gpui_kit::*;`，它带来的 `test` 宏会盖住内建的
    // `#[test]`（无限展开）。显式 import 优先级高于 glob，于是 `#[test]` 又是真的。
    use std::prelude::v1::test;

    /// 「智能体工作区」页面已经删了，命令面板里不能还留着一条打开它的命令。
    #[test]
    fn the_palette_no_longer_offers_a_workspace_page() {
        assert!(
            !COMMANDS
                .iter()
                .any(|c| matches!(c, PaletteCmd::Page(WorkspacePage::Chat))),
            "对话不是页面，一律走「新建对话」"
        );
        for cmd in [
            PaletteCmd::NewChat,
            PaletteCmd::Candidates,
            PaletteCmd::Relations,
        ] {
            assert!(COMMANDS.contains(&cmd), "{cmd:?} 应当出现在命令面板里");
        }
    }

    /// 键盘用户要能用中文关键词找到新命令。
    #[test]
    fn the_new_commands_are_searchable() {
        assert!(matches(PaletteCmd::NewChat, "新建"));
        assert!(matches(PaletteCmd::NewChat, "对话"));
        assert!(matches(PaletteCmd::Candidates, "候选"));
        assert!(matches(PaletteCmd::Relations, "关系"));
    }
}
