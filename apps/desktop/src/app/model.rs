//! 模型配置：决定「用哪个模型」，以及配置存在哪里。
//!
//! 两个来源、一条规则（详见 `docs/changes/2026-11-12-llm-settings.md`）：
//! `~/.ueberneon/llm.json` 存在即为权威；不存在才看环境变量。
//!
//! 几条不能动的理由：
//!
//! - **key 不进 SQLite**：数据库会被备份、拷走、发给别人，key 会跟着走。
//! - **文件 0600**：同一台机器上的其它进程看得见明文。
//! - **文件存在即为权威**：env 优先会让 `.zshrc` 里一个陈年 `OPENAI_API_KEY`
//!   在用户填完设置页之后静默压过它——「配了不生效」正是这次要修的病。
//!
// 设置页的三个页签（Providers / Models / Task Routing）与阅读器翻译动作还在后面两个
// commit 里接上：`level_name` / `level_for` / `Capability::ALL` / `Protocol::label` /
// `Model::label` / `Draft::{model_mut,models_of,models_with}` / `Loaded.read` /
// `resolve_translation` 目前没有读者。**UI 接完必须删掉这行 allow**。
#![allow(dead_code)]

//! 这一层只做「解析出配置」「说清为什么没有」「安全地写回」。真正发请求的是
//! [`provider_for`]，它必须在 tokio runtime 内调用（`reqwest` 需要 reactor，
//! GPUI 的 executor 不是 tokio）。

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// 环境变量名只在这里写一次：界面、错误文案、测试都用同一份。
pub const ENV_API_KEY: &str = "UEBERNEON_LLM_API_KEY";
pub const ENV_OPENAI_KEY: &str = "OPENAI_API_KEY";
pub const ENV_BASE_URL: &str = "UEBERNEON_LLM_BASE_URL";
pub const ENV_MODEL: &str = "UEBERNEON_LLM_MODEL";

pub const DEFAULT_BASE_URL: &str = "https://api.openai.com/v1";
pub const DEFAULT_MODEL: &str = "gpt-4o-mini";

/// 配置文件在 `$HOME` 下的相对位置。
const CONFIG_RELATIVE: &str = ".ueberneon/llm.json";

// ── 配置值 ─────────────────────────────────────────────────────────────────

/// 一套可用的模型配置。
#[derive(Clone, PartialEq, Eq)]
pub struct LlmConfig {
    pub base_url: String,
    pub model: String,
    pub api_key: String,
}

/// 手写 `Debug`：默认派生会把 key 原样打进日志、panic 信息和测试失败输出里。
impl std::fmt::Debug for LlmConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LlmConfig")
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("api_key", &mask(&self.api_key))
            .finish()
    }
}

/// `sk-xxxxxxxx4f2a` → `sk-…4f2a`。太短就整体遮住，别给出「只剩三位」的假打码。
pub fn mask(key: &str) -> String {
    let n = key.chars().count();
    if n <= 8 {
        return "…".to_string();
    }
    let head: String = key.chars().take(3).collect();
    let tail: String = key.chars().skip(n - 4).collect();
    format!("{head}…{tail}")
}

/// 末四位，给输入框占位符用（「已保存 sk-…4f2a」）。
pub fn four_tail(key: &str) -> Option<String> {
    let n = key.chars().count();
    (n >= 4).then(|| key.chars().skip(n - 4).collect())
}

/// API Key 输入框的占位符：已保存就只露末四位，「留空 = 不修改」。
pub fn api_key_placeholder(stored: Option<&str>) -> String {
    match stored.and_then(four_tail) {
        Some(tail) => format!("已保存 sk-…{tail}，留空表示不修改"),
        None => "粘贴 API Key".to_string(),
    }
}

/// key 是哪个环境变量给的。界面要说出变量名，所以不能只存一个 `String`。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyOrigin {
    UeberneonEnv,
    OpenAiEnv,
}

impl KeyOrigin {
    pub fn var_name(self) -> &'static str {
        match self {
            Self::UeberneonEnv => ENV_API_KEY,
            Self::OpenAiEnv => ENV_OPENAI_KEY,
        }
    }
}

/// 环境变量里的原始值（都不做默认值填充，默认值在 [`resolve`] 里给）。
#[derive(Debug, Default, Clone)]
pub struct EnvView {
    pub key: Option<(KeyOrigin, String)>,
    pub base_url: Option<String>,
    pub model: Option<String>,
}

impl EnvView {
    /// 唯一的可测入口：给定 pairs 就能构造，不碰进程环境。
    ///
    /// `std::env::set_var` 在 edition 2024 里是 `unsafe`，而且 `cargo test` 并行会互相污染，
    /// 所以测试一律走这里；[`Self::from_process`] 只是把 `std::env` 读成 pairs 的包装。
    pub fn from_pairs(pairs: &[(&str, String)]) -> Self {
        let get = |name: &str| {
            pairs
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        let key = get(ENV_API_KEY)
            .map(|k| (KeyOrigin::UeberneonEnv, k))
            .or_else(|| get(ENV_OPENAI_KEY).map(|k| (KeyOrigin::OpenAiEnv, k)));
        Self {
            key,
            base_url: get(ENV_BASE_URL),
            model: get(ENV_MODEL),
        }
    }

    pub fn from_process() -> Self {
        let pairs: Vec<(&str, String)> = [ENV_API_KEY, ENV_OPENAI_KEY, ENV_BASE_URL, ENV_MODEL]
            .into_iter()
            .filter_map(|name| std::env::var(name).ok().map(|v| (name, v)))
            .collect();
        Self::from_pairs(&pairs)
    }

    /// 实际被设置了哪些变量——「已忽略环境变量 …」用它，不能把没设置的变量印出来。
    pub fn set_var_names(&self) -> Vec<&'static str> {
        let mut names = Vec::new();
        if let Some((origin, _)) = &self.key {
            names.push(origin.var_name());
        }
        if self.base_url.is_some() {
            names.push(ENV_BASE_URL);
        }
        if self.model.is_some() {
            names.push(ENV_MODEL);
        }
        names
    }
}

/// 可能残缺的一组值：既是「哪些字段缺了」的判据，也是界面回填的唯一来源。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ConfigParts {
    pub base_url: Option<String>,
    pub model: Option<String>,
    pub api_key: Option<String>,
}

impl ConfigParts {
    /// 缺了哪些字段（顺序固定，报错文案因此稳定）。
    fn missing(&self) -> Vec<&'static str> {
        let blank = |v: &Option<String>| v.as_deref().map(str::trim).unwrap_or("").is_empty();
        let mut missing = Vec::new();
        if blank(&self.base_url) {
            missing.push("base_url");
        }
        if blank(&self.model) {
            missing.push("model");
        }
        if blank(&self.api_key) {
            missing.push("api_key");
        }
        missing
    }
}

/// 配置从哪里来。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigSource {
    File(PathBuf),
    Env(KeyOrigin),
    None,
}

// ── 失败 ───────────────────────────────────────────────────────────────────

/// 「现在没有可用配置」的原因。**只**出现在 [`Resolution::problem`] 里。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigProblem {
    NoHome,
    Unreadable {
        path: PathBuf,
        error: String,
    },
    Incomplete {
        path: PathBuf,
        fields: Vec<&'static str>,
    },
    BadBaseUrl {
        value: String,
        from: BadUrlFrom,
    },
    /// 文件里没给这档任务配模型。**不拿另一档顶替**：两档是独立承诺。
    Unrouted {
        level: TaskLevel,
    },
    /// route 指向的 provider 不在了（手改文件，或删 provider 时没级联）。
    UnknownProvider {
        level: TaskLevel,
        id: String,
    },
    /// 任务指向的模型不在了。
    UnknownModel {
        level: TaskLevel,
        id: String,
    },
    /// provider 存在但用不了（停用 / 缺 key / 协议未实现）。
    ProviderUnusable {
        level: TaskLevel,
        label: String,
        why: &'static str,
    },
    /// 这一档被关掉了。
    TaskDisabled {
        level: TaskLevel,
    },
    /// 模型能力不对（主模型要 chat，翻译要 translation）。
    CapabilityMismatch {
        level: TaskLevel,
        model: String,
        need: &'static str,
    },
    /// 翻译模型没配。
    NoTranslationModel,
}

impl ConfigProblem {
    /// 来源行用的短句。细节（路径、变量名）也在这里一次给全。
    pub fn short(&self) -> String {
        match self {
            Self::NoHome => "无法定位 HOME，模型配置不可用".to_string(),
            Self::Unreadable { path, error } => {
                format!("配置无法读取（{}：{error}）", path.display())
            }
            Self::Incomplete { path, fields } => {
                format!("配置文件缺 {}（{}）", fields.join("、"), path.display())
            }
            Self::BadBaseUrl { value, from } => {
                format!("接口地址不是 http(s)：{value}（{}）", from.describe())
            }
            Self::Unrouted { level } => format!("{}未配置模型", level.label()),
            Self::TaskDisabled { level } => format!("{}已停用", level.label()),
            Self::UnknownProvider { level, id } => {
                format!("{}指向的服务已不存在（{id}）", level.label())
            }
            Self::UnknownModel { level, id } => {
                format!("{}指向的模型已不存在（{id}）", level.label())
            }
            Self::ProviderUnusable { level, label, why } => {
                format!("{}：{}（{why}）", level.label(), label)
            }
            Self::CapabilityMismatch { level, model, need } => {
                format!("{}：{model} 不具备 {need} 能力", level.label())
            }
            Self::NoTranslationModel => {
                "未配置翻译模型（在「任务路由」里选一个带 translation 的模型）".to_string()
            }
        }
    }
}

/// 非法 `base_url` 是从哪来的——否则用户不知道去改 `llm.json` 还是 `.zshrc`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BadUrlFrom {
    File(PathBuf),
    Env(&'static str),
}

impl BadUrlFrom {
    fn describe(&self) -> String {
        match self {
            Self::File(path) => format!("来自 {}", path.display()),
            Self::Env(name) => format!("来自环境变量 {name}"),
        }
    }
}

/// 写盘失败。**只**作 `save*` / `clear*` 的 `Err`，永远不进 [`Resolution`]。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteError {
    /// 「保存」/「清除」——文案动词，写进错误里而不是靠调用方猜。
    pub verb: &'static str,
    pub path: Option<PathBuf>,
    pub error: String,
}

impl WriteError {
    fn at(verb: &'static str, path: &Path, error: impl std::fmt::Display) -> Self {
        Self {
            verb,
            path: Some(path.to_path_buf()),
            error: error.to_string(),
        }
    }

    fn without_path(verb: &'static str, error: impl std::fmt::Display) -> Self {
        Self {
            verb,
            path: None,
            error: error.to_string(),
        }
    }

