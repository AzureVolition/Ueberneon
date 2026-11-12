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

/// 表单校验不通过（还没到写盘）。枚举而不是字符串：测试断言变得可证伪。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectReason {
    EmptyKey,
    EmptyModel,
    BadBaseUrl,
}

impl RejectReason {
    pub fn message(self) -> &'static str {
        match self {
            Self::EmptyKey => "API Key 不能为空（要清空请用「清除配置」）",
            Self::EmptyModel => "模型名不能为空",
            Self::BadBaseUrl => "接口地址必须以 http:// 或 https:// 开头",
        }
    }
}

// ── 解析 ───────────────────────────────────────────────────────────────────

/// 一次读盘的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileRead {
    Missing,
    /// 读不了 / JSON 坏：没有任何可信字段。
    Unreadable {
        path: PathBuf,
        error: String,
    },
    /// 解析成功，但字段可能不全（缺的由 [`resolve`] 判）。
    Loaded {
        path: PathBuf,
        parts: ConfigParts,
    },
}

/// 一次解析的结果：谁生效、能回填什么、为什么没生效、以及被忽略的另一份。
#[derive(Debug, Clone)]
pub struct Resolution {
    pub config: Option<LlmConfig>,
    pub source: ConfigSource,
    /// 回填表单用的可信字段（缺的就是 `None`）。界面不再自己读盘。
    pub parts: ConfigParts,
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

/// 文件里的三个字段。`serde(default)` + 忽略未知字段：手写多余键不该让配置报废，
/// 将来加字段也一律用默认值补（否则存量文件会集体变成「坏配置」）。
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
struct FileDto {
    base_url: Option<String>,
    model: Option<String>,
    api_key: Option<String>,
}

pub fn read(path: &Path) -> FileRead {
    let raw = match std::fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return FileRead::Missing,
        Err(e) => {
            return FileRead::Unreadable {
                path: path.to_path_buf(),
                error: e.to_string(),
            };
        }
    };
    match serde_json::from_str::<FileDto>(&raw) {
        Ok(dto) => FileRead::Loaded {
            path: path.to_path_buf(),
            parts: ConfigParts {
                base_url: dto.base_url,
                model: dto.model,
                api_key: dto.api_key,
            },
        },
        Err(e) => FileRead::Unreadable {
            path: path.to_path_buf(),
            error: e.to_string(),
        },
    }
}

/// 解析「用哪套配置」。先看文件，文件不存在才看 env。
pub fn resolve(file: FileRead, env: &EnvView) -> Resolution {
    // 文件为权威时，env 里每一个被设置过的变量都没被采用——这个事实必须说出来。
    let ignored_env = env.set_var_names();
    let env_parts = ConfigParts {
        base_url: env.base_url.clone(),
        model: env.model.clone(),
        api_key: env.key.as_ref().map(|(_, k)| k.clone()),
    };

    match file {
        FileRead::Missing => resolve_from_env(env, env_parts),
        FileRead::Unreadable { path, error } => Resolution {
            config: None,
            source: ConfigSource::None,
            parts: ConfigParts::default(),
            problem: Some(ConfigProblem::Unreadable { path, error }),
            ignored: ignored_env,
        },
        FileRead::Loaded { path, parts } => {
            let missing = parts.missing();
            if let Some(fields) = (!missing.is_empty()).then_some(missing) {
                return Resolution {
                    config: None,
                    source: ConfigSource::None,
                    parts,
                    problem: Some(ConfigProblem::Incomplete { path, fields }),
                    ignored: ignored_env,
                };
            }
            let raw_base_url = parts.base_url.clone().unwrap_or_default();
            let model = parts.model.clone().unwrap_or_default();
            let api_key = parts.api_key.clone().unwrap_or_default();
            match normalize_base_url(&raw_base_url) {
                Some(base_url) => Resolution {
                    config: Some(LlmConfig {
                        base_url: base_url.clone(),
                        model: model.clone(),
                        api_key,
                    }),
                    source: ConfigSource::File(path),
                    parts: ConfigParts {
                        base_url: Some(base_url),
                        model: Some(model),
                        api_key: parts.api_key,
                    },
                    problem: None,
                    ignored: ignored_env,
                },
                None => Resolution {
                    config: None,
                    source: ConfigSource::None,
                    parts,
                    problem: Some(ConfigProblem::BadBaseUrl {
                        value: raw_base_url,
                        from: BadUrlFrom::File(path),
                    }),
                    ignored: ignored_env,
                },
            }
        }
    }
}

