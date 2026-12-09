//! 打包的字体：三个文件进仓库，启动时注册给 GPUI。
//!
//! 为什么打包：`Songti SC` / `Menlo` 这些名字只有在装了它们的机器上才成立。
//! 换一台机器，"读书用衬线、数字等宽"这条规格就悄悄失效了——回落成默认字体，
//! 而且**不报错**。把文件带在仓库里，行为在任何机器上都一样。
//!
//! 三个家族（对应 `docs/design/ui-design-spec.md` §4）：
//!
//! | 用途 | 家族 | 文件 |
//! |---|---|---|
//! | 阅读正文 | Noto Serif SC | `NotoSerifSC.ttf`（可变字重） |
//! | 界面 | Noto Sans SC | `NotoSansSC.ttf`（可变字重） |
//! | 数字 / 页码 | JetBrains Mono | `JetBrainsMono-Regular.ttf` |
//!
//! 三个都是 OFL，许可证和文件放在一起。

use std::borrow::Cow;

/// 阅读正文的家族名。
pub(crate) const SERIF: &str = "Noto Serif SC";
/// 界面文字的家族名。
pub(crate) const SANS: &str = "Noto Sans SC";
/// 数字、页码、快捷键的家族名。
pub(crate) const MONO: &str = "JetBrains Mono";

/// 打包的三个字体：`(家族名, 文件字节)`。
///
/// `include_bytes!` 找不到文件是**编译期错误**——文件被误删不会拖到运行时才发现。
pub(crate) const FONTS: [(&str, &[u8]); 3] = [
    (SERIF, include_bytes!("../../assets/fonts/NotoSerifSC.ttf")),
    (SANS, include_bytes!("../../assets/fonts/NotoSansSC.ttf")),
    (
        MONO,
        include_bytes!("../../assets/fonts/JetBrainsMono-Regular.ttf"),
    ),
];

/// 把打包的字体注册给文本系统。**必须在开窗之前**调。
///
/// 注册完立刻核对一遍：名字查不到时大声说一句，而不是等用户发现"字体没生效"。
/// 查不到通常意味着文件里的 family 名和我们写的常量对不上。
pub fn install(cx: &mut gpui::App) {
    let bytes: Vec<Cow<'static, [u8]>> = FONTS
        .iter()
        .map(|(_, bytes)| Cow::Borrowed(*bytes))
        .collect();
    if let Err(err) = cx.text_system().add_fonts(bytes) {
        eprintln!("[pkos] 字体注册失败：{err}");
        return;
    }

    let available = cx.text_system().all_font_names();
    for (family, _) in FONTS {
        if !available.iter().any(|name| name == family) {
            eprintln!(
                "[pkos] 字体 `{family}` 注册后仍查不到——文件里的 family 名和常量对不上？\
                 文本会回落成系统字体。"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    // `gpui_kit::*` 把 GPUI 的 `test` 过程宏带进了作用域；显式导入优先于 glob。
    use std::prelude::v1::test;

    use super::*;

    /// 三个文件真的打进二进制了，而且像字体。
    ///
    /// TrueType 的魔数是 `0x00010000`（前两个字节 `\0\u{1}`），OpenType/CFF 是 `OTTO`。
    /// 这条挡的是"路径写错"和"拷进来的是个空的占位文件"。
    #[test]
    fn fonts_are_bundled() {
        for (family, bytes) in FONTS {
            assert!(
                bytes.len() > 100_000,
                "{family} 只有 {} 字节，不像真字体",
                bytes.len()
            );
            let magic = &bytes[..4];
            assert!(
                magic == [0x00, 0x01, 0x00, 0x00] || magic == *b"OTTO" || magic == *b"ttcf",
                "{family} 的魔数不是 TrueType/OpenType：{magic:?}"
            );
        }
    }

    /// 常量必须与规格 §4 逐字一致——名字差一个字母就是"静默回落"。
    #[test]
    fn font_constants_match_the_spec() {
        assert_eq!(SERIF, "Noto Serif SC");
        assert_eq!(SANS, "Noto Sans SC");
        assert_eq!(MONO, "JetBrains Mono");
    }
}
