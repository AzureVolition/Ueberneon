//! OpenStax — free, openly licensed (Creative Commons) college textbooks.
//!
//! The whole catalog is downloadable without an account, API key, or token. The
//! catalog is a single JSON endpoint; each book exposes a direct PDF URL.
//!
//! Source: <https://openstax.org/apps/cms/api/books/?format=json>

use serde::Deserialize;

use crate::provider::{MaterialProvider, ProviderError};
use crate::types::{
    AcquiredMaterial, MaterialCandidate, MaterialFormat, MaterialMetadata, MaterialSearchQuery,
};

const CATALOG: &str = "https://openstax.org/apps/cms/api/books/?format=json";

pub struct OpenStaxProvider {
    client: reqwest::Client,
    catalog_url: String,
}

impl Default for OpenStaxProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl OpenStaxProvider {
    pub fn new() -> Self {
        Self {
            client: reqwest::Client::new(),
            catalog_url: CATALOG.to_string(),
        }
    }

    /// Override the catalog URL (used by tests; production always uses OpenStax).
    pub fn with_catalog_url(url: impl Into<String>, client: reqwest::Client) -> Self {
        Self {
            client,
            catalog_url: url.into(),
        }
    }

    async fn fetch_catalog(&self) -> Result<OpenStaxCatalog, ProviderError> {
        let resp = self.client.get(&self.catalog_url).send().await?;
        let status = resp.status();
        if !status.is_success() {
            return Err(ProviderError::Http {
                status: status.as_u16(),
                url: self.catalog_url.clone(),
            });
        }
        resp.json::<OpenStaxCatalog>()
            .await
            .map_err(ProviderError::from)
    }

    async fn find_book(&self, id: &str) -> Result<OpenStaxBook, ProviderError> {
        let catalog = self.fetch_catalog().await?;
        catalog
            .books
            .into_iter()
            .find(|b| b.slug == id)
            .ok_or_else(|| ProviderError::NotFound(format!("OpenStax 教材不存在: {id}")))
    }
}

#[async_trait::async_trait]
impl MaterialProvider for OpenStaxProvider {
    fn name(&self) -> &'static str {
        "openstax"
    }

    async fn search(
        &self,
        query: &MaterialSearchQuery,
    ) -> Result<Vec<MaterialCandidate>, ProviderError> {
        let catalog = self.fetch_catalog().await?;
        let tokens = tokenize(&query.query);
        let mut out: Vec<MaterialCandidate> = catalog
            .books
            .iter()
            .filter(|b| is_live(b) && matches_tokens(b, &tokens))
            .map(map_book)
            .collect();
        // Title hits rank first; keep catalog order within each bucket.
        let needle = query.query.trim().to_lowercase();
        out.sort_by_key(|c| {
            if !needle.is_empty() && c.title.to_lowercase().contains(&needle) {
                0
            } else {
                1
            }
        });
        out.truncate(query.limit.max(1));
        Ok(out)
    }

    async fn get_metadata(&self, id: &str) -> Result<MaterialMetadata, ProviderError> {
        let book = self.find_book(id).await?;
        Ok(map_metadata(&book))
    }

    async fn acquire(
        &self,
        id: &str,
        _format: Option<&str>,
    ) -> Result<AcquiredMaterial, ProviderError> {
        let book = self.find_book(id).await?;
        let pdf = book
            .pdf_url()
            .ok_or_else(|| ProviderError::NotDownloadable(format!("OpenStax {id} 没有 PDF")))?;
        let resp = self.client.get(&pdf).send().await?;
        let status = resp.status();
        if !status.is_success() {
            return Err(ProviderError::Http {
                status: status.as_u16(),
                url: pdf.clone(),
            });
        }
        let bytes = resp.bytes().await?.to_vec();
        Ok(AcquiredMaterial {
            title: book.title.clone(),
            file_name: format!("{id}.pdf"),
            mime: "application/pdf".into(),
            bytes,
            source_url: pdf,
            license: Some("OpenStax (Creative Commons)".into()),
        })
    }
}

// ── wire types ─────────────────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
struct OpenStaxCatalog {
    #[serde(default)]
    books: Vec<OpenStaxBook>,
}

#[derive(Debug, Deserialize)]
struct OpenStaxBook {
    #[serde(default)]
    slug: String,
    #[serde(default)]
    book_state: String,
    title: String,
    #[serde(default)]
    subjects: Vec<String>,
    #[serde(default)]
    subject_categories: Vec<String>,
    #[serde(default)]
    k12subject: Vec<String>,
    #[serde(default)]
    pdf_url: Option<String>,
    #[serde(default)]
    webview_link: Option<String>,
}

impl OpenStaxBook {
    fn pdf_url(&self) -> Option<String> {
        self.pdf_url.clone().filter(|s| !s.is_empty())
    }
}

fn is_live(book: &OpenStaxBook) -> bool {
    book.book_state == "live"
}

/// Tokenize into lowercase words. An empty query matches everything (a browse).
fn tokenize(query: &str) -> Vec<String> {
    query
        .to_lowercase()
        .split_whitespace()
        .map(str::to_string)
        .collect()
}

