//! Shared types for material providers.
//!
//! The split matters: **discovery is unrestricted** (the Agent may surface any
//! title it can find, including books we cannot fetch), while **acquisition is
//! gated** to sources the user has a right to download — public domain or open
//! license. A candidate therefore carries both `download_url` (present only when
//! legal to fetch) and `page_url` (where to learn more regardless).

use serde::{Deserialize, Serialize};

/// What the user is looking for.
#[derive(Debug, Clone, Default)]
pub struct MaterialSearchQuery {
    pub query: String,
    /// e.g. `"en"`, `"zh"`. `None` means any language.
    pub language: Option<String>,
    pub limit: usize,
}

impl MaterialSearchQuery {
    pub fn new(query: impl Into<String>) -> Self {
        Self {
            query: query.into(),
            language: None,
            limit: 20,
        }
    }

    pub fn with_language(mut self, language: impl Into<String>) -> Self {
        self.language = Some(language.into());
        self
    }

    pub fn with_limit(mut self, limit: usize) -> Self {
        self.limit = limit;
        self
    }
}

/// A book/paper a provider found.
///
/// `download_url` is `None` when the source cannot be legally downloaded; the
/// item can still be *recommended* via `page_url`/metadata.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialCandidate {
    pub provider: String,
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default)]
    pub subjects: Vec<String>,
    #[serde(default)]
    pub languages: Vec<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub license: Option<String>,
    /// Direct download URL when legally obtainable; `None` otherwise.
    #[serde(default)]
    pub download_url: Option<String>,
    /// Human page to learn more (license, editions, table of contents).
    #[serde(default)]
    pub page_url: Option<String>,
    #[serde(default)]
    pub formats: Vec<MaterialFormat>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialFormat {
    pub mime: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialMetadata {
    pub provider: String,
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default)]
    pub subjects: Vec<String>,
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default)]
    pub formats: Vec<MaterialFormat>,
    #[serde(default)]
    pub page_url: Option<String>,
}

/// A downloaded file. Bytes are returned rather than a path so the caller
/// decides where to write them (a temp file feeding the existing
/// `MaterialService::import` funnel).
#[derive(Debug, Clone)]
pub struct AcquiredMaterial {
    pub title: String,
    pub file_name: String,
    pub mime: String,
    pub bytes: Vec<u8>,
    pub source_url: String,
    pub license: Option<String>,
}
