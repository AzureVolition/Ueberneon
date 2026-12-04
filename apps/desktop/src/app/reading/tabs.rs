//! 阅读页签：开 / 关 / 恢复。
//!
//! 页签的真相在 `ReaderState.tabs`（材料 id + 标题 + 页数），不在窗口的文档页签里。
//! 这一条是"每个对话一套阅读"能成立的前提：两个宿主各持一份 `ReaderState`，
//! 也就各有一套页签，谁也不覆盖谁。

use crate::app::reader_state::ReaderTab;
use crate::app::*;

impl WorkspaceView {
    /// 按偏好恢复页签，并落到 `active` 那一本。
    pub(in crate::app) fn restore_reader_tabs(
        &mut self,
        ids: &[String],
        active: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for id in ids {
            let Some(row) = self.materials.iter().find(|r| &r.material.id == id) else {
                continue;
            };
            let page = self.reader.reading_positions.get(id).copied().unwrap_or(0);
            self.reader.open(
                ReaderTab {
                    material_id: id.clone(),
                    title: row.material.title.clone(),
                    pages: row.pages,
                    kind: row.material.material_type.clone(),
                    blocks: row.blocks,
                },
                page,
            );
        }
        if self.reader.tabs.is_empty() {
            return;
        }
        let active = active.min(self.reader.tabs.len() - 1);
        let page = self
            .reader
            .reading_positions
            .get(&self.reader.tabs[active].material_id)
            .copied()
            .unwrap_or(0);
        self.reader.activate(active, page);
        self.jump_to_page(page, cx);
    }

    /// 写回偏好用的页签列表。
    pub(in crate::app) fn reader_tab_ids(&self) -> Vec<String> {
        self.reader.tab_ids()
    }
}

impl WorkspaceView {
    /// 阅读宿主：切到第 `ix` 本，并落在它记住的那一页。
    pub(crate) fn activate_reader_tab(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(tab) = self.reader.tabs.get(ix) else {
            return;
        };
        let id = tab.material_id.clone();
        let page = self.reader.reading_positions.get(&id).copied().unwrap_or(0);
        self.reader.activate(ix, page);
        self.jump_to_page(page, cx);
        self.persist_ui(cx);
        cx.notify();
    }

    /// 阅读宿主：关一本。关掉最后一本就关窗口（用户：彻底关闭）。
    pub(crate) fn close_reader_tab(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ix >= self.reader.tabs.len() {
            return;
        }
        let was_active = ix == self.reader.active;
        let last = self.reader.close(ix);
        if last {
            self.persist_ui(cx);
            if self.is_secondary_window {
                window.remove_window();
            }
            cx.notify();
            return;
        }
        if was_active {
            self.activate_reader_tab(self.reader.active, cx);
        }
        self.persist_ui(cx);
        cx.notify();
    }

    pub(crate) fn close_other_reader_tabs(&mut self, keep: usize, cx: &mut Context<Self>) {
        if keep >= self.reader.tabs.len() {
            return;
        }
        let kept = self.reader.tabs.remove(keep);
        self.reader.tabs = vec![kept];
        self.reader.active = 0;
        self.activate_reader_tab(0, cx);
    }

    pub(crate) fn close_all_reader_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reader.tabs.clear();
        self.reader.active = 0;
        self.persist_ui(cx);
        if self.is_secondary_window {
            window.remove_window();
            return;
        }
        cx.notify();
    }
}

impl WorkspaceView {
    /// 对话宿主：切到第 `ix` 本。
    pub(crate) fn activate_chat_reader_tab(
        &mut self,
        session: &str,
        ix: usize,
        cx: &mut Context<Self>,
    ) {
        let host = crate::app::reader_state::ReaderHost::Chat(session.to_string());
        self.with_reader(host, |view| {
            let Some(tab) = view.reader.tabs.get(ix) else {
                return;
            };
            let page = view
                .reader
                .reading_positions
                .get(&tab.material_id)
                .copied()
                .unwrap_or(0);
            view.reader.activate(ix, page);
            view.jump_to_page(page, cx);
        });
        self.persist_ui(cx);
        cx.notify();
    }

    /// 对话宿主：关一本（关掉最后一本不关窗口，对话还在）。
    pub(crate) fn close_chat_reader_tab(
        &mut self,
        session: &str,
        ix: usize,
        cx: &mut Context<Self>,
    ) {
        let host = crate::app::reader_state::ReaderHost::Chat(session.to_string());
        self.with_reader(host, |view| {
            if ix >= view.reader.tabs.len() {
                return;
            }
            view.reader.close(ix);
        });
        self.persist_ui(cx);
        cx.notify();
    }

    pub(crate) fn close_other_chat_reader_tabs(
        &mut self,
        session: &str,
        keep: usize,
        cx: &mut Context<Self>,
    ) {
        let host = crate::app::reader_state::ReaderHost::Chat(session.to_string());
        self.with_reader(host, |view| {
            if keep >= view.reader.tabs.len() {
                return;
            }
            let kept = view.reader.tabs.remove(keep);
            view.reader.tabs = vec![kept];
            view.reader.active = 0;
        });
        self.persist_ui(cx);
        cx.notify();
    }

    pub(crate) fn close_all_chat_reader_tabs(&mut self, session: &str, cx: &mut Context<Self>) {
        let host = crate::app::reader_state::ReaderHost::Chat(session.to_string());
        self.with_reader(host, |view| {
            view.reader.tabs.clear();
            view.reader.active = 0;
        });
        self.persist_ui(cx);
        cx.notify();
    }
}
