//! 短暂点亮已有控件。动画只播放一次，静止时无需逐帧刷新。
use gpui_kit::*;
use std::time::Duration;

pub(in crate::app) fn glint(
    element: Div,
    key: String,
    color: Hsla,
    delay: u64,
    duration: u64,
    enabled: bool,
) -> AnyElement {
    if !enabled {
        return element.into_any_element();
    }
    let total = duration + delay;
    element
        .with_animation(
            ElementId::Name(key.into()),
            Animation::new(Duration::from_millis(total)).with_max_fps(30.),
            move |el, t| {
                let phase = ((t * total as f32 - delay as f32) / duration as f32).clamp(0., 1.);
                let intensity = if phase < 0.25 {
                    phase * 4.
                } else {
                    (1. - phase) / 0.75
                };
                el.opacity(0.84 + 0.16 * intensity).shadow(vec![BoxShadow {
                    color: color.opacity(0.4 * intensity),
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(10.),
                    spread_radius: px(-1.),
                    inset: false,
                }])
            },
        )
        .into_any_element()
}
