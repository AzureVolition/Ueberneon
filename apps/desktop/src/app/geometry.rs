//! 几何契约：窗口里那几条固定尺寸的唯一来源。
//!
//! 规格见 `docs/design/ui-design-spec.md` §5（几何契约）。四个页面共用同一组
//! 数值——顶栏不随页面变高，侧栏不随内容变宽。改了这里就是四个页面一起变，那正是
//! 想要的：同一类东西不该各写一个数。
//!
//! 注意：**这些是默认值，不是不可变的。** 侧栏宽度存在偏好里、用户能拖，
//! 所以这里是"拖动之前的宽度"。其余两条（顶栏、状态栏）没有拖动入口。

use gpui::Pixels;
use gpui::px;

/// 顶栏高度。品牌、工作区名、全局搜索、后台任务都在这一条里。
pub(crate) const APP_BAR: f32 = 44.;
/// 状态栏高度。页码、进度、缩放。
pub(crate) const STATUS_BAR: f32 = 32.;
/// 侧栏的默认宽度（用户拖过之后以偏好为准）。
///
/// 2026-12-08 从 206 改成 248：原型把导航拆成 56px 图标轨 + 页面副面板，
/// 248 是副面板的宽度。图标轨的常数见 `RAIL_WIDTH`。
pub(crate) const NAV_WIDTH: f32 = 248.;
/// 导航轨宽度。固定 56，不可拖：它是图标条，不是内容区。
///
/// S4 把导航拆成「图标轨 + 页面副面板」时才接上；在那之前只有契约测试读它。
#[allow(dead_code)]
pub(crate) const RAIL_WIDTH: f32 = 56.;

/// 圆角：控件（按钮、输入框、页签）。
pub(crate) const RADIUS_CONTROL: f32 = 8.;
/// 圆角：卡片、列表行、封面。
pub(crate) const RADIUS_CARD: f32 = 14.;

pub(crate) fn app_bar_height() -> Pixels {
    px(APP_BAR)
}

pub(crate) fn status_bar_height() -> Pixels {
    px(STATUS_BAR)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 几何契约对着 `docs/design/ui-design-spec.md` §5 钉住。
    ///
    /// 这几个数被四个页面共用；改一个就会全变，所以要在测试里看得见。
    #[test]
    fn geometry_matches_the_design_spec() {
        assert_eq!(APP_BAR, 44.);
        assert_eq!(STATUS_BAR, 32.);
        assert_eq!(RAIL_WIDTH, 56.);
        assert_eq!(NAV_WIDTH, 248.);
        assert_eq!(RADIUS_CONTROL, 8.);
        assert_eq!(RADIUS_CARD, 14.);
    }

    /// 偏好里的默认侧栏宽度必须跟这里一致。
    ///
    /// 两处各写一个数时出过事：几何改了、偏好没改，新用户和老用户看到的宽度
    /// 不是同一个值。这条测试只盯"两处相等"，不盯具体数字。
    #[test]
    fn prefs_default_nav_width_follows_the_contract() {
        let prefs = crate::app::prefs::UiPrefs::default();
        assert_eq!(prefs.nav_width, NAV_WIDTH);
    }
}
