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

use super::overlay::AnchoredMenu;
use super::{WorkspacePage, WorkspaceView};
use crate::app::CenterPane;
use crate::app::theme::DesignTokens as _;

pub(super) fn navigation(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();

    v_flex()
        .size_full()
        // 透明：导航直接坐在夜空上，靠 1px 右边线分界（2026-12-08）。
        .border_r_1()
        .border_color(theme.border)
        .child(
            v_flex()
                .px_3()
                .pt_3()
                .pb_2()
                .gap_0p5()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(div().text_color(theme.accent).child("◈"))
                        .child(div().text_sm().font_semibold().child("UeberNeon")),
                )
                // 工作区名从顶栏搬到这里：它是"我在哪"，不是"我要做什么"。
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_muted())
                        .child(workspace_label(view)),
                ),
        )
        .child(
            // 新建对话与最近会话**只属于对话这个空间**：副面板是"这个空间里有什么"，
            // 不是一块全局收件箱。别的页面不显示会话列表（用户 2026-12-08）。
            v_flex()
                .px_2()
                .pb_2()
                .when(view.page == WorkspacePage::Chat, |this| {
                    this.child(
                        Button::new("nav-new-chat")
                            .small()
                            .label("＋ 新建对话")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.new_chat_tab(window, cx)),
                            ),
                    )
                })
                .when(view.page != WorkspacePage::Chat, |this| this),
        )
        .when(view.page == WorkspacePage::Chat, |this| {
            this.child(
                // 最近会话：开过的对话列在这里，点了就回到那一段。
                v_flex()
                    .id("nav-sessions")
                    .debug_selector(|| "nav-sessions".to_string())
                    .max_h(px(220.))
                    .overflow_y_scroll()
                    .px_2()
                    .pb_2()
                    .gap_0p5()
                    .children(view.chat_sessions.iter().take(20).map(|session| {
                        let active = view.chat().is_some_and(|_| {
                            view.active_chat.as_deref() == Some(session.id.as_str())
                        });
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
                            .when(active, |this| this.bg(theme.selection_fill()))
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
                                this.child(
                                    div().flex_none().text_color(theme.text_muted()).child("空"),
                                )
                            })
                            // 操作入口：右键是习惯，「⋯」是能看见的同一个菜单。
                            .child(
                                Button::new(ElementId::Name(
                                    format!("nav-session-menu-{}", id).into(),
                                ))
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
        })
        .child(
            v_flex()
                .id("nav-scroll")
                .flex_1()
                .overflow_y_scroll()
                .px_2()
                .pb_3()
                // 材料库的分组树就在导航下面：选「材料库」时它才出现，不再是
                // 内容区里的第二列（2026-12-04 原型：左栏 = 导航 + 分组）。
                .when(view.page == WorkspacePage::Materials, |this| {
                    this.child(div().h(px(260.)).flex_none().child(view.materials_pane(cx)))
                }),
        )
        .into_any_element()
}

/// 轨道上的条目：`(元素 id, 图标, 名称, 目标空间, 子页)`。
///
/// 顺序就是导航顺序：材料库 → 知识 → 学习者 → 对话，设置单独放在最底。
/// 图标用字符而不是图标字体——仓库里没有打包图标资源，字符按钮离线可用
/// （`app_bar.rs::shell_icon_button` 同一套理由）。
/// 轨道上的条目：`(元素 id, 图标资源, 字符回退, 名称, 目标空间, 子页)`。
///
/// 图标是仓库里的单色 SVG（`apps/desktop/assets/icons/`），由
/// `app::assets::UeberNeonAssets` 提供。**字符那一位不是装饰**：资源取不到时
/// （比如测试环境没注册我们的 AssetSource）就画字符，而不是画一片空白。
const RAIL_ENTRIES: [(&str, &str, &str, &str, WorkspacePage, Option<CenterPane>); 3] = [
    (
        "rail-materials",
        "icons/materials.svg",
        "▤",
        "材料库",
        WorkspacePage::Materials,
        None,
    ),
    (
        "rail-knowledge",
        "icons/knowledge.svg",
        "◇",
        "知识",
        WorkspacePage::Knowledge,
        Some(CenterPane::Wiki),
    ),
    (
        "rail-chat",
        "icons/chat.svg",
        "◐",
        "对话",
        WorkspacePage::Chat,
        None,
    ),
];

/// 导航图标轨：56px 宽、不可拖，只放「哪个空间」与设置。
///
/// 原型把导航拆成两件东西（`docs/design/ui-design-spec.md` §6.2）：
/// **图标轨**回答"我在哪个空间"，紧挨着的副面板回答"这个空间里有什么"。
/// 这一条就是前者。它比原来那一列文字条目窄得多，所以条目名改挂悬停提示。
///
/// 对话不是"空间"而是一张纸，但它没有别的入口——会话列表在这一轨右边的面板里，
/// 不给一个图标就够不着。
pub(super) fn rail(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> impl IntoElement {
    let theme = cx.theme().clone();

    let mut col = v_flex()
        .debug_selector(|| "nav-rail".to_string())
        .w(px(crate::app::geometry::RAIL_WIDTH))
        .h_full()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .py(px(14.))
        .border_r_1()
        .border_color(theme.border)
        // 标志：地平线的青绿。原型里标志就是这条霓虹的唯一静态用法。
        .child(
            div()
                .mb(px(14.))
                .text_lg()
                .text_color(theme.neon())
                .child("◈"),
        );

    for (id, icon, glyph, label, page, focus) in RAIL_ENTRIES {
        let selected = page == view.page;
        // 学习者页删掉之后没有暖色域的空间了；暖色仍用于「修改中」与掌握度。
        let warm = false;
        col = col.child(
            rail_button(&theme, id, icon, glyph, label, selected, warm).on_click(cx.listener(
                move |this, _, window, cx| match focus {
                    Some(center) => this.show_center(center, window, cx),
                    None => this.go_to(page, window, cx),
                },
            )),
        );
    }

    col = col.child(div().flex_1());
    col.child(
        rail_button(
            &theme,
            "rail-settings",
            "icons/settings.svg",
            "⚙",
            "设置",
            view.page == WorkspacePage::Settings,
            false,
        )
        .on_click(
            cx.listener(|this, _, window, cx| this.go_to(WorkspacePage::Settings, window, cx)),
        ),
    )
}

/// 轨道上的一个图标按钮：40×40、圆角 10。选中 = 填住 + 一圈描边，不靠变亮。
///
/// 图标优先用 `assets/icons/` 里的单色 SVG（颜色跟随 `text_color` 三态）；
/// `assets::UeberNeonAssets::has()` 说不认识这个路径时**回退到字符**，
/// 免得资源没注册时整条轨道变成空白。
fn rail_button(
    theme: &gpui_kit::component::Theme,
    id: &'static str,
    icon: &'static str,
    glyph: &'static str,
    label: &'static str,
    selected: bool,
    warm: bool,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let colour = if selected {
        if warm { theme.learner() } else { theme.accent }
    } else {
        theme.text_muted()
    };
    let face = if selected {
        if warm {
            theme.learner_soft()
        } else {
            theme.selection_fill()
        }
    } else {
        theme.background
    };
    let edge = if warm { theme.learner() } else { theme.accent };

    let mut button = div()
        .id(id)
        .debug_selector(move || format!("{id}-button"))
        .size(px(crate::app::geometry::RAIL_BUTTON))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(crate::app::geometry::RAIL_BUTTON_RADIUS))
        .text_base()
        .cursor_pointer()
        .tooltip(crate::app::theme::title_tooltip(label.to_string()))
        .text_color(colour)
        .when(selected, |this| {
            // 选中永远靠「整块填住 + 一圈描边」。学习者页是暖色域。
            this.bg(face).border_1().border_color(edge)
        })
        .when(!selected, |this| {
            this.hover(|style| style.bg(theme.surface_hover()))
        });

    if crate::app::assets::UeberNeonAssets::has(icon) {
        button = button.child(svg().path(icon).size(px(20.)).text_color(colour));
    } else {
        button = button.child(glyph);
    }
    button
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

    AnchoredMenu::new(
        "chat-menu",
        "chat-menu-dismiss",
        view.chat_menu_at,
        // 宽 232、高约 116：只用于靠边翻转。
        px(232.),
        px(116.),
    )
    .build(
        window,
        cx,
        cx.listener(|this, _, _, cx| {
            this.chat_menu = None;
            this.chat_delete_armed = None;
            cx.notify();
        }),
        || {
            v_flex()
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
                })
                .into_any_element()
        },
    )
}

