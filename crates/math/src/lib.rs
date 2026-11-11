//! LaTeX formulas for the Wiki reader.
//!
//! Markdown carries formulas as text (`$\det(A-\lambda I)=0$`), which is right
//! for the file but wrong for a reader. This crate turns that text into SVG so
//! the desktop app can paint it.
//!
//! ## Why a sidecar
//!
//! There is no usable pure-Rust TeX math typesetter, and the alternatives that
//! exist (bundling a WebView, calling out to a LaTeX toolchain) are heavier than
//! the app itself. MathJax is the reference implementation for TeX → SVG, and
//! running it in a long-lived `node` child mirrors what [`ueberneon_verify`]
//! already does with SymPy: a missing runtime degrades the feature, never the
//! app.
//!
//! ## What this can and cannot do
//!
//! **Can** — anything MathJax's `AllPackages` accepts, rendered as vector paths
//! with the theme colour baked in.
//!
//! **Cannot** — report a semantic error. MathJax paints unparsable input red
//! instead of failing; the sidecar turns that into an error so the caller can
//! fall back to the LaTeX source (which a human can at least read and fix).
//!
//! **Not handled here** — inline baseline alignment. The SVG is a standalone
//! box; where it sits relative to the surrounding line is the renderer's
//! problem.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};

pub mod latex;

/// The sidecar script, embedded so there is no external file to install.
pub const SIDECAR_SCRIPT: &str = include_str!("../js/mathjax_sidecar.cjs");

/// A rendered formula, ready to be turned into an image.
#[derive(Debug, Clone, PartialEq)]
pub struct Formula {
    /// A standalone `<svg>` document.
    pub svg: String,
    pub width_px: f32,
    pub height_px: f32,
}

impl Formula {
    /// Identity for the image cache: two formulas with the same SVG are the same
    /// image, whatever produced them.
    pub fn cache_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.svg.hash(&mut hasher);
        self.width_px.to_bits().hash(&mut hasher);
        self.height_px.to_bits().hash(&mut hasher);
        hasher.finish()
    }
}

/// A formula renderer.
///
/// `Send` but not `Sync`, like [`ueberneon_verify::Verifier`]: it owns a child
/// process, so it is used behind `&mut`. Rendering is serialised anyway.
pub trait MathRenderer: Send {
    /// Identifier for logs and the UI, e.g. `"MathJax 3.2.2"` or `"none"`.
    fn label(&self) -> String;
    /// Whether a render attempt can succeed at all.
    fn available(&self) -> bool;
    /// Render `tex` at `size_px` font size, painted `color` (a CSS colour).
    /// `None` means "render failed" — the caller must keep the source text.
    fn render(&mut self, tex: &str, display: bool, size_px: f32, color: &str) -> Option<Formula>;
}

/// Default: no rendering at all. Not an error — the reader falls back to LaTeX
/// source, which is exactly what the app did before this crate existed.
pub struct NoopMath;

impl MathRenderer for NoopMath {
    fn label(&self) -> String {
        "none".to_string()
    }

    fn available(&self) -> bool {
        false
    }

    fn render(&mut self, _: &str, _: bool, _: f32, _: &str) -> Option<Formula> {
        None
    }
}

// ── MathJax sidecar ────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct SidecarConfig {
    /// Node executable.
    pub node: String,
    /// Path of the sidecar script on disk.
    pub script_path: std::path::PathBuf,
    /// Directory containing `node_modules/mathjax-full`.
    pub module_root: std::path::PathBuf,
    /// Per-request deadline. A pathological formula must not hang the UI.
    pub timeout: Duration,
}

/// Renders formulas in a long-lived `node` child process.
pub struct MathjaxRenderer {
    config: SidecarConfig,
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    lines: Option<Receiver<std::result::Result<String, String>>>,
    next_id: AtomicU64,
    version: Option<String>,
    /// A formula costs ~10ms and the same one appears on every frame.
    cache: HashMap<CacheKey, Option<Formula>>,
    /// Set after a transport failure so a broken sidecar is not respawned on
    /// every single frame (that would be a fork bomb with a pretty face).
    broken: Option<String>,
}

type CacheKey = (String, bool, u32, String);

impl MathjaxRenderer {
    pub fn new(config: SidecarConfig) -> Self {
        Self {
            config,
            child: None,
            stdin: None,
            lines: None,
            next_id: AtomicU64::new(1),
            version: None,
            cache: HashMap::new(),
            broken: None,
        }
    }

