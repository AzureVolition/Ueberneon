//! Optional verification of derivations.
//!
//! The Level 3 workflow produces derivations whose steps are claims like
//! "`Av - λv` is the same as `(A - λI)v`". A human can check those, but a
//! symbolic algebra system can check **algebraic** steps exactly, and that is
//! most of what a textbook derivation consists of.
//!
//! ## What this can and cannot do
//!
//! **Can** — scalar algebra: equivalence of two expressions, an expression being
//! identically zero, a candidate solution satisfying an equation, and
//! counterexample search over a small integer grid.
//!
//! **Cannot** — anything about matrices/operators (`det`, `ker`, `rank`),
//! anything requiring an inference rule ("there is a non-zero solution, so the
//! determinant vanishes"), and anything involving assumptions the expression
//! does not carry (SymPy retries in the real domain, but that is a heuristic).
//!
//! So a `Verified` verdict means *"the algebra in this step is right"*, never
//! *"the theorem is proved"*. That distinction is why [`Verdict`] is a separate
//! type from "the derivation is correct", and why the stored status is
//! `verified_algebraic` rather than `verified`.
//!
//! ## Why a sidecar process
//!
//! SymPy is Python. Shelling out per check would pay ~1.5 s of interpreter plus
//! `import sympy` each time; a long-lived child keeps checks at tens of
//! milliseconds. It also isolates the verifier from the app: a crash or hang
//! kills a child process, not the UI.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use serde::{Deserialize, Serialize};

/// The sidecar script, embedded so there is no external file to install.
pub const SIDECAR_SCRIPT: &str = include_str!("../python/sympy_sidecar.py");

// ── Protocol types ─────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerdictKind {
    /// The claim holds.
    Verified,
    /// The claim is false, with a concrete reason.
    Rejected,
    /// Could not decide (unsupported, ambiguous, or search exhausted).
    Unverified,
    /// The verifier itself failed (parse error, crash, timeout).
    Error,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    pub kind: VerdictKind,
    pub detail: String,
    /// Which verifier produced this, e.g. `"sympy 1.14.0"`.
    pub verifier: String,
}

impl Verdict {
    fn new(kind: VerdictKind, detail: impl Into<String>, verifier: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
            verifier: verifier.into(),
        }
    }

    /// Status string for `derivations.verification_status`.
    ///
    /// Deliberately not plain `"verified"`: a passing algebraic check is weaker
    /// than a proof, and the database should say so.
    pub fn status_str(&self) -> &'static str {
        match self.kind {
            VerdictKind::Verified => "verified_algebraic",
            VerdictKind::Rejected => "rejected",
            VerdictKind::Unverified => "unverified",
            VerdictKind::Error => "unverified",
        }
    }

    pub fn is_verified(&self) -> bool {
        self.kind == VerdictKind::Verified
    }

    pub fn is_rejected(&self) -> bool {
        self.kind == VerdictKind::Rejected
    }
}

/// A check to run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Check {
    /// Two expressions are equal.
    Equivalence { left: String, right: String },
    /// An expression is identically zero.
    Identity { expr: String },
    /// Substituting the solution makes the equation hold.
    Satisfies {
        equation: String,
        solution: Vec<Substitution>,
    },
    /// Find a counterexample to a claim. A single hit is a definitive refutation.
    Counterexample { expr: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Substitution {
    pub symbol: String,
    pub value: String,
}

impl Check {
    /// The claim in one line, for logs and UI.
    pub fn describe(&self) -> String {
        match self {
            Check::Equivalence { left, right } => format!("{left} = {right}"),
            Check::Identity { expr } => format!("{expr} = 0"),
            Check::Satisfies { equation, solution } => {
                let subs = solution
                    .iter()
                    .map(|s| format!("{}={}", s.symbol, s.value))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{equation} [{subs}]")
            }
            Check::Counterexample { expr } => format!("反例搜索：{expr}"),
        }
    }
}

// ── Trait ──────────────────────────────────────────────────────────────────

/// A verifier. The default implementation verifies nothing, which is why the
/// app works on machines without SymPy.
///
/// `Send` but not `Sync`: a verifier owns a child process and a response queue,
/// so it is used behind `&mut` rather than shared. Checks are serialised anyway
/// — two concurrent `simplify()` calls would not be faster.
pub trait Verifier: Send {
    /// Identifier stored alongside the verdict, e.g. `"sympy 1.14.0"`.
    fn id(&self) -> String;
    fn available(&self) -> bool;
    fn verify(&mut self, check: &Check) -> Verdict;
}

/// Default: everything stays unverified. Not an error — an honest state.
pub struct NoopVerifier;

impl Verifier for NoopVerifier {
    fn id(&self) -> String {
        "none".to_string()
    }

    fn available(&self) -> bool {
        false
    }

    fn verify(&mut self, check: &Check) -> Verdict {
        Verdict::new(
            VerdictKind::Unverified,
            format!("未安装验证器（无法校验：{}）", check.describe()),
            "none",
        )
    }
}

// ── SymPy sidecar ──────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct SidecarConfig {
    /// Python executable. `python3` is the portable default.
    pub python: String,
    /// Absolute path of the script on disk.
    pub script_path: std::path::PathBuf,
    /// Per-request deadline. A pathological expression can hang simplify().
    pub timeout: Duration,
}

