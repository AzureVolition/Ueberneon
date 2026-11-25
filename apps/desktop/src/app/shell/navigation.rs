//! 左侧主导航。
//!
//! 规范要求「知识」和「学习者」在视觉上同等重要，因此两者放在同一组、同样
//! 的字号与缩进，不做主次区分。分组标题只是路标，不是可点击项。

use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, button::Button,
    button::ButtonVariants as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{WorkspacePage, WorkspaceView};
use crate::app::CenterPane;
use crate::app::theme::DesignTokens as _;

/// 一个导航条目。
///
/// `focus` 让"同一个页面里的不同子页"也能各占一行：概念 / 候选知识 / 关系审核
/// 都是知识页，但它们是三件事，导航上应该分得开。
struct NavItem {
    page: WorkspacePage,
    icon: &'static str,
    focus: Option<CenterPane>,
}

impl NavItem {
    /// 选中与否：页面 + 子页一起看。
    ///
    /// 光看页面会让「概念 / 候选知识 / 关系审核」三行同时亮——它们本来就是同一页。
    /// `focus: None` 只用于"这一页没有子页可区分"的条目（材料、计划、设置……）。
    fn on(&self, page: WorkspacePage, center: CenterPane) -> bool {
        page == self.page
            && match self.focus {
                None => true,
                Some(focus) => center == focus,
            }
    }

    /// 条目名：有 focus 的时候不能用页面名（三个条目会都叫「知识空间」）。
    fn label(&self) -> &'static str {
        match self.focus {
            Some(CenterPane::Candidates) => "候选知识",
            Some(CenterPane::Relations) => "关系审核",
            _ => self.page.label(),
        }
    }

    /// 元素 id：同一页面里的多个条目必须区分。
    fn id(&self) -> String {
        match self.focus {
            Some(center) => format!("nav-{}-{}", self.page.id(), center.id()),
            None => format!("nav-{}", self.page.id()),
        }
    }
}

pub(super) fn navigation(
    view: &WorkspaceView,
    cx: &mut Context<WorkspaceView>,
) -> impl IntoElement {
    let theme = cx.theme().clone();
    let pending_proposals = view
        .proposals
        .iter()
        .filter(|p| p.status == ueberneon_domain::ProposalStatus::Pending)
        .count();

    v_flex()
        .size_full()
        .bg(theme.sidebar)
        .border_r_1()
        .border_color(theme.border)
        .child(
            v_flex()
                .px_3()
                .pt_3()
                .pb_2()
                .gap_0p5()
                .child(div().text_sm().font_semibold().child("UeberNeon"))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_muted())
                        .child("个人知识工作台"),
                ),
        )
        .child(
            // 新建对话放在分组之上：它是「开始一件事」，不是某个空间里的条目。
            v_flex().px_2().pb_2().child(
                Button::new("nav-new-chat")
                    .small()
                    .label("＋ 新建对话")
                    .on_click(cx.listener(|this, _, window, cx| this.new_chat_tab(window, cx))),
            ),
        )
        .child(
            // 最近会话：开过的对话列在这里，点了就回到那一段。
            v_flex()
                .id("nav-sessions")
                .max_h(px(220.))
                .overflow_y_scroll()
                .px_2()
                .pb_2()
                .gap_0p5()
                .children(view.chat_sessions.iter().take(20).map(|session| {
                    let active = view
                        .chat()
                        .is_some_and(|_| view.active_chat.as_deref() == Some(session.id.as_str()));
                    let id = session.id.clone();
                    let title = if session.title.trim().is_empty() {
                        "新对话".to_string()
                    } else {
                        truncate_label(&session.title, 18)
                    };
                    let empty = session.messages == 0;
                    h_flex()
                        .id(ElementId::Name(
                            format!("nav-session-{}", session.id).into(),
                        ))
                        .w_full()
                        .px_2()
                        .py_1()
                        .gap_2()
                        .rounded(px(5.))
                        .cursor_pointer()
                        .text_xs()
                        .text_color(if active {
                            theme.foreground
                        } else {
                            theme.muted_foreground
                        })
                        .when(active, |this| this.bg(theme.accent_soft()))
                        .when(!active, |this| {
                            this.hover(|style| style.bg(theme.surface_hover()))
                        })
                        .child(
                            div()
                                .w(px(12.))
                                .flex_none()
                                .text_center()
                                .text_color(theme.text_muted())
                                .child("·"),
                        )
                        .child(div().flex_1().min_w(px(0.)).child(title))
                        .when(empty, |this| {
                            this.child(div().flex_none().text_color(theme.text_muted()).child("空"))
                        })
                        // 操作入口：右键是习惯，「⋯」是能看见的同一个菜单。
                        .child(
                            Button::new(ElementId::Name(format!("nav-session-menu-{}", id).into()))
                                .xsmall()
                                .ghost()
                                .label("⋯")
                                .on_click(cx.listener({
                                    let id = id.clone();
                                    move |this, _, window, cx| {
                                        // 点「⋯」不该顺手把对话切过去，否则菜单开在别处了。
                                        cx.stop_propagation();
                                        this.open_chat_menu(&id, window, cx);
                                    }
                                })),
                        )
                        .on_mouse_down(
                            gpui::MouseButton::Right,
                            cx.listener({
                                let id = id.clone();
                                move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.open_chat_menu(&id, window, cx);
                                }
                            }),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_chat_session(&id, window, cx)
                        }))
                        .into_any_element()
                })),
        )
        .child(
            v_flex()
                .id("nav-scroll")
                .flex_1()
                .overflow_y_scroll()
                .px_2()
                .pb_3()
                .children(nav_tree(view, pending_proposals, cx)),
        )
        .into_any_element()
}

