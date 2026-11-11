//! 应用外壳：顶栏、三栏工作区、底部状态栏。
//!
//! 这一层只负责布局与导航，不碰业务数据。三个主栏都可折叠：左导航、主工作区、
//! 右侧 Agent 面板。折叠状态是视图自身的 UI 状态，深色模式与布局偏好都属于
//! 「用户怎么用这个应用」，不属于领域数据。

use gpui_kit::component::{ActiveTheme as _, h_flex, h_resizable, resizable_panel, v_flex};
use gpui_kit::*;

use super::WorkspaceView;
use super::theme::DesignTokens as _;

pub mod agent_panel;
pub mod app_bar;
pub mod command_palette;
pub mod import_dialog;
pub mod navigation;
pub mod status_bar;
pub mod tabs;

/// 顶层工作区。与 `CenterPane` 的区别：`CenterPane` 是旧的工作区内部视图，
/// 这里描述的是左侧导航能到达的「空间」。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WorkspacePage {
    Overview,
    Knowledge,
    Learner,
    Materials,
    Learning,
    Agent,
    Proposals,
    Settings,
}

impl WorkspacePage {
    pub fn label(self) -> &'static str {
        match self {
            Self::Overview => "概览",
            Self::Knowledge => "知识空间",
            Self::Learner => "学习者空间",
            Self::Materials => "材料",
            Self::Learning => "学习计划",
            Self::Agent => "Agent 工作区",
            Self::Proposals => "提案审核",
            Self::Settings => "设置",
        }
    }

    /// 标签页与状态栏共用的稳定 id。
    pub fn id(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Knowledge => "knowledge",
            Self::Learner => "learner",
            Self::Materials => "materials",
            Self::Learning => "learning",
            Self::Agent => "agent",
            Self::Proposals => "proposals",
            Self::Settings => "settings",
        }
    }

    /// 概览是常驻标签，不能被关闭。
    pub fn pinned(self) -> bool {
        self == Self::Overview
    }
}

/// Agent 侧栏的四个页签。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AgentPanelTab {
    Chat,
    Analysis,
    Proposals,
    Activity,
}

impl AgentPanelTab {
    pub fn label(self) -> &'static str {
        match self {
            Self::Chat => "对话",
            Self::Analysis => "分析",
            Self::Proposals => "提案",
            Self::Activity => "活动",
        }
    }
}

impl WorkspaceView {
    /// 切到某个工作区，并确保它出现在标签栏里。
    pub(super) fn go_to(&mut self, page: WorkspacePage, cx: &mut Context<Self>) {
        self.page = page;
        // 内部视图跟着导航走；从其他空间回来时保留知识空间里正在看的子页
        // （候选知识 / 关系审核），用户不会因为点了别处就丢掉位置。
        self.center = match page {
            WorkspacePage::Knowledge => match self.center {
                super::CenterPane::Wiki
                | super::CenterPane::Candidates
                | super::CenterPane::Relations => self.center,
                _ => super::CenterPane::Wiki,
            },
            WorkspacePage::Materials => super::CenterPane::Material,
            WorkspacePage::Learning => super::CenterPane::Learning,
            WorkspacePage::Learner => super::CenterPane::Learner,
            WorkspacePage::Proposals => super::CenterPane::Proposals,
            WorkspacePage::Agent => super::CenterPane::Chat,
            WorkspacePage::Overview | WorkspacePage::Settings => self.center,
        };
        if !self.tabs.contains(&page) {
            self.tabs.push(page);
        }
        // 对话历史是按材料懒加载的；进入 Agent 空间时补一次，否则首次进入
        // 看到的会是空对话。
        if page == WorkspacePage::Agent {
            self.reload_chat(cx);
        }
        cx.notify();
    }

    /// `CenterPane` 的内部跳转（导入完成、命中跳转等）也要让顶层导航跟上，
    /// 否则界面会显示「材料」内容却高亮着「概览」。
    pub(crate) fn show_center(&mut self, center: super::CenterPane) {
        self.center = center;
        self.page = match center {
            super::CenterPane::Wiki
            | super::CenterPane::Candidates
            | super::CenterPane::Relations => WorkspacePage::Knowledge,
            super::CenterPane::Material => WorkspacePage::Materials,
            super::CenterPane::Learning => WorkspacePage::Learning,
            super::CenterPane::Learner => WorkspacePage::Learner,
            super::CenterPane::Proposals => WorkspacePage::Proposals,
            super::CenterPane::Chat => WorkspacePage::Agent,
        };
        if !self.tabs.contains(&self.page) {
            self.tabs.push(self.page);
        }
    }

    /// 关闭一个工作区标签。概览是固定的，关不掉。
    pub(super) fn close_tab(&mut self, page: WorkspacePage, cx: &mut Context<Self>) {
        if page.pinned() {
            return;
        }
        let Some(ix) = self.tabs.iter().position(|p| *p == page) else {
            return;
        };
        self.tabs.remove(ix);
        if self.page == page {
            let next = ix.saturating_sub(1).min(self.tabs.len().saturating_sub(1));
            if let Some(next) = self.tabs.get(next).copied() {
                self.go_to(next, cx);
            }
        }
        cx.notify();
    }

