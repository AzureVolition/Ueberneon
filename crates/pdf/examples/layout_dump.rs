//! 把 PDF 的文本层按"行 / 词"打出来，用于判定一份材料的文本层到底可用不可用。
//!
//! 用法：
//!
//! ```bash
//! cargo run -p ueberneon-pdf --example layout_dump -- ~/Downloads/a.pdf ~/Downloads/b.pdf
//! ```
//!
//! 每页一行汇总：字符数、行数、词数、每行词数的中位数、字号中位数、行宽中位数、
//! 栏数与每栏行数，以及**三层各有多少行**（正文 / 小字 / 页眉页脚）。
//!
//! 三种典型输出，对应基准集分类的三档：
//!
//! * **可选中**：字符数和行数对得上（一行几十个字符），每行词数 > 1（拉丁文）
//!   或 = 1（中文），字号中位数在 8–12pt 之间。
//! * **需 OCR**：字符数 = 0 或行数 = 0（扫描页，没有文本层）。
//! * **文本层是垃圾**：字符数不少但行数极少（整页挤成一行）、或每行词数的中位数
//!   极大（几十个"词"挤在一行里）、或字符里有大量替换符/私用区码位。
//!
//! 这个工具不碰 UI，也不需要 OCR 模型：它只看 PDFium 能读出什么。

use std::path::Path;

fn main() {
    let paths: Vec<String> = std::env::args().skip(1).collect();
    if paths.is_empty() {
        eprintln!("用法: cargo run -p ueberneon-pdf --example layout_dump -- <a.pdf> [b.pdf ...]");
        std::process::exit(2);
    }

    for path in &paths {
        let name = Path::new(path)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| path.clone());
        let doc = match ueberneon_pdf::open(Path::new(path)) {
            Ok(doc) => doc,
            Err(e) => {
                println!("{name}\tERROR\t{e}");
                continue;
            }
        };
        // `PKOS_LAYOUT_PAGES=n` 只打前 n 页：初筛几百份材料时不必整本读一遍。
        let limit = std::env::var("PKOS_LAYOUT_PAGES")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or_else(|| doc.page_count());
        let from = std::env::var("PKOS_LAYOUT_FROM")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0);
        println!("# {name} ({} pages)", doc.page_count());
        for page in from..doc.page_count().min(from.saturating_add(limit)) {
            let (w, h) = match doc.page_size(page) {
                Ok(size) => (size.0 as f64, size.1 as f64),
                Err(e) => {
                    println!("  p{}\tERROR\t{e}", page + 1);
                    continue;
                }
            };
            let chars = doc.page_text_chars(page).unwrap_or_default();
            let layout = ueberneon_pdf::layout::page_layout(&chars, w, h);
            let lines = &layout.lines;
            let col_sizes: Vec<usize> = layout.columns.iter().map(|c| c.lines.len()).collect();
            let layer_count = |layer: ueberneon_pdf::layout::Layer| {
                layout.layers.iter().filter(|l| **l == layer).count()
            };

            let non_space: usize = chars.iter().filter(|c| !c.ch.is_whitespace()).count();
            let mut word_counts: Vec<usize> = lines.iter().map(|l| l.word_count()).collect();
            let mut fonts: Vec<f64> = lines.iter().map(|l| l.font_size).collect();
            let mut widths: Vec<f64> = lines
                .iter()
                .map(|l| (l.right() - l.left()).max(0.0))
                .collect();
            let median = |v: &mut Vec<f64>| -> f64 {
                if v.is_empty() {
                    return 0.0;
                }
                v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                v[(v.len() - 1) / 2]
            };
            let median_usize = |v: &mut Vec<usize>| -> usize {
                if v.is_empty() {
                    return 0;
                }
                v.sort_unstable();
                v[(v.len() - 1) / 2]
            };
            let suspicious = chars
                .iter()
                .filter(|c| c.ch == '\u{FFFD}' || ('\u{E000}'..='\u{F8FF}').contains(&c.ch))
                .count();

            println!(
                "  p{}\tchars={}\tlines={}\twords={}\twords/line={}\tfont={:.1}\twidth={:.1}\tcols={}\tcol-lines={:?}\tlayers={}/{}/{}\tsuspicious={}",
                page + 1,
                non_space,
                lines.len(),
                word_counts.iter().sum::<usize>(),
                median_usize(&mut word_counts),
                median(&mut fonts),
                median(&mut widths),
                layout.columns.len(),
                col_sizes,
                layer_count(ueberneon_pdf::layout::Layer::Body),
                layer_count(ueberneon_pdf::layout::Layer::Small),
                layer_count(ueberneon_pdf::layout::Layer::Furniture),
                suspicious,
            );

            // `PKOS_LAYOUT_LINES=1`：逐行打层与文本，用来回答“这一行为什么是小字/页眉”。
            // 版面判定出错时，只有看到行本身才能判断是判据错还是那一页真的长这样。
            if std::env::var_os("PKOS_LAYOUT_LINES").is_some() {
                for (i, line) in lines.iter().enumerate() {
                    let layer = match layout.layer_of_line(i) {
                        ueberneon_pdf::layout::Layer::Body => 'B',
                        ueberneon_pdf::layout::Layer::Small => 'S',
                        ueberneon_pdf::layout::Layer::Furniture => 'F',
                    };
                    println!(
                        "    [{layer}] y={:.1} h={:.1} font={:.1} x={:.1}..{:.1} {:?}",
                        line.top,
                        line.height(),
                        line.font_size,
                        line.left(),
                        line.right(),
                        line.text().chars().take(40).collect::<String>()
                    );
                }
            }
        }
    }
}
