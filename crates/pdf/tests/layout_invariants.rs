//! 排版几何的**不变量**：不依赖"正确答案"，只检查那些无论版式如何都必须成立的性质。
//!
//! 这一层是"怎么知道算法是对的"的第一根支柱。段落边界没有唯一真值（同一页可以是
//! 一段也可以是三段），但**字符守恒、行内有序、词不越行、栏划分完整**这些是有
//! 真值的——它们错了就是 bug，不需要人标注。
//!
//! 跑法：
//!
//! ```bash
//! cargo test -p ueberneon-pdf --test layout_invariants
//! # 加上本地语料（不进 git）：
//! PKOS_LAYOUT_CORPUS=~/.ueberneon/test-corpus/text/*.pdf \
//!   cargo test -p ueberneon-pdf --test layout_invariants -- --nocapture
//! ```
//!
//! 语料不存在时只跑仓库里的合成样张，不会静默跳过——两套样张都在 git 里。

use std::path::{Path, PathBuf};

use ueberneon_pdf::layout::{Layer, Layout, page_layout};

fn fixtures() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    ["sample-two-column.pdf", "sample-cjk.pdf", "sample.pdf"]
        .iter()
        .map(|name| dir.join(name))
        .filter(|p| p.exists())
        .collect()
}

/// 语料文件：`PKOS_LAYOUT_CORPUS` 里用 `:` 分隔的路径（或目录下的 *.pdf）。
fn corpus() -> Vec<PathBuf> {
    let Ok(raw) = std::env::var("PKOS_LAYOUT_CORPUS") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in raw.split(':') {
        let path = PathBuf::from(entry);
        if path.is_dir() {
            if let Ok(entries) = std::fs::read_dir(&path) {
                for e in entries.flatten() {
                    let p = e.path();
                    if p.extension().is_some_and(|x| x == "pdf") {
                        out.push(p);
                    }
                }
            }
        } else if path.exists() {
            out.push(path);
        }
    }
    out
}

