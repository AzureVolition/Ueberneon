//! Line-level diff for proposals.
//!
//! The user approves what the Agent proposes, so "what changes" has to be
//! visible. A whole-body preview answers "what does the page become", not "what
//! am I agreeing to" — and those differ exactly when it matters.
//!
//! Longest-common-subsequence over lines, no dependencies. Pages are kilobytes;
//! the quadratic table is bounded by [`MAX_LCS_CELLS`] and degrades to a
//! remove-all/add-all diff beyond it, which is worse to read but never slow.

/// What happened to one line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffKind {
    /// Present in both sides.
    Equal,
    /// Only in the new text.
    Added,
    /// Only in the old text.
    Removed,
}

/// One line of the diff, with 1-based line numbers on either side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffKind,
    pub text: String,
    /// Line number in the old text (`None` for added lines).
    pub old_line: Option<usize>,
    /// Line number in the new text (`None` for removed lines).
    pub new_line: Option<usize>,
}

/// Above this many table cells the LCS is dropped in favour of a blunt diff.
/// 1M cells is ~8 MB of `u32` and a few milliseconds — past that a page is
/// either pathological or the caller passed the wrong two strings.
const MAX_LCS_CELLS: usize = 1_000_000;

/// Diff two Markdown bodies line by line.
pub fn lines(old: &str, new: &str) -> Vec<DiffLine> {
    let old_lines: Vec<&str> = split(old);
    let new_lines: Vec<&str> = split(new);

    if old_lines == new_lines {
        return old_lines
            .iter()
            .enumerate()
            .map(|(index, text)| DiffLine {
                kind: DiffKind::Equal,
                text: (*text).to_string(),
                old_line: Some(index + 1),
                new_line: Some(index + 1),
            })
            .collect();
    }

    if old_lines.len().saturating_mul(new_lines.len()) > MAX_LCS_CELLS {
        return blunt(&old_lines, &new_lines);
    }

    let table = lcs_table(&old_lines, &new_lines);
    let mut out = Vec::with_capacity(2 * old_lines.len().max(new_lines.len()));
    let (mut i, mut j) = (0usize, 0usize);
    while i < old_lines.len() && j < new_lines.len() {
        if old_lines[i] == new_lines[j] {
            out.push(DiffLine {
                kind: DiffKind::Equal,
                text: old_lines[i].to_string(),
                old_line: Some(i + 1),
                new_line: Some(j + 1),
            });
            i += 1;
            j += 1;
        } else if table[i + 1][j] >= table[i][j + 1] {
            out.push(DiffLine {
                kind: DiffKind::Removed,
                text: old_lines[i].to_string(),
                old_line: Some(i + 1),
                new_line: None,
            });
            i += 1;
        } else {
            out.push(DiffLine {
                kind: DiffKind::Added,
                text: new_lines[j].to_string(),
                old_line: None,
                new_line: Some(j + 1),
            });
            j += 1;
        }
    }
    for (offset, text) in old_lines[i..].iter().enumerate() {
        out.push(DiffLine {
            kind: DiffKind::Removed,
            text: (*text).to_string(),
            old_line: Some(i + offset + 1),
            new_line: None,
        });
    }
    for (offset, text) in new_lines[j..].iter().enumerate() {
        out.push(DiffLine {
            kind: DiffKind::Added,
            text: (*text).to_string(),
            old_line: None,
            new_line: Some(j + offset + 1),
        });
    }
    out
}

/// How many lines were added and removed.
pub fn summary(diff: &[DiffLine]) -> (usize, usize) {
    let added = diff
        .iter()
        .filter(|line| line.kind == DiffKind::Added)
        .count();
    let removed = diff
        .iter()
        .filter(|line| line.kind == DiffKind::Removed)
        .count();
    (added, removed)
}

/// Collapse runs of unchanged lines, keeping `context` lines around each change.
///
/// A 200-line page where one line changed should not need 200 rows of scrollback
/// to show it. Returns the kept lines plus a flag for "something was elided
/// before this line".
pub fn collapsed(diff: &[DiffLine], context: usize) -> Vec<(bool, DiffLine)> {
    let keep: Vec<bool> = (0..diff.len())
        .map(|index| {
            let changed = |ix: usize| diff[ix].kind != DiffKind::Equal;
            changed(index)
                || (index.saturating_sub(context)..diff.len().min(index + context + 1)).any(changed)
        })
        .collect();

    let mut out = Vec::new();
    let mut elided = false;
    for (line, keep) in diff.iter().zip(keep) {
        if keep {
            out.push((elided, line.clone()));
            elided = false;
        } else {
            elided = true;
        }
    }
    out
}

