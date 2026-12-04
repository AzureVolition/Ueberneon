//! 阅读窗口的页签：从偏好里恢复、写回偏好。
//!
//! 页签是界面状态（开过哪几本），页码是领域状态（读到哪儿，在 `material_progress` 里）。
//! 分开存，是因为关掉窗口不该丢"读到哪"，而备份浏览器式的页签列表不该进库。

use super::super::*;

impl WorkspaceView {
    /// 按偏好恢复材料页签。已经不存在的材料直接跳过，不留指向空气的页签。
    pub(in crate::app) fn restore_reader_tabs(
        &mut self,
        ids: &[String],
        active: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for id in ids {
            let Some(row) = self.materials.iter().find(|r| &r.material.id == id) else {
                continue;
            };
            let mut tab = DocTab::new(
                TabKind::Material {
                    material_id: Some(id.clone()),
                },
                row.material.title.clone(),
            );
            tab.page_index = self.reader.reading_positions.get(id).copied().unwrap_or(0);
            if !self.tabs.iter().any(|t| t.kind == tab.kind) {
                self.tabs.push(tab);
            }
        }
        if self.tabs.is_empty() {
            return;
        }
        self.active_tab = active.min(self.tabs.len() - 1);
        let active = self.active_tab;
        self.apply_tab(active, window, cx);
    }

    /// 写回偏好用的页签列表（只收材料页签）。
    pub(in crate::app) fn reader_tab_ids(&self) -> Vec<String> {
        self.tabs
            .iter()
            .filter_map(|tab| match &tab.kind {
                TabKind::Material {
                    material_id: Some(id),
                } => Some(id.clone()),
                _ => None,
            })
            .collect()
    }
}
