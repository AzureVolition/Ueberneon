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
    /// 文件里没给这个用途配模型。**不拿另一档顶替**：两档是独立承诺。
    Unrouted {
        purpose: Purpose,
    },
    /// route 指向的 provider 不在了（手改文件，或删 provider 时没级联）。
    UnknownProvider {
        purpose: Purpose,
        id: String,
    },
    /// provider 存在但用不了（缺 key 等）。
    ProviderUnusable {
        purpose: Purpose,
        label: String,
        why: &'static str,
    },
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
            Self::Unrouted { purpose } => {
                format!("{}未配置模型", purpose.label())
            }
            Self::UnknownProvider { purpose, id } => {
                format!("{}指向的 provider 已不存在（{id}）", purpose.label())
            }
            Self::ProviderUnusable {
                purpose,
                label,
                why,
            } => format!("{}：{}（{why}）", purpose.label(), label),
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
    let label = form.label.trim();
    let base_url = form.base_url.trim();
    let api_key = form.api_key.trim();
    Provider {
        id: stored.id.clone(),
        label: if label.is_empty() {
            stored.label.clone()
        } else {
            label.to_string()
        },
        base_url: if base_url.is_empty() {
            stored.base_url.clone()
        } else {
            // 合法就顺手规范化（去空白与结尾 `/`）；不合法先原样留着，
            // 让 `validate` 用同一条规则报错——两处判断不能各说各话。
            normalize_base_url(base_url).unwrap_or_else(|| base_url.to_string())
        },
        api_key: if api_key.is_empty() {
            stored.api_key.clone()
        } else {
            api_key.to_string()
        },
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

// ── v2：多 provider + 按用途选模型 ─────────────────────────────────────────
//
// 一个模型不够用：对话要快、后台抽取要稳，将来 PDF 翻译还要第三档。所以配置从
// 「一套 base_url/model/api_key」变成「一组 provider + 每个用途指向其中一个的某个模型」。
// 磁盘格式与迁移规则见 docs/changes/2026-11-12-llm-providers.md §3。

use std::collections::BTreeMap;

/// 模型用来干什么。不是 `Role`（那是 `llm::Role`：system/user/assistant/tool）。
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Purpose {
    /// 对话（ask）：要快、便宜。
    Chat,
    /// 后台抽取（扫描 / 深挖 / 计划）：要稳、上下文长。
    Extract,
}

impl Purpose {
    pub const ALL: [Purpose; 2] = [Purpose::Chat, Purpose::Extract];

    pub fn label(self) -> &'static str {
        match self {
            Self::Chat => "对话",
            Self::Extract => "后台抽取",
        }
    }
}

/// 一个可用的服务端点。
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Provider {
    pub id: String,
    pub label: String,
    pub base_url: String,
    pub api_key: String,
}

/// 手写 `Debug` 脱敏：派生版会把 key 打进日志、panic 信息与测试失败输出。
impl std::fmt::Debug for Provider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Provider")
            .field("id", &self.id)
            .field("label", &self.label)
            .field("base_url", &self.base_url)
            .field("api_key", &mask(&self.api_key))
            .finish()
    }
}

impl Provider {
    pub fn new(label: &str, base_url: &str, api_key: &str) -> Self {
        Self {
            id: ueberneon_storage::Store::next_id("p"),
            label: label.to_string(),
            base_url: base_url.to_string(),
            api_key: api_key.to_string(),
        }
    }
}

/// 某用途用哪个 provider 的哪个模型。`provider` 是 id，不是 label：改名不该断引用。
#[derive(Clone, Debug, PartialEq, Eq, Default, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub struct RouteRef {
    pub provider: String,
    pub model: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Default, serde::Serialize)]
pub struct ModelSettings {
    pub providers: Vec<Provider>,
    pub routes: BTreeMap<Purpose, RouteRef>,
}

impl ModelSettings {
    pub fn provider(&self, id: &str) -> Option<&Provider> {
        self.providers.iter().find(|p| p.id == id)
    }
}

/// 一次读盘的结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsRead {
    Missing,
    Unreadable {
        path: PathBuf,
        error: String,
    },
    /// 扁平旧格式（`base_url` / `model` / `api_key`）：还没能转成 [`ModelSettings`]。
    /// 单独一支是为了让「缺字段」继续报 `Incomplete{fields}`（一次报全），而不是丢掉信息。
    Legacy {
        path: PathBuf,
        parts: ConfigParts,
    },
    Loaded {
        path: PathBuf,
        settings: ModelSettings,
    },
}

/// 设置页草稿：可以处于「还没填完」的状态，只有 [`validate`] 通过才写成 [`ModelSettings`]。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Draft {
    pub providers: Vec<Provider>,
    pub routes: BTreeMap<Purpose, RouteRef>,
    /// 正在编辑的 provider，用 **id** 而不是下标：删一个不会让选中项错位。
    /// 从磁盘建草稿时取 providers 里的第一个；`None` = 没有可编辑的 provider。
    pub selected: Option<String>,
}

impl Draft {
    pub fn from_settings(settings: &ModelSettings) -> Self {
        Self {
            providers: settings.providers.clone(),
            routes: settings.routes.clone(),
            selected: settings.providers.first().map(|p| p.id.clone()),
        }
    }