    pub fn message(&self) -> String {
        match &self.path {
            Some(path) => format!("{}失败（{}）：{}", self.verb, path.display(), self.error),
            None => format!("{}失败：{}", self.verb, self.error),
        }
    }
}

// ── 解析 ───────────────────────────────────────────────────────────────────

/// 一次解析的结果：谁生效、能回填什么、为什么没生效、以及被忽略的另一份。
#[derive(Debug, Clone)]
pub struct Resolution {
    pub config: Option<LlmConfig>,
    pub source: ConfigSource,
    /// `config` 为 `None` 时的唯一解释；「未配置」不是变体，而是两者都空。
    pub problem: Option<ConfigProblem>,
    /// 文件为权威时被忽略的环境变量名（可为空）。
    ///
    /// `source` 是 `Env` 时**强制为空**：谓词是「设置过的」，不置空就会印出
    /// 「· 环境变量 · 已忽略环境变量 …」这种自相矛盾的行。代价：两个 key 变量
    /// 同时存在时（`UEBERNEON_LLM_API_KEY` 胜出，`OPENAI_API_KEY` 被它覆盖），
    /// 后者不报告——只知道 README 里的优先级说明。
    pub ignored: Vec<&'static str>,
}

impl Resolution {
    /// 唯一一处「现在用的是哪套配置」的文案。
    pub fn describe(&self) -> String {
        let mut out = match (&self.config, &self.problem) {
            (Some(cfg), _) => {
                let origin = match self.source {
                    ConfigSource::File(_) => "文件",
                    ConfigSource::Env(_) => "环境变量",
                    ConfigSource::None => "",
                };
                if origin.is_empty() {
                    format!("{} · {}", cfg.model, host_of(&cfg.base_url))
                } else {
                    format!("{} · {} · {origin}", cfg.model, host_of(&cfg.base_url))
                }
            }
            (None, Some(problem)) => problem.short(),
            (None, None) => "未配置模型".to_string(),
        };
        if !self.ignored.is_empty() {
            out.push_str(&format!(" · 已忽略环境变量 {}", self.ignored.join("、")));
        }
        if self.config.is_none() {
            out.push_str(" · 见设置 → 模型");
        }
        out
    }
}

fn host_of(url: &str) -> String {
    url.split("//")
        .nth(1)
        .and_then(|rest| rest.split('/').next())
        .unwrap_or(url)
        .to_string()
}

/// 去掉首尾空白与结尾的 `/`；必须是 `http(s)://<非空 host>`。
pub fn normalize_base_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))?;
    if rest.is_empty() {
        return None;
    }
    Some(trimmed.to_string())
}

/// 纯函数：不给 `HOME` 就没有路径，也不退到 `/tmp`（把 key 写进 `/tmp` 更糟）。
pub fn default_path(home: Option<&Path>) -> Result<PathBuf, ConfigProblem> {
    let home = home.ok_or(ConfigProblem::NoHome)?;
    Ok(home.join(CONFIG_RELATIVE))
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

fn resolve_from_env(env: &EnvView) -> Resolution {
    let Some((origin, api_key)) = env.key.clone() else {
        // 没有 key 就没有配置；「未配置」不是 Problem，它是 config/source/problem 全空。
        return Resolution {
            config: None,
            source: ConfigSource::None,
            problem: None,
            ignored: Vec::new(),
        };
    };

    // 缺省的 base_url / model 与搬家前 `scan.rs` 的 `unwrap_or_else` 逐字一致：
    // 只 export 一个 key 是今天唯一可用的用法，不能因为搬家把它变成「未配置」。
    let raw_base_url = env
        .base_url
        .clone()
        .unwrap_or_else(|| DEFAULT_BASE_URL.to_string());
    let model = env
        .model
        .clone()
        .unwrap_or_else(|| DEFAULT_MODEL.to_string());

    match normalize_base_url(&raw_base_url) {
        Some(base_url) => Resolution {
            config: Some(LlmConfig {
                base_url: base_url.clone(),
                model: model.clone(),
                api_key: api_key.clone(),
            }),
            source: ConfigSource::Env(origin),
            problem: None,
            ignored: Vec::new(),
        },
        None => Resolution {
            config: None,
            source: ConfigSource::None,
            problem: Some(ConfigProblem::BadBaseUrl {
                value: raw_base_url,
                from: BadUrlFrom::Env(ENV_BASE_URL),
            }),
            ignored: Vec::new(),
        },
    }
}

// ── 网络 ───────────────────────────────────────────────────────────────────

/// `reqwest` 需要 reactor，GPUI 的 executor 不是 tokio，所以 provider **只能**在
/// tokio runtime 内构造（`run_with_llm` 与 [`probe`] 各自建一个）。
pub fn provider_for(config: &LlmConfig) -> Result<Box<dyn llm::Provider>, String> {
    llm::build_openai_compatible_provider(
        // `kind` 固定 `openai`：`base_url` 命中 coding-plan 端点时，
        // `build_openai_compatible_provider` 自己会路由到专用实现（`src/llm/src/lib.rs:32`）。
        "openai",
        "ueberneon".into(),
        config.base_url.clone(),
        config.model.clone(),
        config.api_key.clone(),
        None,
        false,
        None,
    )
    .map_err(|e| format!("创建模型客户端失败: {e}"))
}

/// 退化探测的请求：一条 user 消息、`max_tokens = 1`、无工具、温度 0。
///
/// 注意 `llm::Request` 里**没有 `model`**——model 是 provider 的构造参数，
/// 所以「用的是配置里的 model」由 [`provider_for`] 保证，请求结构断言不了。
///
/// 只用来验「鉴权通不通」，所以只要 1 个 token：正常路径根本不走这里——
/// 先用 `GET /models` 验连通（**不生成任何 token**），只有网关不支持它时才退化到这条。
pub fn probe_request() -> llm::Request {
    llm::Request {
        messages: vec![llm::Message {
            role: llm::Role::User,
            content: Some("ping".into()),
            ..Default::default()
        }],
        tools: Vec::new(),
        temperature: 0.0,
        max_tokens: 1,
    }
}

/// 测试连接最多等这么久。
///
/// 重试策略在 provider 内部（`retry::send_with_retry`，最多 10 次、退避上限 15s），
/// **无法按调用关闭**，所以只能在外面套一层超时——否则填错地址时按钮会一直禁用。
pub const PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// 一次测试连接看到的事实。
///
/// `chunks` 不是装饰：出现「连上了但没内容」时，用户能凭它区分「服务端一块都没发」
/// 与「发了很多块但没有文本」，不必再去猜。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeReport {
    pub text: String,
    pub chunks: usize,
}

/// 模型列表最多显示这么多个。
///
/// `/models` 在网关侧可能返回几百个 id，而设置页每帧都重建元素——全量渲染是每帧成本，
/// 不是一次性成本。超出部分照实说「还有 N 个未显示」，手填仍然可用。
pub const MODEL_LIST_CAP: usize = 50;

/// 截断到 [`MODEL_LIST_CAP`]，返回（显示的、被丢弃的数量）。
pub fn cap_models(models: Vec<String>) -> (Vec<String>, usize) {
    if models.len() <= MODEL_LIST_CAP {
        return (models, 0);
    }
    let dropped = models.len() - MODEL_LIST_CAP;
    (models.into_iter().take(MODEL_LIST_CAP).collect(), dropped)
}

/// 拉取模型列表：自建 runtime + 10 秒超时，协议细节在 `src/llm`。
pub fn list_models(base_url: &str, api_key: &str) -> Result<Vec<String>, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("无法启动网络运行时：{e}"))?;
    runtime.block_on(async {
        match tokio::time::timeout(PROBE_TIMEOUT, llm::list_models(base_url, api_key)).await {
            Ok(Ok(models)) => Ok(models),
            Ok(Err(e)) => Err(e.to_string()),
            Err(_) => Err(format!(
                "获取模型列表超时（>{} 秒）",
                PROBE_TIMEOUT.as_secs()
            )),
        }
    })
}

/// 把一条回复流读完，返回去空白后的文本。
///
/// 三条判定（都不是「拿到第一块就返回」）：
/// - 有非空白文本 → 成功（累加**全部**文本块，不是只取第一块）；
/// - 只有空白 → 失败，明说「只返回了空白」；
/// - 一块都没有 → 失败，明说「没有返回任何内容」；
/// - 只有推理块 → 失败，明说「未返回文本（只收到推理内容）」。
pub async fn probe_text<S>(mut stream: S) -> Result<ProbeReport, String>
where
    S: futures::Stream<Item = Result<llm::Chunk, llm::ProviderError>> + Unpin,
{
    use futures::StreamExt as _;

    let mut text = String::new();
    let mut reasoning = String::new();
    let mut chunks = 0usize;
    while let Some(chunk) = stream.next().await {
        chunks += 1;
        match chunk.map_err(|e| e.to_string())? {
            llm::Chunk::Text(part) => text.push_str(&part),
            llm::Chunk::Reasoning { text: part, .. } => reasoning.push_str(&part),
            _ => {}
        }
    }

    let trimmed = text.trim();
    if !trimmed.is_empty() {
        return Ok(ProbeReport {
            text: trimmed.to_string(),
            chunks,
        });
    }
    let reason = if !reasoning.trim().is_empty() {
        "已连接，但模型未返回文本（只收到推理内容）".to_string()
    } else if !text.is_empty() {
        "已连接，但模型只返回了空白".to_string()
    } else {
        "已连接，但模型没有返回任何内容".to_string()
    };
    Err(format!("{reason}（{chunks} 块）"))
}

/// 一次连通性验证看到的事实。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifyReport {
    /// `GET /models` 成功：域名、TLS、鉴权头、key 全通，**没有生成任何 token**。
    Models { count: usize },
    /// 网关不支持 `/models`，退化为一次 `max_tokens = 1` 的探测。
    Chat { note: &'static str },
}

