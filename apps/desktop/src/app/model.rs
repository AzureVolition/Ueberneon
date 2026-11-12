//! 模型配置：决定「用哪个模型」。
//!
//! 两个来源、一条规则（详见 `docs/changes/2026-11-12-llm-settings.md`）：
//! `~/.ueberneon/llm.json` 存在即为权威；不存在才看环境变量。
//!
//! 两条不能动的理由：
//!
//! - **key 不进 SQLite**：数据库会被备份、拷走、发给别人，key 会跟着走。
//! - **文件 0600**：同一台机器上的其它进程看得见明文。
//!
//! 这一层只做「解析出配置」与「说清为什么没有」。真正发请求的是 [`provider_for`]，
//! 它必须在 tokio runtime 内调用（`reqwest` 需要 reactor，GPUI 的 executor 不是 tokio）。

// 本模块的形状一次定完（见变更文档 §4.3），但有些部分要到后续 commit 才接上：
// 文件层（步骤 3）用 `parts` / `ConfigSource::File` / `ConfigProblem::NoHome` / `set_var_names`，
// 设置页（步骤 5）用 `four_tail` / `KeyOrigin::var_name`。
// **步骤 5 收尾时必须删掉这行 allow**（那时全部有读者）。
#![allow(dead_code)]

use std::path::PathBuf;

/// 环境变量名只在这里写一次：界面、错误文案、测试都用同一份。
pub const ENV_API_KEY: &str = "UEBERNEON_LLM_API_KEY";
pub const ENV_OPENAI_KEY: &str = "OPENAI_API_KEY";
pub const ENV_BASE_URL: &str = "UEBERNEON_LLM_BASE_URL";
pub const ENV_MODEL: &str = "UEBERNEON_LLM_MODEL";

pub const DEFAULT_BASE_URL: &str = "https://api.openai.com/v1";
pub const DEFAULT_MODEL: &str = "gpt-4o-mini";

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

/// 配置从哪里来。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigSource {
    File(PathBuf),
    Env(KeyOrigin),
    None,
}

/// 「现在没有可用配置」的原因。**只**出现在 [`Resolution::problem`] 里。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigProblem {
    NoHome,
    BadBaseUrl { value: String, from: BadUrlFrom },
}

impl ConfigProblem {
    /// 来源行用的短句。细节（路径、变量名）也在这里一次给全。
    pub fn short(&self) -> String {
        match self {
            Self::NoHome => "无法定位 HOME，模型配置不可用".to_string(),
            Self::BadBaseUrl { value, from } => {
                format!("接口地址不是 http(s)：{value}（{}）", from.describe())
            }
        }
    }
}

/// 非法 `base_url` 是从哪来的——否则用户不知道去改 `llm.json` 还是 `.zshrc`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BadUrlFrom {
    Env(&'static str),
}

impl BadUrlFrom {
    fn describe(&self) -> String {
        match self {
            Self::Env(name) => format!("来自环境变量 {name}"),
        }
    }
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

// ── 解析 ───────────────────────────────────────────────────────────────────

/// 只用环境变量解析（文件层在下一个 commit 里接进来）。
pub fn resolve(env: &EnvView) -> Resolution {
    let parts = ConfigParts {
        base_url: env.base_url.clone(),
        model: env.model.clone(),
        api_key: env.key.as_ref().map(|(_, k)| k.clone()),
    };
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

/// 当前生效的配置。
///
/// 每次 LLM 动作都重新解析，所以改完配置不用重启。解析不读盘（文件层还没接）；
/// 接上之后也只有一次 `stat` + 一次几百字节的读，发生在用户点击时，不在渲染路径上。
pub fn current() -> Resolution {
    resolve(&EnvView::from_process())
}

/// 要发请求了：把配置解析出来，没有就把原因写进状态栏并返回 `None`。
///
/// 五个动作点都用它，避免每个调用点各自拼一遍同样的错误文案。
#[cfg(test)]
mod tests {
    use super::*;

    fn pairs<'a>(items: &'a [(&'a str, &'a str)]) -> Vec<(&'a str, String)> {
        items.iter().map(|(k, v)| (*k, v.to_string())).collect()
    }

    /// 搬家等价性：`scan.rs` 原来的 `from_env` 有三种组合，这里逐条守住。
    #[test]
    fn env_only_matches_today() {
        // 只有 key：base_url / model 走默认值。
        let only_key = EnvView::from_pairs(&pairs(&[(ENV_API_KEY, "sk-test-123456")]));
        let r = resolve(&only_key);
        let cfg = r.config.unwrap();
        assert_eq!(cfg.base_url, DEFAULT_BASE_URL);
        assert_eq!(cfg.model, DEFAULT_MODEL);
        assert_eq!(r.source, ConfigSource::Env(KeyOrigin::UeberneonEnv));

        // 只有 OPENAI_API_KEY：同样可用，来源不同。
        let openai = EnvView::from_pairs(&pairs(&[(ENV_OPENAI_KEY, "sk-openai-1234")]));
        let r = resolve(&openai);
        assert_eq!(r.source, ConfigSource::Env(KeyOrigin::OpenAiEnv));
        assert_eq!(r.config.unwrap().model, DEFAULT_MODEL);

        // 自定义网关：base_url / model 都生效，值与传入的一致（去掉结尾 /）。
        let custom = EnvView::from_pairs(&pairs(&[
            (ENV_API_KEY, "sk-test-123456"),
            (ENV_BASE_URL, "http://127.0.0.1:8000/v1/"),
            (ENV_MODEL, "qwen-max"),
        ]));
        let r = resolve(&custom);
        let cfg = r.config.unwrap();
        assert_eq!(cfg.base_url, "http://127.0.0.1:8000/v1");
        assert_eq!(cfg.model, "qwen-max");
    }

    #[test]
    fn describe_names_the_env_variable() {
        let env = EnvView::from_pairs(&pairs(&[(ENV_OPENAI_KEY, "sk-openai-1234")]));
        let r = resolve(&env);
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
            base_url: DEFAULT_BASE_URL.to_string(),
            model: DEFAULT_MODEL.to_string(),
            api_key: "sk-secret-abcd1234".to_string(),
        };
        let debug = format!("{cfg:?}");
        assert!(!debug.contains("sk-secret-abcd1234"), "{debug}");
        assert!(debug.contains("sk-…1234"), "{debug}");
        assert_eq!(four_tail(&cfg.api_key).as_deref(), Some("1234"));
    }

    #[test]
    fn unset_environment_is_unconfigured_not_an_error() {
        let r = resolve(&EnvView::default());
        assert!(r.config.is_none());
        assert!(r.problem.is_none());
        assert_eq!(r.source, ConfigSource::None);
        assert_eq!(r.describe(), "未配置模型 · 见设置 → 模型");
    }

    #[test]
    fn bad_base_url_is_a_problem_from_the_env() {
        let env = EnvView::from_pairs(&pairs(&[
            (ENV_API_KEY, "sk-test-123456"),
            (ENV_BASE_URL, "api.example.com"),
        ]));
        let r = resolve(&env);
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
    fn set_var_names_only_lists_what_was_set() {
        let env = EnvView::from_pairs(&pairs(&[(ENV_MODEL, "qwen-max")]));
        assert_eq!(env.set_var_names(), vec![ENV_MODEL]);
        let both = EnvView::from_pairs(&pairs(&[
            (ENV_API_KEY, "sk-a-123456"),
            (ENV_OPENAI_KEY, "sk-b-123456"),
        ]));
        assert_eq!(both.set_var_names(), vec![ENV_API_KEY]);
    }
}
