//! 一个停在鼠标点击处的菜单浮层。
//!
//! 三个地方都要「满屏一层收点击 + 菜单盒钉在点击点 + 靠边向内翻」：知识行菜单
//! （`pages/knowledge.rs`）、会话菜单（`navigation.rs`）、标签菜单（`tabs.rs`）。
//! 在此之前这套外壳被手抄了三遍，每份还各自手算一遍「宽 + 8 / 高 + 12」的夹取，
//! 改一个宽度要同步两处数字。这里只收**外壳**：内容仍由各调用点自己搭。

use crate::app::theme::{DesignTokens as _, ellipsis_line};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Theme,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::*;

/// 菜单贴边时的最小留白。
const EDGE: f32 = 4.;
/// 菜单盒靠边向内翻时，右下方向额外留的余量。
const FLIP_PAD_X: f32 = 8.;
const FLIP_PAD_Y: f32 = 12.;

const PAD: f32 = 6.;
const HEADER: f32 = 30.;
const HEADER_GAP: f32 = 4.;
const ROW: f32 = 35.;

pub(crate) fn context_height(rows: usize) -> Pixels {
    px(2. * (PAD + 1.) + HEADER + HEADER_GAP + ROW * rows as f32)
}

/// 两种定位方式共用同一外观。由宿主决定位置、点击挡板和关闭时机。
pub(crate) fn context_panel(theme: &Theme, title: String, width: Pixels) -> Div {
    v_flex()
        .w(width)
        .p(px(PAD))
        .rounded(px(10.))
        .border_1()
        .border_color(theme.border)
        .bg(theme.overlay_fill())
        .shadow_md()
        .child(
            h_flex()
                .flex_shrink_0()
                .h(px(HEADER))
                .mb(px(HEADER_GAP))
                .px(px(8.))
                .border_b_1()
                .border_color(theme.border)
                .text_size(px(12.))
                .text_color(theme.text_muted())
                .child(ellipsis_line().child(title)),
        )
}

pub(crate) fn context_action(
    theme: &Theme,
    id: &'static str,
    icon: IconName,
    label: impl Into<SharedString>,
    enabled: bool,
) -> Button {
    let label = label.into();
    let ink = if !enabled {
        theme.text_disabled()
    } else if matches!(icon, IconName::Trash) {
        theme.danger
    } else {
        theme.foreground
    };
    Button::new(id)
        .debug_selector(move || id.to_string())
        .ghost()
        .disabled(!enabled)
        .w_full()
        .flex_shrink_0()
        .h(px(ROW))
        .px(px(8.))
        .accessibility_label(label.clone())
        .child(
            h_flex()
                .w_full()
                .gap(px(10.))
                .text_size(px(13.))
                .text_color(ink)
                .child(
                    svg()
                        .path(icon.path())
                        .size(px(16.))
                        .flex_shrink_0()
                        .text_color(ink)
                        .debug_selector(move || format!("{id}-icon")),
                )
                .child(label),
        )
}

/// 待搭的一个菜单浮层。
pub(crate) struct AnchoredMenu {
    id: &'static str,
    dismiss_id: &'static str,
    anchor: Point<Pixels>,
    width: Pixels,
    height: Pixels,
    context_title: Option<String>,
}

impl AnchoredMenu {
    /// `anchor` 是打开菜单时的鼠标位置；`width` / `height` 是菜单盒的外框尺寸，
    /// 只用于靠边翻转，不参与内容布局（内容多高由 `body()` 决定）。
    pub(crate) fn new(
        id: &'static str,
        dismiss_id: &'static str,
        anchor: Point<Pixels>,
        width: Pixels,
        height: Pixels,
    ) -> Self {
        Self {
            id,
            dismiss_id,
            anchor,
            width,
            height,
            context_title: None,
        }
    }

    pub(crate) fn context(
        id: &'static str,
        dismiss_id: &'static str,
        anchor: Point<Pixels>,
        width: Pixels,
        title: String,
        rows: usize,
    ) -> Self {
        Self {
            context_title: Some(title),
            ..Self::new(id, dismiss_id, anchor, width, context_height(rows))
        }
    }

    /// 搭出来：满屏捕获层（点菜单外 → `on_dismiss`）+ 浮在点击处的菜单盒。
    ///
    /// `on_dismiss` 由调用点负责复位自己的状态——各菜单的「上膛」之类不能收进公共件。
    pub(crate) fn build(
        self,
        window: &Window,
        cx: &App,
        on_dismiss: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
        body: impl FnOnce() -> AnyElement,
    ) -> AnyElement {
        let Self {
            id,
            dismiss_id,
            anchor,
            width,
            height,
            context_title,
        } = self;
        let theme = cx.theme();
        let viewport = window.viewport_size();
        let max_left = viewport.width - width - px(FLIP_PAD_X);
        let max_top = viewport.height - height - px(FLIP_PAD_Y);
        let x = anchor.x.min(max_left).max(px(EDGE));
        let y = anchor.y.min(max_top).max(px(EDGE));

        div()
            .absolute()
            .inset_0()
            .child(
                // 捕获层：点菜单外面就关。放在菜单之前，所以菜单的点击不会被它吃掉。
                div()
                    .id(dismiss_id)
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, on_dismiss),
            )
            .child(
                match context_title {
                    Some(title) => context_panel(theme, title, width),
                    None => v_flex()
                        .w(width)
                        .p_1()
                        .gap_0p5()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.background),
                }
                .id(id)
                .debug_selector(move || id.to_string())
                .absolute()
                .left(x)
                .top(y)
                .occlude()
                .child(body()),
            )
            .into_any_element()
    }
}