fn split(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<&str> = text.split('\n').collect();
    // `"a\n"` splits into ["a", ""] — the trailing empty line is an artifact of
    // the separator, not a line of the document.
    if lines.last() == Some(&"") {
        lines.pop();
    }
    lines
}

fn lcs_table(old: &[&str], new: &[&str]) -> Vec<Vec<u32>> {
    let mut table = vec![vec![0u32; new.len() + 1]; old.len() + 1];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            table[i][j] = if old[i] == new[j] {
                table[i + 1][j + 1] + 1
            } else {
                table[i + 1][j].max(table[i][j + 1])
            };
        }
    }
    table
}

fn blunt(old: &[&str], new: &[&str]) -> Vec<DiffLine> {
    let mut out: Vec<DiffLine> = old
        .iter()
        .enumerate()
        .map(|(index, text)| DiffLine {
            kind: DiffKind::Removed,
            text: (*text).to_string(),
            old_line: Some(index + 1),
            new_line: None,
        })
        .collect();
    out.extend(new.iter().enumerate().map(|(index, text)| DiffLine {
        kind: DiffKind::Added,
        text: (*text).to_string(),
        old_line: None,
        new_line: Some(index + 1),
    }));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(diff: &[DiffLine]) -> Vec<DiffKind> {
        diff.iter().map(|line| line.kind).collect()
    }

    #[test]
    fn identical_text_is_all_equal() {
        let diff = lines("# 标题\n\n正文\n", "# 标题\n\n正文\n");
        assert_eq!(kinds(&diff), vec![DiffKind::Equal; 3]);
        assert_eq!(summary(&diff), (0, 0));
    }

    #[test]
    fn a_changed_line_shows_as_one_removed_and_one_added() {
        let diff = lines("A\n旧内容\nC", "A\n新内容\nC");
        assert_eq!(
            kinds(&diff),
            vec![
                DiffKind::Equal,
                DiffKind::Removed,
                DiffKind::Added,
                DiffKind::Equal
            ]
        );
        assert_eq!(diff[1].text, "旧内容");
        assert_eq!(diff[2].text, "新内容");
        assert_eq!(summary(&diff), (1, 1));
    }

    #[test]
    fn pure_insertion_keeps_line_numbers_straight() {
        let diff = lines("A\nB", "A\nX\nY\nB");
        assert_eq!(
            kinds(&diff),
            vec![
                DiffKind::Equal,
                DiffKind::Added,
                DiffKind::Added,
                DiffKind::Equal
            ]
        );
        assert_eq!(diff[1].old_line, None);
        assert_eq!(diff[1].new_line, Some(2));
        assert_eq!(diff[3].old_line, Some(2));
        assert_eq!(diff[3].new_line, Some(4));
    }

    #[test]
    fn an_empty_page_becomes_all_additions() {
        let diff = lines("", "# 新页面\n\n内容");
        assert_eq!(
            kinds(&diff),
            vec![DiffKind::Added, DiffKind::Added, DiffKind::Added]
        );
        assert_eq!(summary(&diff), (3, 0));
    }

    #[test]
    fn deleting_everything_is_all_removals() {
        let diff = lines("旧的\n全部", "");
        assert_eq!(kinds(&diff), vec![DiffKind::Removed, DiffKind::Removed]);
    }

    #[test]
    fn collapse_keeps_context_around_a_change() {
        let old = "1\n2\n3\n4\n5\n6\n7\n8\n9";
        let new = "1\n2\n3\n4\n5\n6\n7\n8\n九";
        let diff = lines(old, new);
        let visible = collapsed(&diff, 1);
        // The change is the last line, plus one line of context after nothing:
        // so "8", "9", "九" survive and everything before is elided.
        assert!(visible.len() <= 4, "{visible:?}");
        assert!(
            visible.iter().any(|(elided, _)| *elided),
            "the elision must be reported, not silently dropped"
        );
        assert_eq!(
            visible.last().map(|(_, line)| line.kind),
            Some(DiffKind::Added)
        );
    }

    #[test]
    fn oversized_input_degrades_instead_of_hanging() {
        let old = "a\n".repeat(2000);
        let new = "b\n".repeat(2000);
        let diff = lines(&old, &new);
        // Blunt diff: every old line removed, every new line added.
        assert_eq!(summary(&diff), (2000, 2000));
    }
}