/// 纯决策：拿到 `/models` 的结果，决定下一步。
///
/// 只对「网关没有这个接口」退化：404/405/501。鉴权失败（401/403）必须直接报出来——
/// 退化掩盖不了 key 的问题，只会多花一次请求。
pub fn verify_step(models: Result<Vec<String>, llm::ProviderError>) -> VerifyStep {
    match models {
        Ok(list) => VerifyStep::Done(VerifyReport::Models { count: list.len() }),
        Err(llm::ProviderError::HttpStatus { status, .. }) if matches!(status, 404 | 405 | 501) => {
            VerifyStep::FallbackToChat
        }
        Err(error) => VerifyStep::Fail(error.to_string()),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifyStep {
    Done(VerifyReport),
    FallbackToChat,
    Fail(String),
}

/// 验连通：先 `/models`（0 token），必要时才退化到 1 token 的探测。
pub fn verify(config: &LlmConfig) -> Result<VerifyReport, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("无法启动网络运行时：{e}"))?;
    runtime.block_on(async {
        let listed = tokio::time::timeout(
            PROBE_TIMEOUT,
            llm::list_models(&config.base_url, &config.api_key),
        )
        .await;
        let step = match listed {
            Ok(result) => verify_step(result),
            Err(_) => {
                return Err(format!("测试连接超时（>{} 秒）", PROBE_TIMEOUT.as_secs()));
            }
        };

        match step {
            VerifyStep::Done(report) => Ok(report),
            VerifyStep::Fail(error) => Err(error),
            VerifyStep::FallbackToChat => {
                let provider = provider_for(config)?;
                let call = async {
                    let stream = provider
                        .stream(&probe_request())
                        .await
                        .map_err(|e| e.to_string())?;
                    // 内容不重要：这条请求只为验鉴权。失败也当「通」，只是没有文本。
                    let _ = probe_text(stream).await;
                    Ok::<(), String>(())
                };
                match tokio::time::timeout(PROBE_TIMEOUT, call).await {
                    Ok(Ok(())) => Ok(VerifyReport::Chat {
                        note: "该网关没有 /models，用 1 token 探测",
                    }),
                    Ok(Err(error)) => Err(error),
                    Err(_) => Err(format!("测试连接超时（>{} 秒）", PROBE_TIMEOUT.as_secs())),
                }
            }
        }
    })
}

// ── 写回 ───────────────────────────────────────────────────────────────────

/// 写盘用的临时文件序号：同一进程内并发保存不会撞名。
static TMP_SEQ: AtomicU32 = AtomicU32::new(0);

/// 原子写：临时文件（pid + 序号）→ `sync_all` → rename → fsync 父目录。
///
/// 失败时目标文件保持原内容；临时文件一律删掉。
fn write_atomic(path: &Path, body: &str) -> Result<(), WriteError> {
    let Some(dir) = path.parent() else {
        return Err(WriteError::at("保存", path, "配置路径没有父目录"));
    };
    let created_dir = !dir.exists();
    std::fs::create_dir_all(dir).map_err(|e| WriteError::at("保存", dir, e))?;
    if created_dir {
        // 只在本次新建时收紧权限：这个目录和遗留的 data.db / books/ 共用，不改既有权限。
        restrict_dir(dir);
    }

    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "llm.json".to_string());
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".{file_name}.{}.{seq}.tmp", std::process::id()));
    let write = || -> std::io::Result<()> {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(body.as_bytes())?;
        file.sync_all()?;
        Ok(())
    };
    if let Err(e) = write() {
        let _ = std::fs::remove_file(&tmp);
        return Err(WriteError::at("保存", path, e));
    }
    restrict_file(&tmp);
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(WriteError::at("保存", path, e));
    }
    // rename 之后 fsync 目录，否则崩溃可能回到「文件不存在」。
    if let Ok(dir) = std::fs::File::open(dir) {
        let _ = dir.sync_all();
    }
    Ok(())
}

/// 删掉配置文件。本来就不存在也算成功——「清除配置」要的是终态，不是历史。
pub fn clear(path: &Path) -> Result<(), WriteError> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(WriteError::at("清除", path, e)),
    }
}

pub fn clear_current() -> Result<(), WriteError> {
    let path = default_path(home_dir().as_deref())
        .map_err(|p| WriteError::without_path("清除", p.short()))?;
    clear(&path)
}

/// 设置页 provider 表单的原始文本（`model` 属于用途，不属于 provider）。
#[derive(Debug, Default, Clone)]
pub struct FormValues {
    pub label: String,
    pub base_url: String,
    pub model: String,
    pub api_key: String,
}

/// provider 表单 → 要保存的 provider。
///
/// 规则（**不能被当成 bug 删掉**）：key 输入框不回填明文，所以「留空」的意思是
/// 「不修改」，沿用已保存的 key。base_url / label 同理留空沿用。
pub fn merge_provider_form(form: &FormValues, stored: &Provider) -> Provider {
    let name = form.label.trim();
    let base_url = form.base_url.trim();
    let api_key = form.api_key.trim();
    Provider {
        id: stored.id.clone(),
        // 名称留空也沿用旧值；接口地址同理。留空 = 不修改。
        name: if name.is_empty() {
            stored.name.clone()
        } else {
            name.to_string()
        },
        protocol: stored.protocol,
        base_url: if base_url.is_empty() {
            stored.base_url.clone()
        } else {
            normalize_base_url(base_url).unwrap_or_else(|| base_url.to_string())
        },
        api_key: if api_key.is_empty() {
            stored.api_key.clone()
        } else {
            api_key.to_string()
        },
        enabled: stored.enabled,
    }
}

#[cfg(unix)]
fn restrict_file(path: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn restrict_file(_path: &Path) {
    // 没有权限位可设；不假装修好（见变更文档 §9）。
}

#[cfg(unix)]
fn restrict_dir(path: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
}

#[cfg(not(unix))]
fn restrict_dir(_path: &Path) {}

// ── v3：provider / model / 任务路由 ─────────────────────────────────────────
//
// 一个模型不够用（对话要快、后台抽取要稳、翻译要单独一个），而且模型本身有多种能力。
// 所以配置分三层：**provider**（服务端点）→ **model**（带能力标签的模型）→ **task**（任务路由）。
// 磁盘格式、迁移与判别规则见 docs/changes/2026-11-12-llm-routing.md §3/§4.4。

use std::collections::BTreeMap;

/// 任务级别。`Fast` = 对话（ask），`Advanced` = 扫描 / 深挖 / 计划 / deep。
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum TaskLevel {
    Fast,
    Advanced,
}

impl TaskLevel {
    pub const ALL: [TaskLevel; 2] = [TaskLevel::Fast, TaskLevel::Advanced];

    pub fn label(self) -> &'static str {
        match self {
            Self::Fast => "对话",
            Self::Advanced => "后台抽取",
        }
    }

    pub fn level_name(self) -> &'static str {
        match self {
            Self::Fast => "Level 1 · Fast",
            Self::Advanced => "Level 2 · Advanced",
        }
    }
}

/// 哪个动作走哪一档。写成函数而不是在 5 个动作点里硬编码，才能被测试。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LlmAction {
    Ask,
    Scan,
    Deepen,
    Plan,
    DeepCurate,
}

pub fn level_for(action: LlmAction) -> TaskLevel {
    match action {
        LlmAction::Ask => TaskLevel::Fast,
        LlmAction::Scan | LlmAction::Deepen | LlmAction::Plan | LlmAction::DeepCurate => {
            TaskLevel::Advanced
        }
    }
}

/// 模型能力。用它来过滤可选模型：主模型必须 `chat`，翻译必须 `translation`。
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Capability {
    Chat,
    Reasoning,
    Translation,
    Embedding,
    Reranking,
}

impl Capability {
    pub const ALL: [Capability; 5] = [
        Capability::Chat,
        Capability::Reasoning,
        Capability::Translation,
        Capability::Embedding,
        Capability::Reranking,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Reasoning => "reasoning",
            Self::Translation => "translation",
            Self::Embedding => "embedding",
            Self::Reranking => "reranking",
        }
    }
}

/// 接口协议。本仓库只实现了 OpenAI 兼容；另外两个**能存不能用**，解析时明说。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Protocol {
    #[default]
    OpenAiCompatible,
    Anthropic,
    Custom,
}

impl Protocol {
    pub fn label(self) -> &'static str {
        match self {
            Self::OpenAiCompatible => "openai-compatible",
            Self::Anthropic => "anthropic",
            Self::Custom => "custom",
        }
    }

    pub fn implemented(self) -> bool {
        matches!(self, Self::OpenAiCompatible)
    }
}

fn default_true() -> bool {
    true
}

fn default_capabilities() -> Vec<Capability> {
    vec![Capability::Chat]
}

/// 一个服务端点。
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Provider {
    pub id: String,
    /// v2 把这叫 `label`：`alias` 让老文件照常能读。
    #[serde(alias = "label")]
    pub name: String,
    #[serde(default)]
    pub protocol: Protocol,
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

/// 手写 `Debug` 脱敏：派生版会把 key 打进日志、panic 信息与测试失败输出。
impl std::fmt::Debug for Provider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Provider")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("protocol", &self.protocol)
            .field("base_url", &self.base_url)
            .field("api_key", &mask(&self.api_key))
            .field("enabled", &self.enabled)
            .finish()
    }
}

impl Provider {
    pub fn new(name: &str, base_url: &str, api_key: &str) -> Self {
        Self {
            id: ueberneon_storage::Store::next_id("p"),
            name: name.to_string(),
            protocol: Protocol::OpenAiCompatible,
            base_url: base_url.to_string(),
            api_key: api_key.to_string(),
            enabled: true,
        }
    }

    /// 有 key 才算「已配置」——界面上的状态徽标就看它。
    pub fn configured(&self) -> bool {
        !self.api_key.trim().is_empty()
    }
}

/// 一个模型。属于某个 provider，名字要跟服务端 `model` 参数一致。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Model {
    pub id: String,
    pub provider: String,
    pub api_name: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default = "default_capabilities")]
    pub capabilities: Vec<Capability>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl Model {
    pub fn new(provider: &str, api_name: &str, capabilities: Vec<Capability>) -> Self {
        Self {
            id: ueberneon_storage::Store::next_id("m"),
            provider: provider.to_string(),
            api_name: api_name.to_string(),
            display_name: api_name.to_string(),
            capabilities,
            enabled: true,
        }
    }

    pub fn has(&self, capability: Capability) -> bool {
        self.capabilities.contains(&capability)
    }

    /// 界面上显示的名字：显示名优先，否则就是 API 名。
    pub fn label(&self) -> &str {
        if self.display_name.trim().is_empty() {
            &self.api_name
        } else {
            &self.display_name
        }
    }
}

/// 一档任务的路由：主模型 + 独立翻译模型 + 各自的开关。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct TaskRoute {
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub primary: Option<String>,
    pub translation: Option<String>,
    /// 默认 **false**：迁移过来的老配置不该因为有了翻译模型就开始烧 token。
    pub translation_enabled: bool,
}

impl Default for TaskRoute {
    /// 手动构造时也默认「启用」——与 serde 的 `default_true` 保持一致。
    /// 两处不一致的后果很隐蔽：草稿里新建的任务是停用态，保存会被 `validate` 拒掉。
    fn default() -> Self {
        Self::new_enabled()
    }
}

