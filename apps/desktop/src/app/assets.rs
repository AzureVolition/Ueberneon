//! 应用自己的资源：导航与菜单图标。
//!
//! 为什么需要它：`gpui_kit::assets::Assets` 只带组件库自己的图标，我们的图标
//! 得自己提供。`AssetSource` 是**一个**入口，所以这里先查自己的文件，
//! 其余路径原样交给组件库那一份——两套资源共用一个 provider。
//!
//! 为什么用 `include_bytes!` 而不是 `rust-embed`：编译期就打进二进制，
//! 不引依赖，也不会有"发布时忘了拷 assets 目录"这种运行时故障。
//!
//! **失败形状**：路径写错 → `svg()` 取不到字节 → 图标什么都不画（不报错）。
//! 所以下面有一组测试直接对每个路径取一次，断言非空且内容像 SVG。

use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString};

/// 图标路径与内容的对应表。**这是唯一的清单**：加图标就加这里，
/// `icons/*.svg` 少一个会在编译期报错（`include_bytes!` 找不到文件）。
const ICONS: &[(&str, &[u8])] = &[
    (
        "icons/materials.svg",
        include_bytes!("../../assets/icons/materials.svg"),
    ),
    (
        "icons/knowledge.svg",
        include_bytes!("../../assets/icons/knowledge.svg"),
    ),
    (
        "icons/learner.svg",
        include_bytes!("../../assets/icons/learner.svg"),
    ),
    (
        "icons/chat.svg",
        include_bytes!("../../assets/icons/chat.svg"),
    ),
    (
        "icons/settings.svg",
        include_bytes!("../../assets/icons/settings.svg"),
    ),
    (
        "icons/folder.svg",
        include_bytes!("../../assets/icons/folder.svg"),
    ),
];

// 默认 Assets 仅包含组件内置图标，按需补齐菜单图标。
gpui_kit::assets::icon_assets!(
    MenuIcons,
    [
        Save,
        GitFork,
        Trash,
        Copy,
        Languages,
        BookSearch,
        Radical,
        MessageSquareQuote,
        House,
        Monitor,
        Download,
        FolderPlus,
        X
    ]
);

/// 应用资源：自己的图标优先，其余交给 `gpui-kit`。
pub struct UeberNeonAssets;

impl UeberNeonAssets {
    /// 自己有没有这个路径。渲染时用它决定"画 SVG"还是"回退到字符"。
    pub fn has(path: &str) -> bool {
        ICONS.iter().any(|(p, _)| *p == path)
    }
}

impl AssetSource for UeberNeonAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, bytes)) = ICONS.iter().find(|(p, _)| *p == path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        if let Some(icon) = MenuIcons.load(path)? {
            return Ok(Some(icon));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut out: Vec<SharedString> = ICONS
            .iter()
            .filter(|(p, _)| p.starts_with(path))
            .map(|(p, _)| SharedString::from(*p))
            .collect();
        out.extend(gpui_kit::assets::Assets.list(path)?);
        for icon in MenuIcons.list(path)? {
            if !out.contains(&icon) {
                out.push(icon);
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    // `gpui_kit::*` 把 GPUI 的 `test` 过程宏带进了作用域；显式导入优先于 glob。
    use std::prelude::v1::test;

    use super::*;

    /// 自定义图标都得真的取到东西，而且看起来是 SVG。
    ///
    /// 这条挡的是本轮最可能的失败形状：路径写错、或者 `AssetSource` 没注册，
    /// 结果是**图标空白但不报错**。
    #[test]
    fn rail_icons_load() {
        for (path, _) in ICONS {
            let bytes = UeberNeonAssets
                .load(path)
                .unwrap_or_else(|e| panic!("{path} 取不到：{e}"))
                .unwrap_or_else(|| panic!("{path} 不在资源里"));
            let text = String::from_utf8_lossy(&bytes);
            assert!(
                text.contains("<svg") && text.contains("viewBox"),
                "{path} 的内容不像 SVG"
            );
        }
    }

    #[test]
    fn picker_icons_load() {
        use gpui_kit::assets::IconName::*;
        for icon in [
            House,
            Monitor,
            Download,
            FolderPlus,
            X,
            ArrowUp,
            ChevronLeft,
            ChevronRight,
            Check,
            Search,
            FileText,
            Folder,
            FolderOpen,
        ] {
            let path = icon.path();
            assert!(UeberNeonAssets.load(&path).unwrap().is_some(), "{path}");
        }
    }

    #[test]
    fn context_menu_icons_load() {
        use gpui_kit::assets::IconName::*;
        for icon in [
            Save,
            GitFork,
            Trash,
            Copy,
            Languages,
            BookSearch,
            Radical,
            MessageSquareQuote,
        ] {
            let path = icon.path();
            let bytes = UeberNeonAssets.load(&path).unwrap().expect("菜单图标缺失");
            assert!(String::from_utf8_lossy(&bytes).contains("<svg"), "{path}");
        }
    }

    /// 不认识的后缀仍能取到组件库自己的东西——两套资源共用一个 provider。
    #[test]
    fn foreign_paths_fall_through_to_the_component_library() {
        let path = "icons/unknown-path-that-we-do-not-own.svg";
        assert!(!UeberNeonAssets::has(path));
        // 组件库也没有它 → `Err` 或 `None`，都不该 panic。
        let _ = UeberNeonAssets.load(path);
    }

    /// 渲染分支靠 `has()` 决定画 SVG 还是回退字符，它只认自己的文件。
    #[test]
    fn has_only_knows_our_own_icons() {
        for (path, _) in ICONS {
            assert!(UeberNeonAssets::has(path), "{path} 应该被认出来");
        }
        assert!(!UeberNeonAssets::has("icons/copy.svg"));
    }
}