    /// 从一次读盘结果建草稿：旧格式能补全就当作「一个 provider + 两档都指向它」。
    pub fn from_read(read: &SettingsRead) -> Self {
        match read {
            SettingsRead::Missing | SettingsRead::Unreadable { .. } => Self::default(),
            SettingsRead::Loaded { settings, .. } => Self::from_settings(settings),
            SettingsRead::Legacy { parts, .. } => {
                // 旧格式：只要填过任意一项就带出一个半成品 provider，用户补完即可保存。
                // （解析侧仍会报 `Incomplete`，这里的草稿只负责让表单有东西可改。）
                if parts.base_url.is_none() && parts.model.is_none() && parts.api_key.is_none() {
                    return Self::default();
                }
                let base_url = parts.base_url.clone().unwrap_or_default();
                let label = host_of(&base_url);
                let provider = Provider::new(
                    if label.is_empty() { "默认" } else { &label },
                    &base_url,
                    parts.api_key.as_deref().unwrap_or_default(),
                );
                let mut draft = Self {
                    providers: vec![provider.clone()],
                    routes: BTreeMap::new(),
                    selected: Some(provider.id.clone()),
                };
                if let Some(model) = parts.model.clone() {
                    for purpose in Purpose::ALL {
                        draft.set_route(purpose, &provider.id, &model);
                    }
                }
                draft
            }
        }
    }

    pub fn selected_provider(&self) -> Option<&Provider> {
        self.selected.as_deref().and_then(|id| self.provider(id))
    }

    pub fn provider(&self, id: &str) -> Option<&Provider> {
        self.providers.iter().find(|p| p.id == id)
    }

    pub fn provider_mut(&mut self, id: &str) -> Option<&mut Provider> {
        self.providers.iter_mut().find(|p| p.id == id)
    }

    /// 新增一个空 provider 并选中它。
    pub fn add_provider(&mut self) -> &mut Provider {
        let provider = Provider::new("新服务", DEFAULT_BASE_URL, "");
        self.selected = Some(provider.id.clone());
        self.providers.push(provider);
        self.providers.last_mut().expect("刚推入")
    }

    /// 删掉一个 provider，并**连带删掉指向它的 route**（否则解析会报悬空引用）。
    /// 另一个 provider 的 route 原样保留。
    pub fn remove_provider(&mut self, id: &str) {
        self.providers.retain(|p| p.id != id);
        self.routes.retain(|_, route| route.provider != id);
        if self.selected.as_deref() == Some(id) {
            self.selected = self.providers.first().map(|p| p.id.clone());
        }
    }

    pub fn set_route(&mut self, purpose: Purpose, provider: &str, model: &str) {
        self.routes.insert(
            purpose,
            RouteRef {
                provider: provider.to_string(),
                model: model.to_string(),
            },
        );
    }
}

/// 保存前的校验。拒掉的状态一律不落盘——文件存在即权威，写坏了等于把 env 也一起废掉。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectReason {
    NoProviders,
    NoRoutes,
    UnknownProvider,
    EmptyKey,
    EmptyModel,
    BadBaseUrl,
}

impl RejectReason {
    pub fn message(self) -> &'static str {
        match self {
            Self::NoProviders => "至少要有一个 provider（要彻底清空请用「清除全部配置」）",
            Self::NoRoutes => {
                "先给某一档选好模型（用途行），再保存；要彻底清空请用「清除全部配置」"
            }
            Self::UnknownProvider => "某个用途指向的 provider 已不存在，请重新选一次",
            Self::EmptyKey => "API Key 不能为空（要清空 provider 请用「删除」）",
            Self::EmptyModel => "模型名不能为空",
            Self::BadBaseUrl => "接口地址必须以 http:// 或 https:// 开头",
        }
    }
}

pub fn validate(draft: &Draft) -> Result<ModelSettings, RejectReason> {
    if draft.providers.is_empty() {
        return Err(RejectReason::NoProviders);
    }
    if draft.routes.is_empty() {
        return Err(RejectReason::NoRoutes);
    }
    for route in draft.routes.values() {
        let provider = draft
            .provider(&route.provider)
            .ok_or(RejectReason::UnknownProvider)?;
        if provider.api_key.trim().is_empty() {
            return Err(RejectReason::EmptyKey);
        }
        if normalize_base_url(&provider.base_url).is_none() {
            return Err(RejectReason::BadBaseUrl);
        }
        if route.model.trim().is_empty() {
            return Err(RejectReason::EmptyModel);
        }
    }
    // 落盘前把 base_url 规范化（去空白与结尾 `/`）：文件是权威，写进去的应当是
    // 一个规范值，而不是「用户怎么粘就怎么存」。没被引用的 provider 可能是半成品，
    // 规范化不了就原样留着，等它被引用时再由上面的校验挡下。
    let providers = draft
        .providers
        .iter()
        .map(|provider| Provider {
            base_url: normalize_base_url(&provider.base_url)
                .unwrap_or_else(|| provider.base_url.trim().to_string()),
            api_key: provider.api_key.trim().to_string(),
            label: provider.label.trim().to_string(),
            id: provider.id.clone(),
        })
        .collect();
    Ok(ModelSettings {
        providers,
        routes: draft.routes.clone(),
    })
}

