//! Project Gutenberg via the [Gutendex](https://gutendex.com) JSON API.
//!
//! Everything Gutenberg hosts is public domain (or redistributed under a
//! compatible permission), so *all* of it is legal to download. The books are
//! mostly plain text / EPUB / HTML — not PDF.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::provider::{MaterialProvider, ProviderError};
use crate::types::{
    AcquiredMaterial, MaterialCandidate, MaterialFormat, MaterialMetadata, MaterialSearchQuery,
};

const BASE: &str = "https://gutendex.com";
/// Preferred download order. UTF-8 text is the cleanest for a future text
/// importer; EPUB keeps structure. HTML is the fallback.
const FORMAT_PREFERENCE: [&str; 5] = [
    "text/plain; charset=utf-8",
    "text/plain",
    "application/epub+zip",
    "text/html; charset=utf-8",
    "text/html",
];

pub struct GutenbergProvider {
    client: reqwest::Client,
    base: String,
}

impl Default for GutenbergProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl GutenbergProvider {
    pub fn new() -> Self {
        Self {
            client: reqwest::Client::new(),
            base: BASE.to_string(),
        }
    }

    /// Override the base URL (used by tests; production always uses Gutendex).
    pub fn with_base(base: impl Into<String>, client: reqwest::Client) -> Self {
        Self {
            client,
            base: base.into(),
        }
    }

    async fn get_json<T: serde::de::DeserializeOwned>(
        &self,
        url: &str,
    ) -> Result<T, ProviderError> {
        let resp = self.client.get(url).send().await?;
        let status = resp.status();
        if !status.is_success() {
            return Err(ProviderError::Http {
                status: status.as_u16(),
                url: url.to_string(),
            });
        }
        resp.json::<T>().await.map_err(ProviderError::from)
    }

    async fn fetch_book(&self, id: &str) -> Result<GutenbergBook, ProviderError> {
        // The id is echoed into the request path, and it comes from a search
        // result that may itself be untrusted: encode it instead of pasting it.
        let id = urlencoding_minimal(id);
        let url = format!("{}/books/{id}", self.base);
        self.get_json(&url).await
    }
}

#[async_trait::async_trait]
impl MaterialProvider for GutenbergProvider {
    fn name(&self) -> &'static str {
        "gutenberg"
    }

    async fn search(
        &self,
        query: &MaterialSearchQuery,
    ) -> Result<Vec<MaterialCandidate>, ProviderError> {
        let mut url = reqwest::Url::parse(&format!("{}/books", self.base))
            .map_err(|e| ProviderError::Parse(e.to_string()))?;
        {
            let mut q = url.query_pairs_mut();
            if !query.query.trim().is_empty() {
                q.append_pair("search", query.query.trim());
            }
            if let Some(lang) = &query.language {
                q.append_pair("languages", lang);
            }
        }
        let resp: GutendexResponse = self.get_json(url.as_str()).await?;
        let mut out: Vec<MaterialCandidate> = resp.results.iter().map(map_book).collect();
        out.truncate(query.limit.max(1));
        Ok(out)
    }

    async fn get_metadata(&self, id: &str) -> Result<MaterialMetadata, ProviderError> {
        let book = self.fetch_book(id).await?;
        Ok(map_metadata(&book))
    }

    async fn acquire(
        &self,
        id: &str,
        format: Option<&str>,
    ) -> Result<AcquiredMaterial, ProviderError> {
        let book = self.fetch_book(id).await?;
        let (mime, url) = pick_format(&book.formats, format).ok_or_else(|| {
            ProviderError::NotDownloadable(format!("Gutenberg #{id} 没有任何可下载格式"))
        })?;
        let bytes = crate::provider::download_bytes(&self.client, &url).await?;
        Ok(AcquiredMaterial {
            title: book.title.clone(),
            file_name: format!("{id}{}", extension_for_mime(&mime)),
            mime,
            bytes,
            source_url: url,
            license: license_label(book.copyright),
        })
    }
}