/// Every token must appear somewhere in the title/slug/subjects/categories.
fn matches_tokens(book: &OpenStaxBook, tokens: &[String]) -> bool {
    if tokens.is_empty() {
        return true;
    }
    let haystack = format!(
        "{} {} {} {} {}",
        book.title,
        book.slug,
        book.subjects.join(" "),
        book.subject_categories.join(" "),
        book.k12subject.join(" ")
    )
    .to_lowercase();
    tokens.iter().all(|t| haystack.contains(t))
}

fn map_book(book: &OpenStaxBook) -> MaterialCandidate {
    let pdf = book.pdf_url();
    MaterialCandidate {
        provider: "openstax".into(),
        id: book.slug.clone(),
        title: book.title.clone(),
        authors: Vec::new(),
        subjects: book.subjects.clone(),
        languages: Vec::new(),
        description: None,
        license: Some("OpenStax (Creative Commons)".into()),
        download_url: pdf.clone(),
        page_url: book.webview_link.clone().filter(|s| !s.is_empty()),
        formats: pdf
            .map(|url| {
                vec![MaterialFormat {
                    mime: "application/pdf".into(),
                    url,
                }]
            })
            .unwrap_or_default(),
    }
}

fn map_metadata(book: &OpenStaxBook) -> MaterialMetadata {
    let pdf = book.pdf_url();
    MaterialMetadata {
        provider: "openstax".into(),
        id: book.slug.clone(),
        title: book.title.clone(),
        authors: Vec::new(),
        subjects: book.subjects.clone(),
        license: Some("OpenStax (Creative Commons)".into()),
        formats: pdf
            .map(|url| {
                vec![MaterialFormat {
                    mime: "application/pdf".into(),
                    url,
                }]
            })
            .unwrap_or_default(),
        page_url: book.webview_link.clone().filter(|s| !s.is_empty()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> OpenStaxCatalog {
        let json = r#"{
            "title": "OpenStax Books",
            "books": [
                {"slug":"college-algebra-2e","book_state":"live","title":"College Algebra 2e",
                 "subjects":["Math"],"subject_categories":["Math"],
                 "pdf_url":"https://assets.openstax.org/oscms-prodcms/media/documents/College-Algebra-2e-WEB.pdf",
                 "webview_link":"https://openstax.org/books/college-algebra-2e/pages/1-introduction"},
                {"slug":"biology-2e","book_state":"live","title":"Biology 2e",
                 "subjects":["Science"],"subject_categories":["Science"],
                 "pdf_url":"https://assets.openstax.org/oscms-prodcms/media/documents/Biology-2e-WEB.pdf",
                 "webview_link":"https://openstax.org/books/biology-2e/pages/1-introduction"},
                {"slug":"retired-math","book_state":"retired","title":"Retired Math",
                 "subjects":["Math"],"subject_categories":["Math"],
                 "pdf_url":"https://assets.openstax.org/oscms-prodcms/media/documents/Retired.pdf",
                 "webview_link":"https://openstax.org/books/retired-math/pages/1-introduction"},
                {"slug":"no-pdf-book","book_state":"live","title":"Web Only",
                 "subjects":["Humanities"],"subject_categories":["Humanities"],
                 "pdf_url":null,"webview_link":"https://openstax.org/books/web-only"}
            ]
        }"#;
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn filters_to_live_matching_books() {
        let books = &catalog().books;
        let tokens = tokenize("algebra");
        let matched: Vec<&OpenStaxBook> = books
            .iter()
            .filter(|b| is_live(b) && matches_tokens(b, &tokens))
            .collect();
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].slug, "college-algebra-2e");
    }

    #[test]
    fn empty_query_browses_all_live_books() {
        let books = &catalog().books;
        let tokens = tokenize("");
        let matched: Vec<&OpenStaxBook> = books
            .iter()
            .filter(|b| is_live(b) && matches_tokens(b, &tokens))
            .collect();
        assert_eq!(matched.len(), 3, "retired book is excluded");
    }

    #[test]
    fn maps_a_pdf_download() {
        let book = catalog()
            .books
            .into_iter()
            .find(|b| b.slug == "college-algebra-2e")
            .unwrap();
        let c = map_book(&book);
        assert_eq!(c.provider, "openstax");
        assert_eq!(c.title, "College Algebra 2e");
        assert_eq!(c.license.as_deref(), Some("OpenStax (Creative Commons)"));
        assert!(c.download_url.as_deref().unwrap().ends_with(".pdf"));
        assert_eq!(c.formats.len(), 1);
        assert_eq!(c.formats[0].mime, "application/pdf");
    }

    #[test]
    fn book_without_pdf_is_still_recommendable() {
        let book = catalog()
            .books
            .into_iter()
            .find(|b| b.slug == "no-pdf-book")
            .unwrap();
        let c = map_book(&book);
        assert_eq!(c.download_url, None);
        assert!(c.formats.is_empty());
        assert!(c.page_url.is_some(), "still has a page to learn more");
    }
}
