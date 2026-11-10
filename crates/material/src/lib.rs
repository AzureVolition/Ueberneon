//! Material Space — raw materials are the external input to the knowledge
//! system, kept distinct from the Wiki. This crate owns the unified document
//! model (`DocumentBlock` + `SourceLocator`) and the `DocumentParser` trait.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use ueberneon_domain::Id;

// ── Document model ─────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockType {
    Heading,
    Paragraph,
    Formula,
    Image,
    Table,
    Code,
    List,
    Quote,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Format-specific location of a block in its original material. Page/coords
/// are always bound to a specific `material_version`; a replaced file can make
/// an old locator point at the wrong place.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SourceLocator {
    Pdf {
        page: u32,
        rect: Option<Rect>,
    },
    Docx {
        paragraph_index: Option<u32>,
    },
    Epub {
        chapter: String,
        element_id: Option<String>,
    },
    Html {
        url: String,
        selector: Option<String>,
    },
    PlainText {
        start_offset: u64,
        end_offset: u64,
    },
}

/// A content unit in a parsed document (paragraph, formula, table, …).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DocumentBlock {
    pub id: Id,
    pub document_id: Id,
    pub parent_id: Option<Id>,
    pub block_type: BlockType,
    pub text: Option<String>,
    pub order: i64,
    pub locator: SourceLocator,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Material {
    pub id: Id,
    pub title: String,
    pub material_type: String,
    pub created_at: ueberneon_domain::Timestamp,
    pub updated_at: ueberneon_domain::Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessingStatus {
    Pending,
    Running,
    Completed,
    Partial,
    Failed,
    Cancelled,
}

// ── Parser trait ───────────────────────────────────────────────────────────

pub struct ParsedDocument {
    pub title: Option<String>,
    pub blocks: Vec<DocumentBlock>,
}

#[async_trait]
pub trait DocumentParser: Send + Sync {
    fn supports(&self, mime_type: &str) -> bool;
    async fn parse(&self, input_path: &std::path::Path) -> anyhow::Result<ParsedDocument>;
}

// ── Service trait ──────────────────────────────────────────────────────────

#[async_trait]
pub trait MaterialService: Send + Sync {
    async fn import_file(&self, path: &std::path::Path) -> anyhow::Result<Material>;
    async fn get_material(&self, id: &str) -> anyhow::Result<Option<Material>>;
    async fn get_blocks(&self, material_id: &str) -> anyhow::Result<Vec<DocumentBlock>>;
    async fn search_blocks(&self, query: &str) -> anyhow::Result<Vec<DocumentBlock>>;
}