    /// Write the sidecar script for `config_dir` and point it at `module_root`.
    ///
    /// The script is rewritten on every start: it is versioned with the binary,
    /// and a stale copy would silently render with last release's rules.
    pub fn install(
        config_dir: &std::path::Path,
        module_root: &std::path::Path,
        node: impl Into<String>,
    ) -> Result<Self> {
        std::fs::create_dir_all(config_dir)
            .with_context(|| format!("创建目录失败: {}", config_dir.display()))?;
        let script_path = config_dir.join("mathjax_sidecar.cjs");
        std::fs::write(&script_path, SIDECAR_SCRIPT)
            .with_context(|| format!("写入 sidecar 脚本失败: {}", script_path.display()))?;
        Ok(Self::new(SidecarConfig {
            node: node.into(),
            script_path,
            module_root: module_root.to_path_buf(),
            timeout: Duration::from_secs(10),
        }))
    }

    /// Whether `node_modules/mathjax-full` is where the sidecar expects it.
    /// A missing module is the normal state before `scripts/setup-math.sh` runs.
    pub fn module_present(module_root: &std::path::Path) -> bool {
        module_root.join("node_modules/mathjax-full").is_dir()
    }

    fn spawn(&mut self) -> Result<()> {
        let mut child = Command::new(&self.config.node)
            .arg(&self.config.script_path)
            .arg(&self.config.module_root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("启动 {} 失败", self.config.node))?;

        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| anyhow!("读取 sidecar stdout 失败"))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| anyhow!("写入 sidecar stdin 失败"))?;

        let (tx, rx) = channel();
        std::thread::Builder::new()
            .name("mathjax-sidecar-reader".into())
            .spawn(move || read_lines(stdout, tx))
            .context("启动 sidecar 读取线程失败")?;

        self.child = Some(child);
        self.stdin = Some(stdin);
        self.lines = Some(rx);

        match self.read_line() {
            Ok(line) => {
                let hello: serde_json::Value = serde_json::from_str(&line)
                    .map_err(|e| anyhow!("sidecar 握手不是 JSON: {e}"))?;
                if hello.get("ready").and_then(|r| r.as_bool()) != Some(true) {
                    let err = hello
                        .get("error")
                        .and_then(|e| e.as_str())
                        .unwrap_or("未知原因")
                        .to_string();
                    self.shutdown();
                    return Err(anyhow!("sidecar 未就绪: {err}"));
                }
                self.version = hello
                    .get("mathjax")
                    .and_then(|v| v.as_str())
                    .map(|v| v.to_string());
            }
            Err(e) => {
                self.shutdown();
                return Err(e);
            }
        }
        Ok(())
    }

    fn read_line(&mut self) -> Result<String> {
        let receiver = self
            .lines
            .as_ref()
            .ok_or_else(|| anyhow!("sidecar 未启动"))?;
        match receiver.recv_timeout(self.config.timeout) {
            Ok(Ok(line)) => Ok(line),
            Ok(Err(e)) => Err(anyhow!("sidecar 读取失败: {e}")),
            Err(RecvTimeoutError::Timeout) => {
                Err(anyhow!("sidecar 超时（{:?}）", self.config.timeout))
            }
            Err(RecvTimeoutError::Disconnected) => Err(anyhow!("sidecar 已退出")),
        }
    }

    fn shutdown(&mut self) {
        self.stdin = None;
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.lines = None;
    }

    fn request(&mut self, tex: &str, display: bool, size_px: f32, color: &str) -> Result<Formula> {
        if self.child.is_none() {
            self.spawn()?;
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let payload = serde_json::json!({
            "id": id.to_string(),
            "tex": tex,
            "display": display,
            "size_px": size_px,
            "color": color,
        });
        let mut line = payload.to_string();
        line.push('\n');
        {
            let stdin = self
                .stdin
                .as_mut()
                .ok_or_else(|| anyhow!("sidecar 未启动"))?;
            stdin
                .write_all(line.as_bytes())
                .and_then(|_| stdin.flush())
                .map_err(|e| anyhow!("写入 sidecar 失败: {e}"))?;
        }

        let response = self.read_line()?;
        let value: serde_json::Value =
            serde_json::from_str(&response).map_err(|e| anyhow!("sidecar 响应不是 JSON: {e}"))?;
        if value.get("ok").and_then(|o| o.as_bool()) != Some(true) {
            let error = value
                .get("error")
                .and_then(|e| e.as_str())
                .unwrap_or("未知错误")
                .to_string();
            // A parse error is about this formula only; the sidecar is healthy.
            return Err(anyhow!("{error}"));
        }
        let svg = value
            .get("svg")
            .and_then(|s| s.as_str())
            .ok_or_else(|| anyhow!("sidecar 响应缺少 svg"))?
            .to_string();
        let width_px = value
            .get("width_px")
            .and_then(|w| w.as_f64())
            .unwrap_or(0.0) as f32;
        let height_px = value
            .get("height_px")
            .and_then(|h| h.as_f64())
            .unwrap_or(0.0) as f32;
        Ok(Formula {
            svg,
            width_px,
            height_px,
        })
    }
}

