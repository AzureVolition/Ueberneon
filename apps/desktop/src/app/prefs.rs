//! 界面偏好持久化。
//!
//! 只存「用户怎么用界面」：主题、两栏的显示状态、默认阅读模式。领域数据
//! （概念、关系、学习证据）一律不在这里。
//!
//! 文件位置：`<workspace>/.app/ui.json`。损坏或缺失都退回默认值——一个配置
//! 文件坏掉不该让应用打不开。写入走临时文件 + rename，避免半截 JSON。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// 打开 Wiki 页面时的默认模式。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReadingMode {
    Read,
    Edit,
}

impl Default for ReadingMode {
    fn default() -> Self {
        Self::Read
    }
}

/// 一个标签的持久化描述。只存稳定 id，不存标题（改名后不该显示旧名字）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabPref {
    pub kind: String,
    pub id: Option<String>,
    pub page: Option<u32>,
    /// 知识标签正在看哪个子页（wiki / relations）。
    pub sub: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiPrefs {
    /// 左侧导航是否显示。
    pub nav_visible: bool,
    /// 学习计划页的上下文栏是否展开（默认收起）。
    pub plan_context: bool,
    /// 打开 Wiki 的默认模式。
    pub reading: ReadingMode,
    /// 左导航宽度（像素）。
    pub nav_width: f32,
    /// 打开的标签与当前激活项。空表示首次运行。
    pub tabs: Vec<TabPref>,
    pub active_tab: usize,
    /// 每份材料上次读到的页码（0-based）。
    pub positions: HashMap<String, u32>,
    /// 每份材料的大纲折叠节点（按标题）。

    /// 阅读窗口开着哪些材料（材料 id，按页签顺序），以及激活的是第几个。
    ///
    /// 页签是界面状态，不是领域状态：页码在 `material_progress` 里，这里只记"开着哪几本"。
    pub reader_tabs: Vec<String>,
    pub reader_active: usize,
    /// 知识页里开着哪些概念（概念 id，按页签顺序），以及激活的那一个。
    ///
    /// 窗口级页签在知识页不画（`docs/decisions/0012`），页签属于知识页自己；
    /// 这里记的是"开着哪些概念"，不是"窗口开了几个文档"。
    pub knowledge_tabs: Vec<String>,
    pub knowledge_active: Option<String>,
    /// 知识页当前在哪个项目里（None = 项目列表）。
    pub knowledge_project: Option<String>,
    /// 左栏当前选中的分组（项目内相对目录；None = 项目根）。
    ///
    /// 它只决定「新建落在哪」，与选中的概念、打开的概念页签互不干扰。
    pub knowledge_group: Option<String>,
    /// 左栏折叠起来的分组（相对目录，`""` 表示项目根那一层）。
    pub collapsed_groups: Vec<String>,
}

impl Default for UiPrefs {
    fn default() -> Self {
        Self {
            nav_visible: true,
            plan_context: false,
            reading: ReadingMode::Read,
            nav_width: crate::app::geometry::NAV_WIDTH,
            tabs: Vec::new(),
            active_tab: 0,
            positions: HashMap::new(),
            reader_tabs: Vec::new(),
            reader_active: 0,
            knowledge_tabs: Vec::new(),
            knowledge_active: None,
            knowledge_project: None,
            knowledge_group: None,
            collapsed_groups: Vec::new(),
        }
    }
}

pub fn path(workspace_root: &str) -> PathBuf {
    Path::new(workspace_root).join(".app").join("ui.json")
}

/// 读取偏好。缺失、不可读、坏 JSON 都返回默认值。
pub fn load(workspace_root: &str) -> UiPrefs {
    let path = path(workspace_root);
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return UiPrefs::default();
    };
    match serde_json::from_str(&raw) {
        Ok(prefs) => prefs,
        Err(e) => {
            eprintln!("[pkos] 界面偏好无法解析，使用默认布局: {e}");
            UiPrefs::default()
        }
    }
}

/// 原子写入偏好。失败只打日志：偏好丢了不影响使用。
pub fn save(workspace_root: &str, prefs: &UiPrefs) {
    let path = path(workspace_root);
    let Some(dir) = path.parent() else {
        return;
    };
    if let Err(e) = std::fs::create_dir_all(dir) {
        eprintln!("[pkos] 创建界面偏好目录失败: {e}");
        return;
    }
    let tmp = path.with_extension("json.tmp");
    let body = match serde_json::to_string_pretty(prefs) {
        Ok(body) => body,
        Err(e) => {
            eprintln!("[pkos] 序列化界面偏好失败: {e}");
            return;
        }
    };
    if let Err(e) = std::fs::write(&tmp, body) {
        eprintln!("[pkos] 写界面偏好失败: {e}");
        return;
    }
    if let Err(e) = std::fs::rename(&tmp, &path) {
        eprintln!("[pkos] 替换界面偏好失败: {e}");
        let _ = std::fs::remove_file(&tmp);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    fn temp_root(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "pkos-prefs-{label}-{}",
            ueberneon_storage::Store::next_id("t")
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn missing_file_uses_defaults() {
        let dir = temp_root("missing");
        assert_eq!(load(dir.to_str().unwrap()), UiPrefs::default());
        assert!(load(dir.to_str().unwrap()).nav_visible);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prefs_roundtrip_survive_reload() {
        let dir = temp_root("roundtrip");
        let root = dir.to_str().unwrap();
        let prefs = UiPrefs {
            nav_visible: false,
            plan_context: true,
            reading: ReadingMode::Edit,
            nav_width: 260.0,
            tabs: vec![TabPref {
                kind: "knowledge".into(),
                id: Some("c1".into()),
                page: None,
                sub: Some("wiki".into()),
            }],
            active_tab: 1,
            reader_tabs: vec!["m1".into(), "m2".into()],
            reader_active: 1,
            positions: HashMap::from([("m1".to_string(), 12)]),
            knowledge_tabs: vec!["c1".into(), "c2".into()],
            knowledge_active: Some("c2".into()),
            knowledge_project: Some("p1".into()),
            knowledge_group: Some("math/algebra".into()),
            collapsed_groups: vec!["math".into()],
        };
        save(root, &prefs);
        assert_eq!(load(root), prefs);
        assert!(path(root).ends_with(".app/ui.json"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_or_partial_file_falls_back_to_defaults() {
        let dir = temp_root("corrupt");
        let root = dir.to_str().unwrap();
        std::fs::create_dir_all(path(root).parent().unwrap()).unwrap();
        std::fs::write(path(root), "{ not json").unwrap();
        assert_eq!(load(root), UiPrefs::default());

        // 缺字段按默认值补齐，而不是整份丢弃。
        // `dark` 是已删除的旧字段：旧文件里还写着它，必须能照常读进来—
        // `#[serde(default)]` 没有 `deny_unknown_fields`，未知字段自动忽略。
        std::fs::write(path(root), r#"{"dark":true,"nav_visible":false}"#).unwrap();
        let prefs = load(root);
        assert!(!prefs.nav_visible);
        assert_eq!(prefs.reading, ReadingMode::Read);
        assert_eq!(prefs.nav_width, crate::app::geometry::NAV_WIDTH);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
