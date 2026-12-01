//! 设置页：模型任务路由、网页检索 provider 与 token、模型拉取与校验开关。
//!
//! 子模块能访问 `WorkspaceView` 的私有字段（可见性范围是定义模块及其后代），
//! 所以这里只换文件、不换数据归属。

use super::*;

impl WorkspaceView {
    /// 解析某用途当前生效的模型配置；没有就说明原因并返回 `None`。
    ///
    /// 每次动作都重新读盘（一次 `stat` + 一次几百字节读，发生在用户点击时），
    /// 所以改完配置不用重启。渲染路径不调用它，只读缓存的 `llm_fast` / `llm_advanced`。
    pub(in crate::app) fn llm_config(
        &mut self,
        purpose: model::TaskLevel,
        cx: &mut Context<Self>,
    ) -> Option<model::LlmConfig> {
        let loaded = model::load_at(self.llm_path.as_deref());
        self.llm_fast = loaded.fast;
        self.llm_advanced = loaded.advanced;
        self.llm_translate =
            model::resolve_translation(&loaded.read, &model::EnvView::from_process());
        let resolution = self.resolution(purpose).clone();
        match resolution.config {
            Some(config) => Some(config),
            None => {
                self.status = resolution.describe();
                cx.notify();
                None
            }
        }
    }

    /// 设置页三个输入框的当前文本。
    ///
    /// 校验与合并都在 `model` 里，这里只负责把字符串取出来——界面不该自己判断
    /// 「key 留空算不算错」。
    pub(crate) fn model_form(&self, cx: &App) -> model::FormValues {
        model::FormValues {
            label: self.llm_label_input.read(cx).value().to_string(),
            base_url: self.llm_base_url.read(cx).value().to_string(),
            model: self.llm_model.read(cx).value().to_string(),
            api_key: self.llm_api_key.read(cx).value().to_string(),
        }
    }

    /// 按 `llm_draft` + 三个输入框拼出一份待保存的草稿。
    ///
    /// 「留空 = 不修改」只作用于 key（provider 表单）；用途模型框就是它的字面值，
    /// 空就是空，保存时由 `validate` 拒绝。
    pub(in crate::app) fn draft_from_form(&self, cx: &App) -> model::Draft {
        let mut draft = self.llm_draft.clone();
        let form = self.model_form(cx);
        if let Some(id) = draft.selected_provider.clone()
            && let Some(stored) = draft.provider(&id).cloned()
        {
            let merged = model::merge_provider_form(&form, &stored);
            if let Some(slot) = draft.provider_mut(&id) {
                *slot = merged;
            }
        }

        // 「用途模型」框就是这一档主模型的 API 名：
        // 已有同名模型就复用，没有就在当前 provider 下新建一个（默认带 chat + translation）。
        let api_name = form.model.trim().to_string();
        if let Some(provider) = draft.selected_provider.clone() {
            // 空输入不当作「清空主模型」：任务路由已经能直接选中模型，
            // 把空框解释成「删掉主模型」会让保存莫名失败。
            if !api_name.is_empty() {
                let model_id = draft.add_model(&provider, &api_name).id.clone();
                let mut task = draft.task(self.llm_task);
                task.primary = Some(model_id);
                draft.set_task(self.llm_task, task);
            }
        }
        draft
    }

    /// 回填三个输入框。
    ///
    /// 规则只有一条：**草稿里有就回填，没有就留空**；key 框永远不填明文，
    /// 只把末四位写进占位符。`selected` 为空（首次启动 / 只靠 env）时三框清空。
    pub(in crate::app) fn apply_model_parts(
        &mut self,
        draft: &model::Draft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selected = draft.selected();
        let label = selected.map(|p| p.name.clone()).unwrap_or_default();
        let base_url = selected.map(|p| p.base_url.clone()).unwrap_or_default();
        let api_key = selected.map(|p| p.api_key.clone());
        let model = draft
            .task(self.llm_task)
            .primary
            .as_deref()
            .and_then(|id| draft.model(id))
            .map(|m| m.api_name.clone())
            .unwrap_or_default();

        self.llm_label_input
            .update(cx, |state, cx| state.set_value(label, window, cx));
        self.llm_base_url
            .update(cx, |state, cx| state.set_value(base_url, window, cx));
        self.llm_model
            .update(cx, |state, cx| state.set_value(model, window, cx));
        let placeholder = model::api_key_placeholder(api_key.as_deref());
        self.llm_api_key.update(cx, |state, cx| {
            state.set_value("", window, cx);
            state.set_placeholder(placeholder, window, cx);
        });
    }

