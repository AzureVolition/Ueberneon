//! Wiki 内部链接只按源文件所在项目的真实路径解析。
use super::*;
use anyhow::{Context as _, ensure};
use std::path::{Component, Path};

fn decode(raw: &str) -> anyhow::Result<String> {
    let mut bytes = raw.bytes();
    let mut out = vec![];
    while let Some(c) = bytes.next() {
        if c == b'%' {
            let mut hex = || {
                bytes
                    .next()
                    .and_then(|x| (x as char).to_digit(16))
                    .context("无效链接编码")
            };
            out.push((hex()? * 16 + hex()?) as u8);
        } else {
            out.push(c);
        }
    }
    Ok(String::from_utf8(out)?)
}

pub(super) fn target(store: &Store, source: &str, href: &str) -> anyhow::Result<WikiPage> {
    let page = store.get_page(source)?.context("找不到当前文件")?;
    if let Some(id) = href.strip_prefix("wiki:") {
        return store.wiki_target(&page, id);
    }
    let project = store
        .get_project(page.project_id.as_deref().context("当前文件没有项目")?)?
        .context("项目不存在")?;
    let path = decode(href.split(['#', '?']).next().unwrap_or_default())?;
    ensure!(
        !path.contains([':', '\\']) && path.to_ascii_lowercase().ends_with(".md"),
        "请使用同项目的 Wiki 链接或 Markdown 相对链接"
    );
    let mut rel = Path::new(&page.path)
        .parent()
        .context("无效来源")?
        .to_owned();
    for part in Path::new(&path).components() {
        match part {
            Component::CurDir => {}
            Component::Normal(name) => rel.push(name),
            Component::ParentDir if rel.pop() => {}
            _ => anyhow::bail!("链接超出了当前项目"),
        }
    }
    let root = Path::new(&project.root_path).canonicalize()?;
    let file = ueberneon_storage::store::project_file_path(&root, &rel)?
        .canonicalize()
        .context("链接指向的文件不存在")?;
    ensure!(
        file.starts_with(&root) && file.is_file(),
        "链接超出了当前项目或目标不是文件"
    );
    store
        .page_by_path(&project.id, &rel.to_string_lossy())?
        .filter(|p| p.status == "active")
        .context("目标文件尚未登记或已移走")
}

pub(super) fn handler(
    view: gpui::WeakEntity<WorkspaceView>,
    source: Option<String>,
    session: Option<String>,
) -> impl Fn(&SharedString, &ClickEvent, &mut Window, &mut App) + Send + Sync + 'static {
    move |url, _, window, cx| {
        if url.starts_with("https://") || url.starts_with("http://") || url.starts_with("mailto:") {
            cx.open_url(url);
            return;
        }
        let Some(source) = source.as_deref() else {
            return;
        };
        let _ = view.update(cx, |view, cx| {
            match target(view.material.store(), source, url) {
                Ok(page) => {
                    if let Some(id) = session.as_deref() {
                        view.open_concept_in_chat_reader(id, &page.id, cx);
                    } else {
                        if !view.rows.iter().any(|r| r.concept.id == page.id) {
                            view.stash_knowledge_draft(cx);
                            view.search.update(cx, |s, cx| s.set_value("", window, cx));
                            view.reload(window, cx);
                            view.knowledge_active = None;
                        }
                        if let Some(ix) = view.rows.iter().position(|r| r.concept.id == page.id) {
                            view.open_concept(ix, window, cx);
                        } else {
                            view.status = "当前项目找不到链接的目标文件".into();
                        }
                    }
                }
                Err(error) => view.status = format!("无法打开链接 · {error}"),
            }
            cx.notify();
        });
    }
}