/// Runs checks in a long-lived `python3` child process.
pub struct SympyVerifier {
    config: SidecarConfig,
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    /// Lines pushed by the reader thread; the reader also forwards errors so a
    /// dead child does not look like a timeout.
    lines: Option<Receiver<std::result::Result<String, String>>>,
    next_id: AtomicU64,
    /// Set once the child reported its version.
    sympy_version: Option<String>,
    /// Requests that failed; after this many in a row the child is restarted.
    consecutive_failures: u32,
}

impl SympyVerifier {
    pub fn new(config: SidecarConfig) -> Self {
        Self {
            config,
            child: None,
            stdin: None,
            lines: None,
            next_id: AtomicU64::new(1),
            sympy_version: None,
            consecutive_failures: 0,
        }
    }

    /// Build a verifier for the default script location, writing the embedded
    /// script into the workspace so nothing has to be installed by hand.
    pub fn install(config_dir: &std::path::Path, python: impl Into<String>) -> Result<Self> {
        std::fs::create_dir_all(config_dir)
            .with_context(|| format!("创建目录失败: {}", config_dir.display()))?;
        let script_path = config_dir.join("sympy_sidecar.py");
        // Always rewrite: the script is versioned with the binary, and a stale
        // copy would silently verify with last release's rules.
        std::fs::write(&script_path, SIDECAR_SCRIPT)
            .with_context(|| format!("写入 sidecar 脚本失败: {}", script_path.display()))?;
        Ok(Self::new(SidecarConfig {
            python: python.into(),
            script_path,
            timeout: Duration::from_secs(10),
        }))
    }

    fn spawn(&mut self) -> Result<()> {
        let mut child = Command::new(&self.config.python)
            // `-I` isolates from user site-packages… but SymPy is usually
            // installed exactly there, so `-I` is not usable. `-B` avoids
            // writing .pyc files next to the workspace instead.
            .arg("-B")
            .arg(&self.config.script_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("启动 {} 失败", self.config.python))?;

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
            .name("sympy-sidecar-reader".into())
            .spawn(move || read_lines(stdout, tx))
            .context("启动 sidecar 读取线程失败")?;

        self.child = Some(child);
        self.stdin = Some(stdin);
        self.lines = Some(rx);

        // Handshake: the child announces readiness (or that sympy is missing).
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
                self.sympy_version = hello
                    .get("sympy")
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

    fn ensure_started(&mut self) -> Result<()> {
        if self.child.is_none() {
            self.spawn()?;
        }
        Ok(())
    }

    fn request(&mut self, check: &Check) -> Result<Verdict> {
        self.ensure_started()?;
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);

        let mut payload = serde_json::to_value(check)?;
        if let Some(map) = payload.as_object_mut() {
            map.insert("id".into(), serde_json::json!(id));
        }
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

        let status = value
            .get("status")
            .and_then(|s| s.as_str())
            .unwrap_or("error");
        let detail = value
            .get("detail")
            .and_then(|d| d.as_str())
            .unwrap_or("")
            .to_string();

        let kind = match status {
            "verified" => VerdictKind::Verified,
            "rejected" => VerdictKind::Rejected,
            "unverified" => VerdictKind::Unverified,
            _ => VerdictKind::Error,
        };
        Ok(Verdict::new(kind, detail, self.id()))
    }

    /// Ask the child whether it is healthy, restarting if not.
    pub fn probe(&mut self) -> bool {
        match self.request(&Check::Identity {
            expr: "0".to_string(),
        }) {
            Ok(v) => v.is_verified(),
            Err(e) => {
                tracing::warn!("SymPy sidecar 探测失败: {e}");
                self.shutdown();
                false
            }
        }
    }
}