impl TaskRoute {
    pub fn new_enabled() -> Self {
        Self {
            enabled: true,
            primary: None,
            translation: None,
            translation_enabled: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct ModelSettings {
    pub providers: Vec<Provider>,
    pub models: Vec<Model>,
    pub tasks: BTreeMap<TaskLevel, TaskRoute>,
}

impl ModelSettings {
    pub fn provider(&self, id: &str) -> Option<&Provider> {
        self.providers.iter().find(|p| p.id == id)
    }

    pub fn model(&self, id: &str) -> Option<&Model> {
        self.models.iter().find(|m| m.id == id)
    }
}

/// 一次读盘的结果。旧格式在读完的那一刻就已经是 v3——没有 `LegacyV1/V2` 分支。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsRead {
    Missing,
    Unreadable {
        path: PathBuf,
        error: String,
    },
    /// 能读、但字段不全（v1 缺 key 等）。带上已能解析出的草稿，界面继续补即可。
    Incomplete {
        path: PathBuf,
        fields: Vec<&'static str>,
        draft: Draft,
    },
    Loaded {
        path: PathBuf,
        settings: ModelSettings,
    },
}

/// 设置页草稿：可以处于「还没填完」的状态，只有 [`validate`] 通过才写成 [`ModelSettings`]。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub providers: Vec<Provider>,
    pub models: Vec<Model>,
    pub tasks: BTreeMap<TaskLevel, TaskRoute>,
    /// 正在编辑的 provider（id，不按下标：删除不错位）。从磁盘建草稿时取第一个。
    pub selected_provider: Option<String>,
    /// 正在编辑的任务级别。
    pub selected_task: TaskLevel,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            providers: Vec::new(),
            models: Vec::new(),
            tasks: BTreeMap::new(),
            selected_provider: None,
            selected_task: TaskLevel::Fast,
        }
    }
}

impl Draft {
    pub fn from_settings(settings: &ModelSettings) -> Self {
        Self {
            providers: settings.providers.clone(),
            models: settings.models.clone(),
            tasks: settings.tasks.clone(),
            selected_provider: settings.providers.first().map(|p| p.id.clone()),
            selected_task: TaskLevel::Fast,
        }
    }

    pub fn selected(&self) -> Option<&Provider> {
        self.selected_provider
            .as_deref()
            .and_then(|id| self.provider(id))
    }

    pub fn provider(&self, id: &str) -> Option<&Provider> {
        self.providers.iter().find(|p| p.id == id)
    }

    pub fn provider_mut(&mut self, id: &str) -> Option<&mut Provider> {
        self.providers.iter_mut().find(|p| p.id == id)
    }

    pub fn model(&self, id: &str) -> Option<&Model> {
        self.models.iter().find(|m| m.id == id)
    }

    pub fn model_mut(&mut self, id: &str) -> Option<&mut Model> {
        self.models.iter_mut().find(|m| m.id == id)
    }

    pub fn models_of<'a>(&'a self, provider: &'a str) -> impl Iterator<Item = &'a Model> + 'a {
        self.models.iter().filter(move |m| m.provider == provider)
    }

    /// 带某能力的、启用中的模型（界面过滤用）。
    pub fn models_with(&self, capability: Capability) -> Vec<&Model> {
        self.models
            .iter()
            .filter(|m| m.enabled && m.has(capability))
            .collect()
    }

    /// 某模型所属 provider 的名字（列表里显示 `OpenAI / gpt-4o-mini`）。
    pub fn provider_name_of(&self, model: &Model) -> String {
        self.provider(&model.provider)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "未知服务".to_string())
    }

    pub fn task(&self, level: TaskLevel) -> TaskRoute {
        self.tasks.get(&level).cloned().unwrap_or_default()
    }

    pub fn add_provider(&mut self) -> &mut Provider {
        let provider = Provider::new("新服务", DEFAULT_BASE_URL, "");
        self.selected_provider = Some(provider.id.clone());
        self.providers.push(provider);
        self.providers.last_mut().expect("刚推入")
    }

    /// 删 provider：连带删它的 models，并清掉指向这些 model 的任务引用。
    pub fn remove_provider(&mut self, id: &str) {
        let doomed: Vec<String> = self
            .models
            .iter()
            .filter(|m| m.provider == id)
            .map(|m| m.id.clone())
            .collect();
        self.providers.retain(|p| p.id != id);
        for model_id in &doomed {
            self.remove_model(model_id);
        }
        if self.selected_provider.as_deref() == Some(id) {
            self.selected_provider = self.providers.first().map(|p| p.id.clone());
        }
    }

    pub fn add_model(&mut self, provider: &str, api_name: &str) -> &mut Model {
        if let Some(ix) = self
            .models
            .iter()
            .position(|m| m.provider == provider && m.api_name == api_name)
        {
            return &mut self.models[ix];
        }
        let model = Model::new(provider, api_name, vec![Capability::Chat]);
        self.models.push(model);
        self.models.last_mut().expect("刚推入")
    }

    /// 删 model：主模型与翻译模型两个位置都要清掉。
    pub fn remove_model(&mut self, id: &str) {
        self.models.retain(|m| m.id != id);
        for task in self.tasks.values_mut() {
            if task.primary.as_deref() == Some(id) {
                task.primary = None;
            }
            if task.translation.as_deref() == Some(id) {
                task.translation = None;
                task.translation_enabled = false;
            }
        }
    }

    pub fn set_task(&mut self, level: TaskLevel, task: TaskRoute) {
        self.tasks.insert(level, task);
    }
}

/// 保存前的校验。拒掉的状态一律不落盘——文件存在即权威，写坏了等于把 env 也废掉。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectReason {
    NoProviders,
    NoEnabledTask,
    UnknownProvider,
    UnknownModel,
    CapabilityMismatch,
    UnsupportedProtocol,
    EmptyKey,
    EmptyModel,
    BadBaseUrl,
}

impl RejectReason {
    pub fn message(self) -> &'static str {
        match self {
            Self::NoProviders => "至少要有一个 provider（要彻底清空请用「清除全部配置」）",
            Self::NoEnabledTask => "至少给一档任务选好主模型；要彻底清空请用「清除全部配置」",
            Self::UnknownProvider => "某个模型指向的服务已不存在，请重新选一次",
            Self::UnknownModel => "任务指向的模型已不存在，请重新选一次",
            Self::CapabilityMismatch => {
                "所选的模型不具备该位置需要的能力（主模型要 chat，翻译要 translation）"
            }
            Self::UnsupportedProtocol => "该协议尚未实现，只能保存 openai-compatible 的服务",
            Self::EmptyKey => "API Key 不能为空（要停用它请关掉「启用」）",
            Self::EmptyModel => "模型名不能为空",
            Self::BadBaseUrl => "接口地址必须以 http:// 或 https:// 开头",
        }
    }
}

pub fn validate(draft: &Draft) -> Result<ModelSettings, RejectReason> {
    if draft.providers.is_empty() {
        return Err(RejectReason::NoProviders);
    }

    // provider：启用的必须能用；协议必须已实现。
    for provider in &draft.providers {
        if !provider.enabled {
            continue;
        }
        if !provider.protocol.implemented() {
            return Err(RejectReason::UnsupportedProtocol);
        }
        if normalize_base_url(&provider.base_url).is_none() {
            return Err(RejectReason::BadBaseUrl);
        }
        if !provider.configured() {
            return Err(RejectReason::EmptyKey);
        }
    }

    // model：启用的必须挂在存在的 provider 上，名字不能空。
    for model in &draft.models {
        if !model.enabled {
            continue;
        }
        if model.api_name.trim().is_empty() {
            return Err(RejectReason::EmptyModel);
        }
        if draft.provider(&model.provider).is_none() {
            return Err(RejectReason::UnknownProvider);
        }
    }

    // task：至少一档启用且配好主模型。
    let mut any_task = false;
    for (level, task) in &draft.tasks {
        if !task.enabled {
            continue;
        }
        let Some(primary) = task.primary.as_deref() else {
            continue;
        };
        let Some(model) = draft.model(primary) else {
            return Err(RejectReason::UnknownModel);
        };
        if !model.has(Capability::Chat) {
            return Err(RejectReason::CapabilityMismatch);
        }
        if let Some(translation) = task.translation.as_deref() {
            let Some(model) = draft.model(translation) else {
                return Err(RejectReason::UnknownModel);
            };
            if task.translation_enabled && !model.has(Capability::Translation) {
                return Err(RejectReason::CapabilityMismatch);
            }
        } else if task.translation_enabled {
            return Err(RejectReason::CapabilityMismatch);
        }
        any_task = true;
        let _ = level;
    }
    if !any_task {
        return Err(RejectReason::NoEnabledTask);
    }

    // 落盘前把 base_url 规范化、去掉多余空白：文件是权威，写进去的应当是规范值。
    let providers = draft
        .providers
        .iter()
        .map(|provider| Provider {
            base_url: normalize_base_url(&provider.base_url)
                .unwrap_or_else(|| provider.base_url.trim().to_string()),
            api_key: provider.api_key.trim().to_string(),
            name: provider.name.trim().to_string(),
            ..provider.clone()
        })
        .collect();

    Ok(ModelSettings {
        providers,
        models: draft.models.clone(),
        tasks: draft.tasks.clone(),
    })
}

/// 保存成功后要提醒什么：文件存在即权威，所以某档没配就等于它原来那份 env 兜底没了。
pub fn saved_notice(settings: &ModelSettings, env: &EnvView) -> Option<String> {
    if env.set_var_names().is_empty() {
        return None;
    }
    let missing: Vec<&str> = TaskLevel::ALL
        .iter()
        .filter(|level| !settings.tasks.get(level).is_some_and(|t| t.enabled))
        .map(|level| level.label())
        .collect();
    (!missing.is_empty()).then(|| {
        format!(
            "已保存；{}未启用，之前的环境变量不再生效",
            missing.join("、")
        )
    })
}

/// 保存结果：要么被校验拒绝（没写盘），要么写盘成功。
#[derive(Debug)]
pub enum SaveFailure {
    Rejected(RejectReason),
    Write(WriteError),
}

impl SaveFailure {
    pub fn message(&self) -> String {
        match self {
            Self::Rejected(reason) => reason.message().to_string(),
            Self::Write(error) => error.message(),
        }
    }
}

pub fn save_draft(path: &Path, draft: &Draft) -> Result<ModelSettings, SaveFailure> {
    let settings = validate(draft).map_err(SaveFailure::Rejected)?;
    let body = serde_json::to_string_pretty(&settings)
        .map_err(|e| SaveFailure::Write(WriteError::at("保存", path, e)))?;
    write_atomic(path, &body).map_err(SaveFailure::Write)?;
    Ok(settings)
}

