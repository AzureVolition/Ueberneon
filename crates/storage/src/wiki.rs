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