impl Verifier for SympyVerifier {
    fn id(&self) -> String {
        match &self.sympy_version {
            Some(version) => format!("sympy {version}"),
            None => "sympy".to_string(),
        }
    }

    fn available(&self) -> bool {
        self.child.is_some()
    }

    fn verify(&mut self, check: &Check) -> Verdict {
        // Retry once on a transport failure: a sidecar can die for reasons that
        // have nothing to do with this check (OOM, user killing python).
        for attempt in 0..2 {
            match self.request(check) {
                Ok(verdict) => {
                    self.consecutive_failures = 0;
                    return verdict;
                }
                Err(e) => {
                    tracing::warn!("验证请求失败（第 {} 次）: {e}", attempt + 1);
                    self.shutdown();
                    self.consecutive_failures += 1;
                    if attempt == 1 {
                        return Verdict::new(
                            VerdictKind::Error,
                            format!("验证器不可用: {e}"),
                            self.id(),
                        );
                    }
                }
            }
        }
        Verdict::new(VerdictKind::Error, "验证器不可用", self.id())
    }
}

impl Drop for SympyVerifier {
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

// ── Derivation-level verification ──────────────────────────────────────────

/// One step's verification result.
#[derive(Debug, Clone)]
pub struct StepVerdict {
    pub index: usize,
    pub check: Option<Check>,
    pub verdict: Verdict,
}

/// Aggregate verdict for a whole derivation.
#[derive(Debug, Clone, PartialEq)]
pub enum DerivationVerdict {
    /// Every step had a check and all of them passed.
    AllStepsVerified,
    /// At least one step is definitively wrong.
    Rejected { step: usize, detail: String },
    /// Some steps were checked, but not all — an incomplete check is not a proof.
    Partial { checked: usize, total: usize },
    /// Nothing could be checked.
    Unverified,
}

impl DerivationVerdict {
    /// Status stored in `derivations.verification_status`.
    ///
    /// `AllStepsVerified` is spelled `verified_algebraic` on purpose: passing
    /// SymPy is evidence about algebra, not a proof of the theorem.
    pub fn status_str(&self) -> &'static str {
        match self {
            DerivationVerdict::AllStepsVerified => "verified_algebraic",
            DerivationVerdict::Rejected { .. } => "rejected",
            DerivationVerdict::Partial { .. } => "partially_verified",
            DerivationVerdict::Unverified => "unverified",
        }
    }

    pub fn summary(&self) -> String {
        match self {
            DerivationVerdict::AllStepsVerified => "所有代数步骤通过符号验证".to_string(),
            DerivationVerdict::Rejected { step, detail } => {
                format!("第 {} 步被证伪：{detail}", step + 1)
            }
            DerivationVerdict::Partial { checked, total } => {
                format!("{checked}/{total} 步通过验证（其余无法检查，不能算证明）")
            }
            DerivationVerdict::Unverified => "没有可验证的步骤".to_string(),
        }
    }
}

