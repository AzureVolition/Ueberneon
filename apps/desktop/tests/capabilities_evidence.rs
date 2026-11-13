//! 校验 `docs/capabilities.md` 不会腐烂。
//!
//! 这条测试只做四件事，全部是保守方向的约束（宁可把真实可用的行判成 `半通`，
//! 决不把没跑通的行读成可用）：
//!
//! 1. 状态词只能是 5 个字面值之一；
//! 2. `偏移`：状态是 `可用(偏移)` / `偏移` 时必非空；`可用` / `半通` 时必空；
//!    `不存在` 时可空（非空写的是缺口说明）；
//! 3. `可用` / `可用(偏移)` 的 `亲手验证` 必须非空且以 `YYYY-MM-DD` 开头；
//! 4. `亲手验证` 里写了「没跑通」之类，状态不得含「可用」。
//!
//! 另外校验 `证据` 列：反引号里只有四种形态算证据（路径 / 路径加符号 / 符号组 / 测试名），
//! 每一个都必须真实存在于本仓库。
//!
//! 它证明不了「功能可用」——那只有人亲手点过才算数，所以 `可用` 那一格只能由人填。

use std::fs;
use std::path::{Path, PathBuf};

/// 表格式契约：按列名读，不按列序。
const COLUMNS: [&str; 5] = ["工程条目", "状态", "偏移", "证据", "亲手验证"];

/// 状态词的唯一列举。
const STATUSES: [&str; 5] = ["可用", "可用(偏移)", "半通", "偏移", "不存在"];

/// 判断「留痕写了跑不通」的关键词。
const FAILURE_WORDS: [&str; 4] = ["没跑通", "跑不通", "不一致", "与预期不符"];

/// 符号定义的形态。
const DEFINITION_KINDS: [&str; 8] = [
    "struct", "enum", "trait", "fn", "mod", "const", "type", "impl",
];

struct Row {
    line: usize,
    item: String,
    status: String,
    offset: String,
    evidence: String,
    manual: String,
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("apps/desktop 的祖父目录就是仓库根")
        .to_path_buf()
}

fn capabilities_doc() -> String {
    let path = repo_root().join("docs").join("capabilities.md");
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("读不到 {}: {e}", path.display()))
}

fn cells(line: &str) -> Vec<String> {
    let trimmed = line.trim().trim_start_matches('|').trim_end_matches('|');
    trimmed.split('|').map(|c| c.trim().to_string()).collect()
}

fn is_separator(line: &str) -> bool {
    let cs = cells(line);
    !cs.is_empty()
        && cs
            .iter()
            .all(|c| !c.is_empty() && c.chars().all(|ch| ch == '-' || ch == ':'))
}

/// 只解析表头与契约一致的表格。其它表格（例如状态词推导表）一概忽略。
fn parse_rows(doc: &str) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut in_table = false;
    for (ix, line) in doc.lines().enumerate() {
        let line_no = ix + 1;
        if !line.trim_start().starts_with('|') {
            in_table = false;
            continue;
        }
        let cs = cells(line);
        if cs.len() == COLUMNS.len() && cs.iter().zip(COLUMNS).all(|(a, b)| a == b) {
            in_table = true;
            continue;
        }
        if !in_table || is_separator(line) {
            continue;
        }
        assert_eq!(
            cs.len(),
            COLUMNS.len(),
            "capabilities.md:{line_no} 列数不对：期望 {} 列，实际 {} 列\n{line}",
            COLUMNS.len(),
            cs.len()
        );
        rows.push(Row {
            line: line_no,
            item: cs[0].clone(),
            status: cs[1].clone(),
            offset: cs[2].clone(),
            evidence: cs[3].clone(),
            manual: cs[4].clone(),
        });
    }
    rows
}

fn backticks(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('`') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('`') else { break };
        out.push(after[..end].to_string());
        rest = &after[end + 1..];
    }
    out
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

