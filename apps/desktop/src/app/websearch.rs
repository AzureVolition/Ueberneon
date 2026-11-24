//! 网页获取：配置落在哪、怎么搜一次、怎么抓一页。
//!
//! 与模型配置**分开一个文件**（`~/.ueberneon/web-search.json`，`llm.json` 照旧）：
//! 一个回答「去哪取材料」，一个回答「用谁想」。混在一个文件里，改 token 会连带
//! 重写模型的 key，一次手滑两处全废。
//!
//! 几条不能动的理由（与 `model.rs` 同源）：
//!
//! - **token 不进 SQLite**：库会被备份、拷走。
//! - **文件 0600**：同机器的其它进程看得见明文。
//! - **`Debug` 打码**：`{:?}` 会进日志、panic 信息、测试失败输出。
//! - **认不出的 provider 名字不静默替换**：存了什么就报什么，让它坏得看得见。
//!
//! 这一层也负责**在 GPUI 线程外发请求**：`reqwest` 需要 reactor，而 GPUI 的 executor
//! 不是 tokio，所以每次调用自建一个 current-thread runtime（与 `model::list_models` 同款）。

use std::path::{Path, PathBuf};
use std::time::Duration;

use ueberneon_providers::websearch::{self, FetchedPage, WebHit};

/// 配置文件在 `$HOME` 下的相对位置。
const CONFIG_RELATIVE: &str = ".ueberneon/web-search.json";

/// 一次搜索 / 一次抓取的上限。超时即报错，不重试、不阻塞界面。
const NET_TIMEOUT: Duration = Duration::from_secs(20);

/// 一次列几条结果。拍板值（见 `docs/changes/2026-11-13-we-a2-web-fetch.md` §7）。
pub const RESULT_LIMIT: usize = 10;

/// 保存下来的网页获取配置。
#[derive(Clone, PartialEq, Eq)]
pub struct WebConfig {
    /// provider 的稳定短名（`duckduckgo` / `brave`）。
    pub provider: String,
    /// Brave 要它，DuckDuckGo 不用。空串与 `None` 等价。
    pub token: Option<String>,
}

impl Default for WebConfig {
    fn default() -> Self {
        Self {
            provider: websearch::default_provider_name().to_string(),
            token: None,
        }
    }
}

/// 手写 `Debug`：默认派生会把 token 打进日志与 panic 输出。
impl std::fmt::Debug for WebConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebConfig")
            .field("provider", &self.provider)
            .field("token", &self.token.as_deref().map(mask))
            .finish()
    }
}

/// `bsk-xxxxxxxx4f2a` → `bsk-…4f2a`；太短就整体遮住，不给出「只剩三位」的假打码。
pub fn mask(token: &str) -> String {
    let n = token.chars().count();
    if n <= 8 {
        return "…".to_string();
    }
    let head: String = token.chars().take(3).collect();
    let tail: String = token.chars().skip(n - 4).collect();
    format!("{head}…{tail}")
}

/// 一次读盘的结果：能用就给出配置，读不懂就说清为什么（并退回默认值）。
#[derive(Debug, Clone)]
pub struct Loaded {
    pub config: WebConfig,
    /// 文件在但读不懂时的说明。`None` = 没毛病（文件不存在也算没毛病）。
    pub problem: Option<String>,
}

/// 纯函数：不给 `HOME` 就没有路径，也不退到 `/tmp`（把 token 写进 `/tmp` 更糟）。
pub fn default_path(home: Option<&Path>) -> Option<PathBuf> {
    home.map(|home| home.join(CONFIG_RELATIVE))
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// 读配置。文件不存在 → 默认值（DuckDuckGo、无 token），这不是错误。
pub fn load_at(path: Option<&Path>) -> Loaded {
    let Some(path) = path else {
        return Loaded {
            config: WebConfig::default(),
            problem: Some("无法定位 HOME，网页获取配置不可用".to_string()),
        };
    };
    let raw = match std::fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Loaded {
                config: WebConfig::default(),
                problem: None,
            };
        }
        Err(e) => {
            return Loaded {
                config: WebConfig::default(),
                problem: Some(format!("读取失败：{e}")),
            };
        }
    };
    match parse(&raw) {
        Ok(config) => Loaded {
            config,
            problem: None,
        },
        Err(problem) => Loaded {
            config: WebConfig::default(),
            problem: Some(problem),
        },
    }
}

