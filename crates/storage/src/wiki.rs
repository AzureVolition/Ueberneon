//! Wiki 链接是 Markdown 派生的导航信息，不参与前置关系遍历。
use crate::Store;
use anyhow::{Context, Result, ensure};
use markdown_parser::mdast::Node;
use std::collections::BTreeSet;
use ueberneon_domain::{WikiKind, WikiPage};

pub fn wiki_links(body: &str) -> BTreeSet<String> {
    fn visit(node: &Node, out: &mut BTreeSet<String>) {
        if let Node::Link(link) = node
            && let Some(id) = link.url.strip_prefix("wiki:")
            && !id.is_empty()
        {
            out.insert(id.to_owned());
        }
        if let Some(children) = node.children() {
            for child in children {
                visit(child, out)
            }
        }
    }
    let mut out = BTreeSet::new();
    if body.contains("wiki:")
        && let Ok(root) = markdown_parser::to_mdast(body, &Default::default())
    {
        visit(&root, &mut out);
    }
    out
}
impl Store {
    pub(crate) fn index_kind(&self, id: &str, kind: WikiKind) -> Result<bool> {
        Ok(self.conn().execute(
            "UPDATE wiki_pages SET page_type=?2 WHERE id=?1 AND page_type<>?2",
            rusqlite::params![id, kind.key()],
        )? > 0)
    }
    pub fn wiki_target(&self, source: &WikiPage, id: &str) -> Result<WikiPage> {
        let target = self.get_page(id)?.context("链接的 Wiki 不存在")?;
        ensure!(
            source.project_id.is_some() && target.project_id == source.project_id,
            "链接超出了当前项目"
        );
        ensure!(
            target.status == "active" && self.page_abs_path(&target)?.is_file(),
            "目标文件已移走"
        );
        Ok(target)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wiki_links_ignore_code_and_deduplicate() {
        let body =
            "[甲](wiki:a) [同页](wiki:a) [乙](wiki:b) `[代码](wiki:c)`\n\n~~~\n[无](wiki:d)\n~~~";
        assert_eq!(wiki_links(body), BTreeSet::from(["a".into(), "b".into()]));
    }
    #[test]
    fn wiki_target_survives_move_and_is_project_local() -> Result<()> {
        let s = Store::open_in_memory()?;
        let project =
            |name: &str| s.create_project(name, &s.workspace().root().join(name).to_string_lossy());
        let a = project("one")?;
        let b = project("two")?;
        let src = s.create_page_in(&a.id, "", "问", "", "question")?;
        let dest = s.create_page_in(&a.id, "", "群", "", "concept")?;
        let other = s.create_page_in(&b.id, "", "群", "", "concept")?;
        s.move_page(&dest.id, Some("代数"), None)?;
        assert_eq!(s.wiki_target(&src, &dest.id)?.path, "代数/群.md");
        assert!(s.wiki_target(&src, &other.id).is_err());
        assert!(s.wiki_target(&src, "missing").is_err());
        crate::watch::reconcile_project(&s, &a)?;
        assert_eq!(s.get_page(&src.id)?.unwrap().page_type, "question");
        Ok(())
    }
}

use crate::markdown;
use std::path::PathBuf;
use ueberneon_domain::ConceptStatus;

/// 用户保存的阅读版与项目里的工作副本分离。外部文件的 id 不可直接充当路径。
fn encoded(id: &str) -> String {
    id.as_bytes().iter().map(|b| format!("{b:02x}")).collect()
}

impl Store {
    fn edition_path(&self, page: &WikiPage) -> Result<PathBuf> {
        let project = page.project_id.as_deref().context("页面不在项目内")?;
        crate::store::project_file_path(
            &self.workspace().root(),
            &PathBuf::from(".app/wiki-saved")
                .join(encoded(project))
                .join(format!("{}.md", encoded(&page.id))),
        )
    }
    pub fn chat_draft_path(&self, session: &str, page: &str) -> Result<PathBuf> {
        crate::store::project_file_path(
            self.workspace().root(),
            &PathBuf::from(".app/wiki-drafts")
                .join(encoded(session))
                .join(format!("{}.swp", encoded(page))),
        )
    }
    pub(crate) fn snapshot_page(&self, page: &WikiPage, raw: &str) -> Result<()> {
        markdown::write_page_atomic(&self.edition_path(page)?, raw)
    }
    /// 兼容升级前已标 saved 的文件。旧 editing 文件无可验证保存版。
    pub fn saved_markdown(&self, page: &WikiPage) -> Result<Option<String>> {
        if page.project_id.is_none()
            || page.status != "active"
            || !self.page_abs_path(page)?.is_file()
        {
            return Ok(None);
        }
        let snapshot = self.edition_path(page)?;
        if snapshot.try_exists()? {
            return markdown::read_page(&snapshot).map(Some);
        }
        if self
            .wiki_files(None, Some(&page.id), "")?
            .first()
            .is_some_and(|f| f.status == ConceptStatus::Saved)
        {
            return markdown::read_page(&self.page_abs_path(page)?).map(Some);
        }
        Ok(None)
    }
    pub(crate) fn preserve_before_edit(&self, page: &WikiPage, raw: &str) -> Result<()> {
        if page.project_id.is_none() {
            return Ok(());
        }
        if !self.edition_path(page)?.try_exists()?
            && self
                .wiki_files(None, Some(&page.id), "")?
                .first()
                .is_some_and(|f| f.status == ConceptStatus::Saved)
        {
            self.snapshot_page(page, raw)?;
        }
        Ok(())
    }
    pub fn wiki_discussions(&self, page_id: &str) -> Result<Vec<(String, String)>> {
        let conn = self.conn();
        let mut stmt=conn.prepare("SELECT s.id,s.title FROM agent_sessions s JOIN session_concepts sc ON sc.session_id=s.id WHERE sc.page_id=?1 GROUP BY s.id ORDER BY MAX(sc.updated_at) DESC")?;
        Ok(stmt
            .query_map([page_id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }
}

#[test]
fn wiki_saved_copy_survives_draft_move_and_restart() -> Result<()> {
    let tmp = Store::open_in_memory()?;
    let ws = tmp.workspace().clone();
    let s = Store::open(ws.clone())?;
    let project = s.create_project("书", &ws.root().join("book").to_string_lossy())?;
    let p = s.create_page_in(&project.id, "", "问", "第一版", "question")?;
    assert!(s.saved_markdown(&p)?.is_none());
    s.mark_file_state(&p.id, ConceptStatus::Saved)?;
    s.save_page_body(&p, "第二版", None)?;
    s.mark_file_state(&p.id, ConceptStatus::Editing)?;
    let p = s.move_page(&p.id, Some("新目录"), None)?;
    let session = s.new_session("讨论")?;
    s.touch_session_concept(&session, &p.id, Some(&p.id), "问")?;
    drop(s);
    let s = Store::open(ws)?;
    assert_eq!(s.wiki_discussions(&p.id)?, vec![(session, "讨论".into())]);
    assert!(s.saved_markdown(&p)?.unwrap().contains("第一版"));
    assert!(markdown::read_page(&s.page_abs_path(&p)?)?.contains("第二版"));
    s.mark_file_state(&p.id, ConceptStatus::Saved)?;
    assert!(s.saved_markdown(&p)?.unwrap().contains("第二版"));
    Ok(())
}