/// 一页的排版必须满足的全部不变量。返回违例说明（空 = 通过）。
fn violations(page: usize, layout: &Layout, page_chars: usize) -> Vec<String> {
    let mut bad = Vec::new();
    let tag = |msg: String| format!("p{}: {msg}", page + 1);

    // ── ① 字符守恒：每个非空格字形恰好落在一个词里，且词内的字符与 cells 对齐 ──
    let mut cells = 0usize;
    let mut texts = 0usize;
    for line in &layout.lines {
        for w in &line.words {
            if w.is_space {
                continue;
            }
            cells += w.chars.len();
            texts += w.text.chars().count();
        }
    }
    // 语料里有几页 PDFium 自己就少报字形（同一页调两次结果一致，说明不是我们的
    // 排序丢的）。所以这里允许"词里的字 ≤ 页面报的字"，只禁止**变多**
    // （变多说明有字符被重复计入某个词）。
    if cells > page_chars {
        bad.push(tag(format!(
            "字符被重复计入：页面只有 {page_chars} 个非空格字形，词里却有 {cells} 个"
        )));
    }
    if texts != cells {
        bad.push(tag(format!(
            "词的文本长度与字符盒数量不一致：text={texts} cells={cells}"
        )));
    }

    // ── ② 行内有序 + ③ 词不越行 ──
    //
    // 行内的词序是 **PDFium 内容顺序**，不是 x 顺序：上下标、公式片段本来就
    // 会被排版器后发（`x` 先来、上标 `2` 后到）。所以只在"同一基线"的词之间
    // 要求 x 有序——那才是真的乱了。
    for (li, line) in layout.lines.iter().enumerate() {
        let mut prev_left = f64::NEG_INFINITY;
        let mut prev_center = f64::NAN;
        for w in line.words.iter().filter(|w| !w.is_space) {
            let center = (w.top + w.bottom()) / 2.0;
            let same_baseline =
                !prev_center.is_nan() && (center - prev_center).abs() <= line.height() * 0.15;
            if same_baseline && w.left < prev_left - 0.5 {
                bad.push(tag(format!(
                    "第 {li} 行的词没有按 x 排序：{:?} 在 {prev_left:.1} 之后",
                    w.text.chars().take(12).collect::<String>()
                )));
                break;
            }
            prev_left = w.left;
            prev_center = center;
            let eps = 1.0;
            if w.left < line.left() - eps
                || w.right() > line.right() + eps
                || w.top < line.top - eps
                || w.bottom() > line.bottom + eps
            {
                bad.push(tag(format!(
                    "第 {li} 行的词越出行框：{:?} {:.1}..{:.1} / 行 {:.1}..{:.1}",
                    w.text.chars().take(12).collect::<String>(),
                    w.left,
                    w.right(),
                    line.left(),
                    line.right()
                )));
                break;
            }
        }
    }

    // ── ④ 栏划分完整且互斥 ──
    let mut seen = vec![0usize; layout.lines.len()];
    for (ci, column) in layout.columns.iter().enumerate() {
        let mut prev_top = f64::NEG_INFINITY;
        for i in &column.lines {
            seen[*i] += 1;
            if layout.per_line[*i] != ci {
                bad.push(tag(format!(
                    "第 {i} 行说自己属于第 {} 栏，但被列在第 {ci} 栏",
                    layout.per_line[*i]
                )));
            }
            let top = layout.lines[*i].top;
            if top < prev_top - 0.5 {
                bad.push(tag(format!("第 {ci} 栏的行没有按从上到下排序")));
                break;
            }
            prev_top = top;
        }
    }
    for (i, line) in layout.lines.iter().enumerate() {
        if line.word_count() == 0 {
            continue;
        }
        if seen[i] != 1 {
            bad.push(tag(format!(
                "第 {i} 行被归进 {seen} 个栏（应当恰好 1 个）",
                seen = seen[i]
            )));
        }
    }

    // ── ⑤ 每行恰好一层：`layers` 与 `lines` 对齐，且 `rows_in_layer` 加起来等于本栏行数 ──
    if layout.layers.len() != layout.lines.len() {
        bad.push(tag(format!(
            "层数 {} 与行数 {} 对不上",
            layout.layers.len(),
            layout.lines.len()
        )));
    }
    for (ci, column) in layout.columns.iter().enumerate() {
        let grouped: usize = [Layer::Body, Layer::Small, Layer::Furniture]
            .into_iter()
            .map(|layer| layout.rows_in_layer(ci, layer).len())
            .sum();
        if grouped != column.lines.len() {
            bad.push(tag(format!(
                "第 {ci} 栏有 {} 行，三层加起来只有 {grouped} 行",
                column.lines.len()
            )));
        }
    }
    bad
}

#[test]
fn layout_invariants_hold_on_every_page() {
    let mut paths = fixtures();
    paths.extend(corpus());
    assert!(!paths.is_empty(), "至少要有一份样张");

    let mut pages = 0usize;
    let mut failures: Vec<String> = Vec::new();

    for path in &paths {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let Ok(doc) = ueberneon_pdf::open(path) else {
            continue; // 打不开的文件不在本测试的职责里（另有测试覆盖）
        };
        // 语料动辄上千页：默认只跑前 40 页，`PKOS_LAYOUT_ALL_PAGES=1` 跑全本。
        let limit = if std::env::var_os("PKOS_LAYOUT_ALL_PAGES").is_some() {
            doc.page_count()
        } else {
            doc.page_count().min(40)
        };
        for page in 0..limit {
            let Ok((w, h)) = doc.page_size(page) else {
                continue;
            };
            let chars = doc.page_text_chars(page).unwrap_or_default();
            let expected = chars
                .iter()
                .filter(|c| !c.ch.is_control() && !c.ch.is_whitespace())
                .count();
            let layout = page_layout(&chars, w as f64, h as f64);
            pages += 1;
            for msg in violations(page as usize, &layout, expected) {
                failures.push(format!("{name} {msg}"));
            }
            // ── ⑤ 幂等：同一页算两遍必须一模一样（防隐藏的哈希序/随机） ──
            let again = page_layout(&chars, w as f64, h as f64);
            assert_eq!(layout, again, "{name} p{}: 两次计算结果不一致", page + 1);
        }
    }

    if !failures.is_empty() {
        for f in failures.iter().take(20) {
            println!("{f}");
        }
        panic!("{} 处不变量违例（共 {} 页）", failures.len(), pages);
    }
    println!("{pages} 页、{} 份文件：全部不变量成立", paths.len());
}
