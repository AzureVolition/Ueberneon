//! 阅读页签：开 / 关 / 恢复。
//!
//! 页签的真相在 `ReaderState.tabs`（材料 id + 标题 + 页数），在**面板**里。
//! 一个宿主一个面板，也就各有一套页签，谁也不覆盖谁。
//!
//! 这个文件里剩下的都是**宿主的编排**：关掉最后一本之后是收起对话还是关窗口、
//! 什么时候落偏好——面板自己不知道这些，它只知道"页签没了"。

use crate::app::reader_pane::ReaderPane;
use crate::app::reader_state::ReaderTab;
use crate::app::*;

impl WorkspaceView {
    /// 某个宿主的阅读面板。`None` = 那个对话已经关掉了。
    pub(in crate::app) fn reader_pane_of(
        &self,
        session: Option<&str>,
    ) -> Option<Entity<ReaderPane>> {
        match session {
            None => Some(self.reader_pane.clone()),
            Some(id) => self.chat_tabs.get(id).map(|chat| chat.reader_pane.clone()),
        }
    }

    /// 这个对话的阅读器现在开着几**本材料**。0 = 没有材料页签条（概念有自己那一条）。
    ///
    /// 只数材料：概念页签也在 `state.tabs` 里（阅读面板要靠它渲染），但它不上材料
    /// 页签条，所以不该让那条条因为"有个概念开着"而冒出来（用户 2026-12-12）。
    pub(in crate::app) fn dock_tab_count(&self, session: &str, cx: &Context<Self>) -> usize {
        self.chat_tabs
            .get(session)
            .map(|chat| {
                chat.reader_pane
                    .read(cx)
                    .state
                    .tabs
                    .iter()
                    .filter(|tab| !tab.is_concept())
                    .count()
            })
            .unwrap_or(0)
    }

    /// 按偏好恢复页签，并落到 `active` 那一本。
    pub(in crate::app) fn restore_reader_tabs(
        &mut self,
        ids: &[String],
        active: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tabs: Vec<ReaderTab> = ids
            .iter()
            .filter_map(|id| {
                self.materials
                    .iter()
                    .find(|r| &r.material.id == id)
                    .map(ReaderTab::from_row)
            })
            .collect();
        if tabs.is_empty() {
            return;
        }
        let why = self.reader_pane.update(cx, |pane, cx| {
            for tab in tabs {
                let page = pane
                    .state
                    .reading_positions
                    .get(&tab.material_id)
                    .copied()
                    .unwrap_or(0);
                pane.state.open(tab, page);
            }
            if pane.state.tabs.is_empty() {
                return None;
            }
            let active = active.min(pane.state.tabs.len() - 1);
            let page = pane
                .state
                .reading_positions
                .get(&pane.state.tabs[active].material_id)
                .copied()
                .unwrap_or(0);
            pane.state.activate(active, page);
            pane.jump_to_page(page, cx)
        });
        if let Some(why) = why {
            self.status = why.into();
        }
    }

    /// 写回偏好用的页签列表。
    pub(in crate::app) fn reader_tab_ids(&self, cx: &Context<Self>) -> Vec<String> {
        self.reader_pane.read(cx).state.tab_ids()
    }
}

impl WorkspaceView {
    /// 阅读宿主：切到第 `ix` 本，并落在它记住的那一页。
    pub(crate) fn activate_reader_tab(&mut self, ix: usize, cx: &mut Context<Self>) {
        let pane = self.reader_pane.clone();
        let why = pane.update(cx, |pane, cx| {
            let tab = pane.state.tabs.get(ix)?;
            let page = pane
                .state
                .reading_positions
                .get(&tab.material_id)
                .copied()
                .unwrap_or(0);
            pane.state.activate(ix, page);
            pane.jump_to_page(page, cx)
        });
        if let Some(why) = why {
            self.status = why.into();
        }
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
        let pane = self.reader_pane.clone();
        let (last, was_active) = pane.update(cx, |pane, _| {
            let was_active = ix == pane.state.active;
            (pane.close_tab(ix), was_active)
        });
        if last {
            self.persist_ui(cx);
            if self.is_secondary_window {
                window.remove_window();
            }
            cx.notify();
            return;
        }
        if was_active {
            let active = self.reader_pane.read(cx).state.active;
            self.activate_reader_tab(active, cx);
        }
        self.persist_ui(cx);
        cx.notify();
    }