pub fn save_draft_current(draft: &Draft) -> Result<ModelSettings, SaveFailure> {
    let path = default_path(home_dir().as_deref())
        .map_err(|p| SaveFailure::Write(WriteError::without_path("保存", p.short())))?;
    save_draft(&path, draft)
}

// ── 读盘与迁移 ─────────────────────────────────────────────────────────────

/// v2 的 route：`{provider, model}`。v3 里没有这个形状，只用于迁移。
#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(default)]
struct V2Route {
    provider: String,
    model: String,
}

/// 三种历史形状共用一个宽松 DTO：**判别靠「哪些键存在」**，而不是靠猜字段。
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
struct SettingsDto {
    // v3
    models: Option<Vec<Model>>,
    tasks: Option<BTreeMap<String, TaskRoute>>,
    // v2 + v3 共用（v2 的 provider 用 `label`，靠别名兼容）
    providers: Option<Vec<Provider>>,
    routes: Option<BTreeMap<String, V2Route>>,
    // v1
    base_url: Option<String>,
    model: Option<String>,
    api_key: Option<String>,
}

pub fn read_settings(path: &Path) -> SettingsRead {
    let raw = match std::fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return SettingsRead::Missing,
        Err(e) => {
            return SettingsRead::Unreadable {
                path: path.to_path_buf(),
                error: e.to_string(),
            };
        }
    };
    let dto: SettingsDto = match serde_json::from_str(&raw) {
        Ok(dto) => dto,
        Err(e) => {
            return SettingsRead::Unreadable {
                path: path.to_path_buf(),
                error: e.to_string(),
            };
        }
    };

    // 判别顺序不能反：v3 文件里也有 `providers`，先看它会把刚保存的 v3 当成 v2 读，
    // `models`/`tasks` 被静默丢弃，两档变 Unrouted，再保存一次就真写没了。
    if dto.models.is_some() || dto.tasks.is_some() {
        let mut tasks = BTreeMap::new();
        for (key, task) in dto.tasks.unwrap_or_default() {
            match key.as_str() {
                "fast" => tasks.insert(TaskLevel::Fast, task),
                "advanced" => tasks.insert(TaskLevel::Advanced, task),
                _ => None,
            };
        }
        return SettingsRead::Loaded {
            path: path.to_path_buf(),
            settings: ModelSettings {
                providers: dto.providers.unwrap_or_default(),
                models: dto.models.unwrap_or_default(),
                tasks,
            },
        };
    }

    if dto.providers.is_some() || dto.routes.is_some() {
        return migrate_v2(
            path,
            dto.providers.unwrap_or_default(),
            dto.routes.unwrap_or_default(),
        );
    }

    migrate_v1(
        path,
        ConfigParts {
            base_url: dto.base_url,
            model: dto.model,
            api_key: dto.api_key,
        },
    )
}

/// v2（`providers[]` + `routes{chat,extract}`）→ v3：每个 route 的模型建一张卡片。
fn migrate_v2(
    path: &Path,
    providers: Vec<Provider>,
    routes: BTreeMap<String, V2Route>,
) -> SettingsRead {
    if providers.is_empty() {
        // 空壳文件等同于「没有配置」：回落 env，别让一份空文件把 env 废掉。
        return SettingsRead::Loaded {
            path: path.to_path_buf(),
            settings: ModelSettings::default(),
        };
    }

    let mut draft = Draft {
        providers: providers.clone(),
        models: Vec::new(),
        tasks: BTreeMap::new(),
        selected_provider: providers.first().map(|p| p.id.clone()),
        selected_task: TaskLevel::Fast,
    };

    let model_for = |draft: &mut Draft, route: &V2Route| -> Option<String> {
        if route.provider.trim().is_empty() || route.model.trim().is_empty() {
            return None;
        }
        Some(
            draft
                .add_model(&route.provider, route.model.trim())
                .id
                .clone(),
        )
    };

    for (key, route) in routes.iter() {
        let model_id = model_for(&mut draft, route);
        let level = match key.as_str() {
            "chat" => TaskLevel::Fast,
            "extract" => TaskLevel::Advanced,
            _ => continue,
        };
        let mut task = TaskRoute::new_enabled();
        task.primary = model_id;
        draft.tasks.insert(level, task);
    }

    SettingsRead::Loaded {
        path: path.to_path_buf(),
        settings: ModelSettings {
            providers: draft.providers,
            models: draft.models,
            tasks: draft.tasks,
        },
    }
}

/// v1（扁平 `base_url`/`model`/`api_key`）→ v3。
///
/// 缺字段时**不造 model 卡片**（`api_name` 为空的模型是脏数据），但仍然造一个待补全的
/// provider，界面能继续补；解析侧照旧报 `Incomplete{fields}`。
fn migrate_v1(path: &Path, parts: ConfigParts) -> SettingsRead {
    let missing = parts.missing();
    let base_url = parts.base_url.clone().unwrap_or_default();
    let api_key = parts.api_key.clone().unwrap_or_default();

    let mut draft = Draft::default();
    if !base_url.is_empty() || !api_key.is_empty() {
        let name = host_of(&base_url);
        let provider = Provider::new(
            if name.is_empty() { "默认" } else { &name },
            &base_url,
            &api_key,
        );
        draft.selected_provider = Some(provider.id.clone());
        draft.providers.push(provider.clone());

        if let Some(api_name) = parts.model.clone().filter(|m| !m.trim().is_empty()) {
            let model = draft.add_model(&provider.id, &api_name);
            // 老配置只有一个模型，聊天与翻译都用它：能力给全一点，翻译动作才开箱可用。
            model.capabilities = vec![Capability::Chat, Capability::Translation];
            let model_id = model.id.clone();
            for level in TaskLevel::ALL {
                let mut task = TaskRoute::new_enabled();
                task.primary = Some(model_id.clone());
                task.translation = Some(model_id.clone());
                task.translation_enabled = true;
                draft.tasks.insert(level, task);
            }
        }
    }

    if !missing.is_empty() {
        return SettingsRead::Incomplete {
            path: path.to_path_buf(),
            fields: missing,
            draft,
        };
    }

    SettingsRead::Loaded {
        path: path.to_path_buf(),
        settings: ModelSettings {
            providers: draft.providers,
            models: draft.models,
            tasks: draft.tasks,
        },
    }
}

/// 一次读盘的全部结果：草稿 + 两档的解析结果。
pub struct Loaded {
    pub draft: Draft,
    pub fast: Resolution,
    pub advanced: Resolution,
    pub read: SettingsRead,
}

pub fn load_at(path: Option<&Path>) -> Loaded {
    let read = match path {
        Some(path) => read_settings(path),
        None => match default_path(home_dir().as_deref()) {
            Ok(path) => read_settings(&path),
            Err(problem) => SettingsRead::Unreadable {
                path: PathBuf::new(),
                error: problem.short(),
            },
        },
    };
    let env = EnvView::from_process();
    let fast = resolve_task(&read, TaskLevel::Fast, &env);
    let advanced = resolve_task(&read, TaskLevel::Advanced, &env);
    Loaded {
        draft: Draft::from_read(&read),
        fast,
        advanced,
        read,
    }
}

impl Draft {
    /// 从读盘结果建草稿：`Incomplete` 带着已解析出的半成品，别让用户重打一遍。
    pub fn from_read(read: &SettingsRead) -> Self {
        match read {
            SettingsRead::Missing | SettingsRead::Unreadable { .. } => Self::default(),
            SettingsRead::Incomplete { draft, .. } => draft.clone(),
            SettingsRead::Loaded { settings, .. } => Self::from_settings(settings),
        }
    }
}

// ── 解析 ───────────────────────────────────────────────────────────────────

/// 某档任务当前用哪套配置。
///
/// `ignored` 只有一条判据：**这次解析有没有回落到 env**。没有回落就说明 env 里
/// 被设置过的变量都没被采用，必须说出来。
pub fn resolve_task(read: &SettingsRead, level: TaskLevel, env: &EnvView) -> Resolution {
    let ignored_env = env.set_var_names();

    match read {
        SettingsRead::Missing => resolve_from_env(env),
        SettingsRead::Unreadable { path, error } => Resolution {
            config: None,
            source: ConfigSource::None,
            problem: Some(ConfigProblem::Unreadable {
                path: path.clone(),
                error: error.clone(),
            }),
            ignored: ignored_env,
        },
        SettingsRead::Incomplete { path, fields, .. } => Resolution {
            config: None,
            source: ConfigSource::None,
            problem: Some(ConfigProblem::Incomplete {
                path: path.clone(),
                fields: fields.clone(),
            }),
            ignored: ignored_env,
        },
        SettingsRead::Loaded { path, settings } => {
            if settings.providers.is_empty() {
                return resolve_from_env(env);
            }
            let Some(task) = settings.tasks.get(&level) else {
                return Resolution {
                    config: None,
                    source: ConfigSource::None,
                    problem: Some(ConfigProblem::Unrouted { level }),
                    ignored: ignored_env,
                };
            };
            if !task.enabled {
                return Resolution {
                    config: None,
                    source: ConfigSource::None,
                    problem: Some(ConfigProblem::TaskDisabled { level }),
                    ignored: ignored_env,
                };
            }
            let Some(model_id) = task.primary.as_deref() else {
                return Resolution {
                    config: None,
                    source: ConfigSource::None,
                    problem: Some(ConfigProblem::Unrouted { level }),
                    ignored: ignored_env,
                };
            };
            resolve_model(
                path,
                settings,
                level,
                model_id,
                Capability::Chat,
                ignored_env,
            )
        }
    }
}

/// 翻译用哪套配置：`fast` 的翻译模型优先，缺则退 `advanced` 的。
pub fn resolve_translation(read: &SettingsRead, env: &EnvView) -> Resolution {
    let ignored_env = env.set_var_names();

    let SettingsRead::Loaded { path, settings } = read else {
        // 文件缺失/坏/不完整时，翻译没有 env 兜底（env 里没有「翻译模型」这种东西）。
        return match read {
            SettingsRead::Missing => Resolution {
                config: None,
                source: ConfigSource::None,
                problem: Some(ConfigProblem::NoTranslationModel),
                ignored: Vec::new(),
            },
            SettingsRead::Unreadable { path, error } => Resolution {
                config: None,
                source: ConfigSource::None,
                problem: Some(ConfigProblem::Unreadable {
                    path: path.clone(),
                    error: error.clone(),
                }),
                ignored: ignored_env,
            },
            SettingsRead::Incomplete { path, fields, .. } => Resolution {
                config: None,
                source: ConfigSource::None,
                problem: Some(ConfigProblem::Incomplete {
                    path: path.clone(),
                    fields: fields.clone(),
                }),
                ignored: ignored_env,
            },
            SettingsRead::Loaded { .. } => unreachable!("上面已经匹配过"),
        };
    };

    if settings.providers.is_empty() {
        return Resolution {
            config: None,
            source: ConfigSource::None,
            problem: Some(ConfigProblem::NoTranslationModel),
            ignored: Vec::new(),
        };
    }

    for level in TaskLevel::ALL {
        let Some(task) = settings.tasks.get(&level) else {
            continue;
        };
        if !task.enabled || !task.translation_enabled {
            continue;
        }
        let Some(model_id) = task.translation.as_deref() else {
            continue;
        };
        let resolution = resolve_model(
            path,
            settings,
            level,
            model_id,
            Capability::Translation,
            ignored_env.clone(),
        );
        if resolution.config.is_some() {
            return resolution;
        }
    }

    Resolution {
        config: None,
        source: ConfigSource::None,
        problem: Some(ConfigProblem::NoTranslationModel),
        ignored: ignored_env,
    }
}

