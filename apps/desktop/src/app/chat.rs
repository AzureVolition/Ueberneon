//! 对话页：会话页签、消息与技术过程、上下文开关、向模型提问。
//!
//! 子模块能访问 `WorkspaceView` 的私有字段（可见性范围是定义模块及其后代），
//! 所以这里只换文件、不换数据归属。

use super::*;

impl WorkspaceView {
    /// 确保某个会话有对话状态（输入框 + 记录），返回它的 id。
    ///
    /// 打开页签、恢复偏好、点「新建对话」都走这里：状态只建一次，切回来还是同一份。
    pub(in crate::app) fn open_chat(
        &mut self,
        session_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.active_chat = Some(session_id.to_string());
        self.center = CenterPane::Chat;
        if self.chat_tabs.contains_key(session_id) {
            // 已经建过：**不重读库**。库里只反映「回答落地」的轮次，重读会把
            // 还没落库的那一轮（提问中 / 正在思考）抹掉——切走再切回来就丢了。
            cx.notify();
            return false;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("继续追问…"));
        let context_search = cx.new(|cx| InputState::new(window, cx).placeholder("查找上下文"));
        cx.subscribe(&context_search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        // 回车即发送：订阅挂在**这个会话的**输入框上，不会串到别的对话。
        cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.ask(window, cx);
            }
        })
        .detach();
        // 这个对话自己的阅读面板：页码从窗口那份进度起步，材料库快照跟着窗口走。
        // 面板持有状态与渲染，宿主只嵌入它——所以这里建的是**实体**，不是一个结构体。
        let shell = cx.entity().downgrade();
        let reading_positions = self.reader_pane.read(cx).state.reading_positions.clone();
        let library = self.reader_pane.read(cx).library.clone();
        let svc = (*self.material).clone();
        let knowledge_for_pane = self.knowledge.clone();
        let math_for_pane = self.math.clone();
        let store_for_pane = self.material.store_arc();
        let workspace_root = self.workspace_root.clone();
        let pane_session = session_id.to_string();
        let reader_pane = cx.new(|cx| {
            crate::app::reader_pane::ReaderPane::new(
                shell,
                crate::app::reader_state::ReaderHost::Chat(pane_session),
                svc,
                knowledge_for_pane,
                store_for_pane,
                math_for_pane,
                reading_positions,
                workspace_root,
                window,
                cx,
            )
        });
        reader_pane.update(cx, |pane, _| pane.set_library(library));
        // 面板发来的请求由宿主接住：换书、引用、落偏好——都是面板做不了的事。
        cx.subscribe_in(&reader_pane, window, |this, pane, event, window, cx| {
            let pane = pane.clone();
            this.on_reader_event(pane, event, window, cx)
        })
        .detach();
        let messages = self.chat_history(session_id);
        // 库是唯一真相：这里问一次，重启恢复的草稿才不会把自己当成真会话。
        let persisted = self
            .material
            .store()
            .session_exists(session_id)
            .unwrap_or(false);
        self.chat_tabs.insert(
            session_id.to_string(),
            ChatState {
                messages,
                input,
                // 草稿从界面上「当前项目」起步；已有会话从库里读回来。
                project_ids: if self
                    .material
                    .store()
                    .session_exists(session_id)
                    .unwrap_or(false)
                {
                    self.material
                        .store()
                        .session_projects(session_id)
                        .unwrap_or_default()
                } else {
                    self.current_project.clone().into_iter().collect()
                },
                persisted,
                asking: false,
                task: None,
                reader_pane,
                quotes: Vec::new(),
                dock_picker: false,
                reader_collapsed: true,
                live: None,
                pane: ChatPane::Conversation,
                dialogue: Default::default(),
                context_search,
                context_open: std::collections::HashSet::new(),
            },
        );
        cx.notify();
        true
    }

    /// 从库里读某个会话的全部消息（含轨迹行）。
    pub(in crate::app) fn session_messages(
        &self,
        session_id: &str,
    ) -> Vec<ueberneon_storage::store::ChatMessageRecord> {
        self.material
            .store()
            .messages(session_id)
            .unwrap_or_default()
    }

    /// 对话视图要的那部分：人看的问答，**按轮**分组。
    ///
    /// 一轮 = 一条 `user` 到下一个 `user` 之前。中间带 `tool_calls` 的 assistant 行
    /// 不单独成条：它的思考与工具调用都进这一轮的 `process`
    /// ——否则对话里会堆满"思考块 + 工具块"（用户原话：堆叠不好看）。
    ///
    /// `tool` 行与 `request` 行一律不进对话：前者是工具返回（`process` 已经概括），
    /// 后者是"这次请求发了什么"的日志，属于「上下文」视图。
    pub(in crate::app) fn chat_history(&self, session_id: &str) -> Vec<RenderedTurn> {
        let mut turns: Vec<RenderedTurn> = Vec::new();
        let mut process: Vec<ProcessStep> = Vec::new();
        for m in self.session_messages(session_id) {
            match m.role.as_str() {
                "user" => {
                    // 上一轮没有最终回答（被取消）：过程单独落一条，别并到新问题里。
                    if !process.is_empty() {
                        turns.push(RenderedTurn {
                            id: format!("round-{}", turns.len()),
                            role: "assistant".into(),
                            content: String::new(),
                            citations: Vec::new(),
                            process: std::mem::take(&mut process),
                        });
                    }
                    turns.push(RenderedTurn {
                        id: m.id,
                        role: "user".into(),
                        // user 行就是原话：检索结果已经是一条独立的 `context` 行。
                        content: m.content,
                        citations: Vec::new(),
                        process: Vec::new(),
                    });
                }
                "assistant" => {
                    if let Some(reasoning) = m.reasoning.filter(|r| !r.trim().is_empty()) {
                        process.push(ProcessStep::Thinking(reasoning));
                    }
                    let calls: Vec<llm::ToolCall> = m
                        .tool_calls_json
                        .as_deref()
                        .and_then(|json| serde_json::from_str(json).ok())
                        .unwrap_or_default();
                    // 正文与工具调用是**两件事**：一条消息里同时有两者时，以前
                    // 只走 `calls.is_empty()` 这一支，正文就没有归宿——2026-12-09 实机
                    // 925 字答案与 CiteMaterial 同条，刷回来整段消失。
                    // 顺序跟流式一致：reasoning → text → tool calls。
                    let has_text = !m.content.trim().is_empty();
                    let citations: Vec<ContextSource> =
                        serde_json::from_str(&m.citations_json).unwrap_or_default();
                    // `calls` 为空也要落一条：只有思考的回合（被取消）也得有地方挂过程。
                    if has_text || calls.is_empty() {
                        turns.push(RenderedTurn {
                            id: m.id,
                            role: "assistant".into(),
                            content: m.content,
                            citations,
                            process: std::mem::take(&mut process),
                        });
                    }
                    for call in calls {
                        let args: serde_json::Value = serde_json::from_str(&call.arguments)
                            .unwrap_or(serde_json::Value::Null);
                        process.push(ProcessStep::Tool {
                            name: call.name,
                            summary: tool_args_summary(&args),
                            status: None,
                        });
                    }
                }
                _ => {}
            }
        }
        if !process.is_empty() {
            turns.push(RenderedTurn {
                id: format!("round-{}", turns.len()),
                role: "assistant".into(),
                content: String::new(),
                citations: Vec::new(),
                process,
            });
        }
        turns
    }

    /// 读会话列表（导航用）。
    pub(in crate::app) fn reload_chat_sessions(&mut self) {
        self.chat_sessions = self
            .material
            .store()
            .list_agent_sessions(50)
            .unwrap_or_default();
    }

    /// 停止当前这一轮的生成。循环会把**已收到的内容**落库，然后正常收尾。
    pub(in crate::app) fn stop_chat(&mut self, cx: &mut Context<Self>) {
        let cancelled = self
            .chat()
            .and_then(|c| c.live.as_ref())
            .and_then(|slot| slot.lock().ok().and_then(|guard| guard.clone()))
            .map(|handles| {
                handles.cancel.cancel();
            });
        if cancelled.is_some() {
            self.status = "已请求停止…".into();
        }
        cx.notify();
    }

    /// 会话最后一轮的锚点。列表菜单的 fork 锚在这里——列表说不出第几轮，
    /// 于是它等于"整段复制"，与对话里逐轮的「从这里分叉」是同一次操作的粗细粒度。
    pub(in crate::app) fn last_round_anchor(&self, session_id: &str) -> Option<String> {
        self.session_messages(session_id)
            .into_iter()
            .filter(|m| m.role == "user")
            .next_back()
            .map(|m| m.id)
    }

    /// 关掉某个会话的所有页签、清掉内存里的对话状态。
    ///
    /// 激活会话跟着当前页签走：还站在对话上就切到那个，一个对话都不剩就清空
    /// （对话区显示「还没有对话」空态，**不自动新建**——那会立刻多出一个空会话）。
    pub(in crate::app) fn close_chat(
        &mut self,
        session_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.chat_tabs.remove(session_id);
        // 从后往前关：每关一个都会重算激活页签，倒序下标才不会错位。
        let doomed: Vec<usize> = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, tab)| {
                matches!(&tab.kind, TabKind::Chat { session_id: id } if id == session_id)
            })
            .map(|(ix, _)| ix)
            .collect();
        for ix in doomed.into_iter().rev() {
            self.close_tab_at(ix, window, cx);
        }
        let on_chat = self
            .tabs
            .get(self.active_tab)
            .map(|tab| tab.kind.clone())
            .and_then(|kind| match kind {
                TabKind::Chat { session_id } => Some(session_id),
                _ => None,
            });
        self.active_chat = on_chat;
        self.reload_chat_sessions();
    }

    /// 一条对话消息的 Markdown 与公式图（按 key 缓存，原文变了才重算）。
    ///
    /// `with_math = false` 时不跑 MathJax：公式渲染是同步子进程往返，
    /// 流式期间每 60ms 一帧会把 UI 拖死（`markdown_with_formulas` 的注释）。
    /// 没有 `$` 的文本直接原样返回，连切分都不做。
    pub(in crate::app) fn chat_markdown(
        &self,
        key: &str,
        text: &str,
        with_math: bool,
        color: &str,
    ) -> (
        String,
        Arc<std::collections::HashMap<u64, Arc<gpui::Image>>>,
    ) {
        let mut cache = match self.chat_renders.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(hit) = cache.get(key)
            && hit.source == text
            && hit.color == color
            && hit.with_math == with_math
        {
            return (hit.markdown.clone(), hit.images.clone());
        }
        let (markdown, images) = if with_math && text.contains('$') {
            let mut renderer = match self.math.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            let (markdown, images, _, _) = markdown_with_formulas(&mut **renderer, text, color);
            (markdown, Arc::new(images))
        } else {
            (text.to_string(), Arc::new(std::collections::HashMap::new()))
        };
        cache.insert(
            key.to_string(),
            ChatRender {
                color: color.to_string(),
                source: text.to_string(),
                with_math,
                markdown: markdown.clone(),
                images: images.clone(),
            },
        );
        (markdown, images)
    }

    /// 从库里重读某个会话的对话（回答落地之后调用：库里是唯一真相）。
    pub(in crate::app) fn reload_chat(&mut self, session_id: &str) {
        let history = self.chat_history(session_id);
        if let Some(chat) = self.chat_tabs.get_mut(session_id) {
            chat.messages = history;
            chat.context_open.clear();
        }
    }

    /// 这个对话是不是空的：库里一行消息都没有。
    ///
    /// 只看库，不看内存里的 `messages`——那个列表在回答落地前不重读，
    /// 判定迟早会跟库里不一致（草稿在库里本来就没有行，自然是空的）。
    pub(in crate::app) fn chat_is_empty(&self, session_id: &str) -> bool {
        self.material
            .store()
            .messages(session_id)
            .map(|m| m.is_empty())
            .unwrap_or(true)
    }

    /// 发消息之前：把对话里那个概念编辑器的未保存改动**落盘并记账**。
    ///
    /// 用户 2026-12-10：「我没有保存，他回复 能看到当前保存的正文，看不到编辑历史」。
    /// 没保存的话 agent 读到的还是旧正文，而清单又说"他改过"——两边打架。
    /// 所以发送 = 顺手保存（只针对对话里打开的那条概念；知识页的编辑不动）。
    pub(in crate::app) fn flush_chat_concept_edits(
        &mut self,
        session: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.reader_pane_of(Some(session)) else {
            return;
        };
        let saved = pane.update(cx, |pane, cx| {
            if !pane.state.active_is_concept() || !pane.concept_dirty(cx) {
                return None;
            }
            let title = pane.state.active_title().unwrap_or("概念").to_string();
            pane.save_concept(cx).ok().map(|version| (title, version))
        });
        if let Some((title, version)) = saved {
            self.status = format!("已保存你在对话里改的「{title}」 v{version}");
        }
    }

    /// 把草稿对话落库（第一次提问之前调）。返回能不能继续发问。
    ///
    /// 落库之后**立刻**重读会话列表：条目要跟着"你开始问了"出现，而不是跟着回答
    /// ——回答要好几秒，那几秒的空窗就是用户看到的"新对话迟迟不出现"。
    pub(in crate::app) fn persist_chat(
        &mut self,
        session_id: &str,
        title: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .chat_tabs
            .get(session_id)
            .is_some_and(|chat| chat.persisted)
        {
            return true;
        }
        let projects = self
            .chat_tabs
            .get(session_id)
            .map(|chat| chat.project_ids.clone())
            .unwrap_or_default();
        match self.material.store().create_session(session_id, title) {
            Ok(()) => {
                // 会话第一次落库时把项目一起写上：之后每轮都从库里读（`0023`）。
                if !projects.is_empty() {
                    let _ = self
                        .material
                        .store()
                        .set_session_projects(session_id, &projects);
                }
                if let Some(chat) = self.chat_tabs.get_mut(session_id) {
                    chat.persisted = true;
                }
                self.reload_chat_sessions();
                true
            }
            Err(e) => {
                self.status = format!("新建对话失败: {e}");
                cx.notify();
                false
            }
        }
    }

    /// 展开/收起上下文里的一条消息。状态只在内存里，不落偏好。
    pub(in crate::app) fn toggle_context(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(chat) = self.chat_mut()
            && !chat.context_open.remove(key)
        {
            chat.context_open.insert(key.to_string());
        }
        cx.notify();
    }

    /// 展开/收起某条回答的思考过程。状态只在内存里，不落偏好。
    pub(in crate::app) fn toggle_process(&mut self, message_id: &str, cx: &mut Context<Self>) {
        if !self.chat_process_open.remove(message_id) {
            self.chat_process_open.insert(message_id.to_string());
        }
        cx.notify();
    }

    /// 清空对话输入框。**只在确定要发出去之后**调。
    ///
    /// 读值与清空分开，是因为模型配置检查夹在中间：配置缺失时提前返回，
    /// 输入框必须原样留着，否则用户敲的问题就没了（`ask` 里的注释）。
    pub(in crate::app) fn clear_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(chat) = self.chat_mut() {
            chat.input
                .update(cx, |state, cx| state.set_value("", window, cx));
        }
    }

    /// Ask the Agent about the current material, with the open page as focus.
    pub(in crate::app) fn ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat_busy() {
            return;
        }
        let Some(session_id) = self.active_chat.clone() else {
            return;
        };
        let question = match self.chat() {
            Some(chat) => chat.input.read(cx).value().trim().to_string(),
            None => return,
        };
        if question.is_empty() {
            return;
        }
        // 对话属于一个项目：没绑就不发（用户 2026-12-10：概念查询在项目范围内）。
        // 新对话从知识页的当前项目起步；老会话可以在这里补绑。
        if self
            .chat_tabs
            .get(&session_id)
            .is_none_or(|chat| chat.project_ids.is_empty())
        {
            self.status = "这个对话还没选项目：点对话头部的「＋项目」选一个（可以多选）".into();
            cx.notify();
            return;
        }
        let config = match self.llm_config(model::level_for(model::LlmAction::Ask), cx) {
            Some(c) => c,
            None => return,
        };
        // 到这里才清空输入框：读值在配置检查之前（要判空），清空放在这之后
        // ——配置缺失会提前返回，那时清空等于把用户敲的问题吞掉。
        // 草稿到这一步才落库：消息一写就要外键对上，而且"点了新建对话"本身
        // 不该在库里留痕（D2）。标题直接用这句提问，列表里立刻认得出。
        if !self.persist_chat(&session_id, &truncate(question.trim(), 60), cx) {
            return;
        }

        // 发出去了就先把"你在对话里改过的概念"落盘：不然 agent 读到的还是旧正文，
        // 而清单却说「他改过」——两边打架（用户 2026-12-10：没点保存就发消息）。
        self.flush_chat_concept_edits(&session_id, cx);
        self.clear_question(window, cx);

        let focus = self.chat_focus(cx);

        let quotes_for_run = self
            .chat()
            .map(|chat| chat.quotes.clone())
            .unwrap_or_default();
        if let Some(chat) = self.chat_mut() {
            chat.asking = true;
            chat.dialogue.history = false;
            chat.dialogue.quiet = false;
            chat.dialogue.bubble.set_offset(Default::default());
            chat.dialogue.discussion.scroll_to_bottom();
            // 引用随这一条请求送出去，发完就清（它已经进了 context 条目）。
            chat.quotes.clear();
            // 先把问题显示出来（库里也会在跑之前写一份，重读时以库为准）。
            chat.messages.push(RenderedTurn {
                id: String::new(),
                role: "user".into(),
                content: question.clone(),
                citations: Vec::new(),
                process: Vec::new(),
            });
        }
        // 页签标题跟着第一句提问走（D2）：还叫「新对话」的才改，改过的别动。
        if let Some(pos) = self.tabs.iter().position(
            |tab| matches!(&tab.kind, TabKind::Chat { session_id: id } if id == &session_id),
        ) && self.tabs[pos].title == "新对话"
        {
            self.tabs[pos].title = truncate(question.trim(), 14);
        }
        self.center = CenterPane::Chat;
        self.status = "正在思考…".into();
        cx.notify();

        let store = self.material.store_arc();
        let knowledge = self.knowledge.clone();
        // 流式句柄的落点：后台跑起来之后填进来，UI 每 50ms 读一次。
        let live: std::sync::Arc<std::sync::Mutex<Option<agent_loop::LiveHandles>>> =
            std::sync::Arc::new(std::sync::Mutex::new(None));
        if let Some(chat) = self.chat_mut() {
            chat.live = Some(live.clone());
        }
        let session = Some(session_id.clone());
        let asked_in = session_id.clone();
        // 后台任务里要用一份自己的克隆：`asked_in` 之后还要在 UI 回调里用。
        let run_session = session_id.clone();
        let live_for_run = live.clone();
        let work_dir = PathBuf::from(&self.workspace_root);
        // 搜索来源与 token 来自设置页（`~/.ueberneon/web-search.json`）。
        let search_provider = self.web_provider.clone();
        let search_token = self.web_saved_token.clone();

        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    // 老循环的 `execute` 会 `tokio::spawn`，所以这里必须自带 runtime。
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()?;
                    let input = agent_loop::RunInput {
                        session_id: run_session.clone(),
                        question: question.clone(),
                        focus,
                        options: ContextOptions::default(),
                        search_provider,
                        search_token,
                        work_dir,
                        live: Some(live_for_run),
                        quotes: quotes_for_run,
                    };
                    let reply = runtime.block_on(agent_loop::ask(
                        config,
                        store.clone(),
                        knowledge.clone(),
                        input,
                    ))?;
                    // 提问与过程已经由循环逐条写进库了（`StoreHistorySink`）。
                    // 这里只补两件它不知道的事：引用挂到回答上、页签标题回写。
                    if let Some(session) = &session
                        && let Ok(citations) = serde_json::to_string(&reply.cited)
                    {
                        let _ = store.attach_citations(session, &citations);
                    }
                    Ok::<_, anyhow::Error>(reply)
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                // 结果回到**发起提问的那个会话**，哪怕用户已经切了页签。
                if let Some(chat) = this.chat_tabs.get_mut(&asked_in) {
                    chat.asking = false;
                    if !chat.reader_collapsed
                        && (chat.dialogue.hidden || this.focus_mode || chat.dialogue.history)
                    {
                        chat.dialogue.unread = true;
                    }
                }
                match result {
                    Ok(reply) => {
                        this.status = if reply.cited.is_empty() {
                            "已回答（未引用来源）".into()
                        } else {
                            format!(
                                "已回答 · 引用 {} 处来源（检索到 {} 条）",
                                reply.cited.len(),
                                reply.used_all_sources
                            )
                        };
                        // 对话与轨迹都从库里读（循环逐条写完，内存不留第二份）。
                        this.reload_chat(&asked_in);
                        this.reload_chat_sessions();
                    }
                    Err(e) => {
                        // 提问已经入库了（跑之前就写），所以这里不是"撤回"，
                        // 而是按库重画：你会看到问题、看不到回答——这就是发生的事。
                        this.reload_chat(&asked_in);
                        this.record_failure("Agent 对话", e.to_string());
                    }
                }
                cx.notify();
            });
        });
        if let Some(chat) = self.chat_tabs.get_mut(&session_id) {
            chat.task = Some(task);
        }

        let streaming_session = session_id.clone();
        // 流式期间的重绘：每 60ms 摸一次 segments（只读内存），答完就自己退出。
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_spawn(async {
                    std::thread::sleep(std::time::Duration::from_millis(60));
                })
                .await;
                let still_asking = this
                    .update(cx, |this, cx| {
                        let asking = this
                            .chat_tabs
                            .get(&streaming_session)
                            .is_some_and(|c| c.asking);
                        if asking && this.active_chat.as_ref() == Some(&streaming_session) {
                            cx.notify();
                        }
                        asking
                    })
                    .unwrap_or(false);
                if !still_asking {
                    break;
                }
            }
        })
        .detach();
    }

    /// Start a study session on the open plan.
    pub(in crate::app) fn start_session(&mut self, cx: &mut Context<Self>) {
        self.start_session_on(None, cx);
    }

    /// Start a session focused on one task, or on the plan as a whole.
    ///
    /// The task id is the difference between「我学了半小时」和「我推进了这一步」：
    /// 历史里能看出时间是花在哪个任务上的。
    pub(in crate::app) fn start_session_on(
        &mut self,
        task_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(ix) = self.open_plan else { return };
        let Some(plan_id) = self.plans.get(ix).map(|r| r.plan.id.clone()) else {
            return;
        };
        if self.active_session.is_some() {
            self.status = "已经有一个进行中的会话，先结束它".into();
            cx.notify();
            return;
        }
        match self
            .material
            .store()
            .start_session(&plan_id, task_id.as_deref())
        {
            Ok(session) => {
                self.status = format!("学习会话已开始（{}）", session.id);
                self.reload_plan_detail(ix, cx);
            }
            Err(e) => self.status = format!("开始会话失败: {e}"),
        }
        cx.notify();
    }

    /// Close the running session on the open plan.
    pub(in crate::app) fn end_active_session(&mut self, cx: &mut Context<Self>) {
        let Some(ix) = self.open_plan else { return };
        let Some(session_id) = self.active_session.as_ref().map(|s| s.id.clone()) else {
            return;
        };
        match self.material.store().end_session(&session_id, None, None) {
            Ok(()) => {
                self.status = "学习会话已结束".into();
                self.reload_plan_detail(ix, cx);
            }
            Err(e) => self.status = format!("结束会话失败: {e}"),
        }
        cx.notify();
    }

    /// Conversation view. Answers show citation chips that jump to the source.    /// Conversation view. Answers show citation chips that jump to the source.
    pub(in crate::app) fn chat_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        // 没有激活对话时给一句「点左边新建」，而不是 panic 或空白。
        let Some(chat) = self.chat() else {
            return v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child("还没有对话"),
                )
                .child(
                    Button::new("chat-empty-new")
                        .small()
                        .label("＋ 新建对话")
                        .on_click(cx.listener(|this, _, window, cx| this.new_chat_tab(window, cx))),
                )
                .into_any_element();
        };
        let pane = chat.pane;
        let reading = !chat.reader_collapsed;
        if pane == ChatPane::Context {
            return self.chat_context_view(&theme, cx);
        }
        let main = if reading {
            self.chat_reader_view(window, cx)
        } else {
            self.message_flow(false, cx)
        };
        let composer = self.chat_composer(&theme, cx);
        let session_for_strip = self.active_chat.clone().unwrap_or_default();
        let has_materials = self.dock_tab_count(&session_for_strip, cx) > 0;
        let concept_strip =
            self.chat_concept_strip(&session_for_strip, &theme, reading && !has_materials, cx);
        let strip = (self.dock_tab_count(&session_for_strip, cx) > 0)
            .then(|| super::shell::tabs::chat_dock_strip(self, &session_for_strip, !reading, cx));

        v_flex()
            .size_full()
            .when(!self.focus_mode, |root| {
                root.child(
                    h_flex()
                        .px_3()
                        .py_2()
                        .gap_2()
                        .border_b_1()
                        .border_color(theme.border)
                        .text_xs()
                        .child(
                            h_flex()
                                .gap_1()
                                .child(
                                    div()
                                        .debug_selector(|| "chat-project".to_string())
                                        .text_color(theme.muted_foreground)
                                        .child(self.chat_project_label()),
                                )
                                // 在对话里选项目（可多选）。知识页的当前项目只决定新建对话的默认值。
                                .child(
                                    Button::new("chat-project-add")
                                        .debug_selector(|| "chat-project-add".to_string())
                                        .xsmall()
                                        .ghost()
                                        .label("＋项目")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.chat_projects_menu_at =
                                                Some(window.mouse_position());
                                            cx.notify();
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .text_color(theme.muted_foreground)
                                .child(self.chat_header_title()),
                        )
                        .child(
                            div()
                                .ml_auto()
                                .text_color(theme.muted_foreground)
                                .child(self.llm_fast.describe()),
                        )
                        .child(
                            Button::new("chat-pane-context")
                                .small()
                                .ghost()
                                .label(ChatPane::Context.label())
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if let Some(chat) = this.chat_mut() {
                                        chat.pane = ChatPane::Context;
                                        window.focus(
                                            &chat.context_search.read(cx).focus_handle(cx),
                                            cx,
                                        );
                                    }
                                    cx.notify();
                                })),
                        ),
                )
            })
            .child(main)
            .when_some(concept_strip, |this, strip| this.child(strip))
            .when_some(strip, |this, strip| this.child(strip))
            .child(
                h_flex()
                    .justify_center()
                    .child(div().w_full().max_w(rems(48.75)).child(composer)),
            )
            .into_any_element()
    }

    fn chat_reader_view(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let chat = self.chat().unwrap();
        let state = &chat.dialogue;
        let theme = cx.theme().clone();
        let left = state.left;
        let room = (window.viewport_size().width.as_f32()
            - if self.history_visible && self.nav_visible {
                self.nav_width
            } else {
                0.
            })
        .max(0.);
        let width = if state.large {
            (room * 0.29).clamp(360., 465.)
        } else {
            (room * 0.24).clamp(300., 382.)
        }
        .min((room - 24.).max(0.));
        let visible = !chat.messages.is_empty() && !state.hidden && !self.focus_mode;
        let margin = if visible && room > 980. {
            px(width + 28.)
        } else {
            px(0.)
        };
        let mut layer = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .w_full()
            .min_h_0()
            .overflow_hidden()
            .child(
                v_flex()
                    .size_full()
                    .when(left, |pane| pane.pl(margin))
                    .when(!left, |pane| pane.pr(margin))
                    .on_scroll(cx.listener(|this, _, _, cx| {
                        if let Some(chat) = this.chat_mut()
                            && !chat.dialogue.quiet
                        {
                            chat.dialogue.quiet = true;
                            cx.notify();
                        }
                    }))
                    .child(chat.reader_pane.clone()),
            );
        if chat.messages.is_empty() {
            return layer.into_any_element();
        }
        let anchor = v_flex()
            .absolute()
            .bottom_3()
            .when(left, |el| el.left_3())
            .when(!left, |el| el.right_3());
        if !visible {
            layer = layer.child(
                anchor.child(
                    Button::new("show-bubble")
                        .small()
                        .label(if state.unread {
                            "显示对话 · 新回答"
                        } else {
                            "显示对话"
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.focus_mode = false;
                            if let Some(chat) = this.chat_mut() {
                                chat.dialogue.hidden = false;
                                chat.dialogue.quiet = false;
                                chat.dialogue.unread = false;
                            }
                            cx.notify();
                        })),
                ),
            );
        } else {
            let toolbar = h_flex()
                .w_full()
                .justify_between()
                .bg(theme.overlay_fill())
                .rounded_md()
                .child(
                    Button::new("bubble-history")
                        .xsmall()
                        .ghost()
                        .label(if state.history {
                            "最新一轮"
                        } else {
                            "↑ 上文"
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(chat) = this.chat_mut() {
                                let d = &mut chat.dialogue;
                                d.history = !d.history;
                                d.unread = false;
                                if d.history {
                                    d.bubble.scroll_to_bottom();
                                } else {
                                    d.bubble.set_offset(Default::default());
                                }
                            }
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("bubble-flip")
                        .xsmall()
                        .ghost()
                        .label(if left { "移右" } else { "移左" })
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(chat) = this.chat_mut() {
                                chat.dialogue.left = !chat.dialogue.left;
                            }
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("bubble-size")
                        .xsmall()
                        .ghost()
                        .label(if state.large { "缩小" } else { "放大" })
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(chat) = this.chat_mut() {
                                chat.dialogue.large = !chat.dialogue.large;
                            }
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("bubble-hide")
                        .xsmall()
                        .ghost()
                        .label("隐藏")
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(chat) = this.chat_mut() {
                                chat.dialogue.hidden = true;
                            }
                            cx.notify();
                        })),
                );
            layer = layer.child(
                anchor
                    .id("reading-bubbles")
                    .debug_selector(|| "reading-bubbles".into())
                    .w(px(width))
                    .max_h(relative(0.82))
                    .occlude()
                    .gap_2()
                    .when(state.quiet, |el| el.opacity(0.59))
                    .on_hover(cx.listener(|this, hover: &bool, _, cx| {
                        if *hover
                            && let Some(chat) = this.chat_mut()
                            && chat.dialogue.quiet
                        {
                            chat.dialogue.quiet = false;
                            cx.notify();
                        }
                    }))
                    .child(toolbar)
                    .child(
                        v_flex()
                            .min_h_0()
                            .max_h(rems(if state.large { 33.75 } else { 23.875 }))
                            .child(self.message_flow(true, cx)),
                    ),
            );
        }
        layer.into_any_element()
    }

    fn message_flow(&self, mini: bool, cx: &mut Context<Self>) -> AnyElement {
        let chat = self.chat().unwrap();
        let theme = cx.theme().clone();
        let session = self.active_chat.as_deref().unwrap_or_default();
        let scroll = if mini {
            &chat.dialogue.bubble
        } else {
            &chat.dialogue.discussion
        };
        let last = chat
            .messages
            .iter()
            .rposition(|m| m.role == "user")
            .unwrap_or(0);
        let first = if mini && !chat.dialogue.history {
            last
        } else {
            0
        };
        let mut round = chat.messages[..first]
            .iter()
            .filter(|m| m.role == "user")
            .count();
        let mut flow = v_flex()
            .id(SharedString::from(format!("chat-scroll-{mini}-{session}")))
            .track_scroll(scroll)
            .w_full()
            .min_h_0()
            .overflow_y_scroll()
            .items_center()
            .when(!mini, |el| el.flex_1().py_6().px_4().gap_4())
            .when(mini, |el| {
                el.gap_2().on_scroll(|_, _, cx| cx.stop_propagation())
            });
        for turn in &chat.messages[first..] {
            if turn.role == "user" {
                round += 1;
            }
            flow = flow.child(
                div()
                    .w_full()
                    .flex_none()
                    .max_w(rems(45.))
                    .when(!mini && turn.role == "user", |el| {
                        el.mt_4().pt_3().border_t_1().border_color(theme.border)
                    })
                    .child(self.message_row(turn, round, mini, cx)),
            );
        }
        if chat.asking {
            if let Some(slot) = &chat.live {
                flow = flow.child(
                    div()
                        .w_full()
                        .max_w(rems(45.))
                        .flex_none()
                        .when(mini, |el| el.p_3().rounded_lg().bg(theme.overlay_fill()))
                        .child(self.live_block(
                            &format!("live-{session}-{round}"),
                            slot,
                            &theme,
                            mini,
                            cx,
                        )),
                );
            }
            flow = flow.child(div().text_xs().text_color(theme.neon()).child("正在思考…"));
        } else if chat.messages.is_empty() {
            flow = flow
                .justify_center()
                .child(
                    div()
                        .text_2xl()
                        .font_family(theme::READING_FONT)
                        .child("今天想弄懂什么？"),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.text_muted())
                        .child("从一个问题开始，或打开材料，选一段原文一起读。"),
                );
        }
        flow.into_any_element()
    }

    fn message_row(
        &self,
        turn: &RenderedTurn,
        round: usize,
        mini: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let math_color = color_hex(theme.foreground);
        let session_now = self.active_chat.clone();
        let asking = self.chat_busy();
        let is_user = turn.role == "user";
        let turn_id = turn.id.clone();
        let session_for_fork = self.active_chat.clone();
        let thinking_open = self.chat_process_open.contains(&turn.id);
        v_flex()
            .w_full()
            .gap_1()
            .flex_none()
            .when(mini, |row| {
                row.rounded_lg()
                    .p_3()
                    .bg(if is_user {
                        theme.neon().opacity(0.13)
                    } else {
                        theme.overlay_fill()
                    })
                    .border_l_2()
                    .border_color(theme.neon().opacity(0.45))
            })
            .when(is_user && !mini, |row| {
                row.child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(format!("第 {} 问", round)),
                        )
                        // 分叉的粒度是**一整轮**（提问 + 思考 + 工具 + 回答）：
                        // 单条分出去会毁掉 tool 配对。入口挂在提问那一行。
                        // 分叉不动原对话，所以不像删除那样要二次确认。
                        .when(!asking && is_user && !turn.id.is_empty(), |this| {
                            this.child(
                                div()
                                    .id(SharedString::from(format!("fork-round-{turn_id}")))
                                    .ml_auto()
                                    .text_xs()
                                    .cursor_pointer()
                                    .text_color(theme.text_muted())
                                    .hover(|style| style.bg(theme.surface_hover()))
                                    .child("从这里分叉")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let Some(session) = session_for_fork.clone() else {
                                            return;
                                        };
                                        this.fork_chat_at(&session, Some(&turn_id), window, cx);
                                    })),
                            )
                        }),
                )
            })
            .when(!turn.process.is_empty(), |this| {
                let key = turn.id.clone();
                let body_key = format!("process-body-{key}");
                let (thoughts, tools) = process_counts(&turn.process);
                let mut block = v_flex()
                    .w_full()
                    .gap_1()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .id(SharedString::from(format!("process-{key}")))
                            .px_2()
                            .py_1()
                            .text_xs()
                            .cursor_pointer()
                            .text_color(theme.text_muted())
                            .hover(|style| style.bg(theme.surface_hover()))
                            .child(format!(
                                "{} 过程 · {thoughts} 段思考 · {tools} 次工具",
                                if thinking_open { "▾" } else { "▸" }
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_process(&key, cx);
                            })),
                    );
                if thinking_open {
                    // 自己的滚动句柄：滚轮要读 offset/max 才能决定「留在里面
                    // 还是交给外层」，滚动条也要靠它定位。
                    let handle = self
                        .process_scroll
                        .borrow_mut()
                        .entry(body_key.clone())
                        .or_default()
                        .clone();
                    let wheel = handle.clone();
                    let offset_y = handle.offset().y.as_f32();
                    let max_y = handle.max_offset().y.as_f32();
                    // 滚动条必须是**兄弟**而不是滚动容器的子节点：
                    // 滚动容器的子节点跟着内容一起平移，滑块会当场
                    // 滑出视野（实机：一滚就没了）。
                    block = block.child(
                        div()
                            .relative()
                            .child(
                                div()
                                    .id(SharedString::from(body_key))
                                    .px_2()
                                    .pr_3()
                                    .pb_2()
                                    .max_h(px(PROCESS_MAX_H))
                                    .overflow_y_scroll()
                                    .track_scroll(&handle)
                                    .on_scroll(move |event, window, cx| {
                                        let delta = event
                                            .delta
                                            .pixel_delta(window.line_height())
                                            .y
                                            .as_f32();
                                        let offset = wheel.offset().y.as_f32();
                                        let max = wheel.max_offset().y.as_f32();
                                        let keep = keep_wheel_inside(delta, offset, max);
                                        if keep {
                                            cx.stop_propagation();
                                        }
                                    })
                                    .child(self.process_steps_view(
                                        &format!("turn-{}", turn.id),
                                        &turn.process,
                                        &theme,
                                        &math_color,
                                        true,
                                    )),
                            )
                            .children(scrollbar_thumb(PROCESS_MAX_H, offset_y, max_y).map(
                                |(top, height)| {
                                    // gpui-pre 只为滚动条预留宽度、不画条
                                    // （style.rs:1200），所以自己画。
                                    div()
                                        .absolute()
                                        .top(px(top))
                                        .right(px(1.))
                                        .w(px(PROCESS_BAR_W))
                                        .h(px(height))
                                        .rounded_full()
                                        .bg(theme.scrollbar_thumb)
                                },
                            )),
                    );
                }
                this.child(block)
            })
            // 被取消的轮次只有过程、没有正文：不画空气泡。
            .when(!turn.content.trim().is_empty(), |this| {
                let key = format!(
                    "turn-{}-{}",
                    turn.role,
                    if turn.id.is_empty() {
                        "pending"
                    } else {
                        turn.id.as_str()
                    }
                );
                if is_user {
                    let (markdown, images) =
                        self.chat_markdown(&key, &turn.content, true, &math_color);
                    this.child(
                        div()
                            .font_family(theme::READING_FONT)
                            .text_size(rems(if mini { 0.95 } else { 1.55 }))
                            .line_height(relative(1.55))
                            .child(chat_markdown_element(format!("md-{key}"), markdown, images)),
                    )
                } else {
                    this.child(self.reply(&turn.id, &turn.content, mini, false, cx))
                }
            })
            .when(!turn.citations.is_empty(), |this| {
                this.child(h_flex().flex_wrap().gap_1().children(
                    turn.citations.iter().enumerate().map(|(ci, source)| {
                        let label = match source.kind {
                            SourceKind::MaterialPage => {
                                // 引用的标题与页码来自 CiteMaterial 的结果：
                                // 「材料 p.N」会把不同材料混成一个。
                                format!("[{}] {}", source.index, source.title)
                            }
                            SourceKind::WikiConcept => {
                                format!("[{}] Wiki · {}", source.index, source.title)
                            }
                            SourceKind::LearnerState => {
                                format!("[{}] 学习者档案", source.index)
                            }
                            SourceKind::ConceptEdited => {
                                format!("[{}] 你改过的", source.index)
                            }
                            SourceKind::LearningContext => {
                                format!("[{}] 学习计划", source.index)
                            }
                        };
                        let material_id = source.material_id.clone();
                        let page = source.page;
                        let concept_id = source.concept_id.clone();
                        // 引用的精确位置在 `span.rects` 里（页面 pt、
                        // 原点左上），渲染期直接拿来画——不查库、不再算几何。
                        let citation_rects = source
                            .span
                            .as_ref()
                            .map(|span| span.rects.clone())
                            .filter(|rects| !rects.is_empty());
                        div()
                            .id(format!("cite-{}-{}", turn.id, ci))
                            .text_xs()
                            .px_1p5()
                            .rounded(px(4.))
                            .text_color(if concept_id.is_some() {
                                theme.accent
                            } else {
                                theme.material_ink()
                            })
                            .cursor_pointer()
                            .child(label)
                            .on_click(cx.listener({
                                let session_now = session_now.clone();
                                move |this, _, _, cx| {
                                    if let (Some(mid), Some(page)) = (&material_id, page) {
                                        // 对话里的引用：就地在这个对话的阅读器里打开，
                                        // 不再弹独立窗口（S7）。
                                        let Some(session) = session_now.clone() else {
                                            return;
                                        };
                                        this.open_citation_in_chat(
                                            &session,
                                            mid,
                                            page,
                                            citation_rects.clone(),
                                            cx,
                                        );
                                    } else if let Some(cid) = &concept_id
                                        && let Ok(Some(concept)) = this.knowledge.get_concept(cid)
                                    {
                                        if let Some(session) = session_now.as_deref() {
                                            this.open_concept_in_chat_reader(
                                                session,
                                                &concept.id,
                                                cx,
                                            );
                                        }
                                    }
                                }
                            }))
                    }),
                ))
            })
            .into_any_element()
    }

    /// 这段对话**编辑过**的概念。
    ///
    /// 用户 2026-12-12：概念不该藏在「＋」那份材料清单里——材料是**你挑进来的**
    /// （一次动作），概念是**自己攒出来的**（正文被就写过就有），
    /// 一个动作和一个状态共用同一个下拉，就是“混在一起”的根源。所以它单独占一条行，
    /// 贴在材料页签条上方。
    ///
    /// 表里只有「正文写入」一种事件（打开页签不写，见 `open_concept_in_chat_reader`），
    /// 所以 `session_concepts()` 给的顺序就是编辑时间倒序，这里不再排。
    /// 一条都没有 → 整条不画：常驻的东西一出现就应该是有内容的。
    ///
    /// `can_collapse`：阅读区展开、且没有材料页签条时，那句「收起」由这条出
    /// （材料条不在，▾ 就没地方待；否则概念一打开就没法收回对话）。
    fn chat_concept_strip(
        &self,
        session: &str,
        theme: &gpui_kit::component::Theme,
        can_collapse: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let rows = self
            .material
            .store()
            .session_concepts(session)
            .unwrap_or_default();
        if rows.is_empty() {
            return None;
        }
        // 圆点只说一件事：**这一条正开着，而且还有没保存的改动**。
        // “改过”已经由出现在这条上表达了，不再重复。
        let (active_concept, dirty) = match self.reader_pane_of(Some(session)) {
            Some(pane) => {
                let pane = pane.read(cx);
                (
                    pane.state.active_concept_id().map(str::to_string),
                    pane.concept_dirty(cx),
                )
            }
            None => (None, false),
        };

        let mut strip = h_flex()
            .w_full()
            .flex_none()
            .h(px(26.))
            .items_center()
            .gap_1()
            .px_2()
            .debug_selector(|| "chat-concept-strip".to_string())
            .border_t_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex_none()
                    .pr_1()
                    .text_xs()
                    .text_color(theme.text_muted())
                    .child("概念"),
            );
        for row in rows {
            let is_active = active_concept.as_deref() == Some(row.concept_id.as_str());
            let session_owned = session.to_string();
            let concept_id = row.concept_id.clone();
            let marker = row.concept_id.clone();
            let dot_id = row.concept_id.clone();
            let hover = theme.clone();
            strip = strip.child(
                div()
                    .id(SharedString::from(format!(
                        "chat-concept-lane-{}",
                        row.concept_id
                    )))
                    .debug_selector(move || format!("chat-concept-lane:{marker}"))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .h(px(20.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .text_xs()
                    .text_color(if is_active {
                        theme.foreground
                    } else {
                        theme.muted_foreground
                    })
                    .when(is_active, |this| this.bg(theme.muted))
                    .hover(move |style| style.bg(hover.surface_hover()))
                    .child(theme::ellipsis_line().child(row.title.clone()))
                    .when(is_active && dirty, |this| {
                        this.child(
                            div()
                                .debug_selector(move || format!("chat-concept-dirty:{dot_id}"))
                                .flex_none()
                                .w(px(5.))
                                .h(px(5.))
                                .rounded_full()
                                .bg(theme.warning),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_concept_in_chat_reader(&session_owned, &concept_id, cx);
                    })),
            );
        }
        if can_collapse {
            let session_owned = session.to_string();
            let hover = theme.clone();
            strip = strip.child(div().flex_1()).child(
                div()
                    .id("chat-concept-collapse")
                    .debug_selector(|| "chat-concept-collapse".to_string())
                    .flex_none()
                    .px_2()
                    .rounded(px(4.))
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .cursor_pointer()
                    .hover(move |style| style.bg(hover.surface_hover()))
                    .child("▾")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(chat) = this.chat_tabs.get_mut(&session_owned) {
                            chat.reader_collapsed = true;
                        }
                        cx.notify();
                    })),
            );
        }
        Some(strip.into_any_element())
    }

    /// 打开材料的小列表：本对话已经开着的排在前面，其余按标题。
    ///
    /// 做成列表而不是复用材料库，是因为这里要回答的问题只有一句：
    /// "把这个对话里再打开哪本书"。
    ///
    /// **这里只有材料**（用户 2026-12-12）：概念那条走 `chat_concept_strip`，
    /// 因为材料是「你挑进来的」（一次动作），概念是「自己攒出来的」（状态），
    /// 两件事共用一个下拉就是把它们混在一起的根源。
    fn material_picker(
        &mut self,
        session: &str,
        theme: &gpui_kit::component::Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open: Vec<String> = self
            .chat_tabs
            .get(session)
            .map(|chat| chat.reader_pane.read(cx).state.tab_ids())
            .unwrap_or_default();
        let mut rows: Vec<(String, String, u32)> = self
            .materials
            .iter()
            .map(|row| {
                (
                    row.material.id.clone(),
                    row.material.title.clone(),
                    row.pages,
                )
            })
            .collect();
        rows.sort_by(|a, b| {
            let a_open = open.contains(&a.0);
            let b_open = open.contains(&b.0);
            b_open.cmp(&a_open).then_with(|| a.1.cmp(&b.1))
        });
        let total = rows.len();
        let session_owned = session.to_string();
        v_flex()
            .w_full()
            .max_h(gpui::px(280.))
            .id("dock-material-picker")
            .debug_selector(|| "dock-material-picker".to_string())
            .overflow_y_scroll()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.sidebar)
            .text_xs()
            // 「打开材料」四个字：这份清单只回答一件事，标题写出来就不会再有人
            // 到这里找概念（用户 2026-12-12 定的词，见 GLOSSARY「引入」）。
            .child(
                div()
                    .px_3()
                    .pt_2()
                    .pb_1()
                    .text_color(theme.text_muted())
                    .child("打开材料"),
            )
            .when(rows.is_empty(), |this| {
                this.child(
                    div()
                        .p_3()
                        .text_color(theme.muted_foreground)
                        .child("材料库是空的：先在「材料」页导入一份。"),
                )
            })
            .children(rows.into_iter().take(200).map(|(id, title, pages)| {
                let is_open = open.contains(&id);
                let session_for_click = session_owned.clone();
                div()
                    .id(SharedString::from(format!("dock-pick-{id}")))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_1()
                    .cursor_pointer()
                    .text_color(if is_open {
                        theme.foreground
                    } else {
                        theme.muted_foreground
                    })
                    .hover(|style| style.bg(theme.surface_hover()))
                    .child(
                        div()
                            .flex_1()
                            .min_w(gpui::px(0.))
                            .child(crate::app::theme::ellipsis_line().child(title)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_color(theme.text_muted())
                            .child(format!("{pages} 页")),
                    )
                    .when(is_open, |this| {
                        this.child(div().flex_none().text_color(theme.accent).child("已打开"))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(chat) = this.chat_tabs.get_mut(&session_for_click) {
                            chat.dock_picker = false;
                        }
                        this.open_in_chat_reader(&session_for_click, &id, None, cx);
                    }))
            }))
            .when(total > 200, |this| {
                this.child(
                    div()
                        .px_3()
                        .py_1()
                        .text_color(theme.text_muted())
                        .child(format!(
                            "只列出前 200 份（共 {total} 份），用材料库搜索找其余的"
                        )),
                )
            })
            .into_any_element()
    }

    /// 输入条。阅读与对话两个视图共用同一条（不是两份）。
    /// 输入区（**只有这一份**）：引用卡片 + 「+」打开的材料小列表 + 输入行。
    ///
    /// 阅读区展开与收起画的是同一个块，所以「+」与引用条在两个状态下都在
    /// ——收起时阅读区整块消失，但这块是**输入**，它一直在。
    fn chat_composer(
        &mut self,
        theme: &gpui_kit::component::Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(session) = self.active_chat.clone() else {
            return div().into_any_element();
        };
        let Some(chat) = self.chat_tabs.get(&session) else {
            return div().into_any_element();
        };
        let input = chat.input.clone();
        let asking = chat.asking;
        let quotes = chat.quotes.clone();
        let picker_open = chat.dock_picker;
        // 「+」：打开材料小列表。列表里点一份就在这个对话里打开它（`open_in_chat_reader`
        // 会顺手展开阅读区）。放在发送那一块，是因为它回答的问题和发送一样：
        // "这一次要把什么带上去"。
        let picker = picker_open.then(|| self.material_picker(&session, theme, cx));
        let picker_theme = theme.clone();
        let session_for_plus = session.clone();
        v_flex()
            .w_full()
            // 小列表在框外（它是下拉层），贴着框的上沿。
            .when_some(picker, |this, picker| this.child(picker))
            // 引用卡片在**框里**、输入行也在框里：它们都是"这次要发出去的内容"，
            // 摆成两条会让人以为卡片是框外的一行提示。
            .child(
                v_flex()
                    .w_full()
                    .m_2()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(theme.border)
                    .debug_selector(|| "chat-composer-box".to_string())
                    .when(!quotes.is_empty(), |this| {
                        this.child(h_flex().flex_wrap().gap_1().px_2().pt_2().children(
                            quotes.into_iter().enumerate().map(|(ix, quote)| {
                                let label = format!(
                                    "「{}」{} P{}",
                                    truncate(&quote.text, 18),
                                    truncate(&quote.title, 10),
                                    quote.page
                                );
                                div()
                                    .id(("chat-quote", ix))
                                    .debug_selector(move || format!("chat-quote-{ix}"))
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded(px(4.))
                                    .border_1()
                                    .border_color(theme.border)
                                    // 底色比输入框亮一档：卡片要像"贴在输入框里的一枚标签"。
                                    .bg(theme.muted)
                                    .text_xs()
                                    .text_color(theme.foreground)
                                    .child(label)
                                    .child(
                                        div()
                                            .id(("chat-quote-remove", ix))
                                            .px_1()
                                            .cursor_pointer()
                                            .text_color(theme.muted_foreground)
                                            .child("×")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if let Some(chat) = this.chat_mut() {
                                                    if ix < chat.quotes.len() {
                                                        chat.quotes.remove(ix);
                                                    }
                                                }
                                                cx.notify();
                                            })),
                                    )
                            }),
                        ))
                    })
                    .child(
                        h_flex()
                            .w_full()
                            .p_2()
                            .gap_2()
                            .items_center()
                            // 输入控件自己的边框去掉：框由外面这一层给，
                            // 否则框里再套一个框，看起来像两个控件。
                            .child(div().flex_1().child(
                                Input::new(&input).small().appearance(false).bordered(false),
                            ))
                            .child(
                                div()
                                    .id("chat-dock-open")
                                    .debug_selector(|| "chat-dock-open".to_string())
                                    .px_2()
                                    .py_1()
                                    .rounded(px(4.))
                                    .text_xs()
                                    .text_color(picker_theme.muted_foreground)
                                    .cursor_pointer()
                                    .hover({
                                        let theme = picker_theme.clone();
                                        move |style| style.bg(theme.surface_hover())
                                    })
                                    .child("+")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(chat) =
                                            this.chat_tabs.get_mut(&session_for_plus)
                                        {
                                            chat.dock_picker = !chat.dock_picker;
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(if asking {
                                // 流式期间给它一个出口：停止 = 取消令牌，循环会把已收到的内容落库。
                                Button::new("chat-stop")
                                    .small()
                                    .outline()
                                    .label("停止")
                                    .on_click(cx.listener(|this, _, _, cx| this.stop_chat(cx)))
                                    .into_any_element()
                            } else {
                                Button::new("send")
                                    .small()
                                    .label("发送")
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.ask(window, cx)),
                                    )
                                    .into_any_element()
                            }),
                    ),
            )
            .into_any_element()
    }

    /// 回答里的引用点进来：在**这个对话**的阅读器里就地打开，并高亮那几行。
    ///
    /// 与 `open_evidence` 的区别是"落在哪儿"：知识页的证据跳转仍然送去独立阅读窗口，
    /// 对话里的引用落回它自己那本（否则问答两边来回跳两个窗口）。
    pub(crate) fn open_citation_in_chat(
        &mut self,
        session: &str,
        material_id: &str,
        page: u32,
        rects: Option<Vec<ueberneon_material::Rect>>,
        cx: &mut Context<Self>,
    ) {
        let opened =
            self.open_in_chat_reader(session, material_id, Some(page.saturating_sub(1)), cx);
        // 高亮**在打开之后**写：打开会换书并清派生缓存（含 hit_highlight），
        // 先写就被清掉了。
        if let Some(rects) = rects {
            if let Some(pane) = self.reader_pane_of(Some(session)) {
                pane.update(cx, |pane, _| {
                    pane.state.hit_highlight = Some(HitHighlight {
                        material_id: material_id.to_string(),
                        page,
                        rects,
                    });
                });
            }
        }
        if opened {
            self.status = format!("跳转到第 {page} 页");
        }
        cx.notify();
    }

    /// 把一条 `Excerpt` 变成引用，放在这个对话的输入框上方。
    ///
    /// **这是 AI 层的事**：面板只交出一条纯事实（选中了哪些字、第几页、行框在哪），
    /// 变成 `Quote` 需要对话 id 与块定位，两样都不属于阅读核心。
    ///
    /// 位置靠 `blocks_in_page` 反查：选区文本来自页面的取文流，块的正文也是同一份，
    /// 所以直接找子串就能拿到块 id 与块内字符区间（给模型定位用）。
    pub(crate) fn quote_excerpt_into_chat(
        &mut self,
        session: &str,
        material_id: String,
        title: String,
        excerpt: crate::app::reader_state::Excerpt,
        cx: &mut Context<Self>,
    ) {
        let blocks = self
            .material
            .store_arc()
            .blocks_in_page(&material_id, excerpt.page)
            .unwrap_or_default();
        let (block_id, range) =
            match crate::app::chat_quotes::locate_in_blocks(&blocks, &excerpt.text) {
                Some((id, start, end)) => (Some(id), Some((start, end))),
                None => (None, None),
            };
        let quote = crate::app::chat_quotes::Quote {
            material_id,
            title,
            page: excerpt.page,
            text: excerpt.text,
            block_id,
            range,
            rects: excerpt.rects,
        };
        if let Some(chat) = self.chat_tabs.get_mut(session) {
            chat.quotes.push(quote);
        }
        self.status = "已引用到对话".into();
        self.persist_ui(cx);
        cx.notify();
    }

    /// 在**这段对话自己的**阅读面板里打开一个概念（可看可改）。
    ///
    /// 只有这条路径的保存会被记进 `session_concept_edits`（`ReaderHost::Chat`），
    /// 下一轮提问时告诉 agent（用户 2026-12-10）。
    ///
    /// **打开本身不记账**（用户 2026-12-12）：`session_concepts` 只记正文写入，
    /// 于是它的 `updated_at` 就是「这条概念最后一次被编辑」，概念条直接按它倒序。
    /// 以前这里会 `touch` 一行，结果「点开看一眼」也能把一条顶到最前面。
    pub(crate) fn open_concept_in_chat_reader(
        &mut self,
        session: &str,
        concept_id: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(concept) = self.knowledge.get_concept(concept_id).ok().flatten() else {
            self.status = "这条概念不在了（可能已被删除）".into();
            cx.notify();
            return false;
        };
        let title = concept.title.clone();
        let Some(pane) = self.reader_pane_of(Some(session)) else {
            return false;
        };
        pane.update(cx, |pane, _| {
            pane.state.open(
                crate::app::reader_state::ReaderTab::concept(concept_id, &title),
                0,
            );
        });
        if let Some(chat) = self.chat_tabs.get_mut(session) {
            chat.reader_collapsed = false;
        }
        self.status = format!("已在对话里打开「{title}」");
        cx.notify();
        true
    }

    pub(crate) fn open_in_chat_reader(
        &mut self,
        session: &str,
        material_id: &str,
        page: Option<u32>,
        cx: &mut Context<Self>,
    ) -> bool {
        // 材料库是界面侧的只读快照，可能是旧的（材料刚在别处导入）。
        // 找不到就先刷新一次；刷新后仍然没有，才如实说"不在了"。
        if !self.materials.iter().any(|r| r.material.id == material_id) {
            self.reload_materials(cx);
        }
        let Some(row) = self.materials.iter().find(|r| r.material.id == material_id) else {
            self.status = "材料库里没有这份材料（可能已被删除）".into();
            cx.notify();
            return false;
        };
        let tab = crate::app::reader_state::ReaderTab::from_row(row);
        let page = page.unwrap_or_else(|| self.saved_page(material_id, cx));
        let Some(pane) = self.reader_pane_of(Some(session)) else {
            return false;
        };
        let why = pane.update(cx, |pane, cx| {
            pane.open_tab(tab, page);
            pane.jump_to_page(page, cx)
        });
        if let Some(chat) = self.chat_tabs.get_mut(session) {
            chat.reader_collapsed = false;
        }
        if let Some(why) = why {
            self.status = why.into();
        }
        self.persist_ui(cx);
        cx.notify();
        true
    }

    /// 面板发来的请求：**在面板这一帧之外**接住（`cx.emit` 是延迟的），
    /// 所以这里可以放心再回头读面板状态。
    pub(in crate::app) fn on_reader_event(
        &mut self,
        pane: Entity<crate::app::reader_pane::ReaderPane>,
        event: &crate::app::reader_pane::ReaderEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::app::reader_pane::ReaderEvent;
        match event {
            ReaderEvent::PersistPrefs => self.persist_ui(cx),
            ReaderEvent::Translate { source } => {
                self.translate_selection(source.clone(), cx);
                cx.notify();
            }
            ReaderEvent::Lookup { query } => {
                self.lookup_selection_in_knowledge(query.clone(), window, cx);
            }
            ReaderEvent::ReadingPosition { page } => {
                // 材料文档页签记住"读到哪一页"（与原来的时机一致：落进度时顺带记一笔）。
                let active = self.active_tab;
                if let Some(tab) = self.tabs.get_mut(active) {
                    if matches!(tab.kind, TabKind::Material { .. }) {
                        tab.page_index = *page;
                    }
                }
            }
            ReaderEvent::Quote {
                session,
                material_id,
                title,
                excerpt,
            } => self.quote_excerpt_into_chat(
                session,
                material_id.clone(),
                title.clone(),
                excerpt.clone(),
                cx,
            ),
            ReaderEvent::OpenMaterial {
                material_id,
                page,
                status,
            } => {
                // 换书就是"证据跳转"：材料库选中项、文档页签都跟着动。
                let session = pane.read(cx).state.host.clone();
                if let crate::app::reader_state::ReaderHost::Chat(session) = session {
                    self.open_in_chat_reader(&session, material_id, Some(page - 1), cx);
                } else {
                    self.open_evidence(material_id, *page, cx);
                }
                if let Some(status) = status {
                    self.status = status.clone();
                }
                cx.notify();
            }
        }
    }

    /// 上下文视图：**一条 message 一块**，全部从库里读，默认收起只露一行。
    ///
    /// 不做"按轮分组"：模型交换的是 message，不是"轮"；`request` 行是请求日志
    /// （每次带整段历史），列出来就是成片重复（见 `ContextEntry`）。
    pub(in crate::app) fn chat_context_view(
        &self,
        theme: &gpui_kit::component::Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(session_id) = self.active_chat.clone() else {
            return div().into_any_element();
        };
        let math_color = color_hex(theme.foreground);
        let chat = self.chat().unwrap();
        let query = chat.context_search.read(cx).value().trim().to_lowercase();
        let mut entries = context_entries(&self.session_messages(&session_id));
        entries.retain(|e| {
            query.is_empty()
                || e.body.to_lowercase().contains(&query)
                || e.label.to_lowercase().contains(&query)
        });
        let keys = entries.iter().map(|e| e.key.clone()).collect::<Vec<_>>();
        let collapse = !keys.is_empty() && keys.iter().all(|k| chat.context_open.contains(k));
        let open = self
            .chat()
            .map(|chat| chat.context_open.clone())
            .unwrap_or_default();

        v_flex()
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .max_w(rems(50.))
            .mx_auto()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if let Some(chat) = this.chat_mut() {
                    match event.keystroke.key.as_str() {
                        "escape" => {
                            chat.pane = ChatPane::Conversation;
                            window.focus(&chat.input.read(cx).focus_handle(cx), cx);
                            cx.notify();
                        }
                        "f" if event.keystroke.modifiers.platform
                            || event.keystroke.modifiers.control =>
                        {
                            window.focus(&chat.context_search.read(cx).focus_handle(cx), cx)
                        }
                        _ => return,
                    }
                    cx.stop_propagation();
                }
            }))
            .gap_2()
            .p_3()
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!("{} 条消息 · 点一行展开", entries.len())),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&chat.context_search).small()),
                    )
                    .child(
                        Button::new("context-toggle-all")
                            .small()
                            .ghost()
                            .label(if collapse {
                                "全部收起"
                            } else {
                                "全部展开"
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(chat) = this.chat_mut() {
                                    for key in &keys {
                                        if collapse {
                                            chat.context_open.remove(key);
                                        } else {
                                            chat.context_open.insert(key.clone());
                                        }
                                    }
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("chat-context-back")
                            .xsmall()
                            .outline()
                            .label(if chat.reader_collapsed {
                                "回到讨论"
                            } else if chat.reader_pane.read(cx).state.active_is_concept() {
                                "返回概念"
                            } else {
                                "返回材料"
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(chat) = this.chat_mut() {
                                    chat.pane = ChatPane::Conversation;
                                }
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .id("chat-context-scroll")
                    .track_scroll(&chat.dialogue.log)
                    .when(entries.is_empty(), |el| {
                        el.child(if query.is_empty() {
                            "本次对话还没有消息。"
                        } else {
                            "没有匹配的消息。"
                        })
                    })
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .child(
                        v_flex()
                            .w_full()
                            .gap_1()
                            .children(entries.iter().map(|entry| {
                                let is_open = open.contains(&entry.key);
                                let key = entry.key.clone();
                                let mut block = v_flex()
                                    .w_full()
                                    .rounded(px(6.))
                                    .border_1()
                                    .border_color(theme.border)
                                    .child(
                                        h_flex()
                                            // `on_click` 挂在 stateful 元素上，先给 id。
                                            .id(SharedString::from(format!(
                                                "ctx-row-{}",
                                                entry.key
                                            )))
                                            .w_full()
                                            .gap_2()
                                            .items_center()
                                            .px_2()
                                            .py_1()
                                            .cursor_pointer()
                                            .hover(|style| style.bg(theme.surface_hover()))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(theme.text_muted())
                                                    .child(if is_open { "▾" } else { "▸" }),
                                            )
                                            .child(
                                                div()
                                                    .flex_none()
                                                    .text_xs()
                                                    .text_color(theme.foreground)
                                                    .child(entry.label.clone()),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w(px(0.))
                                                    .text_xs()
                                                    .text_color(theme.muted_foreground)
                                                    .child(entry.preview.clone()),
                                            )
                                            .child(
                                                div()
                                                    .flex_none()
                                                    .text_xs()
                                                    .text_color(theme.text_muted())
                                                    .child(entry.at.clone()),
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.toggle_context(&key, cx);
                                            })),
                                    );
                                if is_open {
                                    let (markdown, images) = self.chat_markdown(
                                        &format!("ctx-{}", entry.key),
                                        &entry.body,
                                        entry.with_math,
                                        &math_color,
                                    );
                                    block = block.child(
                                        div()
                                            .id(SharedString::from(format!(
                                                "ctx-body-{}",
                                                entry.key
                                            )))
                                            .px_2()
                                            .pb_2()
                                            .max_h(px(480.))
                                            .overflow_y_scroll()
                                            .child(chat_markdown_element(
                                                format!("ctx-md-{}", entry.key),
                                                markdown,
                                                images,
                                            )),
                                    );
                                }
                                block.into_any_element()
                            })),
                    ),
            )
            .into_any_element()
    }

    /// 正在流式输出的那一块：文本 + 思考（折叠成字数）+ 已排队的工具调用。
    ///
    /// 数据来自循环的 `segments`（只读内存，不查库）；50ms 刷一次由 `ask` 启动的
    /// 后台任务驱动，所以这里只管把当下这一刻画出来。
    pub(in crate::app) fn live_block(
        &self,
        key: &str,
        slot: &std::sync::Arc<std::sync::Mutex<Option<agent_loop::LiveHandles>>>,
        theme: &gpui_kit::component::Theme,
        mini: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(handles) = slot.lock().ok().and_then(|guard| guard.clone()) else {
            return div().into_any_element();
        };
        let segments = handles
            .segments
            .lock()
            .map(|segs| segs.clone())
            .unwrap_or_default();
        let blocks = live_blocks(&segments);

        let mut block = v_flex().w_full().gap_1();
        if blocks.is_empty() {
            block = block.child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted())
                    .child("正在等待模型输出…"),
            );
        }
        for (ix, live) in blocks.into_iter().enumerate() {
            block = block.child(match live {
                LiveBlock::Process { steps, collapsed } => {
                    // 流式期间**只留一行状态**（D3/D4）：还在长的思考与工具行
                    // 都不铺开——半截 markdown 既晃眼又难看。落地后点开才有全文。
                    let title = process_title(&steps, collapsed);
                    v_flex()
                        .w_full()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .px_2()
                                .py_1()
                                .text_xs()
                                .text_color(theme.text_muted())
                                .child(if collapsed {
                                    format!("▸ {title}")
                                } else {
                                    format!("▾ {title}")
                                }),
                        )
                        .into_any_element()
                }
                LiveBlock::Text(text) => {
                    self.reply(&format!("{key}-text-{ix}"), &text, mini, true, cx)
                }
            });
        }
        block.into_any_element()
    }

    /// 过程块的正文：按顺序列思考段与工具行。
    ///
    /// 流式与落地共用这一个：区别只在 `with_math`（流式不跑公式子进程）。
    pub(in crate::app) fn process_steps_view(
        &self,
        key: &str,
        steps: &[ProcessStep],
        theme: &gpui_kit::component::Theme,
        math_color: &str,
        with_math: bool,
    ) -> AnyElement {
        v_flex()
            .w_full()
            .gap_1()
            .children(steps.iter().enumerate().map(|(ix, step)| match step {
                ProcessStep::Thinking(text) => {
                    // 思考当纯文本（D7）：围栏挡住 markdown 语法与公式子进程。
                    let _ = with_math;
                    let (markdown, images) = self.chat_markdown(
                        &format!("{key}-think-{ix}"),
                        &fenced_markdown(text),
                        false,
                        math_color,
                    );
                    div()
                        .id(SharedString::from(format!("step-think-{key}-{ix}")))
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(chat_markdown_element(
                            format!("step-md-{key}-{ix}"),
                            markdown,
                            images,
                        ))
                        .into_any_element()
                }
                ProcessStep::Tool {
                    name,
                    summary,
                    status,
                } => {
                    let mut line = name.clone();
                    if !summary.is_empty() {
                        line.push_str(" · ");
                        line.push_str(summary);
                    }
                    if let Some(status) = status {
                        line.push_str(" · ");
                        line.push_str(status);
                    }
                    div()
                        .text_xs()
                        .text_color(theme.accent)
                        .child(line)
                        .into_any_element()
                }
            }))
            .into_any_element()
    }

    pub(in crate::app) fn list_block(
        &self,
        items: Vec<String>,
        empty: &'static str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();
        v_flex()
            .gap_1()
            .when(items.is_empty(), |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(empty),
                )
            })
            // 列表用**上边线分组**，不套框（`docs/design/ui-design-spec.md` §6.5）。
            // 原来每条是一块填色圆角行，几条并排就像一排按钮；改成线之后它们才读成
            // 「同一个列表里的几条」。
            .children(items.into_iter().enumerate().map(|(ix, item)| {
                div()
                    .text_sm()
                    .px_1()
                    .py_1p5()
                    .when(ix > 0, |this| this.border_t_1().border_color(theme.border))
                    .child(item)
            }))
    }
}