fn nearest(target: &str, candidates: impl Iterator<Item = String>) -> String {
    let mut best: Option<(usize, String)> = None;
    for c in candidates {
        let d = levenshtein(target, &c);
        if best.as_ref().is_none_or(|(bd, _)| d < *bd) {
            best = Some((d, c));
        }
    }
    match best {
        Some((d, c)) if d <= 4 => format!("最近的候选：`{c}`（编辑距离 {d}）"),
        _ => "附近没有任何相像的名字".to_string(),
    }
}

fn rs_files() -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if path.file_name().and_then(|n| n.to_str()) == Some("target") {
                    continue;
                }
                walk(&path, out);
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                out.push(path);
            }
        }
    }
    let root = repo_root();
    let mut out = Vec::new();
    for top in ["crates", "apps", "src", "tests"] {
        let dir = root.join(top);
        if dir.is_dir() {
            walk(&dir, &mut out);
        }
    }
    out
}

/// 证据的四种形态。
enum Evidence {
    Path(PathBuf),
    Symbol {
        file: PathBuf,
        path: String,
        symbol: String,
    },
    Test(String),
}

fn classify(raw: &str) -> Option<Evidence> {
    let text = raw.trim();
    if text.is_empty() {
        return None;
    }
    if let Some(idx) = text.find("::") {
        let file = &text[..idx];
        let symbol = &text[idx + 2..];
        // `a.rs::{x,y}`：展开成多条，调用方按 `,` 拆。
        return Some(Evidence::Symbol {
            file: repo_root().join(file),
            path: file.to_string(),
            symbol: symbol
                .trim_start_matches('{')
                .trim_end_matches('}')
                .to_string(),
        });
    }
    if text.contains('/') {
        return Some(Evidence::Path(repo_root().join(text)));
    }
    Some(Evidence::Test(text.to_string()))
}

fn symbol_definitions(file: &Path) -> Vec<String> {
    let Ok(src) = fs::read_to_string(file) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in src.lines() {
        for kind in DEFINITION_KINDS {
            if let Some(pos) = line.find(&format!("{kind} ")) {
                let rest = &line[pos + kind.len() + 1..];
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                if !name.is_empty() {
                    out.push(name);
                }
            }
        }
    }
    out
}

fn test_names() -> Vec<String> {
    let mut out = Vec::new();
    for file in rs_files() {
        let Ok(src) = fs::read_to_string(&file) else {
            continue;
        };
        let lines: Vec<&str> = src.lines().collect();
        for (ix, line) in lines.iter().enumerate() {
            let Some(pos) = line.find("fn ") else {
                continue;
            };
            let name: String = line[pos + 3..]
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if name.is_empty() {
                continue;
            }
            let head_start = ix.saturating_sub(3);
            let annotated = lines[head_start..ix]
                .iter()
                .any(|l| l.contains("#[test]") || l.contains("::test]"));
            if annotated {
                out.push(name);
            }
        }
    }
    out
}

fn verify_test_name(name: &str, known: &[String]) -> Result<(), String> {
    if known.iter().any(|n| n == name) {
        return Ok(());
    }
    Err(nearest(name, known.iter().cloned()))
}

fn verify_symbol(file: &Path, path: &str, symbol: &str) -> Result<(), String> {
    if !file.is_file() {
        return Err(format!("文件不存在：{path}"));
    }
    let defs = symbol_definitions(file);
    if defs.iter().any(|d| d == symbol) {
        return Ok(());
    }
    Err(nearest(symbol, defs.into_iter()))
}

fn verify_evidence(raw: &str, known_tests: &[String]) -> Vec<Result<String, String>> {
    let mut out = Vec::new();
    for token in backticks(raw) {
        match classify(&token) {
            None => continue,
            Some(Evidence::Path(p)) => {
                let label = format!("路径 `{}`", p.display());
                out.push(if p.is_file() {
                    Ok(label)
                } else {
                    Err(format!("{label} 不存在"))
                });
            }
            Some(Evidence::Symbol { file, path, symbol }) => {
                if symbol.contains(',') {
                    for one in symbol.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                        let label = format!("符号 `{path}::{one}`");
                        out.push(match verify_symbol(&file, &path, one) {
                            Ok(()) => Ok(label),
                            Err(why) => Err(format!("{label}：{why}")),
                        });
                    }
                } else {
                    let label = format!("符号 `{path}::{symbol}`");
                    out.push(match verify_symbol(&file, &path, &symbol) {
                        Ok(()) => Ok(label),
                        Err(why) => Err(format!("{label}：{why}")),
                    });
                }
            }
            Some(Evidence::Test(name)) => {
                let label = format!("测试 `{name}`");
                out.push(match verify_test_name(&name, known_tests) {
                    Ok(()) => Ok(label),
                    Err(why) => Err(format!("{label}：{why}")),
                });
            }
        }
    }
    out
}