/// 把「某档任务指向某个模型」解析成一套可用配置。
fn resolve_model(
    path: &Path,
    settings: &ModelSettings,
    level: TaskLevel,
    model_id: &str,
    need: Capability,
    ignored: Vec<&'static str>,
) -> Resolution {
    let Some(model) = settings.model(model_id) else {
        return Resolution {
            config: None,
            source: ConfigSource::None,
            problem: Some(ConfigProblem::UnknownModel {
                level,
                id: model_id.to_string(),
            }),
            ignored,
        };
    };
    let Some(provider) = settings.provider(&model.provider) else {
        return Resolution {
            config: None,
            source: ConfigSource::None,
            problem: Some(ConfigProblem::UnknownProvider {
                level,
                id: model.provider.clone(),
            }),
            ignored,
        };
    };
    let unusable = |why: &'static str| Resolution {
        config: None,
        source: ConfigSource::None,
        problem: Some(ConfigProblem::ProviderUnusable {
            level,
            label: provider.name.clone(),
            why,
        }),
        ignored: ignored.clone(),
    };
    if !provider.enabled {
        return unusable("已停用");
    }
    if !provider.protocol.implemented() {
        return unusable("该协议尚未实现");
    }
    if !provider.configured() {
        return unusable("缺少 API Key");
    }
    if !model.has(need) {
        return Resolution {
            config: None,
            source: ConfigSource::None,
            problem: Some(ConfigProblem::CapabilityMismatch {
                level,
                model: model.api_name.clone(),
                need: need.label(),
            }),
            ignored,
        };
    }
    match normalize_base_url(&provider.base_url) {
        Some(base_url) => Resolution {
            config: Some(LlmConfig {
                base_url,
                model: model.api_name.clone(),
                api_key: provider.api_key.clone(),
            }),
            source: ConfigSource::File(path.to_path_buf()),
            problem: None,
            ignored,
        },
        None => Resolution {
            config: None,
            source: ConfigSource::None,
            problem: Some(ConfigProblem::BadBaseUrl {
                value: provider.base_url.clone(),
                from: BadUrlFrom::File(path.to_path_buf()),
            }),
            ignored,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs<'a>(items: &'a [(&'a str, &'a str)]) -> Vec<(&'a str, String)> {
        items.iter().map(|(k, v)| (*k, v.to_string())).collect()
    }

    fn env_with_key() -> EnvView {
        EnvView::from_pairs(&pairs(&[(ENV_API_KEY, "sk-env-123456")]))
    }

    fn config() -> LlmConfig {
        LlmConfig {
            base_url: "https://api.example.com/v1".to_string(),
            model: "qwen-max".to_string(),
            api_key: "sk-file-abcdef".to_string(),
        }
    }

    fn write(path: &Path, body: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }

    fn temp_path(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ueberneon-model-{label}-{}",
            ueberneon_storage::Store::next_id("t")
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("llm.json")
    }

    /// 两份服务 + 一个模型各自归属，两档指向不同服务。
    fn two_services() -> Draft {
        let mut openai = Provider::new("OpenAI", "https://api.openai.com/v1", "sk-openai-123456");
        openai.id = "p-openai".into();
        let mut bailian = Provider::new(
            "百炼",
            "https://dashscope.example.com/v1",
            "sk-bailian-1234",
        );
        bailian.id = "p-bailian".into();

        let mut draft = Draft {
            providers: vec![openai, bailian],
            ..Default::default()
        };
        let chat = draft.add_model("p-openai", "gpt-4o-mini");
        chat.id = "m-chat".into();
        chat.capabilities = vec![Capability::Chat, Capability::Translation];
        let extract = draft.add_model("p-bailian", "qwen-max");
        extract.id = "m-extract".into();
        extract.capabilities = vec![Capability::Chat];

        let mut fast = TaskRoute::new_enabled();
        fast.primary = Some("m-chat".into());
        fast.translation = Some("m-chat".into());
        fast.translation_enabled = true;
        draft.set_task(TaskLevel::Fast, fast);

        let mut advanced = TaskRoute::new_enabled();
        advanced.primary = Some("m-extract".into());
        draft.set_task(TaskLevel::Advanced, advanced);
        draft.selected_provider = Some("p-openai".into());
        draft
    }

    // ── env 兜底（搬家不回归）──

    #[test]
    fn env_only_matches_today() {
        let r = resolve_task(&SettingsRead::Missing, TaskLevel::Fast, &env_with_key());
        let cfg = r.config.unwrap();
        assert_eq!(cfg.base_url, DEFAULT_BASE_URL);
        assert_eq!(cfg.model, DEFAULT_MODEL);
        assert_eq!(r.source, ConfigSource::Env(KeyOrigin::UeberneonEnv));

        let openai = EnvView::from_pairs(&pairs(&[(ENV_OPENAI_KEY, "sk-openai-1234")]));
        let r = resolve_task(&SettingsRead::Missing, TaskLevel::Advanced, &openai);
        assert_eq!(r.source, ConfigSource::Env(KeyOrigin::OpenAiEnv));

        let custom = EnvView::from_pairs(&pairs(&[
            (ENV_API_KEY, "sk-test-123456"),
            (ENV_BASE_URL, "http://127.0.0.1:8000/v1/"),
            (ENV_MODEL, "qwen-max"),
        ]));
        let cfg = resolve_task(&SettingsRead::Missing, TaskLevel::Fast, &custom)
            .config
            .unwrap();
        assert_eq!(cfg.base_url, "http://127.0.0.1:8000/v1");
        assert_eq!(cfg.model, "qwen-max");
    }

    #[test]
    fn unset_environment_is_unconfigured_not_an_error() {
        let r = resolve_task(&SettingsRead::Missing, TaskLevel::Fast, &EnvView::default());
        assert!(r.config.is_none());
        assert!(r.problem.is_none());
        assert_eq!(r.describe(), "未配置模型 · 见设置 → 模型");
    }

    #[test]
    fn bad_env_base_url_is_a_problem_from_the_env() {
        let env = EnvView::from_pairs(&pairs(&[
            (ENV_API_KEY, "sk-test-123456"),
            (ENV_BASE_URL, "api.example.com"),
        ]));
        let r = resolve_task(&SettingsRead::Missing, TaskLevel::Fast, &env);
        assert!(matches!(
            r.problem,
            Some(ConfigProblem::BadBaseUrl {
                from: BadUrlFrom::Env(ENV_BASE_URL),
                ..
            })
        ));
    }

    #[test]
    fn describe_names_the_env_variable() {
        let env = EnvView::from_pairs(&pairs(&[(ENV_OPENAI_KEY, "sk-openai-1234")]));
        let r = resolve_task(&SettingsRead::Missing, TaskLevel::Fast, &env);
        assert_eq!(r.source, ConfigSource::Env(KeyOrigin::OpenAiEnv));
        let line = r.describe();
        assert!(!line.contains("sk-openai"), "{line}");
        assert!(line.contains("环境变量"), "{line}");
    }

    // ── 迁移 ──

    #[test]
    fn v1_migrates_to_provider_model_and_both_tasks() {
        let path = temp_path("v1");
        write(
            &path,
            r#"{"base_url":"https://api.openai.com/v1","model":"gpt-4o-mini","api_key":"sk-flat-123456"}"#,
        );

        let read = read_settings(&path);
        let SettingsRead::Loaded { settings, .. } = &read else {
            panic!("v1 应当直接迁移成 v3，得到 {read:?}");
        };
        assert_eq!(settings.providers.len(), 1);
        assert_eq!(settings.models.len(), 1);
        assert_eq!(settings.models[0].api_name, "gpt-4o-mini");
        assert!(settings.models[0].has(Capability::Translation));

        for level in TaskLevel::ALL {
            let r = resolve_task(&read, level, &EnvView::default());
            assert_eq!(r.config.unwrap().model, "gpt-4o-mini");
        }
        // 翻译也开箱可用（老配置只有一个模型，两处都指向它）。
        assert!(
            resolve_translation(&read, &EnvView::default())
                .config
                .is_some()
        );
    }

    #[test]
    fn v2_migrates_routes_to_models_and_tasks() {
        let path = temp_path("v2");
        write(
            &path,
            r#"{"providers":[
                 {"id":"p1","label":"DeepSeek","base_url":"https://api.deepseek.com/v1","api_key":"sk-ds-123456"},
                 {"id":"p2","label":"OpenAI","base_url":"https://api.openai.com/v1","api_key":"sk-oa-123456"}],
               "routes":{
                 "chat":{"provider":"p1","model":"deepseek-chat"},
                 "extract":{"provider":"p2","model":"gpt-4o-mini"}}}"#,
        );

        let read = read_settings(&path);
        let SettingsRead::Loaded { settings, .. } = &read else {
            panic!("v2 应当迁移成 v3，得到 {read:?}");
        };
        assert_eq!(settings.providers.len(), 2);
        assert_eq!(
            settings.providers[0].name, "DeepSeek",
            "v2 的 label 要读进 name"
        );
        assert_eq!(settings.models.len(), 2);
        assert_eq!(settings.models[0].api_name, "deepseek-chat");
        assert!(
            settings.tasks[&TaskLevel::Fast]
                .primary
                .as_deref()
                .is_some()
        );

        let fast = resolve_task(&read, TaskLevel::Fast, &EnvView::default())
            .config
            .unwrap();
        assert_eq!(fast.model, "deepseek-chat");
        let advanced = resolve_task(&read, TaskLevel::Advanced, &EnvView::default())
            .config
            .unwrap();
        assert_eq!(advanced.model, "gpt-4o-mini");
        // 迁移出来的配置不带翻译模型：不该因为有了这个功能就开始烧 token。
        assert!(matches!(
            resolve_translation(&read, &EnvView::default()).problem,
            Some(ConfigProblem::NoTranslationModel)
        ));
    }

    #[test]
    fn saved_v3_file_is_not_read_as_v2() {
        let path = temp_path("v3-roundtrip");
        save_draft(&path, &two_services()).unwrap();
        let read = read_settings(&path);
        let SettingsRead::Loaded { settings, .. } = &read else {
            panic!("刚保存的 v3 不能被读成 v2");
        };
        assert_eq!(settings.models.len(), 2);
        assert_eq!(settings.tasks.len(), 2);
        assert!(
            resolve_task(&read, TaskLevel::Fast, &EnvView::default())
                .config
                .is_some()
        );
    }

    #[test]
    fn empty_v2_file_falls_back_to_environment() {
        let path = temp_path("empty-v2");
        write(&path, r#"{"providers":[],"routes":{}}"#);
        let r = resolve_task(&read_settings(&path), TaskLevel::Fast, &env_with_key());
        assert!(r.config.is_some(), "空壳文件不能把 env 废掉");
        assert_eq!(r.source, ConfigSource::Env(KeyOrigin::UeberneonEnv));
    }

    #[test]
    fn incomplete_v1_file_reports_all_missing_fields_and_keeps_a_draft() {
        let path = temp_path("v1-incomplete");
        write(&path, r#"{"base_url":"https://api.example.com/v1"}"#);

        let read = read_settings(&path);
        match &read {
            SettingsRead::Incomplete { fields, draft, .. } => {
                assert_eq!(fields, &vec!["model", "api_key"], "一次报全");
                assert_eq!(draft.providers.len(), 1, "半成品 provider 也要能带出来");
                assert_eq!(draft.providers[0].base_url, "https://api.example.com/v1");
            }
            other => panic!("expected Incomplete, got {other:?}"),
        }

        let r = resolve_task(&read, TaskLevel::Fast, &EnvView::default());
        assert!(matches!(r.problem, Some(ConfigProblem::Incomplete { .. })));
        assert!(r.config.is_none());
    }

    #[test]
    fn corrupt_file_is_reported_and_does_not_fall_back_to_env() {
        let path = temp_path("corrupt");
        write(&path, r#"{"providers": 1}"#);
        let r = resolve_task(&read_settings(&path), TaskLevel::Fast, &env_with_key());
        assert!(r.config.is_none(), "坏文件不能悄悄回退到 env");
        assert!(matches!(r.problem, Some(ConfigProblem::Unreadable { .. })));
        assert!(r.describe().contains("已忽略环境变量"), "{}", r.describe());
    }

    // ── 解析与失败语义 ──

    #[test]
    fn tasks_resolve_independently() {
        let path = temp_path("tasks");
        save_draft(&path, &two_services()).unwrap();
        let read = read_settings(&path);

        let fast = resolve_task(&read, TaskLevel::Fast, &EnvView::default())
            .config
            .unwrap();
        assert_eq!(fast.model, "gpt-4o-mini");
        assert_eq!(fast.api_key, "sk-openai-123456");

        let advanced = resolve_task(&read, TaskLevel::Advanced, &EnvView::default())
            .config
            .unwrap();
        assert_eq!(advanced.model, "qwen-max");
        assert_eq!(advanced.api_key, "sk-bailian-1234");
    }

    #[test]
    fn level_for_action_maps_each_workflow() {
        assert_eq!(level_for(LlmAction::Ask), TaskLevel::Fast);
        for action in [
            LlmAction::Scan,
            LlmAction::Deepen,
            LlmAction::Plan,
            LlmAction::DeepCurate,
        ] {
            assert_eq!(level_for(action), TaskLevel::Advanced);
        }
    }

    #[test]
    fn disabled_task_is_reported_not_routed() {
        let path = temp_path("disabled");
        let mut draft = two_services();
        let mut task = draft.task(TaskLevel::Advanced);
        task.enabled = false;
        draft.set_task(TaskLevel::Advanced, task);
        save_draft(&path, &draft).unwrap();

        let read = read_settings(&path);
        assert!(matches!(
            resolve_task(&read, TaskLevel::Advanced, &EnvView::default()).problem,
            Some(ConfigProblem::TaskDisabled {
                level: TaskLevel::Advanced
            })
        ));
        // 另一档不受影响。
        assert!(
            resolve_task(&read, TaskLevel::Fast, &EnvView::default())
                .config
                .is_some()
        );
    }

    #[test]
    fn missing_primary_is_not_filled_from_the_other_task() {
        let path = temp_path("unrouted");
        let mut draft = two_services();
        let mut fast = draft.task(TaskLevel::Fast);
        fast.primary = None;
        draft.set_task(TaskLevel::Fast, fast);
        // 绕过 validate 手写：模拟手改文件。
        let body = serde_json::to_string_pretty(&ModelSettings {
            providers: draft.providers.clone(),
            models: draft.models.clone(),
            tasks: draft.tasks.clone(),
        })
        .unwrap();
        write(&path, &body);

        let read = read_settings(&path);
        assert!(matches!(
            resolve_task(&read, TaskLevel::Fast, &EnvView::default()).problem,
            Some(ConfigProblem::Unrouted {
                level: TaskLevel::Fast
            })
        ));
        assert!(
            resolve_task(&read, TaskLevel::Advanced, &EnvView::default())
                .config
                .is_some()
        );
    }

    #[test]
    fn unknown_model_or_provider_is_reported() {
        let path = temp_path("dangling");
        write(
            &path,
            r#"{"providers":[{"id":"p1","name":"X","base_url":"https://x.example/v1","api_key":"k"}],
               "models":[{"id":"m1","provider":"p-missing","api_name":"m"}],
               "tasks":{"fast":{"primary":"m1"}}}"#,
        );
        let read = read_settings(&path);
        assert!(matches!(
            resolve_task(&read, TaskLevel::Fast, &EnvView::default()).problem,
            Some(ConfigProblem::UnknownProvider { .. })
        ));

        write(
            &path,
            r#"{"providers":[{"id":"p1","name":"X","base_url":"https://x.example/v1","api_key":"k"}],
               "models":[],"tasks":{"fast":{"primary":"m-missing"}}}"#,
        );
        let read = read_settings(&path);
        assert!(matches!(
            resolve_task(&read, TaskLevel::Fast, &EnvView::default()).problem,
            Some(ConfigProblem::UnknownModel { .. })
        ));
    }

    #[test]
    fn provider_without_key_or_with_unimplemented_protocol_is_unusable() {
        let path = temp_path("unusable");
        let mut draft = two_services();
        draft.provider_mut("p-openai").unwrap().api_key = "  ".into();
        let body = serde_json::to_string_pretty(&ModelSettings {
            providers: draft.providers.clone(),
            models: draft.models.clone(),
            tasks: draft.tasks.clone(),
        })
        .unwrap();
        write(&path, &body);
        let read = read_settings(&path);
        assert!(matches!(
            resolve_task(&read, TaskLevel::Fast, &EnvView::default()).problem,
            Some(ConfigProblem::ProviderUnusable { why, .. }) if why == "缺少 API Key"
        ));

        let mut draft = two_services();
        draft.provider_mut("p-openai").unwrap().protocol = Protocol::Anthropic;
        let body = serde_json::to_string_pretty(&ModelSettings {
            providers: draft.providers.clone(),
            models: draft.models.clone(),
            tasks: draft.tasks.clone(),
        })
        .unwrap();
        write(&path, &body);
        assert!(matches!(
            resolve_task(&read_settings(&path), TaskLevel::Fast, &EnvView::default()).problem,
            Some(ConfigProblem::ProviderUnusable { why, .. }) if why == "该协议尚未实现"
        ));
    }

    #[test]
    fn capability_mismatch_is_reported() {
        let path = temp_path("capability");
        let mut draft = two_services();
        // 把 Advanced 的主模型换成一个不带 chat 的模型
        let model = draft.add_model("p-bailian", "embed-only");
        model.capabilities = vec![Capability::Embedding];
        let id = model.id.clone();
        let mut task = draft.task(TaskLevel::Advanced);
        task.primary = Some(id);
        draft.set_task(TaskLevel::Advanced, task);

        let body = serde_json::to_string_pretty(&ModelSettings {
            providers: draft.providers.clone(),
            models: draft.models.clone(),
            tasks: draft.tasks.clone(),
        })
        .unwrap();
        write(&path, &body);
        assert!(matches!(
            resolve_task(
                &read_settings(&path),
                TaskLevel::Advanced,
                &EnvView::default()
            )
            .problem,
            Some(ConfigProblem::CapabilityMismatch { need: "chat", .. })
        ));
    }

    #[test]
    fn translation_prefers_fast_then_falls_back_to_advanced() {
        let path = temp_path("translation");
        let mut draft = two_services();
        save_draft(&path, &draft).unwrap();
        let read = read_settings(&path);
        let first = resolve_translation(&read, &EnvView::default())
            .config
            .unwrap();
        assert_eq!(first.model, "gpt-4o-mini", "fast 的翻译模型优先");

        // 关掉 fast 的翻译 → 退到 advanced（它没配翻译模型 → 报未配置）
        let mut fast = draft.task(TaskLevel::Fast);
        fast.translation_enabled = false;
        draft.set_task(TaskLevel::Fast, fast);
        let mut advanced = draft.task(TaskLevel::Advanced);
        advanced.translation = Some("m-extract".into());
        advanced.translation_enabled = true;
        draft.set_task(TaskLevel::Advanced, advanced);
        draft
            .model_mut("m-extract")
            .unwrap()
            .capabilities
            .push(Capability::Translation);
        save_draft(&path, &draft).unwrap();

        let second = resolve_translation(&read_settings(&path), &EnvView::default())
            .config
            .unwrap();
        assert_eq!(second.model, "qwen-max", "退到 advanced 的翻译模型");
    }

    // ── 校验与级联 ──

    #[test]
    fn validate_rejects_empty_providers_and_unrouted_tasks() {
        let draft = Draft::default();
        assert_eq!(validate(&draft).unwrap_err(), RejectReason::NoProviders);

        let mut only_provider = Draft::default();
        only_provider.add_provider();
        only_provider.providers[0].api_key = "sk-123456".into();
        assert_eq!(
            validate(&only_provider).unwrap_err(),
            RejectReason::NoEnabledTask
        );

        let mut no_key = two_services();
        no_key.provider_mut("p-openai").unwrap().api_key = String::new();
        assert_eq!(validate(&no_key).unwrap_err(), RejectReason::EmptyKey);

        let mut bad_protocol = two_services();
        bad_protocol.provider_mut("p-openai").unwrap().protocol = Protocol::Custom;
        assert_eq!(
            validate(&bad_protocol).unwrap_err(),
            RejectReason::UnsupportedProtocol
        );
    }

    #[test]
    fn validate_allows_a_single_task_level() {
        let mut draft = two_services();
        let mut advanced = draft.task(TaskLevel::Advanced);
        advanced.enabled = false;
        draft.set_task(TaskLevel::Advanced, advanced);
        assert!(validate(&draft).is_ok(), "只配一档应当允许保存");
    }

    #[test]
    fn deleting_a_provider_cascades_models_and_task_refs() {
        let mut draft = two_services();
        draft.remove_provider("p-openai");

        assert_eq!(draft.models.len(), 1, "它的模型要一起删掉");
        assert_eq!(draft.models[0].api_name, "qwen-max");
        let fast = draft.task(TaskLevel::Fast);
        assert!(fast.primary.is_none(), "指向被删模型的引用要清掉");
        assert!(fast.translation.is_none());
        assert!(!fast.translation_enabled);
        // 另一档的引用原样保留。
        assert_eq!(
            draft.task(TaskLevel::Advanced).primary.as_deref(),
            Some("m-extract")
        );
        assert_eq!(draft.selected_provider.as_deref(), Some("p-bailian"));
    }

    #[test]
    fn deleting_a_model_clears_task_refs() {
        let mut draft = two_services();
        draft.remove_model("m-chat");
        let fast = draft.task(TaskLevel::Fast);
        assert!(fast.primary.is_none());
        assert!(fast.translation.is_none());
        assert_eq!(
            draft.task(TaskLevel::Advanced).primary.as_deref(),
            Some("m-extract")
        );
    }

    #[test]
    fn selected_is_first_provider_by_default_and_none_when_empty() {
        let settings = validate(&two_services()).unwrap();
        let draft = Draft::from_settings(&settings);
        assert_eq!(draft.selected_provider.as_deref(), Some("p-openai"));
        assert_eq!(draft.selected_task, TaskLevel::Fast);

        let empty = Draft::from_settings(&ModelSettings::default());
        assert!(empty.selected_provider.is_none());
        assert!(empty.selected().is_none());
    }

    #[test]
    fn ignored_env_vars_listed_for_every_task_when_the_file_wins() {
        let path = temp_path("ignored-v3");
        save_draft(&path, &two_services()).unwrap();
        let env = EnvView::from_pairs(&pairs(&[
            (ENV_API_KEY, "sk-env-123456"),
            (ENV_MODEL, "gpt-4o"),
        ]));
        for level in TaskLevel::ALL {
            let r = resolve_task(&read_settings(&path), level, &env);
            assert_eq!(r.ignored, vec![ENV_API_KEY, ENV_MODEL], "{level:?}");
        }
    }

    #[test]
    fn saved_notice_names_the_task_that_lost_its_env() {
        let env = env_with_key();
        let mut draft = two_services();
        assert!(saved_notice(&validate(&draft).unwrap(), &env).is_none());

        let mut advanced = draft.task(TaskLevel::Advanced);
        advanced.enabled = false;
        draft.set_task(TaskLevel::Advanced, advanced);
        let notice = saved_notice(&validate(&draft).unwrap(), &env).unwrap();
        assert!(notice.contains("后台抽取"), "{notice}");

        assert!(saved_notice(&validate(&two_services()).unwrap(), &EnvView::default()).is_none());
    }

    // ── 写盘与密钥 ──

    #[test]
    fn saving_draft_writes_v3_and_stays_0600() {
        let path = temp_path("v3-write");
        save_draft(&path, &two_services()).unwrap();
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains("\"models\""), "{raw}");
        assert!(raw.contains("\"tasks\""), "{raw}");
        assert!(raw.contains("\"fast\""), "{raw}");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn save_failure_leaves_the_original_intact_and_returns_write_error() {
        let path = temp_path("readonly");
        save_draft(&path, &two_services()).unwrap();
        let before = std::fs::read_to_string(&path).unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let dir = path.parent().unwrap();
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o500)).unwrap();
            let error = match save_draft(&path, &two_services()) {
                Err(SaveFailure::Write(error)) => error,
                other => panic!("expected Write failure, got {other:?}"),
            };
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap();
            assert!(error.message().contains("保存失败"), "{}", error.message());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        }
    }

    #[test]
    fn clear_returns_ok_and_read_becomes_missing() {
        let path = temp_path("clear");
        save_draft(&path, &two_services()).unwrap();
        clear(&path).unwrap();
        assert_eq!(read_settings(&path), SettingsRead::Missing);
        assert!(clear(&path).is_ok(), "文件不在也算清除成功");
    }

    #[test]
    fn debug_redacts_the_key() {
        let cfg = LlmConfig {
            api_key: "sk-secret-abcd1234".to_string(),
            ..config()
        };
        let debug = format!("{cfg:?}");
        assert!(!debug.contains("sk-secret-abcd1234"), "{debug}");
        assert!(debug.contains("sk-…1234"), "{debug}");
        assert_eq!(four_tail(&cfg.api_key).as_deref(), Some("1234"));

        let provider = Provider::new("OpenAI", DEFAULT_BASE_URL, "sk-secret-abcd1234");
        let debug = format!("{provider:?}");
        assert!(!debug.contains("sk-secret-abcd1234"), "{debug}");
        assert!(debug.contains("sk-…1234"), "{debug}");
    }

    #[test]
    fn default_path_refuses_without_home() {
        assert_eq!(default_path(None).unwrap_err(), ConfigProblem::NoHome);
        let home = Path::new("/home/someone");
        assert_eq!(
            default_path(Some(home)).unwrap(),
            home.join(".ueberneon").join("llm.json")
        );
    }

    #[test]
    fn base_url_is_trimmed_and_must_be_http() {
        assert_eq!(
            normalize_base_url(" https://api.example.com/v1/ ").as_deref(),
            Some("https://api.example.com/v1")
        );
        assert_eq!(normalize_base_url("api.example.com"), None);
        assert_eq!(normalize_base_url("https://"), None);
    }

    #[test]
    fn provider_form_keeps_the_stored_key_when_left_blank() {
        let stored = Provider::new("OpenAI", "https://api.openai.com/v1", "sk-stored-abcd");
        let form = FormValues {
            label: "  ".into(),
            base_url: " https://api.example.com/v1/ ".into(),
            model: String::new(),
            api_key: "   ".into(),
        };
        let merged = merge_provider_form(&form, &stored);
        assert_eq!(merged.api_key, "sk-stored-abcd", "留空 = 不修改");
        assert_eq!(merged.base_url, "https://api.example.com/v1");
        assert_eq!(merged.name, "OpenAI");
    }

    #[test]
    fn unknown_task_keys_are_ignored_not_fatal() {
        let path = temp_path("future-task");
        write(
            &path,
            r#"{"providers":[{"id":"p1","name":"X","base_url":"https://x.example/v1","api_key":"k"}],
                "models":[{"id":"m1","provider":"p1","api_name":"m"}],
                "tasks":{"fast":{"primary":"m1"},"translation-only":{"primary":"m1"}}}"#,
        );
        match read_settings(&path) {
            SettingsRead::Loaded { settings, .. } => {
                assert_eq!(settings.tasks.len(), 1, "未知任务键被忽略，文件仍可用");
                assert!(settings.tasks.contains_key(&TaskLevel::Fast));
            }
            other => panic!("expected Loaded, got {other:?}"),
        }
    }

    // ── 0 token 探测 / 模型列表 ──

    #[test]
    fn verify_step_returns_models_count_on_success() {
        assert_eq!(
            verify_step(Ok(vec!["a".into(), "b".into()])),
            VerifyStep::Done(VerifyReport::Models { count: 2 })
        );
    }

    #[test]
    fn verify_step_falls_back_only_for_404_405_501() {
        for status in [404u16, 405, 501] {
            assert_eq!(
                verify_step(Err(llm::ProviderError::HttpStatus {
                    status,
                    body: String::new()
                })),
                VerifyStep::FallbackToChat,
                "status {status}"
            );
        }
        for status in [400u16, 401, 403, 429, 500] {
            assert!(
                matches!(
                    verify_step(Err(llm::ProviderError::HttpStatus {
                        status,
                        body: String::new()
                    })),
                    VerifyStep::Fail(_)
                ),
                "status {status} 不该退化"
            );
        }
    }

    #[test]
    fn verify_step_reports_auth_failure_without_fallback() {
        match verify_step(Err(llm::ProviderError::HttpStatus {
            status: 401,
            body: "invalid api key".into(),
        })) {
            VerifyStep::Fail(message) => {
                assert!(message.contains("401"), "{message}");
                assert!(message.contains("invalid api key"), "{message}");
            }
            other => panic!("expected Fail, got {other:?}"),
        }
    }

    #[test]
    fn probe_request_asks_for_one_token_only() {
        let req = probe_request();
        assert_eq!(req.max_tokens, 1, "只剩退化路径用它，1 个 token 就够验鉴权");
        assert_eq!(req.messages.len(), 1);
        assert!(req.tools.is_empty());
    }

    fn chunks(
        items: Vec<Result<llm::Chunk, llm::ProviderError>>,
    ) -> impl futures::Stream<Item = Result<llm::Chunk, llm::ProviderError>> + Unpin {
        futures::stream::iter(items)
    }

    #[test]
    fn probe_text_returns_every_chunk() {
        let stream = chunks(vec![
            Ok(llm::Chunk::Text("Po".into())),
            Ok(llm::Chunk::Text("ng".into())),
        ]);
        let report = futures::executor::block_on(probe_text(stream)).unwrap();
        assert_eq!(report.text, "Pong");
    }

    #[test]
    fn probe_text_rejects_whitespace_only() {
        let stream = chunks(vec![Ok(llm::Chunk::Text("\n\n".into()))]);
        let err = futures::executor::block_on(probe_text(stream)).unwrap_err();
        assert!(err.contains("空白"), "{err}");
    }

    #[test]
    fn probe_text_reports_reasoning_only() {
        let stream = chunks(vec![Ok(llm::Chunk::Reasoning {
            text: "思考中…".into(),
            signature: None,
        })]);
        let err = futures::executor::block_on(probe_text(stream)).unwrap_err();
        assert!(err.contains("推理"), "{err}");
    }

    #[test]
    fn cap_models_keeps_fifty_and_reports_the_rest() {
        let many: Vec<String> = (0..63).map(|i| format!("m{i}")).collect();
        let (kept, dropped) = cap_models(many);
        assert_eq!(kept.len(), MODEL_LIST_CAP);
        assert_eq!(dropped, 13);
    }
}