/// Percent-encode everything that could change the shape of a URL path segment.
///
/// The id is echoed into `{base}/books/{id}`; without this, an id containing
/// `/`, `?` or `..` would silently retarget the request.
fn urlencoding_minimal(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        let safe = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~');
        if safe {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

// ── wire types ─────────────────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
struct GutendexResponse {
    #[serde(default)]
    results: Vec<GutenbergBook>,
}

#[derive(Debug, Deserialize)]
struct GutenbergBook {
    id: i64,
    title: String,
    #[serde(default)]
    authors: Vec<GutenbergAuthor>,
    #[serde(default)]
    subjects: Vec<String>,
    #[serde(default)]
    languages: Vec<String>,
    #[serde(default)]
    copyright: Option<bool>,
    #[serde(default)]
    formats: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct GutenbergAuthor {
    name: String,
}

fn map_book(book: &GutenbergBook) -> MaterialCandidate {
    let formats = formats_vec(&book.formats);
    MaterialCandidate {
        provider: "gutenberg".into(),
        id: book.id.to_string(),
        title: book.title.clone(),
        authors: book.authors.iter().map(|a| a.name.clone()).collect(),
        subjects: book.subjects.clone(),
        languages: book.languages.clone(),
        description: None,
        license: license_label(book.copyright),
        download_url: preferred_url(&book.formats),
        page_url: Some(format!("https://www.gutenberg.org/ebooks/{}", book.id)),
        formats,
    }
}

fn map_metadata(book: &GutenbergBook) -> MaterialMetadata {
    MaterialMetadata {
        provider: "gutenberg".into(),
        id: book.id.to_string(),
        title: book.title.clone(),
        authors: book.authors.iter().map(|a| a.name.clone()).collect(),
        subjects: book.subjects.clone(),
        license: license_label(book.copyright),
        formats: formats_vec(&book.formats),
        page_url: Some(format!("https://www.gutenberg.org/ebooks/{}", book.id)),
    }
}

fn formats_vec(formats: &BTreeMap<String, String>) -> Vec<MaterialFormat> {
    formats
        .iter()
        .map(|(mime, url)| MaterialFormat {
            mime: mime.clone(),
            url: url.clone(),
        })
        .collect()
}

fn preferred_url(formats: &BTreeMap<String, String>) -> Option<String> {
    pick_format(formats, None).map(|(_, url)| url)
}

/// Choose a download format: the explicit request wins, then the preference
/// order, then whatever is left.
fn pick_format(
    formats: &BTreeMap<String, String>,
    requested: Option<&str>,
) -> Option<(String, String)> {
    if let Some(req) = requested
        && let Some(url) = formats.get(req)
    {
        return Some((req.to_string(), url.clone()));
    }
    for mime in FORMAT_PREFERENCE {
        if let Some(url) = formats.get(mime) {
            return Some((mime.to_string(), url.clone()));
        }
    }
    formats.iter().next().map(|(m, u)| (m.clone(), u.clone()))
}

/// What we are willing to *claim* about a book's license.
///
/// Gutendex reports `copyright` as `Some(false)` for public domain and `null`
/// when it does not know. Only an explicit `false` becomes a license claim:
/// labelling an unknown work "Public Domain" is a legal statement we cannot back
/// up, and the UI renders this string verbatim.
fn license_label(copyright: Option<bool>) -> Option<String> {
    match copyright {
        Some(false) => Some("Public Domain".into()),
        _ => None,
    }
}

fn extension_for_mime(mime: &str) -> &'static str {
    match mime {
        "application/pdf" => ".pdf",
        "application/epub+zip" => ".epub",
        "text/html" | "text/html; charset=utf-8" => ".html",
        _ => ".txt",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> GutenbergBook {
        let json = r#"{
            "id": 84,
            "title": "Frankenstein; Or, The Modern Prometheus",
            "authors": [{"name": "Shelley, Mary Wollstonecraft", "birth_year": 1797}],
            "subjects": ["Horror tales", "Scientists -- Fiction"],
            "languages": ["en"],
            "copyright": false,
            "formats": {
                "text/plain": "https://www.gutenberg.org/ebooks/84.txt.utf-8",
                "text/plain; charset=utf-8": "https://www.gutenberg.org/ebooks/84.txt.utf-8",
                "application/epub+zip": "https://www.gutenberg.org/ebooks/84.epub3.images",
                "text/html": "https://www.gutenberg.org/ebooks/84-h.htm"
            }
        }"#;
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn maps_a_public_domain_book() {
        let c = map_book(&book());
        assert_eq!(c.provider, "gutenberg");
        assert_eq!(c.id, "84");
        assert_eq!(c.title, "Frankenstein; Or, The Modern Prometheus");
        assert_eq!(c.authors, vec!["Shelley, Mary Wollstonecraft".to_string()]);
        assert_eq!(c.license.as_deref(), Some("Public Domain"));
        assert_eq!(c.formats.len(), 4);
        // Preferred format is UTF-8 plain text, and it is the download URL too.
        assert_eq!(
            c.download_url.as_deref(),
            Some("https://www.gutenberg.org/ebooks/84.txt.utf-8")
        );
    }

    #[test]
    fn prefers_utf8_text_then_epub() {
        let formats = book().formats;
        assert_eq!(
            pick_format(&formats, None).map(|(m, _)| m),
            Some("text/plain; charset=utf-8".into())
        );
        assert_eq!(
            pick_format(&formats, Some("application/epub+zip")).map(|(m, _)| m),
            Some("application/epub+zip".into())
        );
        // A requested format that does not exist falls back, not panic.
        assert_eq!(
            pick_format(&formats, Some("application/pdf")).map(|(m, _)| m),
            Some("text/plain; charset=utf-8".into())
        );
    }

    #[test]
    fn an_explicit_copyright_is_not_public_domain() {
        let mut b = book();
        b.copyright = Some(true);
        assert_eq!(license_label(b.copyright), None);
    }

    /// "Unknown" must not be rendered as a license claim.
    #[test]
    fn an_unknown_copyright_is_not_labelled_public_domain() {
        assert_eq!(license_label(None), None);
        assert_eq!(license_label(Some(false)).as_deref(), Some("Public Domain"));
    }

    #[test]
    fn epub_maps_to_an_epub_extension() {
        assert_eq!(extension_for_mime("application/epub+zip"), ".epub");
        assert_eq!(extension_for_mime("application/pdf"), ".pdf");
        assert_eq!(extension_for_mime("text/plain"), ".txt");
    }
}
