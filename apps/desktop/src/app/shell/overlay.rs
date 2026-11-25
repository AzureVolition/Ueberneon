//! 一个停在鼠标点击处的菜单浮层。
//!
//! 三个地方都要「满屏一层收点击 + 菜单盒钉在点击点 + 靠边向内翻」：知识行菜单
//! （`pages/knowledge.rs`）、会话菜单（`navigation.rs`）、标签菜单（`tabs.rs`）。
//! 在此之前这套外壳被手抄了三遍，每份还各自手算一遍「宽 + 8 / 高 + 12」的夹取，
//! 改一个宽度要同步两处数字。这里只收**外壳**：内容仍由各调用点自己搭。

use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::*;

/// 菜单贴边时的最小留白。
const EDGE: f32 = 4.;
/// 菜单盒靠边向内翻时，右下方向额外留的余量。
const FLIP_PAD_X: f32 = 8.;
const FLIP_PAD_Y: f32 = 12.;

/// 待搭的一个菜单浮层。
pub(crate) struct AnchoredMenu {
    id: &'static str,
    dismiss_id: &'static str,
    anchor: Point<Pixels>,
    width: Pixels,
    height: Pixels,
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
                v_flex()
                    .id(id)
                    .debug_selector(move || id.to_string())
                    .absolute()
                    .left(x)
                    .top(y)
                    .w(width)
                    .p_1()
                    .gap_0p5()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.background)
                    .occlude()
                    .child(body()),
            )
            .into_any_element()
    }
}