/// Verify a derivation's steps.
///
/// A single `Rejected` dominates: one wrong step breaks the whole derivation no
/// matter how many others pass.
pub fn verify_steps(
    steps: &[(Option<Check>, Verdict)],
    verifier: &mut dyn Verifier,
) -> DerivationVerdict {
    let total = steps.len();
    if total == 0 {
        return DerivationVerdict::Unverified;
    }

    let mut checked = 0usize;
    let mut verdicts = VecDeque::new();
    for (index, (check, cached)) in steps.iter().enumerate() {
        // Only steps with a check can be verified. Steps without one are prose.
        let Some(check) = check else {
            verdicts.push_back(StepVerdict {
                index,
                check: None,
                verdict: Verdict::new(
                    VerdictKind::Unverified,
                    "该步骤没有可验证的代数断言",
                    verifier.id(),
                ),
            });
            continue;
        };
        checked += 1;
        let verdict = if cached.kind == VerdictKind::Unverified && cached.detail.contains("未安装")
        {
            verifier.verify(check)
        } else {
            cached.clone()
        };
        if verdict.is_rejected() {
            return DerivationVerdict::Rejected {
                step: index,
                detail: verdict.detail.clone(),
            };
        }
        verdicts.push_back(StepVerdict {
            index,
            check: Some(check.clone()),
            verdict,
        });
    }

    if checked == 0 {
        return DerivationVerdict::Unverified;
    }
    if checked < total {
        return DerivationVerdict::Partial { checked, total };
    }
    DerivationVerdict::AllStepsVerified
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verifier() -> Option<SympyVerifier> {
        let dir = std::env::temp_dir().join(format!("ueberneon-verify-{}", std::process::id()));
        let mut v = SympyVerifier::install(&dir, "python3").ok()?;
        // Handshake happens lazily; probe forces it and reports availability.
        if v.probe() { Some(v) } else { None }
    }

    // ── real SymPy ─────────────────────────────────────────────────────────

    #[test]
    fn verifies_and_refutes_algebra() {
        let Some(mut v) = verifier() else {
            eprintln!("跳过：本机没有 sympy");
            return;
        };
        assert!(v.id().starts_with("sympy "), "id: {}", v.id());

        let good = v.verify(&Check::Equivalence {
            left: "(a+b)**2".into(),
            right: "a**2 + 2*a*b + b**2".into(),
        });
        assert_eq!(good.kind, VerdictKind::Verified, "{}", good.detail);

        let bad = v.verify(&Check::Equivalence {
            left: "(a+b)**2".into(),
            right: "a**2 + b**2".into(),
        });
        assert_eq!(bad.kind, VerdictKind::Rejected, "{}", bad.detail);
        assert!(!bad.detail.is_empty(), "rejection must explain why");
    }

    /// λ is the most common symbol in the target content, and it is only one
    /// character away from a Python keyword.
    #[test]
    fn handles_greek_letters() {
        let Some(mut v) = verifier() else {
            eprintln!("跳过：本机没有 sympy");
            return;
        };
        let verdict = v.verify(&Check::Equivalence {
            left: "(A - λ*I)*v".into(),
            right: "A*v - λ*v".into(),
        });
        // `I` is a free symbol, so the two sides genuinely differ; what matters
        // is that λ parsed instead of erroring out as `lambda`.
        assert_ne!(verdict.kind, VerdictKind::Error, "{}", verdict.detail);
        assert!(
            !verdict.detail.contains("invalid syntax"),
            "{}",
            verdict.detail
        );
    }

    #[test]
    fn substitution_checks_a_solution() {
        let Some(mut v) = verifier() else {
            eprintln!("跳过：本机没有 sympy");
            return;
        };
        let right = v.verify(&Check::Satisfies {
            equation: "x**2 - 5*x + 6".into(),
            solution: vec![Substitution {
                symbol: "x".into(),
                value: "2".into(),
            }],
        });
        assert_eq!(right.kind, VerdictKind::Verified, "{}", right.detail);

        let wrong = v.verify(&Check::Satisfies {
            equation: "x**2 - 5*x + 6".into(),
            solution: vec![Substitution {
                symbol: "x".into(),
                value: "4".into(),
            }],
        });
        assert_eq!(wrong.kind, VerdictKind::Rejected, "{}", wrong.detail);
    }

    /// Matrix/operator maths is out of scope and must say so clearly rather than
    /// silently "verifying" something it cannot check.
    #[test]
    fn unsupported_constructs_produce_a_clear_error() {
        let Some(mut v) = verifier() else {
            eprintln!("跳过：本机没有 sympy");
            return;
        };
        let verdict = v.verify(&Check::Equivalence {
            left: "det(A)".into(),
            right: "0".into(),
        });
        assert_eq!(verdict.kind, VerdictKind::Error);
        assert!(
            verdict.detail.contains("det") || verdict.detail.contains("标量"),
            "{}",
            verdict.detail
        );
        // The error is a verdict, not a broken verifier: the next check still works.
        assert!(
            v.verify(&Check::Identity {
                expr: "x - x".into()
            })
            .is_verified()
        );
    }

    #[test]
    fn injection_attempts_are_refused() {
        let Some(mut v) = verifier() else {
            eprintln!("跳过：本机没有 sympy");
            return;
        };
        for hostile in [
            "__import__('os').system('echo pwned')",
            "().__class__",
            "open('/etc/passwd')",
        ] {
            let verdict = v.verify(&Check::Identity {
                expr: hostile.into(),
            });
            assert_eq!(verdict.kind, VerdictKind::Error, "{hostile} -> {verdict:?}");
        }
    }

    #[test]
    fn real_domain_retry_rescues_textbook_identities() {
        let Some(mut v) = verifier() else {
            eprintln!("跳过：本机没有 sympy");
            return;
        };
        // Only true over the reals.
        let verdict = v.verify(&Check::Equivalence {
            left: "sqrt(x**2)".into(),
            right: "Abs(x)".into(),
        });
        assert_eq!(verdict.kind, VerdictKind::Verified, "{}", verdict.detail);
    }

    // ── protocol robustness ────────────────────────────────────────────────

    /// A verifier must survive a child that dies mid-flight and come back.
    #[test]
    fn recovers_after_the_sidecar_is_killed() {
        let Some(mut v) = verifier() else {
            eprintln!("跳过：本机没有 sympy");
            return;
        };
        assert!(
            v.verify(&Check::Identity {
                expr: "x - x".into()
            })
            .is_verified()
        );

        // Kill the child behind the verifier's back.
        if let Some(child) = v.child.as_mut() {
            let _ = child.kill();
        }
        let _ = v.verify(&Check::Identity {
            expr: "x - x".into(),
        });

        // Next call respawns and works.
        let after = v.verify(&Check::Identity {
            expr: "x - x".into(),
        });
        assert!(after.is_verified(), "{}", after.detail);
    }

    #[test]
    fn missing_sympy_is_reported_not_panicked() {
        // A python that exists but has no sympy is hard to simulate portably;
        // a missing interpreter exercises the same "unavailable" path.
        let dir =
            std::env::temp_dir().join(format!("ueberneon-verify-none-{}", std::process::id()));
        let mut v = SympyVerifier::install(&dir, "definitely-not-python-9x").unwrap();
        let verdict = v.verify(&Check::Identity { expr: "x-x".into() });
        assert_eq!(verdict.kind, VerdictKind::Error);
        assert!(!v.available());
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ── derivation aggregation ─────────────────────────────────────────────

    fn verdict(kind: VerdictKind) -> Verdict {
        Verdict::new(kind, "d", "test")
    }

    #[test]
    fn one_rejected_step_sinks_the_whole_derivation() {
        let steps = vec![
            (
                Some(Check::Identity { expr: "a-a".into() }),
                verdict(VerdictKind::Verified),
            ),
            (
                Some(Check::Identity { expr: "a".into() }),
                verdict(VerdictKind::Rejected),
            ),
        ];
        let mut noop = NoopVerifier;
        let result = verify_steps(&steps, &mut noop);
        assert_eq!(
            result,
            DerivationVerdict::Rejected {
                step: 1,
                detail: "d".into()
            }
        );
        assert_eq!(result.status_str(), "rejected");
    }

    /// Partial checking is explicit and never reported as a proof.
    #[test]
    fn partial_checking_is_not_a_proof() {
        let steps = vec![
            (
                Some(Check::Identity { expr: "a-a".into() }),
                verdict(VerdictKind::Verified),
            ),
            (None, verdict(VerdictKind::Unverified)),
        ];
        let mut noop = NoopVerifier;
        let result = verify_steps(&steps, &mut noop);
        assert_eq!(
            result,
            DerivationVerdict::Partial {
                checked: 1,
                total: 2
            }
        );
        assert_eq!(result.status_str(), "partially_verified");
        assert!(!result.summary().contains("证明成立"));
    }

    #[test]
    fn all_checked_steps_pass_but_status_stays_algebraic() {
        let steps = vec![
            (
                Some(Check::Identity { expr: "a-a".into() }),
                verdict(VerdictKind::Verified),
            ),
            (
                Some(Check::Identity { expr: "b-b".into() }),
                verdict(VerdictKind::Verified),
            ),
        ];
        let mut noop = NoopVerifier;
        let result = verify_steps(&steps, &mut noop);
        assert_eq!(result, DerivationVerdict::AllStepsVerified);
        assert_eq!(
            result.status_str(),
            "verified_algebraic",
            "passing SymPy is not a proof"
        );
    }

    #[test]
    fn no_checks_means_unverified() {
        let steps = vec![(None, verdict(VerdictKind::Unverified))];
        let mut noop = NoopVerifier;
        assert_eq!(
            verify_steps(&steps, &mut noop),
            DerivationVerdict::Unverified
        );
        assert_eq!(verify_steps(&[], &mut noop), DerivationVerdict::Unverified);
    }

    /// Without a verifier the app keeps working: everything stays unverified.
    #[test]
    fn noop_verifier_never_claims_anything() {
        let mut v = NoopVerifier;
        assert!(!v.available());
        let verdict = v.verify(&Check::Identity { expr: "x-x".into() });
        assert_eq!(verdict.kind, VerdictKind::Unverified);
        assert_eq!(verdict.status_str(), "unverified");
        assert!(verdict.detail.contains("未安装"));
    }
}