/// 对话头部的「＋」：勾选这个对话要用哪些项目（可以多选）。
///
/// 用户 2026-12-10：项目应该在对话题里选，而且可以选多个——知识页的「当前项目」
/// 只决定新建对话的默认值，不再左右任何已有对话的范围。
pub(in crate::app) fn chat_projects_overlay(
    view: &WorkspaceView,
    window: &gpui::Window,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let Some(at) = view.chat_projects_menu_at else {
        return div().into_any_element();
    };
    let theme = cx.theme().clone();
    let chosen = view.chat_projects();
    let mut items = v_flex().child(
        div()
            .px_2()
            .py_1()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child("这个对话用哪些项目（可多选）"),
    );
    if view.projects.is_empty() {
        items = items.child(
            div()
                .px_2()
                .py_1()
                .text_xs()
                .text_color(theme.text_muted())
                .child("还没有项目：先去知识页建一个"),
        );
    }
    for project in view.projects.clone() {
        let on = chosen.iter().any(|id| id == &project.id);
        let id = project.id.clone();
        items = items.child(
            Button::new(gpui::SharedString::from(format!(
                "chat-project-toggle:{}",
                project.id
            )))
            .debug_selector({
                let id = project.id.clone();
                move || format!("chat-project-toggle:{id}")
            })
            .small()
            .ghost()
            .label(format!("{} {}", if on { "✓" } else { "　" }, project.name))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.toggle_chat_project(&id, cx);
            })),
        );
    }
    AnchoredMenu::new(
        "chat-projects-menu",
        "chat-projects-dismiss",
        at,
        px(240.),
        px(220.),
    )
    .build(
        window,
        cx,
        cx.listener(|this, _, _, cx| {
            this.chat_projects_menu_at = None;
            cx.notify();
        }),
        move || items.into_any_element(),
    )
}