    pub(crate) fn close_other_reader_tabs(&mut self, keep: usize, cx: &mut Context<Self>) {
        let kept = self.reader_pane.update(cx, |pane, _| {
            if keep >= pane.state.tabs.len() {
                return false;
            }
            let kept = pane.state.tabs.remove(keep);
            pane.state.tabs = vec![kept];
            pane.state.active = 0;
            true
        });
        if kept {
            self.activate_reader_tab(0, cx);
        }
    }

    pub(crate) fn close_all_reader_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reader_pane.update(cx, |pane, _| {
            pane.state.tabs.clear();
            pane.state.active = 0;
        });
        self.persist_ui(cx);
        if self.is_secondary_window {
            window.remove_window();
            return;
        }
        cx.notify();
    }
}

impl WorkspaceView {
    fn chat_reader_pane(&self, session: &str) -> Option<Entity<ReaderPane>> {
        self.chat_tabs
            .get(session)
            .map(|chat| chat.reader_pane.clone())
    }

    /// 对话宿主：切到第 `ix` 本。
    pub(crate) fn activate_chat_reader_tab(
        &mut self,
        session: &str,
        ix: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.chat_reader_pane(session) else {
            return;
        };
        let why = pane.update(cx, |pane, cx| {
            let tab = pane.state.tabs.get(ix)?;
            let page = pane
                .state
                .reading_positions
                .get(&tab.material_id)
                .copied()
                .unwrap_or(0);
            pane.state.activate(ix, page);
            pane.jump_to_page(page, cx)
        });
        if let Some(why) = why {
            self.status = why.into();
        }
        // 点页签 = 回到那本书：收起态下点它就把阅读区展开。
        if let Some(chat) = self.chat_tabs.get_mut(session) {
            chat.reader_collapsed = false;
        }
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
        let Some(pane) = self.chat_reader_pane(session) else {
            return;
        };
        let last = pane.update(cx, |pane, _| pane.close_tab(ix));
        if last {
            // 最后一本没了 = 没有阅读器了：整块（含页签条）都消失。
            if let Some(chat) = self.chat_tabs.get_mut(session) {
                chat.reader_collapsed = true;
            }
        }
        self.persist_ui(cx);
        cx.notify();
    }

    pub(crate) fn close_other_chat_reader_tabs(
        &mut self,
        session: &str,
        keep: usize,
        cx: &mut Context<Self>,
    ) {
        // 这里动的是**阅读面板**的状态，不是窗口页签：记住动手前窗口停在哪，
        // 收尾时钉回去。不钉的话 `persist_ui` 会顺手 `sync_active_tab`，
        // 而那时主窗口的 `active_tab` 指向哪一条并不由这里决定（用户 2026-12-12：
        // 「关闭全部」之后跳到了一个新对话）。
        let pinned = self.active_tab;
        let Some(pane) = self.chat_reader_pane(session) else {
            return;
        };
        let kept = self
            .chat_tabs
            .get(session)
            .map(|chat| chat.reader_pane.read(cx).state.tabs.get(keep))
            .flatten()
            .map(|tab| tab.material_id.clone());
        let Some(kept) = kept else { return };
        pane.update(cx, |pane, _| pane.state.close_material_tabs(Some(&kept)));
        self.active_tab = pinned;
        self.tab_menu_open = false;
        self.persist_ui(cx);
        cx.notify();
    }

    pub(crate) fn close_all_chat_reader_tabs(&mut self, session: &str, cx: &mut Context<Self>) {
        let pinned = self.active_tab;
        let Some(pane) = self.chat_reader_pane(session) else {
            return;
        };
        // 「关闭全部」在材料条上点的，就只关材料：藏在它下面的概念页签
        // 不该被一个看不见的动作删掉（用户 2026-12-12）。
        let empty = pane.update(cx, |pane, _| {
            pane.state.close_material_tabs(None);
            pane.state.tabs.is_empty()
        });
        if empty {
            // 全关了 = 没有阅读器：整块（含页签条）都收起。
            if let Some(chat) = self.chat_tabs.get_mut(session) {
                chat.reader_collapsed = true;
            }
        }
        // 窗口页签钉回原处（理由同 `close_other_chat_reader_tabs`），
        // 顺手把菜单关掉：菜单是浮层，关完东西还挂在上面很怪。
        self.active_tab = pinned;
        self.tab_menu_open = false;
        self.persist_ui(cx);
        cx.notify();
    }
}