#[test]
fn capability_rows_follow_the_contract() {
    let doc = capabilities_doc();
    let rows = parse_rows(&doc);
    assert!(
        rows.len() >= 20,
        "只解析到 {} 行——表格式契约被破坏了，或者表头改了列名",
        rows.len()
    );

    let known_tests = test_names();
    let mut problems: Vec<String> = Vec::new();
    let mut checked = 0usize;

    for row in &rows {
        let at = format!("capabilities.md:{} 〈{}〉", row.line, row.item);

        // A. 状态词合法。
        if !STATUSES.contains(&row.status.as_str()) {
            problems.push(format!("{at} 状态「{}」不在 {:?} 里", row.status, STATUSES));
            continue;
        }

        // B. 偏移与状态相容。
        // `不存在` 行的偏移列填的是「缺口说明」，因此可空也可非空。
        let has_offset = !row.offset.trim().is_empty() && row.offset.trim() != "—";
        let offset_ok = match row.status.as_str() {
            "可用" | "半通" => !has_offset,
            "可用(偏移)" | "偏移" => has_offset,
            "不存在" => true,
            _ => false,
        };
        if !offset_ok {
            problems.push(format!(
                "{at} 状态「{}」与偏移列不相容（偏移{}空）。规则：可用/半通 偏移必空；可用(偏移)/偏移 偏移必非空；不存在 可空（非空时是缺口说明）",
                row.status,
                if has_offset { "不" } else { "" }
            ));
        }

        // C. 可用必有留痕。
        let manual = row.manual.trim();
        if matches!(row.status.as_str(), "可用" | "可用(偏移)") {
            let dated = manual.len() >= 10
                && manual
                    .get(0..4)
                    .is_some_and(|y| y.chars().all(|c| c.is_ascii_digit()))
                && manual.get(4..5) == Some("-")
                && manual.get(7..8) == Some("-");
            if !dated {
                problems.push(format!(
                    "{at} 状态是「{}」，但「亲手验证」不是 `YYYY-MM-DD ...` 的形式：{manual:?}",
                    row.status
                ));
            }
        }

        // D. 留痕写了跑不通，状态不得含「可用」。
        if manual.contains("可用") || row.status.contains("可用") {
            if let Some(word) = FAILURE_WORDS.iter().find(|w| manual.contains(*w)) {
                if row.status.contains("可用") {
                    problems.push(format!(
                        "{at} 「亲手验证」写了「{word}」，状态却仍是「{}」",
                        row.status
                    ));
                }
            }
        }

        // 证据：反引号里的东西必须真实存在。
        let verdicts = verify_evidence(&row.evidence, &known_tests);
        let ok_count = verdicts.iter().filter(|v| v.is_ok()).count();
        for err in verdicts.iter().filter_map(|v| v.as_ref().err()) {
            problems.push(format!("{at} 证据不成立：{err}"));
        }
        if ok_count == 0 && row.status != "不存在" {
            problems.push(format!(
                "{at} 状态「{}」但一条有效证据都没有（只有「不存在」豁免）",
                row.status
            ));
        }
        checked += 1;
    }

    eprintln!(
        "capabilities.md：{checked} 行通过契约校验（共解析 {} 行）",
        rows.len()
    );
    assert!(
        problems.is_empty(),
        "capabilities.md 有 {} 处不符合契约：\n{}",
        problems.len(),
        problems
            .iter()
            .map(|p| format!("  - {p}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
}
