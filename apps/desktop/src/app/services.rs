//! 服务装配：工作区打开、模型/校验器/数学渲染的构建与重载。

use super::*;

impl Services {
    pub fn local(pending_import: Option<PathBuf>) -> anyhow::Result<Self> {
        Self::at(
            ueberneon_storage::filesystem::Workspace::default_local()?,
            pending_import,
        )
    }

    /// Services over an explicit workspace.
    ///
    /// Exists so tests (and a future "open another profile" path) do not have to
    /// touch `~/.ueberneon/knowledge-os`.
    pub fn at(
        workspace: ueberneon_storage::filesystem::Workspace,
        pending_import: Option<PathBuf>,
    ) -> anyhow::Result<Self> {
        let root = workspace.root().display().to_string();
        let store = Arc::new(Store::open(workspace)?);
        // 项目 = 目录之前的孤儿概念：正文页挂在项目之外（或干脆没有页），
        // 任何项目视图都不显示它们。启动时收掉。Agent 现在建概念也带项目，
        // 不会再长新的。
        match store.sweep_orphan_concepts() {
            Ok(0) => {}
            Ok(count) => eprintln!("[pkos] 清掉 {count} 个没有归属的概念"),
            Err(error) => eprintln!("[pkos] 清理孤儿概念失败: {error}"),
        }
        // A process that died mid-import leaves runs claiming to be running
        // forever; nothing else would ever close them.
        if let Err(e) = store.fail_stale_runs() {
            eprintln!("[pkos] 清理僵死的导入任务失败: {e}");
        }
        let (verifier, verifier_label) = build_verifier(&root);
        let (math, math_label) = build_math(&root);
        Ok(Self {
            knowledge: Arc::new(SqliteKnowledgeService::new(store.clone())),
            learner: Arc::new(SqliteLearnerService::new(store.clone())),
            material: Arc::new(MaterialService::new(store)),
            workspace_root: root,
            pending_import,
            verifier,
            verifier_label,
            math,
            math_label,
        })
    }
}

/// Build a provider and run `fut` on a fresh current-thread tokio runtime.
///
/// `reqwest` needs a reactor and GPUI's executor is not tokio, so the runtime is
/// created inside the background task. Kept in one place so the two scan levels
/// cannot drift apart.
pub(crate) fn run_with_llm<T, F, Fut>(config: model::LlmConfig, f: F) -> anyhow::Result<T>
where
    F: FnOnce(std::sync::Arc<dyn llm::Provider>) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<T>>,
{
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async move {
        let provider = model::provider_for(&config).map_err(anyhow::Error::msg)?;
        f(std::sync::Arc::from(provider)).await
    })
}

/// Build the verifier once at startup.
///
/// Probe, don't assume: SymPy may be missing, and a missing verifier is a
/// normal state (derivations stay `unverified`), not an error.
pub(crate) fn build_verifier(
    workspace_root: &str,
) -> (Arc<std::sync::Mutex<Box<dyn Verifier>>>, String) {
    let dir = std::path::Path::new(workspace_root)
        .join(".app")
        .join("verify");
    match SympyVerifier::install(&dir, "python3") {
        Ok(mut verifier) => {
            if verifier.probe() {
                let label = verifier.id();
                (
                    Arc::new(std::sync::Mutex::new(
                        Box::new(verifier) as Box<dyn Verifier>
                    )),
                    label,
                )
            } else {
                (
                    Arc::new(std::sync::Mutex::new(
                        Box::new(ueberneon_verify::NoopVerifier) as Box<dyn Verifier>,
                    )),
                    "未安装 sympy".to_string(),
                )
            }
        }
        Err(_) => (
            Arc::new(std::sync::Mutex::new(
                Box::new(ueberneon_verify::NoopVerifier) as Box<dyn Verifier>,
            )),
            "未安装 sympy".to_string(),
        ),
    }
}

/// Where `scripts/setup-math.sh` puts MathJax.
pub(in crate::app) fn math_module_root() -> PathBuf {
    if let Ok(root) = std::env::var("UEBERNEON_MATH_ROOT") {
        return PathBuf::from(root);
    }
    let home = std::env::var("HOME").unwrap_or_default();
    PathBuf::from(home)
        .join(".ueberneon")
        .join("knowledge-os")
        .join("sidecars")
        .join("math")
}

/// Optional LaTeX rendering. Absent MathJax means formulas stay LaTeX source —
/// the same text the author wrote, which is readable enough to keep the app
/// usable and ugly.
pub(crate) fn build_math(
    workspace_root: &str,
) -> (Arc<std::sync::Mutex<Box<dyn MathRenderer>>>, String) {
    let noop = |label: String| {
        (
            Arc::new(std::sync::Mutex::new(
                Box::new(NoopMath) as Box<dyn MathRenderer>
            )),
            label,
        )
    };
    let module_root = math_module_root();
    if !MathjaxRenderer::module_present(&module_root) {
        return noop("未安装 MathJax（scripts/setup-math.sh）".to_string());
    }
    let dir = std::path::Path::new(workspace_root)
        .join(".app")
        .join("math");
    match MathjaxRenderer::install(&dir, &module_root, "node") {
        Ok(renderer) => (
            Arc::new(std::sync::Mutex::new(
                Box::new(renderer) as Box<dyn MathRenderer>
            )),
            "MathJax".to_string(),
        ),
        Err(e) => noop(format!("公式渲染不可用: {e}")),
    }
}