/// 默认来源的名。界面文案与测试都用它，不再各处写死字符串。
pub fn default_provider_name() -> &'static str {
    websearch::default_provider_name()
}

pub fn load() -> Loaded {
    load_at(default_path(home_dir().as_deref()).as_deref())
}

/// 从 JSON 文本解析。空 provider 视为「没配」→ 用默认值。
pub fn parse(raw: &str) -> Result<WebConfig, String> {
    let value: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| format!("配置文件不是合法 JSON：{e}"))?;
    let provider = value
        .get("provider")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| websearch::default_provider_name().to_string());
    let token = value
        .get("token")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string);
    Ok(WebConfig { provider, token })
}

/// 写盘：原子写 + 0600。失败时原文件保持原内容。
pub fn save_at(path: &Path, config: &WebConfig) -> Result<(), String> {
    let body = serde_json::to_string_pretty(&serde_json::json!({
        "provider": config.provider,
        "token": config.token,
    }))
    .map_err(|e| format!("序列化失败：{e}"))?;
    crate::app::model::write_atomic(path, &format!("{body}\n")).map_err(|e| e.message())
}

/// 当前路径（用于写盘）。拿不到 `HOME` 就报错，不写别处。
pub fn save_path() -> Result<PathBuf, String> {
    default_path(home_dir().as_deref()).ok_or_else(|| "无法定位 HOME，配置未保存".to_string())
}

/// 搜一次。整段跑在自建 runtime 上，调用方（界面）不需要是 async。
pub fn search(provider: &str, token: Option<&str>, query: &str) -> Result<Vec<WebHit>, String> {
    let provider = provider.to_string();
    let token = token.map(str::to_string);
    let query = query.trim().to_string();
    run(async move { websearch::search(&provider, token.as_deref(), &query, RESULT_LIMIT).await })
}

/// 抓一页。返回的 `final_url` 是**重定向之后**的地址，必须用它当 locator。
pub fn fetch(url: &str) -> Result<FetchedPage, String> {
    let url = url.to_string();
    run(async move { websearch::fetch::fetch_page(&url).await })
}

/// 用系统默认浏览器打开一个 http(s) 地址。
///
/// 逃生口的一半：派生文本永远不是唯一路径，抓回来的页面必须能回到原网页。
/// 只放行 http(s)——这是「打开网页」，不是「执行任意参数」。
pub fn open_in_browser(url: &str) -> Result<(), String> {
    let url = url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(format!("只支持 http(s) 地址，收到：{url}"));
    }
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut c = std::process::Command::new("open");
        c.arg(url);
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(url);
        c
    };
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", "start", "", url]);
        c
    };
    command
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("打开浏览器失败：{e}"))
}

