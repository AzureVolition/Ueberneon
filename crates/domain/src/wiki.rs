use serde::{Deserialize, Serialize};

/// 页面用途与图谱的知识关系独立。旧 knowledge 文件按概念展示。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WikiKind {
    #[default]
    Concept,
    Insight,
    Question,
    Relation,
}
impl WikiKind {
    pub const ALL: [Self; 4] = [Self::Concept, Self::Insight, Self::Question, Self::Relation];
    pub fn from_header(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|k| k.key() == key)
            .unwrap_or_default()
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Concept => "concept",
            Self::Insight => "insight",
            Self::Question => "question",
            Self::Relation => "relation",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Concept => "概念",
            Self::Insight => "洞见",
            Self::Question => "问题",
            Self::Relation => "关联",
        }
    }
    pub fn outline(self) -> &'static str {
        match self {
            Self::Concept => "定义 · 直觉理解 · 核心性质",
            Self::Insight => "发现 · 解释 · 启发",
            Self::Question => "问题背景 · 探索过程 · 当前结论",
            Self::Relation => "关联对象 · 联系 · 差异与边界",
        }
    }
}
