//! 对话页签：开/关/复制会话，页签标题与忙碌状态。
//!
//! 子模块能访问 `WorkspaceView` 的私有字段（可见性范围是定义模块及其后代），
//! 所以这里只换文件、不换数据归属。

use super::*;

pub(super) fn chat_label(title: &str) -> &str {
    if title.trim().is_empty() {
        "新对话"
    } else {
        title
    }
}

impl WorkspaceView {
    pub(super) fn chat_tab_title(&self, session_id: &str) -> String {
        let title = self
            .chat_sessions
            .iter()
            .find(|s| s.id == session_id)
            .map_or("", |s| s.title.as_str());
        chat_label(title).to_owned()
    }

    /// 状态栏里「当前：…」该写什么。
    ///
    /// 只按**当前页面**判断，不做跨页兜底：在对话页就不该声称「当前：某份材料」。
    pub(crate) fn status_context(&self) -> Option<String> {
        match self.page {
            WorkspacePage::Learning => self
                .open_plan
                .and_then(|ix| self.plans.get(ix))
                .map(|p| p.plan.title.clone()),
            WorkspacePage::Materials => self
                .current_material
                .and_then(|ix| self.materials.get(ix))
                .map(|m| m.material.title.clone()),
            WorkspacePage::Knowledge => self.selected_row().map(|r| r.concept.title.clone()),
            _ => None,
        }
    }

    /// 这一轮对话的焦点：**只有真的在看材料**时才带材料。
    ///
    /// `current_material` 在启动时被设成 `Some(0)`（列表第一份），拿它当
    /// 「当前材料」会让对话页签在问「你好」时也收到一页材料原文。
    pub(crate) fn chat_focus(&self, cx: &Context<Self>) -> Focus {
        let on_material = self.center == CenterPane::Material;
        // 「当前材料」= 主窗口这一侧在读的那本。对话内那块面板是"边问边看"的
        // 临时阅读区，不属于这一轮提问的焦点（焦点跟着材料页走）。
        let pane = self.reader_pane.read(cx);
        let material = on_material
            .then(|| pane.state.active_row(&self.materials))
            .flatten();
        Focus {
            material_id: material.map(|m| m.material.id.clone()),
            material_title: material.map(|m| m.material.title.clone()),
            page: on_material.then(|| pane.state.page_index + 1),
            // 选中原文**不再**从这里走：`ChatState.preset` 是死字段（从来没有赋值点），
            // 已删除。现在"带一段原文去问"只走引用（`quotes` → `ContextSource`），
            // 那条路带块 id 与字符区间，比一句裸文本更准。
            selection: None,
            // Anchor the answer to the plan the user is studying, if any.
            learning_context: self.open_plan.and_then(|ix| self.plans.get(ix)).map(|row| {
                let topic = row.plan.goal.topic.trim();
                if topic.is_empty() {
                    format!("学习计划「{}」", row.plan.title)
                } else {
                    format!("学习计划「{}」（{}）", row.plan.title, topic)
                }
            }),
        }
    }

    /// 当前对话是否正在等回答（状态栏、Agent 面板、按钮禁用都用它）。
    pub(in crate::app) fn compact_sessions(&self) -> bool {
        self.viewport_width < 820.
    }