/// 建一个 current-thread runtime 跑完 `fut`，带超时。
///
/// 错误一律转成一句能给人看的中文：界面只负责显示，不再解释 HTTP。
fn run<T, F>(fut: F) -> Result<T, String>
where
    F: std::future::Future<Output = Result<T, ueberneon_providers::ProviderError>>,
{
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("无法启动网络运行时：{e}"))?;
    match runtime.block_on(async { tokio::time::timeout(NET_TIMEOUT, fut).await }) {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err(format!("请求超时（>{} 秒）", NET_TIMEOUT.as_secs())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "pkos-webcfg-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_missing_file_is_the_default_not_an_error() {
        let dir = temp_dir("missing");
        let loaded = load_at(Some(&dir.join("web-search.json")));
        assert_eq!(loaded.config, WebConfig::default());
        assert_eq!(
            loaded.config.provider,
            websearch::default_provider_name(),
            "没有文件时用默认来源"
        );
        assert!(loaded.config.token.is_none());
        assert!(loaded.problem.is_none(), "文件不存在不是问题");
    }

    #[test]
    fn saving_and_loading_round_trips_the_token() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("web-search.json");
        let config = WebConfig {
            provider: "brave".into(),
            token: Some("bsk-abcdefgh1234".into()),
        };
        save_at(&path, &config).unwrap();
        let loaded = load_at(Some(&path));
        assert_eq!(loaded.config, config);
        assert!(loaded.problem.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn the_config_file_is_not_world_readable() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = temp_dir("mode");
        let path = dir.join("web-search.json");
        save_at(
            &path,
            &WebConfig {
                provider: "brave".into(),
                token: Some("bsk-abcdefgh1234".into()),
            },
        )
        .unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "token 不能被同机器其它进程读到");
    }

    #[test]
    fn debug_masks_the_token() {
        let config = WebConfig {
            provider: "brave".into(),
            token: Some("bsk-abcdefgh1234".into()),
        };
        let shown = format!("{config:?}");
        assert!(!shown.contains("abcdefgh"), "日志里不许出现明文：{shown}");
        assert!(shown.contains("bsk…1234"), "但要看得出是哪一个：{shown}");
        assert_eq!(mask("short"), "…", "太短就整体遮住，不留三位");
    }

    #[test]
    fn a_broken_file_falls_back_to_defaults_and_says_why() {
        let dir = temp_dir("broken");
        let path = dir.join("web-search.json");
        std::fs::write(&path, "{ this is not json").unwrap();
        let loaded = load_at(Some(&path));
        assert_eq!(loaded.config, WebConfig::default());
        assert!(loaded.problem.is_some(), "读不懂必须说出来，不能装作没配");
    }

    #[test]
    fn a_blank_provider_or_token_falls_back_instead_of_being_stored_empty() {
        let config = parse(r#"{"provider":"  ","token":"   "}"#).unwrap();
        assert_eq!(config.provider, websearch::default_provider_name());
        assert_eq!(config.token, None);
    }

    #[test]
    fn an_unknown_provider_is_reported_not_silently_replaced() {
        let err = search("mojeek", None, "vector space").expect_err("未知来源必须报错");
        assert!(
            err.contains("未知的搜索来源"),
            "错误里要说清是哪个来源：{err}"
        );
    }

    #[test]
    fn only_http_urls_can_be_opened_in_a_browser() {
        // 不真的拉起浏览器：只验拒绝分支（非法地址必须在 spawn 之前就报错）。
        assert!(open_in_browser("file:///etc/passwd").is_err());
        assert!(open_in_browser("javascript:alert(1)").is_err());
    }

    /// 真连一次（平时跳过：`cargo test -- --ignored` 才跑）。
    ///
    /// 存在理由：默认来源必须**此刻**能用。DuckDuckGo 曾被反爬整页挡掉，
    /// 而全部测试都是夹具，谁也没发现「默认配置一个结果都拿不到」。
    #[test]
    #[ignore = "需要网络"]
    fn the_default_source_answers_a_query() {
        let hits = search(websearch::default_provider_name(), None, "vector space")
            .expect("默认搜索来源应当可用");
        assert!(!hits.is_empty(), "默认来源返回了空结果");
        assert!(
            hits.iter().all(|h| h.url.starts_with("http")),
            "每条结果都要是能直接 GET 的地址"
        );
        // 抓一页试试：搜索能用、抓取却挂掉，一样不算通。
        let page = fetch(&hits[0].url).expect("第一条结果应当抓得下来");
        assert!(!page.bytes.is_empty());
        assert!(page.final_url.starts_with("http"));
    }

    #[test]
    fn without_home_there_is_no_path() {
        assert!(default_path(None).is_none());
        assert_eq!(
            default_path(Some(Path::new("/home/someone"))).unwrap(),
            Path::new("/home/someone")
                .join(".ueberneon")
                .join("web-search.json")
        );
    }
}