/// 会话行菜单的**顶层浮层**：删除对话 / 从这里分叉。
///
/// 与概念行菜单（`pages::knowledge::row_menu_overlay`）同一套做法：挂在
/// `render_shell` 的 relative 根容器上，不挂在行里——行在 `overflow_y_scroll`
/// 容器内，绝对定位会被裁剪、也会被后面的行盖住。另外铺一层全窗捕获层，
/// 点菜单外任意处就消失。
///
/// 删除是不可撤销的硬删，所以要点两次：第一次只是上膛（菜单原地变红），
/// 第二次才真删。fork 是安全动作，一次点击即可。
pub(super) fn session_menu_overlay(
    view: &WorkspaceView,
    window: &gpui::Window,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let Some(session_id) = view.chat_menu.clone() else {
        return div().into_any_element();
    };
    let Some(row) = view.chat_sessions.iter().find(|s| s.id == session_id) else {
        return div().into_any_element();
    };
    let theme = cx.theme().clone();
    let title = if row.title.trim().is_empty() {
        "新对话".to_string()
    } else {
        truncate_label(&row.title, 22)
    };
    let messages = row.messages;
    let rounds = view
        .session_messages(&session_id)
        .iter()
        .filter(|m| m.role == "user")
        .count();
    let armed = view.chat_delete_armed.as_deref() == Some(session_id.as_str());
    let busy = view
        .chat_tabs
        .get(&session_id)
        .is_some_and(|chat| chat.asking);

    // 靠边向内翻转：菜单宽 232、高约 116。
    let size = window.viewport_size();
    let x = view.chat_menu_at.x.min(size.width - px(240.)).max(px(4.));
    let y = view.chat_menu_at.y.min(size.height - px(124.)).max(px(4.));

    div()
        .absolute()
        .inset_0()
        .child(
            // 捕获层：点菜单外就关。放在菜单之前，所以菜单的点击不会被它吃掉。
            div()
                .id("chat-menu-dismiss")
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.chat_menu = None;
                        this.chat_delete_armed = None;
                        cx.notify();
                    }),
                ),
        )
        .child(
            v_flex()
                .id("chat-menu")
                .absolute()
                .left(x)
                .top(y)
                .w(px(232.))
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
                        .child(format!("{title} · {messages} 条消息")),
                )
                .child(if rounds == 0 {
                    div()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .text_color(theme.text_muted())
                        .child("分叉（还没有对话轮次）")
                        .into_any_element()
                } else {
                    Button::new("chat-menu-fork")
                        .small()
                        .ghost()
                        .label(format!("从这里分叉（到第 {rounds} 轮）"))
                        .disabled(busy)
                        .on_click(cx.listener({
                            let session_id = session_id.clone();
                            move |this, _, window, cx| {
                                let anchor = this.last_round_anchor(&session_id);
                                this.fork_chat_at(&session_id, anchor.as_deref(), window, cx);
                            }
                        }))
                        .into_any_element()
                })
                .child(if armed {
                    Button::new("chat-menu-delete-armed")
                        .small()
                        .danger()
                        .label(format!("再点一次确认删除（{messages} 条消息）"))
                        .on_click(cx.listener({
                            let session_id = session_id.clone();
                            move |this, _, window, cx| {
                                this.delete_chat_session(&session_id, window, cx);
                            }
                        }))
                        .into_any_element()
                } else {
                    Button::new("chat-menu-delete")
                        .small()
                        .ghost()
                        .label("删除对话…")
                        .disabled(busy)
                        .on_click(cx.listener({
                            let session_id = session_id.clone();
                            move |this, _, _, cx| {
                                this.chat_delete_armed = Some(session_id.clone());
                                this.status = "再点一次就删掉整个对话".into();
                                cx.notify();
                            }
                        }))
                        .into_any_element()
                }),
        )
        .into_any_element()
}