    /// 整个外壳。
    pub(super) fn render_shell(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let shell_state = self.shell_state.clone();
        let body = if self.focus_mode {
            // 专注模式：只留主工作区，导航与 Agent 都不占宽度。
            self.main_workspace(cx)
        } else if self.nav_visible && self.agent_visible {
            h_resizable("shell")
                .with_state(&shell_state)
                .child(
                    resizable_panel()
                        .size(px(self.nav_width))
                        .size_range(px(180.)..px(320.))
                        .child(self.navigation(cx)),
                )
                .child(resizable_panel().child(self.main_workspace(cx)))
                .child(
                    resizable_panel()
                        .size(px(self.agent_width))
                        .size_range(px(280.)..px(520.))
                        .child(self.agent_panel(cx)),
                )
                .into_any_element()
        } else if self.nav_visible {
            h_resizable("shell")
                .with_state(&shell_state)
                .child(
                    resizable_panel()
                        .size(px(self.nav_width))
                        .size_range(px(180.)..px(320.))
                        .child(self.navigation(cx)),
                )
                .child(resizable_panel().child(self.main_workspace(cx)))
                .into_any_element()
        } else if self.agent_visible {
            h_resizable("shell")
                .with_state(&shell_state)
                .child(resizable_panel().child(self.main_workspace(cx)))
                .child(
                    resizable_panel()
                        .size(px(self.agent_width))
                        .size_range(px(280.)..px(520.))
                        .child(self.agent_panel(cx)),
                )
                .into_any_element()
        } else {
            self.main_workspace(cx)
        };

        let mut root = v_flex()
            .size_full()
            .relative()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(self.app_bar(window, cx));

        if self.focus_mode {
            root = root.child(
                h_flex()
                    .w_full()
                    .px_3()
                    .py_1()
                    .justify_between()
                    .border_b_1()
                    .border_color(theme.border)
                    .bg(theme.sidebar)
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted())
                            .child("专注模式"),
                    )
                    .child(
                        super::shell::app_bar::shell_icon_button("focus-exit", "退出专注")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.focus_mode = false;
                                cx.notify();
                            })),
                    ),
            );
        }

        root = root
            .on_action(
                cx.listener(|this, _: &super::ToggleCommandPalette, window, cx| {
                    this.toggle_palette(window, cx);
                }),
            )
            .on_action(
                cx.listener(|this, _: &super::ToggleAgentPanelAction, _window, cx| {
                    this.set_agent_visible(!this.agent_visible, cx);
                }),
            )
            .on_action(
                cx.listener(|this, _: &super::ToggleFocusAction, _window, cx| {
                    this.focus_mode = !this.focus_mode;
                    cx.notify();
                }),
            );

        root.child(div().flex_1().min_h(px(0.)).child(body))
            .child(self.status_bar(cx))
            .child(self.command_palette(window, cx))
            .child(self.import_dialog(window, cx))
            .into_any_element()
    }

    /// 主工作区：标签栏 + 当前页面。
    fn main_workspace(&mut self, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .size_full()
            .min_w(px(0.))
            .child(self.workspace_tabs(cx))
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_hidden()
                    .child(self.page_content(cx)),
            )
            .into_any_element()
    }

    /// 页面分发。每个分支返回整块内容，页面内部不再关心外壳。
    fn page_content(&mut self, cx: &mut Context<Self>) -> AnyElement {
        match self.page {
            WorkspacePage::Overview => super::pages::overview::render(self, cx),
            WorkspacePage::Knowledge => super::pages::knowledge::render(self, cx),
            WorkspacePage::Materials => super::pages::materials::render(self, cx),
            WorkspacePage::Learner => super::pages::learner::render(self, cx),
            WorkspacePage::Learning => self.learning_view(cx),
            WorkspacePage::Proposals => self.proposals_view(cx),
            WorkspacePage::Agent => self.agent_workspace(cx),
            WorkspacePage::Settings => super::pages::settings::render(self, cx),
        }
    }
}

/// 外壳各部分对 `WorkspaceView` 的入口。
///
/// 子模块里的函数用 `pub(super)` 暴露，方法本身也只在 `app` 内可见。
impl WorkspaceView {
    pub(super) fn app_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        app_bar::app_bar(self, window, cx)
    }

    pub(super) fn navigation(&self, cx: &mut Context<Self>) -> impl IntoElement {
        navigation::navigation(self, cx)
    }

    pub(super) fn workspace_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        tabs::workspace_tabs(self, cx)
    }

    pub(super) fn agent_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        agent_panel::agent_panel(self, cx)
    }

    pub(super) fn status_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        status_bar::status_bar(self, cx)
    }

    pub(super) fn agent_workspace(&self, cx: &mut Context<Self>) -> AnyElement {
        super::pages::agent::agent_workspace(self, cx)
    }

    pub(super) fn command_palette(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        command_palette::render(self, window, cx)
    }

    pub(super) fn import_dialog(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        import_dialog::render(self, window, cx)
    }
}
