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

/// 导航轨上的图标按钮：边长与圆角。
pub(crate) const RAIL_BUTTON: f32 = 40.;
pub(crate) const RAIL_BUTTON_RADIUS: f32 = 10.;

/// 状态栏里的阅读进度条：宽、高。
pub(crate) const STATUS_PROGRESS_W: f32 = 120.;
pub(crate) const STATUS_PROGRESS_H: f32 = 3.;

/// 选区操作栏：容器内边距与圆角、每格的高/圆角/左右内边距。
pub(crate) const SELBAR_PAD: f32 = 5.;
pub(crate) const SELBAR_RADIUS: f32 = 12.;
pub(crate) const SELBAR_ITEM_H: f32 = 28.;
pub(crate) const SELBAR_ITEM_RADIUS: f32 = 8.;
pub(crate) const SELBAR_ITEM_PAD: f32 = 10.;

/// 依据条：左栏（书名 + 页码）宽度、右跳转按钮边长与圆角。
pub(crate) const EVIDENCE_SOURCE_W: f32 = 200.;
pub(crate) const EVIDENCE_JUMP: f32 = 28.;
pub(crate) const EVIDENCE_JUMP_RADIUS: f32 = 8.;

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
        assert_eq!(RAIL_BUTTON, 40.);
        assert_eq!(RAIL_BUTTON_RADIUS, 10.);
        assert_eq!(STATUS_PROGRESS_W, 120.);
        assert_eq!(STATUS_PROGRESS_H, 3.);
        assert_eq!(SELBAR_RADIUS, 12.);
        assert_eq!(SELBAR_ITEM_H, 28.);
        assert_eq!(EVIDENCE_SOURCE_W, 200.);
        assert_eq!(EVIDENCE_JUMP, 28.);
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