/// 分组 + 条目。单独拉出来是因为 `children` 需要一次性拿到所有节点。
fn nav_tree(
    view: &WorkspaceView,
    pending_proposals: usize,
    cx: &mut Context<WorkspaceView>,
) -> Vec<AnyElement> {
    let groups: [(&str, &[NavItem]); 5] = [
        (
            "工作区",
            &[NavItem {
                page: WorkspacePage::Overview,
                icon: "◈",
                focus: None,
            }],
        ),
        (
            // 概念是「世界」，候选与关系是「待处理的世界」，学习者单独一屏。
            "知识",
            &[
                NavItem {
                    page: WorkspacePage::Knowledge,
                    icon: "◇",
                    // 概念 = 知识页的正文子页。写死 Wiki，否则在候选/关系子页时
                    // 这一行也会亮。
                    focus: Some(CenterPane::Wiki),
                },
                NavItem {
                    page: WorkspacePage::Knowledge,
                    icon: "⌕",
                    focus: Some(CenterPane::Candidates),
                },
                NavItem {
                    page: WorkspacePage::Knowledge,
                    icon: "⇄",
                    focus: Some(CenterPane::Relations),
                },
                NavItem {
                    page: WorkspacePage::Learner,
                    icon: "◎",
                    focus: None,
                },
            ],
        ),
        (
            "资源",
            &[NavItem {
                page: WorkspacePage::Materials,
                icon: "▤",
                focus: None,
            }],
        ),
        (
            "学习",
            &[NavItem {
                page: WorkspacePage::Learning,
                icon: "◷",
                focus: None,
            }],
        ),
        (
            "系统",
            &[
                NavItem {
                    page: WorkspacePage::Proposals,
                    icon: "⇄",
                    focus: None,
                },
                NavItem {
                    page: WorkspacePage::Settings,
                    icon: "⚙",
                    focus: None,
                },
            ],
        ),
    ];

    let mut out = Vec::new();
    for (label, items) in groups {
        out.push(
            div()
                .px_2()
                .pt_3()
                .pb_1()
                .text_size(px(10.))
                .font_semibold()
                .text_color(cx.theme().text_muted())
                .child(label)
                .into_any_element(),
        );
        for item in items {
            let badge = match (item.page, item.focus) {
                (WorkspacePage::Proposals, _) if pending_proposals > 0 => Some(pending_proposals),
                (WorkspacePage::Knowledge, Some(CenterPane::Relations))
                    if !view.pending_relations.is_empty() =>
                {
                    Some(view.pending_relations.len())
                }
                (WorkspacePage::Knowledge, Some(CenterPane::Candidates))
                    if view.candidate_count > 0 =>
                {
                    Some(view.candidate_count)
                }
                _ => None,
            };
            out.push(nav_item(view, item, badge, cx).into_any_element());
        }
    }
    out
}

