//! 权限决策。只搬了 [`Decision`]：`Check` 那套策略留在各自的 App 里。

pub use Decision::*;

/// 权限决策结果。
///
/// 优先级（从高到低）：Deny > Ask > Allow
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// 允许执行。
    Allow,
    /// 需要询问用户（或委托给 Guardian 子代理）。
    Ask,
    /// 拒绝执行，携带拒绝原因。
    Deny(String),
}

impl Decision {
    /// 将两个决策按优先级合并：Deny > Ask > Allow。
    ///
    /// 注意：两条 Deny 合并后**不保留**原始原因（历史行为，别在这里改语义——
    /// 改它会让工具的拒绝文案悄悄变样）。
    pub fn combine(self, other: Decision) -> Decision {
        match (self, other) {
            (Decision::Deny(_), _) | (_, Decision::Deny(_)) => Decision::Deny("denied".into()),
            (Decision::Ask, _) | (_, Decision::Ask) => Decision::Ask,
            _ => Decision::Allow,
        }
    }
}

impl std::fmt::Display for Decision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Decision::Allow => write!(f, "allow"),
            Decision::Ask => write!(f, "ask"),
            Decision::Deny(_) => write!(f, "deny"),
        }
    }
}

/// 将字符串解析为 Decision。未知/空输入默认为 Ask（保守的写操作 fallback）。
pub fn parse_decision(s: &str) -> Decision {
    match s.trim().to_lowercase().as_str() {
        "allow" => Decision::Allow,
        "deny" => Decision::Deny("denied".into()),
        _ => Decision::Ask,
    }
}