fn resolve_from_env(env: &EnvView, parts: ConfigParts) -> Resolution {
    let Some((origin, api_key)) = env.key.clone() else {
        // 没有 key 就没有配置；「未配置」不是 Problem，它是 config/source/problem 全空。
        return Resolution {
            config: None,
            source: ConfigSource::None,
            parts,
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
            parts: ConfigParts {
                base_url: Some(base_url),
                model: Some(model),
                api_key: Some(api_key),
            },
            problem: None,
            ignored: Vec::new(),
        },
        None => Resolution {
            config: None,
            source: ConfigSource::None,
            parts: ConfigParts {
                base_url: Some(raw_base_url.clone()),
                model: Some(model),
                api_key: Some(api_key),
            },
            problem: Some(ConfigProblem::BadBaseUrl {
                value: raw_base_url,
                from: BadUrlFrom::Env(ENV_BASE_URL),
            }),
            ignored: Vec::new(),
        },
    }
}

/// 当前生效的配置。`path` 为 `None` 时用 `$HOME/.ueberneon/llm.json`。
///
/// 每次 LLM 动作都重新解析（一次 `stat` + 一次几百字节读，在用户点击路径上），
/// 所以改完配置不用重启。渲染路径不调用它，只读缓存的 `Resolution`。
pub fn current_at(path: Option<&Path>) -> Resolution {
    let env = EnvView::from_process();
    let file = match path {
        Some(path) => read(path),
        None => match default_path(home_dir().as_deref()) {
            Ok(path) => read(&path),
            Err(problem) => {
                return Resolution {
                    config: None,
                    source: ConfigSource::None,
                    parts: ConfigParts::default(),
                    problem: Some(problem),
                    ignored: Vec::new(),
                };
            }
        },
    };
    resolve(file, &env)
}