fn nav_item(
    view: &WorkspaceView,
    item: &NavItem,
    badge: Option<usize>,
    cx: &mut Context<WorkspaceView>,
) -> impl IntoElement {
    let theme = cx.theme().clone();
    let selected = item.on(view.page, view.center);
    let page = item.page;
    let focus = item.focus;
    let icon = item.icon;
    let label = item.label();
    let id = item.id();

    h_flex()
        .id(ElementId::Name(id.into()))
        .w_full()
        .h(px(32.))
        .px_2()
        .gap_2()
        .rounded(px(5.))
        .cursor_pointer()
        .text_sm()
        .text_color(if selected {
            theme.foreground
        } else {
            theme.muted_foreground
        })
        .when(selected, |this| {
            this.bg(theme.accent_soft()).font_semibold()
        })
        .when(!selected, |this| {
            this.hover(|style| style.bg(theme.surface_hover()))
        })
        .child(
            div()
                .w(px(16.))
                .flex_none()
                .text_center()
                .text_color(if selected {
                    theme.accent
                } else {
                    theme.text_muted()
                })
                .child(icon),
        )
        .child(div().flex_1().min_w(px(0.)).child(label))
        .when_some(badge, |this, count| {
            this.child(
                div()
                    .px_1p5()
                    .rounded(px(4.))
                    .bg(theme.surface_secondary())
                    .text_xs()
                    .text_color(theme.warning)
                    .child(count.to_string()),
            )
        })
        .on_click(cx.listener(move |this, _, window, cx| match focus {
            // 同一个页面里的子页：走 `show_center`，它会复用当前知识页签
            // （没有才新开），再把子页切过去。
            Some(center) => this.show_center(center, window, cx),
            None => this.go_to(page, window, cx),
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    // 这两个文件都 `use gpui_kit::*;`，它带来的 `test` 宏会盖住内建的
    // `#[test]`（无限展开）。显式 import 优先级高于 glob，于是 `#[test]` 又是真的。
    use std::prelude::v1::test;

    fn item(page: WorkspacePage, focus: Option<CenterPane>) -> NavItem {
        NavItem {
            page,
            icon: "·",
            focus,
        }
    }

    /// 三个条目共用知识页，选中态必须靠子页区分。
    #[test]
    fn the_three_knowledge_items_are_distinguishable() {
        let concept = item(WorkspacePage::Knowledge, Some(CenterPane::Wiki));
        let candidates = item(WorkspacePage::Knowledge, Some(CenterPane::Candidates));
        let relations = item(WorkspacePage::Knowledge, Some(CenterPane::Relations));

        assert!(concept.on(WorkspacePage::Knowledge, CenterPane::Wiki));
        assert!(!concept.on(WorkspacePage::Knowledge, CenterPane::Candidates));

        assert!(candidates.on(WorkspacePage::Knowledge, CenterPane::Candidates));
        assert!(!candidates.on(WorkspacePage::Knowledge, CenterPane::Wiki));

        assert!(relations.on(WorkspacePage::Knowledge, CenterPane::Relations));
        assert!(!relations.on(WorkspacePage::Knowledge, CenterPane::Candidates));

        // 名字与元素 id 也不能撞：撞了 GPUI 的 ElementId 会复用同一个节点状态。
        assert_eq!(concept.label(), "知识空间");
        assert_eq!(candidates.label(), "候选知识");
        assert_eq!(relations.label(), "关系审核");
        let ids = [concept.id(), candidates.id(), relations.id()];
        assert_eq!(
            ids.iter().collect::<std::collections::HashSet<_>>().len(),
            3,
            "元素 id 必须互不相同：{ids:?}"
        );
    }

    /// 别的页面走普通条目，不受子页影响。
    #[test]
    fn a_plain_item_ignores_the_sub_page() {
        let materials = item(WorkspacePage::Materials, None);
        assert!(materials.on(WorkspacePage::Materials, CenterPane::Material));
        assert!(!materials.on(WorkspacePage::Knowledge, CenterPane::Wiki));
    }
}

/// 导航里的标题截断：汉字按字算，够用就行。
fn truncate_label(text: &str, max: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max {
        return text.to_string();
    }
    format!("{}…", chars[..max].iter().collect::<String>())
}