/// 工作区名：取根目录名，取不到就说「本地工作区」。
fn workspace_label(view: &WorkspaceView) -> String {
    std::path::Path::new(&view.workspace_root)
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "本地工作区".to_string())
}

/// 导航里的标题截断：汉字按字算，够用就行。
fn truncate_label(text: &str, max: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max {
        return text.to_string();
    }
    format!("{}…", chars[..max].iter().collect::<String>())
}

#[cfg(test)]
mod tests {
    // `gpui_kit::*` 把 GPUI 的 `test` 过程宏带进了作用域；显式导入优先于 glob，
    // 于是 `#[test]` 又是内置那个了（`theme.rs` 里同一个坑）。
    use std::prelude::v1::test;

    use super::*;

    /// 每个空间只出现一次，id 不重复——重复的 id 会让 `debug_bounds` 拿到别人的矩形。
    #[test]
    fn rail_lists_each_space_once() {
        let mut ids = std::collections::HashSet::new();
        let mut pages = std::collections::HashSet::new();
        for (id, _, _, label, page, _) in RAIL_ENTRIES {
            assert!(ids.insert(id), "轨道元素 id 重复：{id}");
            assert!(pages.insert(page.label()), "空间重复：{label}");
        }
        assert_eq!(RAIL_ENTRIES.len(), 3, "轨道上现在只有 材料库 / 知识 / 对话");
    }

    /// 学习者页删掉之后，轨道上没有暖色域空间了（暖色仍用于「修改中」与掌握度）。
    ///
    /// 这条留着是为了：将来再加回一个暖色域空间时，必须**同时**改这里和
    /// `rail()` 里的 `warm` 判定，不会只在一边加。
    #[test]
    fn no_space_is_warm_right_now() {
        for (_, _, _, label, page, _) in RAIL_ENTRIES {
            assert_ne!(
                format!("{page:?}"),
                "Learner",
                "轨道上又出现了学习者空间（{label}）"
            );
        }
    }
}