pub fn current() -> Resolution {
    current_at(None)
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

/// 测试连接的请求：一条 user 消息、`max_tokens` 很小、无工具、温度 0。
///
/// 注意 `llm::Request` 里**没有 `model`**——model 是 provider 的构造参数，
/// 所以「用的是配置里的 model」由 [`provider_for`] 保证，请求结构断言不了。
///
/// `max_tokens` 不能太小：推理模型会先花 token 思考，16 个可能全被 reasoning 吃掉，
/// 于是只拿到「没有文本」的假失败。
pub fn probe_request() -> llm::Request {
    llm::Request {
        messages: vec![llm::Message {
            role: llm::Role::User,
            content: Some("ping".into()),
            ..Default::default()
        }],
        tools: Vec::new(),
        temperature: 0.0,
        max_tokens: 64,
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

/// 真的发一次最小请求。
pub fn probe(config: &LlmConfig) -> Result<ProbeReport, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("无法启动网络运行时：{e}"))?;
    runtime.block_on(async {
        let provider = provider_for(config)?;
        let call = async {
            let stream = provider
                .stream(&probe_request())
                .await
                .map_err(|e| e.to_string())?;
            probe_text(stream).await
        };
        match tokio::time::timeout(PROBE_TIMEOUT, call).await {
            Ok(result) => result,
            Err(_) => Err(format!(
                "测试连接超时（>{} 秒）：服务端可能在限流或重试",
                PROBE_TIMEOUT.as_secs()
            )),
        }
    })
}

// ── 写回 ───────────────────────────────────────────────────────────────────

/// 写盘用的临时文件序号：同一进程内并发保存不会撞名。
static TMP_SEQ: AtomicU32 = AtomicU32::new(0);

/// 原子写：临时文件 → fsync → rename → fsync 父目录。失败时目标文件保持原内容。
pub fn save(path: &Path, config: &LlmConfig) -> Result<(), WriteError> {
    let Some(dir) = path.parent() else {
        return Err(WriteError::at("保存", path, "配置路径没有父目录"));
    };
    let created_dir = !dir.exists();
    std::fs::create_dir_all(dir).map_err(|e| WriteError::at("保存", dir, e))?;
    if created_dir {
        // 只在本次新建时收紧权限：这个目录和遗留的 data.db / books/ 共用，不改既有权限。
        restrict_dir(dir);
    }

    let body = serde_json::json!({
        "base_url": config.base_url,
        "model": config.model,
        "api_key": config.api_key,
    });
    let body = serde_json::to_string_pretty(&body).map_err(|e| WriteError::at("保存", path, e))?;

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

pub fn save_current(config: &LlmConfig) -> Result<(), WriteError> {
    let path = default_path(home_dir().as_deref())
        .map_err(|p| WriteError::without_path("保存", p.short()))?;
    save(&path, config)
}

pub fn clear_current() -> Result<(), WriteError> {
    let path = default_path(home_dir().as_deref())
        .map_err(|p| WriteError::without_path("清除", p.short()))?;
    clear(&path)
}

/// 设置页三个输入框的原始文本。
#[derive(Debug, Default, Clone)]
pub struct FormValues {
    pub base_url: String,
    pub model: String,
    pub api_key: String,
}

/// 表单 → 要写入的配置。
///
/// 规则（**不能被当成 bug 删掉**）：输入框不回填明文 key，所以「留空」的意思是
/// 「不修改」，沿用已保存的 key；连已保存的 key 都没有才算错。
pub fn merge_form(form: &FormValues, stored: &ConfigParts) -> Result<LlmConfig, RejectReason> {
    let base_url = normalize_base_url(&form.base_url).ok_or(RejectReason::BadBaseUrl)?;
    let model = form.model.trim().to_string();
    if model.is_empty() {
        return Err(RejectReason::EmptyModel);
    }
    let typed = form.api_key.trim();
    let api_key = if typed.is_empty() {
        stored
            .api_key
            .clone()
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty())
            .ok_or(RejectReason::EmptyKey)?
    } else {
        typed.to_string()
    };
    Ok(LlmConfig {
        base_url,
        model,
        api_key,
    })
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
        let r = resolve(FileRead::Missing, &env_with_key());
        let cfg = r.config.unwrap();
        assert_eq!(cfg.base_url, DEFAULT_BASE_URL);
        assert_eq!(cfg.model, DEFAULT_MODEL);
        assert_eq!(r.source, ConfigSource::Env(KeyOrigin::UeberneonEnv));

        // 只有 OPENAI_API_KEY：同样可用，来源不同。
        let openai = EnvView::from_pairs(&pairs(&[(ENV_OPENAI_KEY, "sk-openai-1234")]));
        let r = resolve(FileRead::Missing, &openai);
        assert_eq!(r.source, ConfigSource::Env(KeyOrigin::OpenAiEnv));
        assert_eq!(r.config.unwrap().model, DEFAULT_MODEL);

        // 自定义网关：base_url / model 都生效，值与传入的一致（去掉结尾 /）。
        let custom = EnvView::from_pairs(&pairs(&[
            (ENV_API_KEY, "sk-test-123456"),
            (ENV_BASE_URL, "http://127.0.0.1:8000/v1/"),
            (ENV_MODEL, "qwen-max"),
        ]));
        let cfg = resolve(FileRead::Missing, &custom).config.unwrap();
        assert_eq!(cfg.base_url, "http://127.0.0.1:8000/v1");
        assert_eq!(cfg.model, "qwen-max");
    }

    #[test]
    fn describe_names_the_env_variable() {
        let env = EnvView::from_pairs(&pairs(&[(ENV_OPENAI_KEY, "sk-openai-1234")]));
        let r = resolve(FileRead::Missing, &env);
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
        let r = resolve(FileRead::Missing, &EnvView::default());
        assert!(r.config.is_none());
        assert!(r.problem.is_none());
        assert_eq!(r.source, ConfigSource::None);
        assert_eq!(r.describe(), "未配置模型 · 见设置 → 模型");
    }

    #[test]
    fn file_config_wins_over_environment() {
        let path = temp_path("wins");
        save(&path, &config()).unwrap();

        let env = EnvView::from_pairs(&pairs(&[
            (ENV_API_KEY, "sk-env-123456"),
            (ENV_MODEL, "gpt-4o"),
        ]));
        let r = resolve(read(&path), &env);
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
        let r = resolve(read(&path), &env_with_key());
        assert!(r.config.is_some());
        assert_eq!(r.source, ConfigSource::Env(KeyOrigin::UeberneonEnv));
        assert!(r.ignored.is_empty());
    }

    #[test]
    fn corrupt_file_is_reported_and_does_not_fall_back_to_env() {
        let path = temp_path("corrupt");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{\"base_url\": 1}").unwrap();

        let r = resolve(read(&path), &env_with_key());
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

        let r = resolve(read(&path), &EnvView::default());
        match r.problem {
            Some(ConfigProblem::Incomplete { fields, .. }) => {
                assert_eq!(fields, vec!["model", "api_key"], "一次报全，不一个个试");
            }
            other => panic!("expected Incomplete, got {other:?}"),
        }
        assert!(r.config.is_none());
    }

    #[test]
    fn incomplete_file_still_backfills_from_parts() {
        let path = temp_path("backfill");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{\"model\": \"qwen-max\"}").unwrap();

        let r = resolve(read(&path), &EnvView::default());
        // 界面靠 parts 回填，不需要自己再读一次盘。
        assert_eq!(r.parts.model.as_deref(), Some("qwen-max"));
        assert!(r.parts.api_key.is_none());
    }

    #[test]
    fn ignored_lists_the_env_vars_actually_set() {
        let path = temp_path("ignored");
        save(&path, &config()).unwrap();

        let only_model = EnvView::from_pairs(&pairs(&[(ENV_MODEL, "gpt-4o")]));
        let r = resolve(read(&path), &only_model);
        assert_eq!(r.ignored, vec![ENV_MODEL]);

        // source 是 Env 时强制为空：否则会印出「环境变量 · 已忽略环境变量 …」。
        let fallback = resolve(read(&temp_path("ignored-empty")), &env_with_key());
        assert!(fallback.ignored.is_empty());
    }

    #[test]
    fn bad_base_url_is_a_problem_from_the_env() {
        let env = EnvView::from_pairs(&pairs(&[
            (ENV_API_KEY, "sk-test-123456"),
            (ENV_BASE_URL, "api.example.com"),
        ]));
        let r = resolve(FileRead::Missing, &env);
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
        save(&path, &config()).unwrap();
        let r = resolve(read(&path), &EnvView::default());
        assert_eq!(r.config.unwrap(), config());
    }

    #[cfg(unix)]
    #[test]
    fn saved_file_is_0600() {
        use std::os::unix::fs::PermissionsExt as _;
        let path = temp_path("mode");
        save(&path, &config()).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "配置里有明文 key，必须只有本人可读");
    }

    #[test]
    fn save_failure_leaves_the_original_intact_and_returns_write_error() {
        let path = temp_path("readonly");
        save(&path, &config()).unwrap();
        let before = std::fs::read_to_string(&path).unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let dir = path.parent().unwrap();
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o500)).unwrap();
            let mut other = config();
            other.model = "should-not-land".into();
            let err = save(&path, &other).unwrap_err();
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap();

            assert_eq!(err.verb, "保存");
            assert!(err.message().contains("保存失败"), "{}", err.message());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        }
    }

    #[test]
    fn clear_returns_ok_and_read_becomes_missing() {
        let path = temp_path("clear");
        save(&path, &config()).unwrap();
        clear(&path).unwrap();
        assert_eq!(read(&path), FileRead::Missing);
        let r = resolve(read(&path), &EnvView::default());
        // parts 全空 → 回填规则会把设置页的三个输入框清空。
        assert_eq!(r.parts, ConfigParts::default());
        assert!(clear(&path).is_ok(), "文件不在也算清除成功");
    }

    #[test]
    fn empty_key_on_save_keeps_the_stored_key() {
        let stored = ConfigParts {
            base_url: Some(DEFAULT_BASE_URL.into()),
            model: Some(DEFAULT_MODEL.into()),
            api_key: Some("sk-stored-abcd".into()),
        };
        let form = FormValues {
            base_url: " https://api.example.com/v1/ ".into(),
            model: " qwen-max ".into(),
            api_key: "   ".into(),
        };
        let merged = merge_form(&form, &stored).unwrap();
        assert_eq!(merged.api_key, "sk-stored-abcd");
        assert_eq!(merged.base_url, "https://api.example.com/v1");
        assert_eq!(merged.model, "qwen-max");

        let no_stored = ConfigParts::default();
        assert_eq!(
            merge_form(&form, &no_stored).unwrap_err(),
            RejectReason::EmptyKey
        );
        let bad_url = FormValues {
            base_url: "api.example.com".into(),
            ..form
        };
        assert_eq!(
            merge_form(&bad_url, &stored).unwrap_err(),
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
        // 小，但没有小到让推理模型把预算全花在思考上（16 就会）。
        assert!(
            (16..=128).contains(&req.max_tokens),
            "max_tokens={}",
            req.max_tokens
        );
    }

    fn chunks(
        items: Vec<Result<llm::Chunk, llm::ProviderError>>,
    ) -> impl futures::Stream<Item = Result<llm::Chunk, llm::ProviderError>> + Unpin {
        futures::stream::iter(items)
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