    /// 重新读盘：两档解析结果 + 草稿 + 输入框。调用它需要 `&mut Window`。
    pub(in crate::app) fn reload_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let loaded = model::load_at(self.llm_path.as_deref());
        self.llm_fast = loaded.fast;
        self.llm_advanced = loaded.advanced;
        self.llm_translate =
            model::resolve_translation(&loaded.read, &model::EnvView::from_process());
        self.llm_draft = loaded.draft;
        self.apply_model_parts(&self.llm_draft.clone(), window, cx);
    }

    /// 进入设置页：重新读配置并回填。
    ///
    /// 这是「手改过 llm.json / 另一个窗口保存过」之后唯一的刷新入口——回填 `InputState`
    /// 需要 `&mut Window`，而五个 LLM 动作点只有 `Context`，它们只更新来源行。
    pub(crate) fn refresh_model_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.llm_dirty {
            // 上一轮改动没能写进磁盘（校验不过/写失败）：保留内存里的草稿，
            // 只刷新来源行，否则用户刚填的东西会在切页时静默消失。
            let loaded = model::load_at(self.llm_path.as_deref());
            self.llm_fast = loaded.fast;
            self.llm_advanced = loaded.advanced;
            self.llm_translate =
                model::resolve_translation(&loaded.read, &model::EnvView::from_process());
            self.status = "有改动尚未保存，见上方原因".into();
        } else {
            self.reload_model(window, cx);
        }
        cx.notify();
    }

    pub(crate) fn set_model_tab(&mut self, tab: ModelTab, cx: &mut Context<Self>) {
        self.llm_tab = tab;
        self.llm_editor = None;
        cx.notify();
    }

    /// 当前搜索来源给人看的名字。
    pub(crate) fn web_source_label(&self) -> String {
        ueberneon_providers::websearch::resolve(&self.web_provider)
            .map(|p| p.label().to_string())
            .unwrap_or_else(|| format!("{}（未知来源）", self.web_provider))
    }

    /// 当前来源要不要 token。
    pub(crate) fn web_needs_token(&self) -> bool {
        ueberneon_providers::websearch::resolve(&self.web_provider)
            .map(|p| p.needs_token())
            .unwrap_or(true)
    }

    pub(crate) fn web_token_state(&self) -> &'static str {
        match &self.web_saved_token {
            Some(_) => "有 token",
            None => "无 token",
        }
    }

    /// 换搜索来源：立刻写盘（与模型配置「改动立即生效」一致，没有保存按钮）。
    pub(crate) fn set_web_provider(
        &mut self,
        provider: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.web_provider == provider {
            return;
        }
        self.web_provider = provider.to_string();
        self.refresh_web_token_input(window, cx);
        self.persist_web_config(cx);
    }

    /// 保存 token。**留空 = 不修改**：输入框不回填明文，所以空串只能是「没动它」。
    pub(crate) fn save_web_token(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.web_token_input.read(cx).value().trim().to_string();
        if !typed.is_empty() {
            self.web_saved_token = Some(typed);
        }
        self.refresh_web_token_input(window, cx);
        self.persist_web_config(cx);
    }

    /// 清掉 token（换机器、换 key、不想再留着的时候）。
    pub(crate) fn clear_web_token(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.web_saved_token = None;
        self.refresh_web_token_input(window, cx);
        self.persist_web_config(cx);
    }

    pub(in crate::app) fn refresh_web_token_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let placeholder = match &self.web_saved_token {
            Some(token) => websearch::mask(token),
            None if self.web_needs_token() => {
                "这个来源的 token（如 Brave 的 X-Subscription-Token）".to_string()
            }
            None => "这个来源不需要 token".to_string(),
        };
        self.web_token_input.update(cx, |state, cx| {
            state.set_value("", window, cx);
            state.set_placeholder(placeholder, window, cx);
        });
    }

    pub(in crate::app) fn web_config_path(&self) -> Result<PathBuf, String> {
        match &self.web_path {
            Some(path) => Ok(path.clone()),
            None => websearch::save_path(),
        }
    }

    /// 重新读盘（测试注入路径之后用）。
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn reload_web_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let loaded = match &self.web_path {
            Some(path) => websearch::load_at(Some(path)),
            None => websearch::load(),
        };
        self.web_provider = loaded.config.provider;
        self.web_saved_token = loaded.config.token;
        self.web_problem = loaded.problem;
        self.refresh_web_token_input(window, cx);
        cx.notify();
    }

    pub(in crate::app) fn persist_web_config(&mut self, cx: &mut Context<Self>) {
        let config = websearch::WebConfig {
            provider: self.web_provider.clone(),
            token: self.web_saved_token.clone(),
        };
        match self
            .web_config_path()
            .and_then(|path| websearch::save_at(&path, &config))
        {
            Ok(()) => {
                self.web_problem = None;
                self.web_result = Some(Ok(format!(
                    "已保存：{}（{}）",
                    self.web_source_label(),
                    self.web_token_state()
                )));
            }
            Err(e) => self.web_result = Some(Err(e)),
        }
        cx.notify();
    }

    /// 打开 provider 编辑器（`id` 为 `None` 表示新增）。
    pub(crate) fn open_provider_editor(
        &mut self,
        id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 先写回当前表单，别把正在编辑的值丢掉。
        self.llm_draft = self.draft_from_form(cx);
        self.llm_edit_id = id.clone();
        if let Some(id) = &id {
            self.llm_draft.selected_provider = Some(id.clone());
        }
        let provider = id
            .as_deref()
            .and_then(|id| self.llm_draft.provider(id))
            .cloned();
        let (name, base_url, key) = match &provider {
            Some(p) => (p.name.clone(), p.base_url.clone(), p.api_key.clone()),
            None => (String::new(), String::new(), String::new()),
        };
        self.llm_label_input
            .update(cx, |state, cx| state.set_value(name, window, cx));
        self.llm_base_url
            .update(cx, |state, cx| state.set_value(base_url, window, cx));
        let placeholder = model::api_key_placeholder(Some(key.as_str()));
        self.llm_api_key.update(cx, |state, cx| {
            state.set_value("", window, cx);
            state.set_placeholder(placeholder, window, cx);
        });
        self.llm_editor = Some(ModelEditor::Provider);
        cx.notify();
    }

    /// 打开 model 编辑器（`id` 为 `None` 表示新增）。
    pub(crate) fn open_model_editor(
        &mut self,
        id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.llm_draft = self.draft_from_form(cx);
        self.llm_edit_id = id.clone();
        let existing = id
            .as_deref()
            .and_then(|id| self.llm_draft.model(id))
            .cloned();
        let (api_name, display, provider) = match &existing {
            Some(m) => (
                m.api_name.clone(),
                m.display_name.clone(),
                m.provider.clone(),
            ),
            None => (
                String::new(),
                String::new(),
                self.llm_draft.selected_provider.clone().unwrap_or_default(),
            ),
        };
        self.llm_edit_provider = if provider.is_empty() {
            None
        } else {
            Some(provider)
        };
        self.llm_model_api
            .update(cx, |state, cx| state.set_value(api_name, window, cx));
        self.llm_model_display
            .update(cx, |state, cx| state.set_value(display, window, cx));
        self.llm_editor = Some(ModelEditor::Model);
        self.llm_select = None;
        cx.notify();
    }

    pub(crate) fn close_model_editor(&mut self, cx: &mut Context<Self>) {
        self.llm_editor = None;
        self.llm_edit_id = None;
        self.llm_edit_provider = None;
        self.llm_select = None;
        cx.notify();
    }

    /// 把草稿写到磁盘。**每次改动都调它**——界面没有「保存」按钮。
    ///
    /// 注意它**不看 `llm_busy`**：拉取/测试连接是网络动作，与「改配置要落盘」无关；
    /// 早先版本在网络忙时静默跳过写盘，界面改了、磁盘没改。
    pub(in crate::app) fn persist(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let draft = self.llm_draft.clone();
        let outcome = match self.llm_path.clone() {
            Some(path) => model::save_draft(&path, &draft),
            None => model::save_draft_current(&draft),
        };
        match outcome {
            Ok(settings) => {
                self.llm_dirty = false;
                // 用磁盘上的事实刷新来源行与输入框（草稿 == 磁盘，所以不会丢东西）。
                let loaded = model::load_at(self.llm_path.as_deref());
                self.llm_fast = loaded.fast;
                self.llm_advanced = loaded.advanced;
                self.llm_translate =
                    model::resolve_translation(&loaded.read, &model::EnvView::from_process());
                self.llm_draft = loaded.draft;
                self.apply_model_parts(&self.llm_draft.clone(), window, cx);
                let env = model::EnvView::from_process();
                self.status =
                    model::saved_notice(&settings, &env).unwrap_or_else(|| "已保存".to_string());
                self.llm_result = Some(Ok("已保存".into()));
            }
            Err(failure) => {
                // 校验不过/写盘失败：**不写盘**，草稿留在内存，原因说清楚。
                self.llm_dirty = true;
                let message = format!("未保存：{}", failure.message());
                self.status = message.clone();
                self.llm_result = Some(Err(message));
            }
        }
        cx.notify();
    }

    /// 按 id 删 provider（列表里每个卡片各自一个按钮）。
    pub(crate) fn delete_provider_by_id(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.llm_draft = self.draft_from_form(cx);
        self.llm_draft.remove_provider(&id);
        if self.llm_draft.providers.is_empty() {
            // 删到最后一个 = 清除全部配置；留一个空壳文件会把 env 一起废掉。
            self.clear_model(window, cx);
            return;
        }
        self.apply_model_parts(&self.llm_draft.clone(), window, cx);
        self.status = "已删除该服务（它的模型与相关任务引用也一并清掉，记得保存）".into();
        cx.notify();
    }

    /// 拉取列表里点一个 id：直接加进当前 provider（能力默认 chat）。
    pub(crate) fn add_fetched_model(
        &mut self,
        api_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.llm_draft = self.draft_from_form(cx);
        let Some(provider) = self.llm_draft.selected_provider.clone() else {
            self.llm_result = Some(Err("先选一个 Provider".into()));
            cx.notify();
            return;
        };
        let already = self
            .llm_draft
            .models
            .iter()
            .any(|m| m.provider == provider && m.api_name == api_name);
        self.llm_draft.add_model(&provider, &api_name);
        self.status = if already {
            format!("{api_name} 已经在列表里")
        } else {
            format!("已加入 {api_name}")
        };
        self.persist(window, cx);
    }

    /// 「从服务拉取」：用**表单里的** base_url + key 调一次 `/models`（还没保存也能拉）。
    pub(crate) fn fetch_models(&mut self, cx: &mut Context<Self>) {
        if self.llm_busy {
            return;
        }
        let Some(stored) = self.llm_draft.selected().cloned() else {
            self.llm_models_error = Some("先选一个 Provider".to_string());
            cx.notify();
            return;
        };
        // 留空 = 不修改：表单里没写 key 时用已保存的那把。
        let provider = model::merge_provider_form(&self.model_form(cx), &stored);
        self.llm_busy = true;
        self.llm_models.clear();
        self.llm_models_error = None;
        self.status = "正在获取模型列表…".into();
        cx.notify();

        self.models_task = Some(cx.spawn(async move |this, cx| {
            let fetched = cx
                .background_spawn(async move {
                    model::list_models(&provider.base_url, &provider.api_key)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.llm_busy = false;
                match fetched {
                    Ok(models) => {
                        let (kept, dropped) = model::cap_models(models);
                        this.llm_models_dropped = dropped;
                        this.status = format!("拉到 {} 个模型", kept.len() + dropped);
                        this.llm_models = kept;
                    }
                    Err(error) => {
                        // 拉不到只影响列表：手填仍然可用。
                        this.status = format!("获取模型失败：{error}");
                        this.llm_models_error = Some(error);
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(crate) fn delete_model(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.llm_draft.remove_model(&id);
        self.persist(window, cx);
    }

    /// 任务路由：开关 / 主模型 / 翻译模型 / 翻译开关。
    pub(crate) fn set_task_enabled(
        &mut self,
        level: model::TaskLevel,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut task = self.llm_draft.task(level);
        task.enabled = enabled;
        self.llm_draft.set_task(level, task);
        self.persist(window, cx);
    }

    /// 打开/关闭某个下拉。同一时刻只允许一个，且打开下拉会关掉编辑器。
    pub(crate) fn toggle_select(&mut self, target: SelectTarget, cx: &mut Context<Self>) {
        self.llm_select = if self.llm_select == Some(target) {
            None
        } else {
            // 两个弹层不能同时开：留一个就不会有「关不掉的那一层」。
            self.llm_editor = None;
            Some(target)
        };
        cx.notify();
    }

    pub(crate) fn close_select(&mut self, cx: &mut Context<Self>) {
        self.llm_select = None;
        cx.notify();
    }

    /// 下拉里点了一项：主模型直接落盘；Provider 选择只改编辑器里的归属（保存时一起写）。
    pub(crate) fn pick_option(
        &mut self,
        target: SelectTarget,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.llm_select = None;
        match target {
            SelectTarget::Task(level) => {
                let mut task = self.llm_draft.task(level);
                task.primary = Some(id);
                task.enabled = true;
                self.llm_draft.set_task(level, task);
                self.persist(window, cx);
            }
            SelectTarget::EditorProvider => {
                self.llm_edit_provider = Some(id);
                cx.notify();
            }
        }
    }

    /// 「取消」拉取模型列表：丢弃任务即取消，不必等超时。
    pub(crate) fn cancel_fetch(&mut self, cx: &mut Context<Self>) {
        self.models_task = None;
        self.llm_busy = false;
        self.llm_models_error = Some("已取消".to_string());
        self.status = "已取消获取模型列表".into();
        cx.notify();
    }

    pub(crate) fn clear_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.llm_busy {
            return;
        }
        let outcome = match self.llm_path.clone() {
            Some(path) => model::clear(&path),
            None => model::clear_current(),
        }
        .map(|()| "已清除模型配置".to_string())
        .map_err(|e| e.message());
        match &outcome {
            Ok(message) => {
                self.reload_model(window, cx);
                self.status = message.clone();
            }
            Err(message) => self.status = message.clone(),
        }
        self.llm_result = Some(outcome);
        cx.notify();
    }

    /// 测试连接：验这一档当前**解析出来的**配置能不能用。
    ///
    /// 先 `GET /models`（不生成 token），只有网关不支持它时才退化到 1 token 探测。
    pub(crate) fn verify_task(&mut self, level: model::TaskLevel, cx: &mut Context<Self>) {
        if self.llm_busy {
            return;
        }
        let resolution = self.resolution(level).clone();
        let Some(config) = resolution.config.clone() else {
            let reason = resolution.describe();
            self.llm_result = Some(Err(reason.clone()));
            self.status = reason;
            cx.notify();
            return;
        };
        self.llm_busy = true;
        self.llm_result = None;
        self.status = format!("正在测试{}的连接…", level.label());
        cx.notify();

        // 句柄必须存下来：丢掉的 `Task` 会被取消，完成回调不跑，`llm_busy` 永远卡住。
        self.probe_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { model::verify(&config) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.llm_busy = false;
                let message = match &result {
                    Ok(model::VerifyReport::Models { count }) => {
                        format!("连接可用（/models 返回 {count} 个模型，未生成 token）")
                    }
                    Ok(model::VerifyReport::Chat { note }) => format!("已连接（{note}）"),
                    Err(e) => format!("连接失败：{e}"),
                };
                this.status = message.clone();
                this.llm_result = Some(match result {
                    Ok(_) => Ok(message),
                    Err(e) => Err(format!("连接失败：{e}")),
                });
                cx.notify();
            });
        }));
    }
}