impl MathRenderer for MathjaxRenderer {
    fn label(&self) -> String {
        match &self.version {
            Some(version) => format!("MathJax {version}"),
            None => "MathJax".to_string(),
        }
    }

    fn available(&self) -> bool {
        self.broken.is_none() && MathjaxRenderer::module_present(&self.config.module_root)
    }

    fn render(&mut self, tex: &str, display: bool, size_px: f32, color: &str) -> Option<Formula> {
        if self.broken.is_some() {
            return None;
        }
        let key: CacheKey = (
            tex.to_string(),
            display,
            (size_px * 10.0) as u32,
            color.to_string(),
        );
        if let Some(cached) = self.cache.get(&key) {
            return cached.clone();
        }

        let rendered = match self.request(tex, display, size_px, color) {
            Ok(formula) => Some(formula),
            Err(e) => {
                let reason = e.to_string();
                // A parse failure is about this formula only; the sidecar is
                // healthy and the result is cached so the same broken formula is
                // not re-sent every frame.
                // Anything else is a transport failure: poison the renderer so
                // the app stops paying for a child that is not coming back.
                if !reason.contains("无法解析") {
                    self.shutdown();
                    self.broken = Some(reason);
                }
                warn(&e);
                None
            }
        };
        self.cache.insert(key, rendered.clone());
        rendered
    }
}

fn warn(error: &anyhow::Error) {
    // No tracing dependency here on purpose: this crate is called from the UI
    // thread and a stderr line is enough to diagnose a missing sidecar.
    eprintln!("[pkos] 公式渲染失败: {error}");
}

impl Drop for MathjaxRenderer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Drain child stdout into a channel. Own thread so a hung child cannot block
/// the caller: the caller uses `recv_timeout` instead.
fn read_lines(
    stdout: ChildStdout,
    tx: std::sync::mpsc::Sender<std::result::Result<String, String>>,
) {
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => {
                let _ = tx.send(Err("sidecar 关闭了 stdout".to_string()));
                return;
            }
            Ok(_) => {
                let trimmed = line.trim_end().to_string();
                if trimmed.is_empty() {
                    continue;
                }
                if tx.send(Ok(trimmed)).is_err() {
                    return;
                }
            }
            Err(e) => {
                let _ = tx.send(Err(e.to_string()));
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where `scripts/setup-math.sh` installs MathJax. `None` means the optional
    /// runtime is absent and rendering tests are skipped.
    fn module_root() -> Option<std::path::PathBuf> {
        if let Ok(root) = std::env::var("UEBERNEON_MATH_ROOT") {
            return Some(root.into());
        }
        let home = std::env::var("HOME").ok()?;
        let root = std::path::PathBuf::from(home)
            .join(".ueberneon")
            .join("knowledge-os")
            .join("sidecars")
            .join("math");
        MathjaxRenderer::module_present(&root).then_some(root)
    }

    fn renderer() -> Option<MathjaxRenderer> {
        let root = module_root()?;
        let dir = std::env::temp_dir().join(format!(
            "ueberneon-math-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let renderer = MathjaxRenderer::install(&dir, &root, "node").ok()?;
        Some(renderer)
    }

    #[test]
    fn renders_a_real_formula_with_mathjax() {
        let Some(mut renderer) = renderer() else {
            eprintln!("跳过：未安装 MathJax（先跑 scripts/setup-math.sh）");
            return;
        };

        let formula = renderer
            .render("\\det(A-\\lambda I)=0", false, 14.0, "#222222")
            .expect("a valid formula must render");
        assert!(formula.svg.starts_with("<svg"), "{}", formula.svg);
        assert!(
            formula.svg.contains("#222222"),
            "the theme colour must be baked in, not left as currentColor"
        );
        assert!(
            formula.width_px > 10.0 && formula.height_px > 5.0,
            "px dimensions come from the viewBox: {}x{}",
            formula.width_px,
            formula.height_px
        );
        assert!(renderer.label().starts_with("MathJax"));

        // Broken LaTeX must not take the renderer down with it: the reader keeps
        // the source text for that one formula and keeps working.
        assert!(
            renderer
                .render("\\notacommand{x}", false, 14.0, "#222222")
                .is_none()
        );
        assert!(
            renderer.render("x^2", false, 14.0, "#222222").is_some(),
            "the sidecar must still be usable after a parse error"
        );
    }

    #[test]
    fn noop_renderer_never_claims_a_formula() {
        let mut noop = NoopMath;
        assert!(!noop.available());
        assert!(noop.render("x^2", false, 14.0, "#000000").is_none());
        assert_eq!(noop.label(), "none");
    }
}