/// 保存成功后要提醒什么：文件存在即权威，所以某个用途没配就等于它原来那份 env 兜底没了。
///
/// 按**实际缺失的档**生成文案（不是写死「后台抽取」），env 里本来什么都没有时不必提醒。
pub fn saved_notice(settings: &ModelSettings, env: &EnvView) -> Option<String> {
    if env.set_var_names().is_empty() {
        return None;
    }
    let missing: Vec<&str> = Purpose::ALL
        .iter()
        .filter(|purpose| !settings.routes.contains_key(purpose))
        .map(|purpose| purpose.label())
        .collect();
    (!missing.is_empty()).then(|| {
        format!(
            "已保存；{}未配置，之前的环境变量不再生效",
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

/// 校验 + 原子写。写出来的永远是 v2 结构（把旧格式也顺手迁过来）。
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

// ── v2 读盘 ────────────────────────────────────────────────────────────────

/// 磁盘上的三种形状共用这一个 DTO：
/// - v2：`providers` / `routes` 是 `Some`（`Some(空)` 也合法，表示「有文件但没配」）；
/// - 旧格式：两个键都**不存在**（`None`）——`Option` 就是迁移判据本身；
/// - 手写的多余键：忽略（`serde(default)` + 不 deny unknown fields）。
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
struct SettingsDto {
    providers: Option<Vec<Provider>>,
    /// 先按 `String` 收，再筛已知用途：未知 purpose 键不该让整份文件报废。
    routes: Option<BTreeMap<String, RouteRef>>,
    // 旧格式的三个字段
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

    if dto.providers.is_none() && dto.routes.is_none() {
        // 旧格式：把三个字段交给 resolve 判完整性，语义与上一轮完全一致。
        return SettingsRead::Legacy {
            path: path.to_path_buf(),
            parts: ConfigParts {
                base_url: dto.base_url,
                model: dto.model,
                api_key: dto.api_key,
            },
        };
    }

    let mut routes = BTreeMap::new();
    for (key, route) in dto.routes.unwrap_or_default() {
        match key.as_str() {
            "chat" => routes.insert(Purpose::Chat, route),
            "extract" => routes.insert(Purpose::Extract, route),
            _ => None,
        };
    }
    SettingsRead::Loaded {
        path: path.to_path_buf(),
        settings: ModelSettings {
            providers: dto.providers.unwrap_or_default(),
            routes,
        },
    }
}

/// 打开设置时读的那份草稿（`path` 为 `None` 时用 `$HOME/.ueberneon/llm.json`）。
pub fn draft_at(path: Option<&Path>) -> (Draft, SettingsRead) {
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
    let draft = Draft::from_read(&read);
    (draft, read)
}

/// 一次读盘的全部结果：草稿 + 两档的解析结果。
///
/// 分开读两次会读到不同版本的文件（另一个窗口刚保存过），所以一次读完。
pub struct Loaded {
    pub draft: Draft,
    pub chat: Resolution,
    pub extract: Resolution,
}

pub fn load_at(path: Option<&Path>) -> Loaded {
    let (draft, read) = draft_at(path);
    let env = EnvView::from_process();
    let chat = resolve_purpose(&read, Purpose::Chat, &env);
    let extract = resolve_purpose(&read, Purpose::Extract, &env);
    Loaded {
        draft,
        chat,
        extract,
    }
}

// ── v2 解析 ────────────────────────────────────────────────────────────────

/// 某用途当前用哪套配置。
///
/// 一条判据管 `ignored`：**这次解析有没有回落到 env**？没有回落就说明 env 里
/// 被设置过的变量都没被采用，必须说出来（README 承诺过「设置页会说明哪几个环境变量
/// 被忽略」）。只有 `resolve_from_env` 与 `NoHome` 早退返回空。
pub fn resolve_purpose(read: &SettingsRead, purpose: Purpose, env: &EnvView) -> Resolution {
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
        SettingsRead::Legacy { path, parts } => resolve_flat(path, parts.clone(), ignored_env),
        SettingsRead::Loaded { path, settings } => {
            if settings.providers.is_empty() {
                // 手工改出来的 `providers: []` 等同于「没有配置」：回落 env，
                // 而不是让一个空壳文件把 env 静默废掉。
                return resolve_from_env(env);
            }
            let Some(route) = settings.routes.get(&purpose) else {
                return Resolution {
                    config: None,
                    source: ConfigSource::None,
                    problem: Some(ConfigProblem::Unrouted { purpose }),
                    ignored: ignored_env,
                };
            };
            let Some(provider) = settings.provider(&route.provider) else {
                return Resolution {
                    config: None,
                    source: ConfigSource::None,
                    problem: Some(ConfigProblem::UnknownProvider {
                        purpose,
                        id: route.provider.clone(),
                    }),
                    ignored: ignored_env,
                };
            };
            if provider.api_key.trim().is_empty() {
                return Resolution {
                    config: None,
                    source: ConfigSource::None,
                    problem: Some(ConfigProblem::ProviderUnusable {
                        purpose,
                        label: provider.label.clone(),
                        why: "缺少 API Key",
                    }),
                    ignored: ignored_env,
                };
            }
            match normalize_base_url(&provider.base_url) {
                Some(base_url) => Resolution {
                    config: Some(LlmConfig {
                        base_url,
                        model: route.model.clone(),
                        api_key: provider.api_key.clone(),
                    }),
                    source: ConfigSource::File(path.clone()),
                    problem: None,
                    ignored: ignored_env,
                },
                None => Resolution {
                    config: None,
                    source: ConfigSource::None,
                    problem: Some(ConfigProblem::BadBaseUrl {
                        value: provider.base_url.clone(),
                        from: BadUrlFrom::File(path.clone()),
                    }),
                    ignored: ignored_env,
                },
            }
        }
    }
}

/// 旧扁平格式的解析（搬家前就是这套语义，一字不改）。
fn resolve_flat(path: &Path, parts: ConfigParts, ignored: Vec<&'static str>) -> Resolution {
    let missing = parts.missing();
    if let Some(fields) = (!missing.is_empty()).then_some(missing) {
        return Resolution {
            config: None,
            source: ConfigSource::None,
            problem: Some(ConfigProblem::Incomplete {
                path: path.to_path_buf(),
                fields,
            }),
            ignored,
        };
    }
    let raw_base_url = parts.base_url.clone().unwrap_or_default();
    let model = parts.model.clone().unwrap_or_default();
    let api_key = parts.api_key.clone().unwrap_or_default();
    match normalize_base_url(&raw_base_url) {
        Some(base_url) => Resolution {
            config: Some(LlmConfig {
                base_url,
                model,
                api_key,
            }),
            source: ConfigSource::File(path.to_path_buf()),
            problem: None,
            ignored,
        },
        None => Resolution {
            config: None,
            source: ConfigSource::None,
            problem: Some(ConfigProblem::BadBaseUrl {
                value: raw_base_url,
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

    /// 写一份旧格式（扁平）文件：迁移路径的入口就是它。
    fn legacy_file(path: &Path, config: &LlmConfig) {
        write(
            path,
            &serde_json::json!({
                "base_url": config.base_url,
                "model": config.model,
                "api_key": config.api_key,
            })
            .to_string(),
        );
    }

    fn resolve_legacy(path: &Path, env: &EnvView) -> Resolution {
        resolve_purpose(&read_settings(path), Purpose::Chat, env)
    }

    /// 一份最小可用草稿：一个 provider + 两档都指向它。写盘走的就是它。
    fn draft_with(config: &LlmConfig) -> Draft {
        let mut provider = Provider::new("Test", &config.base_url, &config.api_key);
        provider.id = "p-test".into();
        let mut draft = Draft {
            providers: vec![provider],
            routes: BTreeMap::new(),
            selected: Some("p-test".into()),
        };
        for purpose in Purpose::ALL {
            draft.set_route(purpose, "p-test", &config.model);
        }
        draft
    }

    fn resolve_missing(env: &EnvView) -> Resolution {
        resolve_purpose(&SettingsRead::Missing, Purpose::Chat, env)
    }

    /// 每个测试一个独立目录（不同步地删/建同一个路径会让并行测试互相踩）。
    fn temp_path(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ueberneon-model-{label}-{}",
            ueberneon_storage::Store::next_id("t")
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("llm.json")
    }

    /// 搬家等价性：`scan.rs` 原来的 `from_env` 有三种组合，这里逐条守住。
    #[test]
    fn env_only_matches_today() {
        // 只有 key：base_url / model 走默认值。
        let r = resolve_missing(&env_with_key());
        let cfg = r.config.unwrap();
        assert_eq!(cfg.base_url, DEFAULT_BASE_URL);
        assert_eq!(cfg.model, DEFAULT_MODEL);
        assert_eq!(r.source, ConfigSource::Env(KeyOrigin::UeberneonEnv));

        // 只有 OPENAI_API_KEY：同样可用，来源不同。
        let openai = EnvView::from_pairs(&pairs(&[(ENV_OPENAI_KEY, "sk-openai-1234")]));
        let r = resolve_missing(&openai);
        assert_eq!(r.source, ConfigSource::Env(KeyOrigin::OpenAiEnv));
        assert_eq!(r.config.unwrap().model, DEFAULT_MODEL);

        // 自定义网关：base_url / model 都生效，值与传入的一致（去掉结尾 /）。
        let custom = EnvView::from_pairs(&pairs(&[
            (ENV_API_KEY, "sk-test-123456"),
            (ENV_BASE_URL, "http://127.0.0.1:8000/v1/"),
            (ENV_MODEL, "qwen-max"),
        ]));
        let cfg = resolve_missing(&custom).config.unwrap();
        assert_eq!(cfg.base_url, "http://127.0.0.1:8000/v1");
        assert_eq!(cfg.model, "qwen-max");
    }

    #[test]
    fn describe_names_the_env_variable() {
        let env = EnvView::from_pairs(&pairs(&[(ENV_OPENAI_KEY, "sk-openai-1234")]));
        let r = resolve_missing(&env);
        assert_eq!(r.source, ConfigSource::Env(KeyOrigin::OpenAiEnv));
        assert_eq!(KeyOrigin::OpenAiEnv.var_name(), ENV_OPENAI_KEY);
        assert_eq!(KeyOrigin::UeberneonEnv.var_name(), ENV_API_KEY);
        // 来源行不含 key，也不应把没设置的变量印出来。
        let line = r.describe();
        assert!(!line.contains("sk-openai"), "{line}");
        assert!(line.contains("环境变量"), "{line}");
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
    }

    #[test]
    fn unset_environment_is_unconfigured_not_an_error() {
        let r = resolve_missing(&EnvView::default());
        assert!(r.config.is_none());
        assert!(r.problem.is_none());
        assert_eq!(r.source, ConfigSource::None);
        assert_eq!(r.describe(), "未配置模型 · 见设置 → 模型");
    }

    #[test]
    fn file_config_wins_over_environment() {
        let path = temp_path("wins");
        legacy_file(&path, &config());

        let env = EnvView::from_pairs(&pairs(&[
            (ENV_API_KEY, "sk-env-123456"),
            (ENV_MODEL, "gpt-4o"),
        ]));
        let r = resolve_legacy(&path, &env);
        let cfg = r.config.clone().unwrap();
        assert_eq!(cfg.model, "qwen-max");
        assert_eq!(cfg.api_key, "sk-file-abcdef");
        assert_eq!(r.source, ConfigSource::File(path.clone()));
        // env 被忽略了，必须说出来——否则用户不知道改 .zshrc 为什么没用。
        assert_eq!(r.ignored, vec![ENV_API_KEY, ENV_MODEL]);
        assert!(r.describe().contains("已忽略环境变量"), "{}", r.describe());
    }

    #[test]
    fn missing_file_falls_back_to_environment() {
        let path = temp_path("fallback");
        let r = resolve_legacy(&path, &env_with_key());
        assert!(r.config.is_some());
        assert_eq!(r.source, ConfigSource::Env(KeyOrigin::UeberneonEnv));
        assert!(r.ignored.is_empty());
    }

    #[test]
    fn corrupt_file_is_reported_and_does_not_fall_back_to_env() {
        let path = temp_path("corrupt");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{\"base_url\": 1}").unwrap();

        let r = resolve_legacy(&path, &env_with_key());
        assert!(r.config.is_none(), "坏文件不能悄悄回退到 env");
        assert!(matches!(r.problem, Some(ConfigProblem::Unreadable { .. })));
        // 但 env 确实存在、确实被忽略了，这句话必须出现。
        assert_eq!(r.ignored, vec![ENV_API_KEY]);
        let line = r.describe();
        assert!(line.contains("配置无法读取"), "{line}");
        assert!(line.contains("已忽略环境变量"), "{line}");
    }

    #[test]
    fn incomplete_file_reports_all_missing_fields() {
        let path = temp_path("incomplete");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{\"base_url\": \"https://api.example.com/v1\"}").unwrap();

        let r = resolve_legacy(&path, &EnvView::default());
        match r.problem {
            Some(ConfigProblem::Incomplete { fields, .. }) => {
                assert_eq!(fields, vec!["model", "api_key"], "一次报全，不一个个试");
            }
            other => panic!("expected Incomplete, got {other:?}"),
        }
        assert!(r.config.is_none());
    }

    #[test]
    fn incomplete_file_still_backfills_what_it_can() {
        let path = temp_path("backfill");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            "{\"model\": \"qwen-max\", \"base_url\": \"https://x.example/v1\"}",
        )
        .unwrap();

        // 旧格式缺 key：草稿照样带出已填的字段，用户补一个 key 就能保存。
        let draft = Draft::from_read(&read_settings(&path));
        assert_eq!(draft.providers.len(), 1, "缺字段也要能带出半成品");
        assert_eq!(draft.providers[0].base_url, "https://x.example/v1");
        assert!(draft.providers[0].api_key.is_empty());
    }

    #[test]
    fn ignored_lists_the_env_vars_actually_set() {
        let path = temp_path("ignored");
        save_draft(&path, &draft_with(&config())).unwrap();

        let only_model = EnvView::from_pairs(&pairs(&[(ENV_MODEL, "gpt-4o")]));
        let r = resolve_legacy(&path, &only_model);
        assert_eq!(r.ignored, vec![ENV_MODEL]);

        // source 是 Env 时强制为空：否则会印出「环境变量 · 已忽略环境变量 …」。
        let fallback = resolve_legacy(&temp_path("ignored-empty"), &env_with_key());
        assert!(fallback.ignored.is_empty());
    }

    #[test]
    fn bad_base_url_is_a_problem_from_the_env() {
        let env = EnvView::from_pairs(&pairs(&[
            (ENV_API_KEY, "sk-test-123456"),
            (ENV_BASE_URL, "api.example.com"),
        ]));
        let r = resolve_missing(&env);
        assert!(r.config.is_none());
        assert!(matches!(
            r.problem,
            Some(ConfigProblem::BadBaseUrl {
                from: BadUrlFrom::Env(ENV_BASE_URL),
                ..
            })
        ));
        assert!(r.describe().contains(ENV_BASE_URL), "{}", r.describe());
    }

    #[test]
    fn save_then_read_roundtrips() {
        let path = temp_path("roundtrip");
        save_draft(&path, &draft_with(&config())).unwrap();
        let r = resolve_legacy(&path, &EnvView::default());
        assert_eq!(r.config.unwrap(), config());
    }

    #[cfg(unix)]
    #[test]
    fn saved_file_is_0600() {
        use std::os::unix::fs::PermissionsExt as _;
        let path = temp_path("mode");
        save_draft(&path, &draft_with(&config())).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "配置里有明文 key，必须只有本人可读");
    }

    #[test]
    fn save_failure_leaves_the_original_intact_and_returns_write_error() {
        let path = temp_path("readonly");
        save_draft(&path, &draft_with(&config())).unwrap();
        let before = std::fs::read_to_string(&path).unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let dir = path.parent().unwrap();
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o500)).unwrap();
            let error = match save_draft(&path, &draft_with(&config())) {
                Err(SaveFailure::Write(error)) => error,
                other => panic!("expected Write failure, got {other:?}"),
            };
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap();

            assert_eq!(error.verb, "保存");
            assert!(error.message().contains("保存失败"), "{}", error.message());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        }
    }

    #[test]
    fn clear_returns_ok_and_read_becomes_missing() {
        let path = temp_path("clear");
        save_draft(&path, &draft_with(&config())).unwrap();
        clear(&path).unwrap();
        assert_eq!(read_settings(&path), SettingsRead::Missing);
        // 文件没了 → 草稿为空 → 回填规则会把设置页的三个输入框清空。
        let draft = Draft::from_read(&read_settings(&path));
        assert!(draft.providers.is_empty());
        assert!(draft.selected.is_none());
        assert!(clear(&path).is_ok(), "文件不在也算清除成功");
    }

    #[test]
    fn empty_key_on_save_keeps_the_stored_key() {
        let stored = Provider::new("OpenAI", "https://api.openai.com/v1", "sk-stored-abcd");
        let form = FormValues {
            label: "   ".into(),
            base_url: " https://api.example.com/v1/ ".into(),
            model: String::new(),
            api_key: "   ".into(),
        };
        let merged = merge_provider_form(&form, &stored);
        assert_eq!(merged.api_key, "sk-stored-abcd", "留空 = 不修改");
        assert_eq!(merged.base_url, "https://api.example.com/v1");
        assert_eq!(merged.label, "OpenAI", "名称留空也沿用旧值");

        // 空 key 又没有旧 key：验证层拒绝，而不是写一个用不了的 provider。
        let mut no_key = stored.clone();
        no_key.api_key = String::new();
        let draft = Draft {
            providers: vec![no_key],
            routes: BTreeMap::from([(
                Purpose::Chat,
                RouteRef {
                    provider: stored.id.clone(),
                    model: "gpt-4o-mini".into(),
                },
            )]),
            selected: Some(stored.id.clone()),
        };
        assert_eq!(validate(&draft).unwrap_err(), RejectReason::EmptyKey);

        let mut bad_url = stored.clone();
        bad_url.base_url = "api.example.com".into();
        assert_eq!(
            validate(&Draft {
                providers: vec![bad_url],
                ..draft
            })
            .unwrap_err(),
            RejectReason::BadBaseUrl
        );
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
    fn probe_request_is_small_and_well_formed() {
        let req = probe_request();
        assert_eq!(req.messages.len(), 1);
        assert!(
            req.messages[0]
                .content
                .as_deref()
                .is_some_and(|c| !c.is_empty())
        );
        assert!(req.tools.is_empty());
        // 退化探测只要 1 个 token：正常路径根本不走它。
        assert_eq!(req.max_tokens, 1);
    }

    fn chunks(
        items: Vec<Result<llm::Chunk, llm::ProviderError>>,
    ) -> impl futures::Stream<Item = Result<llm::Chunk, llm::ProviderError>> + Unpin {
        futures::stream::iter(items)
    }

    /// 正常路径：`/models` 成功就够了，**不再发 chat**（因此不生成 token）。
    #[test]
    fn verify_step_returns_models_count_on_success() {
        let step = verify_step(Ok(vec!["a".into(), "b".into()]));
        assert_eq!(step, VerifyStep::Done(VerifyReport::Models { count: 2 }));
    }

    /// 只有「网关没有这个接口」才退化；别的状态码都要如实报。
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

    /// 鉴权失败必须把服务端的说法带出来，而不是含糊的「已连接」。
    #[test]
    fn verify_step_reports_auth_failure_without_fallback() {
        let step = verify_step(Err(llm::ProviderError::HttpStatus {
            status: 401,
            body: "invalid api key".into(),
        }));
        match step {
            VerifyStep::Fail(message) => {
                assert!(message.contains("401"), "{message}");
                assert!(message.contains("invalid api key"), "{message}");
            }
            other => panic!("expected Fail, got {other:?}"),
        }
    }

    /// 回归：「连接可用」后面必须是完整文本，不是第一小块。
    #[test]
    fn probe_text_returns_every_chunk() {
        let stream = chunks(vec![
            Ok(llm::Chunk::Text("Po".into())),
            Ok(llm::Chunk::Text("ng".into())),
        ]);
        let report = futures::executor::block_on(probe_text(stream)).unwrap();
        assert_eq!(report.text, "Pong");
        assert_eq!(report.chunks, 2);
    }

    /// 非空但全是空白：不能报成功——那正是「连接可用：」后面空一排的来源。
    #[test]
    fn probe_text_rejects_whitespace_only() {
        let stream = chunks(vec![Ok(llm::Chunk::Text("\n\n".into()))]);
        let err = futures::executor::block_on(probe_text(stream)).unwrap_err();
        assert!(err.contains("空白"), "{err}");
    }

    /// 只有推理块：说清「未返回文本」，而不是含糊的失败。
    #[test]
    fn probe_text_reports_reasoning_only() {
        let stream = chunks(vec![Ok(llm::Chunk::Reasoning {
            text: "思考中…".into(),
            signature: None,
        })]);
        let err = futures::executor::block_on(probe_text(stream)).unwrap_err();
        assert!(err.contains("推理"), "{err}");
    }

    // ── v2：多 provider + 按用途 ──

    fn two_providers() -> Draft {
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
            routes: BTreeMap::new(),
            selected: Some("p-openai".into()),
        };
        draft.set_route(Purpose::Chat, "p-openai", "gpt-4o-mini");
        draft.set_route(Purpose::Extract, "p-bailian", "qwen-max");
        draft
    }

    fn write(path: &Path, body: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }

    #[test]
    fn legacy_flat_file_migrates_to_one_provider_two_routes() {
        let path = temp_path("migrate");
        write(
            &path,
            r#"{"base_url":"https://api.openai.com/v1","model":"gpt-4o-mini","api_key":"sk-flat-123456"}"#,
        );

        let read = read_settings(&path);
        assert!(matches!(read, SettingsRead::Legacy { .. }));
        let draft = Draft::from_read(&read);
        assert_eq!(draft.providers.len(), 1, "旧格式要变成一个 provider");
        assert_eq!(draft.routes.len(), 2, "两档都指向它");
        assert_eq!(
            draft.selected.as_deref(),
            Some(draft.providers[0].id.as_str())
        );

        // 迁移后的草稿要能直接解析出配置：不保存也不能「丢配置」。
        for purpose in Purpose::ALL {
            let r = resolve_purpose(&read, purpose, &EnvView::default());
            let cfg = r.config.expect("旧配置应当可用");
            assert_eq!(cfg.model, "gpt-4o-mini");
            assert_eq!(r.source, ConfigSource::File(path.clone()));
        }
    }

    #[test]
    fn empty_v2_file_falls_back_to_environment() {
        let path = temp_path("empty-v2");
        write(&path, r#"{"providers":[],"routes":{}}"#);

        let read = read_settings(&path);
        assert!(matches!(read, SettingsRead::Loaded { .. }));
        let r = resolve_purpose(&read, Purpose::Chat, &env_with_key());
        assert!(r.config.is_some(), "空壳文件不能把 env 废掉");
        assert_eq!(r.source, ConfigSource::Env(KeyOrigin::UeberneonEnv));
        assert!(r.ignored.is_empty());
    }

    #[test]
    fn flat_file_missing_fields_keeps_incomplete_semantics() {
        let path = temp_path("legacy-incomplete");
        write(&path, r#"{"base_url":"https://api.openai.com/v1"}"#);

        let r = resolve_purpose(&read_settings(&path), Purpose::Chat, &EnvView::default());
        match r.problem {
            Some(ConfigProblem::Incomplete { fields, .. }) => {
                assert_eq!(fields, vec!["model", "api_key"], "一次报全");
            }
            other => panic!("expected Incomplete, got {other:?}"),
        }
    }

    #[test]
    fn purposes_resolve_independently() {
        let path = temp_path("purposes");
        save_draft(&path, &two_providers()).unwrap();
        let read = read_settings(&path);

        let chat = resolve_purpose(&read, Purpose::Chat, &EnvView::default())
            .config
            .unwrap();
        assert_eq!(chat.model, "gpt-4o-mini");
        assert_eq!(chat.api_key, "sk-openai-123456");

        let extract = resolve_purpose(&read, Purpose::Extract, &EnvView::default())
            .config
            .unwrap();
        assert_eq!(extract.model, "qwen-max");
        assert_eq!(extract.api_key, "sk-bailian-1234");
        assert_ne!(chat.base_url, extract.base_url);
    }

    #[test]
    fn missing_route_is_not_filled_from_the_other_purpose() {
        let path = temp_path("unrouted");
        let mut draft = two_providers();
        draft.routes.remove(&Purpose::Chat);
        save_draft(&path, &draft).unwrap();

        let r = resolve_purpose(&read_settings(&path), Purpose::Chat, &EnvView::default());
        assert!(r.config.is_none());
        assert!(matches!(
            r.problem,
            Some(ConfigProblem::Unrouted {
                purpose: Purpose::Chat
            })
        ));
        // 另一档不受影响。
        assert!(
            resolve_purpose(&read_settings(&path), Purpose::Extract, &EnvView::default())
                .config
                .is_some()
        );
    }

    #[test]
    fn route_to_unknown_provider_is_reported() {
        let path = temp_path("dangling");
        let mut draft = two_providers();
        draft.set_route(Purpose::Chat, "p-missing", "gpt-4o-mini");
        // 绕过 validate 写盘：模拟手改文件。
        let body = serde_json::to_string_pretty(&ModelSettings {
            providers: draft.providers.clone(),
            routes: draft.routes.clone(),
        })
        .unwrap();
        write(&path, &body);

        let r = resolve_purpose(&read_settings(&path), Purpose::Chat, &EnvView::default());
        assert!(matches!(
            r.problem,
            Some(ConfigProblem::UnknownProvider { id, .. }) if id == "p-missing"
        ));
    }

    #[test]
    fn provider_without_key_is_unusable() {
        let path = temp_path("no-key");
        let mut draft = two_providers();
        draft.provider_mut("p-openai").unwrap().api_key = "  ".into();
        draft.routes.retain(|_, route| route.provider != "p-openai");
        let body = serde_json::to_string_pretty(&ModelSettings {
            providers: draft.providers.clone(),
            routes: BTreeMap::from([(
                Purpose::Chat,
                RouteRef {
                    provider: "p-openai".into(),
                    model: "gpt-4o-mini".into(),
                },
            )]),
        })
        .unwrap();
        write(&path, &body);

        let r = resolve_purpose(&read_settings(&path), Purpose::Chat, &EnvView::default());
        assert!(matches!(
            r.problem,
            Some(ConfigProblem::ProviderUnusable { .. })
        ));
    }

    #[test]
    fn validate_rejects_no_providers_and_no_routes_and_dangling_refs() {
        let mut draft = two_providers();
        let saved = validate(&draft).unwrap();
        assert_eq!(saved.providers.len(), 2);

        let mut empty = Draft::default();
        assert_eq!(validate(&empty).unwrap_err(), RejectReason::NoProviders);

        empty.providers = two_providers().providers;
        assert_eq!(validate(&empty).unwrap_err(), RejectReason::NoRoutes);

        draft.set_route(Purpose::Chat, "p-missing", "gpt-4o-mini");
        assert_eq!(validate(&draft).unwrap_err(), RejectReason::UnknownProvider);

        let mut no_key = two_providers();
        no_key.provider_mut("p-openai").unwrap().api_key = String::new();
        assert_eq!(validate(&no_key).unwrap_err(), RejectReason::EmptyKey);

        let mut empty_model = two_providers();
        empty_model.set_route(Purpose::Chat, "p-openai", "  ");
        assert_eq!(
            validate(&empty_model).unwrap_err(),
            RejectReason::EmptyModel
        );
    }

    #[test]
    fn validate_allows_a_single_purpose() {
        let mut draft = two_providers();
        draft.routes.remove(&Purpose::Extract);
        assert!(validate(&draft).is_ok(), "只配一档应当允许保存");
    }

    #[test]
    fn deleting_a_provider_drops_only_its_routes() {
        let mut draft = two_providers();
        draft.remove_provider("p-openai");

        assert!(
            !draft.routes.contains_key(&Purpose::Chat),
            "指向它的 route 要级联删掉"
        );
        let extract = draft.routes.get(&Purpose::Extract).unwrap();
        assert_eq!(extract.provider, "p-bailian");
        assert_eq!(extract.model, "qwen-max", "另一档的模型不能被一起清掉");
        assert_eq!(
            draft.selected.as_deref(),
            Some("p-bailian"),
            "选中项要落到剩下的那个"
        );
    }

    #[test]
    fn selected_is_first_provider_by_default_and_none_when_empty() {
        let settings = validate(&two_providers()).unwrap();
        let draft = Draft::from_settings(&settings);
        assert_eq!(draft.selected.as_deref(), Some("p-openai"));

        let empty = Draft::from_settings(&ModelSettings::default());
        assert!(empty.selected.is_none());
        assert!(
            empty.selected_provider().is_none(),
            "空草稿不能解析出某个 provider"
        );
    }

    #[test]
    fn ignored_env_vars_listed_for_every_purpose_when_the_file_wins() {
        let path = temp_path("ignored-v2");
        save_draft(&path, &two_providers()).unwrap();
        let env = EnvView::from_pairs(&pairs(&[
            (ENV_API_KEY, "sk-env-123456"),
            (ENV_MODEL, "gpt-4o"),
        ]));

        for purpose in Purpose::ALL {
            let r = resolve_purpose(&read_settings(&path), purpose, &env);
            assert_eq!(r.ignored, vec![ENV_API_KEY, ENV_MODEL], "{purpose:?}");
            assert!(r.describe().contains("已忽略环境变量"), "{}", r.describe());
        }

        // 「文件权威但这一档没配」也要说，那正是用户最想知道 env 为什么没用的时刻。
        let mut draft = two_providers();
        draft.routes.remove(&Purpose::Extract);
        let path = temp_path("ignored-unrouted");
        save_draft(&path, &draft).unwrap();
        let r = resolve_purpose(&read_settings(&path), Purpose::Extract, &env);
        assert!(matches!(r.problem, Some(ConfigProblem::Unrouted { .. })));
        assert_eq!(r.ignored, vec![ENV_API_KEY, ENV_MODEL]);
    }

    #[test]
    fn saved_notice_names_the_purpose_that_lost_its_env() {
        let env = env_with_key();
        let full = validate(&two_providers()).unwrap();
        assert!(saved_notice(&full, &env).is_none(), "两档都配了就没有损失");

        let mut single = two_providers();
        single.routes.remove(&Purpose::Extract);
        let notice = saved_notice(&validate(&single).unwrap(), &env).unwrap();
        assert!(notice.contains("后台抽取"), "{notice}");
        assert!(!notice.contains("对话未配置"), "{notice}");

        // env 里什么都没有：没有兜底可丢，不需要提醒。
        let draft = two_providers();
        assert!(saved_notice(&validate(&draft).unwrap(), &EnvView::default()).is_none());
    }

    #[test]
    fn saving_draft_writes_v2_and_stays_0600() {
        let path = temp_path("v2-roundtrip");
        let saved = save_draft(&path, &two_providers()).unwrap();
        assert_eq!(saved.providers.len(), 2);

        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains("\"providers\""), "{raw}");
        assert!(raw.contains("\"chat\""), "{raw}");
        assert!(raw.contains("\"extract\""), "{raw}");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    #[test]
    fn cap_models_keeps_fifty_and_reports_the_rest() {
        let many: Vec<String> = (0..63).map(|i| format!("m{i}")).collect();
        let (kept, dropped) = cap_models(many);
        assert_eq!(kept.len(), MODEL_LIST_CAP);
        assert_eq!(dropped, 13);

        let few = vec!["a".to_string(), "b".to_string()];
        let (kept, dropped) = cap_models(few.clone());
        assert_eq!(kept, few);
        assert_eq!(dropped, 0);
    }

    #[test]
    fn provider_debug_redacts_the_key() {
        let provider = Provider::new("OpenAI", DEFAULT_BASE_URL, "sk-secret-abcd1234");
        let debug = format!("{provider:?}");
        assert!(!debug.contains("sk-secret-abcd1234"), "{debug}");
        assert!(debug.contains("sk-…1234"), "{debug}");
    }

    #[test]
    fn unknown_purpose_keys_are_ignored_not_fatal() {
        let path = temp_path("future-purpose");
        write(
            &path,
            r#"{"providers":[{"id":"p1","label":"X","base_url":"https://x.example/v1","api_key":"k"}],
                "routes":{"chat":{"provider":"p1","model":"m"},
                          "translate":{"provider":"p1","model":"m"}}}"#,
        );
        let read = read_settings(&path);
        match read {
            SettingsRead::Loaded { settings, .. } => {
                assert_eq!(settings.routes.len(), 1, "未知用途键被忽略，文件仍可用");
                assert!(settings.routes.contains_key(&Purpose::Chat));
            }
            other => panic!("expected Loaded, got {other:?}"),
        }
    }

    #[test]
    fn base_url_is_trimmed_and_must_be_http() {
        assert_eq!(
            normalize_base_url(" https://api.example.com/v1/ ").as_deref(),
            Some("https://api.example.com/v1")
        );
        assert_eq!(normalize_base_url("api.example.com"), None);
        assert_eq!(normalize_base_url("ftp://api.example.com"), None);
        assert_eq!(normalize_base_url("https://"), None);
    }
}