    pub(in crate::app) fn close_session_tabs(
        &mut self,
        keep: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let targets = self
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(ix, t)| {
                (Some(ix) != keep && matches!(t.kind, TabKind::Chat { .. })).then_some(ix)
            })
            .collect::<Vec<_>>();
        for ix in targets.into_iter().rev() {
            self.close_tab_at(ix, window, cx);
        }
    }

    pub(crate) fn chat_busy(&self) -> bool {
        self.chat().is_some_and(|c| c.asking)
    }

    /// 当前激活的那个对话。
    pub(crate) fn chat(&self) -> Option<&ChatState> {
        self.chat_tabs.get(self.active_chat.as_deref()?)
    }

    pub(crate) fn chat_mut(&mut self) -> Option<&mut ChatState> {
        let id = self.active_chat.clone()?;
        self.chat_tabs.get_mut(&id)
    }

    /// 对话页顶部那行写什么：**这个会话自己的标题**。
    ///
    /// 早先这里拼的是 `current_material`，于是站在任何对话页顶部都能看到
    /// 「对话 · 园林设计」——那是库里排第一的材料，不是你在读的东西。
    /// 对话不属于任何材料（`GLOSSARY.md`），标题就不该替它认领一份。
    ///
    /// 标题取页签上的那一个：草稿是「新对话」，问出第一句后是那句摘要，
    /// 两边永远同一份字，不用第二套命名。
    pub(crate) fn chat_header_title(&self) -> String {
        let Some(session) = self.active_chat.as_deref() else {
            return "对话".into();
        };
        self.tabs
            .iter()
            .find(|tab| matches!(&tab.kind, TabKind::Chat { session_id } if session_id == session))
            .map(|tab| tab.title.trim().to_string())
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| "对话".into())
    }

    /// 这个对话选了哪些项目。
    pub(crate) fn chat_projects(&self) -> Vec<String> {
        let Some(session) = self.active_chat.as_deref() else {
            return Vec::new();
        };
        self.chat_tabs
            .get(session)
            .map(|chat| chat.project_ids.clone())
            .unwrap_or_default()
    }

    /// 头部那一格：「项目：代数 / 拓扑」或「项目：未选」。
    pub(crate) fn chat_project_label(&self) -> String {
        let ids = self.chat_projects();
        if ids.is_empty() {
            return "项目：未选".to_string();
        }
        let names: Vec<String> = ids
            .iter()
            .map(|id| {
                self.projects
                    .iter()
                    .find(|project| project.id == *id)
                    .map(|project| project.name.clone())
                    .unwrap_or_else(|| id.clone())
            })
            .collect();
        format!("项目：{}", names.join(" / "))
    }

    /// 勾上/取消一个项目（对话里的多选）。已落库的立刻写库，草稿等落库时写。
    pub(crate) fn toggle_chat_project(&mut self, project_id: &str, cx: &mut Context<Self>) {
        let Some(session) = self.active_chat.clone() else {
            return;
        };
        let Some(chat) = self.chat_tabs.get_mut(&session) else {
            return;
        };
        if let Some(pos) = chat.project_ids.iter().position(|id| id == project_id) {
            chat.project_ids.remove(pos);
        } else {
            chat.project_ids.push(project_id.to_string());
        }
        // 顺序跟着 projects 走，界面上不跳。
        let order: Vec<String> = self.projects.iter().map(|p| p.id.clone()).collect();
        let mut ids = self.chat_tabs[&session].project_ids.clone();
        ids.sort_by_key(|id| order.iter().position(|p| p == id).unwrap_or(usize::MAX));
        if let Some(chat) = self.chat_tabs.get_mut(&session) {
            chat.project_ids = ids.clone();
            chat.reader_pane.update(cx, |pane, cx| {
                pane.project_scope = ids.clone();
                cx.notify();
            });
        }
        if self
            .material
            .store()
            .session_exists(&session)
            .unwrap_or(false)
        {
            let _ = self.material.store().set_session_projects(&session, &ids);
        }
        self.status = if ids.is_empty() {
            "这个对话没选项目：概念检索与写概念都用不了".to_string()
        } else {
            format!("这个对话的项目：{} 个", ids.len())
        };
        cx.notify();
    }

    /// 确保有一个对话页签并切过去；已经有就切过去，不新开会话。
    ///
    /// 启动落点、以及「引用到对话」这类旁路入口用它，避免点一次生一个空会话。
    pub(crate) fn ensure_chat_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 已经站在某个对话页签上：只要中间区还在对话。
        let on_active_chat = self.tabs.iter().position(|tab| {
            matches!(&tab.kind, TabKind::Chat { session_id }
                if self.active_chat.as_deref() == Some(session_id.as_str()))
        });
        if let Some(ix) = on_active_chat {
            if self.active_tab != ix || self.page != WorkspacePage::Chat {
                self.activate_tab(ix, window, cx);
            }
            self.center = CenterPane::Chat;
            cx.notify();
            return;
        }
        // 有别的对话页签（从偏好恢复的）：切过去。`activate_tab` 会走
        // `apply_tab` → `open_chat`，page/center/激活会话一起对上。
        if let Some(pos) = self
            .tabs
            .iter()
            .position(|tab| matches!(tab.kind, TabKind::Chat { .. }))
        {
            self.activate_tab(pos, window, cx);
            return;
        }
        self.new_chat_tab(window, cx);
    }

    /// 打开一个已存在的会话：有页签就切过去，没有就按这个 id 开一个。
    pub(crate) fn open_chat_session(
        &mut self,
        session_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = self.chat_tab_title(session_id);
        if let Some(pos) = self.tabs.iter().position(
            |tab| matches!(&tab.kind, TabKind::Chat { session_id: id } if id == session_id),
        ) {
            self.tabs[pos].title = title;
            self.activate_tab(pos, window, cx);
            return;
        }
        self.open_chat(session_id, window, cx);
        self.open_tab(
            DocTab::new(
                TabKind::Chat {
                    session_id: session_id.to_string(),
                },
                title,
            ),
            window,
            cx,
        );
    }

    /// 打开/收起会话行菜单（右键或「⋯」）。
    ///
    /// 位置取鼠标：菜单浮在**点击处**，与概念行菜单（`open_row_menu`）同一套手感。
    /// 换一条会话就重新上膛——不能把上一条的"确认删除"带到新菜单上。
    pub(crate) fn open_chat_menu(
        &mut self,
        session_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.chat_menu_at = window.mouse_position();
        self.chat_delete_armed = None;
        self.chat_menu = if self.chat_menu.as_deref() == Some(session_id) {
            None
        } else {
            Some(session_id.to_string())
        };
        cx.notify();
    }

    /// 删掉**整个会话**：库里的行、它的页签、以及内存里的对话状态。
    ///
    /// 删的若是当前对话，激活会话落到还开着的那个对话页签；一个都不剩就把
    /// `active_chat` 清空，对话区显示「还没有对话」空态——**不自动新建**，
    /// 空会话正是会话列表里「空」标记想避免的噪音。
    pub(crate) fn delete_chat_session(
        &mut self,
        session_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .chat_tabs
            .get(session_id)
            .is_some_and(|chat| chat.reader_pane.read(cx).has_drafts(cx))
        {
            self.status = "对话内有未保存的概念，请先保存".into();
            cx.notify();
            return;
        }
        // 正在生成的对话删到一半没有意义：先让它停。
        if self.chat_tabs.get(session_id).is_some_and(|c| c.asking) {
            self.status = "这个对话还在生成，先点「停止」再删".into();
            self.chat_menu = None;
            self.chat_delete_armed = None;
            cx.notify();
            return;
        }
        // 草稿（还没落库）在库里没有行可删，但页签该关。
        let draft = self
            .chat_tabs
            .get(session_id)
            .is_some_and(|chat| !chat.persisted);
        match self.material.store().delete_session(session_id) {
            Ok(None) if draft => {
                self.status = "已关闭这个对话（它还没落库）".into();
                self.close_chat(session_id, window, cx);
            }
            Ok(None) => self.status = "没找到要删的对话".into(),
            Ok(Some(n)) => {
                self.status = format!("已删除对话（{n} 条消息）");
                self.close_chat(session_id, window, cx);
            }
            Err(e) => self.status = format!("删除失败: {e}"),
        }
        self.chat_menu = None;
        self.chat_delete_armed = None;
        cx.notify();
    }

    /// 从某一轮分叉：复制到该轮结束开一个新对话，并切过去。
    ///
    /// `anchor` 是该轮的提问消息 id。原对话不动，所以这是「换个方向再问一遍」
    /// 的安全入口——不用毁掉已经答过的那几轮。
    pub(crate) fn fork_chat_at(
        &mut self,
        session_id: &str,
        anchor: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chat_tabs.get(session_id).is_some_and(|c| c.asking) {
            self.status = "这个对话还在生成，等它答完再分叉".into();
            self.chat_menu = None;
            cx.notify();
            return;
        }
        let Some(anchor) = anchor else {
            self.status = "这个对话还没有可以分叉的轮次".into();
            self.chat_menu = None;
            cx.notify();
            return;
        };
        match self.material.store().fork_session_at(session_id, anchor) {
            Ok(Some(fork)) => {
                self.reload_chat_sessions();
                let title = self
                    .chat_sessions
                    .iter()
                    .find(|s| s.id == fork)
                    .map(|s| s.title.clone())
                    .unwrap_or_else(|| "分支".into());
                self.status = format!("已从这一轮分叉出「{title}」");
                self.open_chat_session(&fork, window, cx);
            }
            Ok(None) => self.status = "没找到要分叉的那一轮".into(),
            Err(e) => self.status = format!("分叉失败: {e}"),
        }
        self.chat_menu = None;
        cx.notify();
    }

    /// 开一个新对话：复用空对话，否则开一张草稿。**不写库。**
    ///
    /// 顺序：① 已经开着的空对话页签 → 切过去；② 库里的 0 消息会话 → 打开它；
    /// ③ 都没有才开草稿。点一下「新建对话」就往库里塞一个空会话，左侧列表会被
    /// 一行行「空」塞满，而这正是用户抱怨的东西。
    pub(crate) fn new_chat_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reset_history_search(window, cx);
        // ① 开着的空对话：切过去，别再造一个。
        let open_empty = self.tabs.iter().find_map(|tab| match &tab.kind {
            TabKind::Chat { session_id } if self.chat_is_empty(session_id) => {
                Some(session_id.clone())
            }
            _ => None,
        });
        if let Some(id) = open_empty {
            if let Some(pos) = self.tabs.iter().position(
                |tab| matches!(&tab.kind, TabKind::Chat { session_id } if session_id == &id),
            ) {
                self.activate_tab(pos, window, cx);
            } else {
                self.open_chat_session(&id, window, cx);
            }
            return;
        }
        // ② 库里的空会话（上次开了没问就走开）：打开它，省一条空行。
        //    列表里的消息数不一定是最新的，所以拿 id 回库里确认一次——
        //    否则刚问过的会话会被自己列表里的旧计数骗成"空"。
        let empty = self
            .chat_sessions
            .iter()
            .find(|s| s.messages == 0)
            .map(|s| s.id.clone())
            .filter(|id| self.chat_is_empty(id));
        if let Some(id) = empty {
            self.open_chat_session(&id, window, cx);
            return;
        }
        // ③ 都没有：开草稿。id 现在就定下来——页签、偏好、落库都用它。
        let draft = Store::next_id("session");
        self.open_chat(&draft, window, cx);
        self.open_tab(
            DocTab::new(TabKind::Chat { session_id: draft }, "新对话"),
            window,
            cx,
        );
    }
}
