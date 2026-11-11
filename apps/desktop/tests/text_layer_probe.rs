//! 文字层健康度诊断：给「文字层看起来有、其实没法用」攒真实样本。
//!
//! 这是**测量工具**，不是判定器：只打印数字，不给阈值、不参与任何产品路径。
//! 目的就是让「要不要做文字层可用性判定」这件事有证据可用，而不是凭直觉定阈值。
//!
//! ```bash
//! PROBE_PDF=~/Downloads/some-book.pdf \
//!   cargo test -p ueberneon-desktop --test text_layer_probe -- --ignored --nocapture
//!
//! # 不传 PROBE_PDF 时扫描本工作区的全部原件
//! cargo test -p ueberneon-desktop --test text_layer_probe -- --ignored --nocapture
//! ```

use std::path::{Path, PathBuf};

struct Stats {
    pages: u32,
    empty_pages: u32,
    chars: u64,
    replacement: u64,
    private_use: u64,
    control: u64,
    cjk: u64,
    ascii: u64,
    worst_pages: Vec<(u32, u64, u64)>, // (page, chars, suspicious)
}

impl Stats {
    fn ratio(&self, n: u64) -> f64 {
        if self.chars == 0 {
            0.0
        } else {
            n as f64 / self.chars as f64
        }
    }
}

fn is_private_use(c: char) -> bool {
    matches!(c as u32, 0xE000..=0xF8FF | 0xF0000..=0xFFFFD | 0x100000..=0x10FFFD)
}

fn probe(path: &Path) -> Option<Stats> {
    let doc = ueberneon_pdf::open(path).ok()?;
    let pages = doc.page_count();
    let mut stats = Stats {
        pages,
        empty_pages: 0,
        chars: 0,
        replacement: 0,
        private_use: 0,
        control: 0,
        cjk: 0,
        ascii: 0,
        worst_pages: Vec::new(),
    };
    for index in 0..pages {
        let chars = doc.page_text_chars(index).unwrap_or_default();
        let visible: Vec<char> = chars
            .iter()
            .map(|c| c.ch)
            .filter(|c| !c.is_control() || *c == '\n')
            .collect();
        if visible.is_empty() {
            stats.empty_pages += 1;
            continue;
        }
        let mut page_bad = 0u64;
        for ch in &visible {
            stats.chars += 1;
            if *ch == '\u{FFFD}' {
                stats.replacement += 1;
                page_bad += 1;
            } else if is_private_use(*ch) {
                stats.private_use += 1;
                page_bad += 1;
            } else if ch.is_control() {
                stats.control += 1;
            } else if ch.is_ascii() {
                stats.ascii += 1;
            } else if matches!(*ch as u32, 0x3400..=0x9FFF | 0xF900..=0xFAFF) {
                stats.cjk += 1;
            }
        }
        stats
            .worst_pages
            .push((index + 1, visible.len() as u64, page_bad));
    }
    stats.worst_pages.sort_by(|a, b| b.2.cmp(&a.2));
    stats.worst_pages.truncate(3);
    Some(stats)
}

fn defaults() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(dir) = std::env::var("HOME") {
        let root = PathBuf::from(dir).join(".ueberneon/knowledge-os/materials/originals");
        if let Ok(entries) = std::fs::read_dir(&root) {
            for entry in entries.flatten() {
                let pdf = entry.path().join("original.pdf");
                if pdf.is_file() {
                    out.push(pdf);
                }
            }
        }
    }
    out
}

#[test]
#[ignore = "手动诊断工具：只打印文字层统计，不做断言"]
fn print_text_layer_health() {
    let targets: Vec<PathBuf> = match std::env::var("PROBE_PDF") {
        Ok(path) => path
            .split(':')
            .map(PathBuf::from)
            .filter(|p| p.is_file())
            .collect(),
        Err(_) => defaults(),
    };
    if targets.is_empty() {
        eprintln!("没有可诊断的 PDF：设置 PROBE_PDF=<path>[:<path>...]");
        return;
    }
    for path in targets {
        let label = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.chars().take(60).collect::<String>())
            .unwrap_or_else(|| "?".into());
        let Some(stats) = probe(&path) else {
            println!("\n== {label}\n   打不开（加密/损坏/非 PDF），已跳过");
            continue;
        };
        let name = label;
        println!(
            "\n== {name}\n   页数 {}  空文字层 {}  ({:.0}%)\n   字符 {}  U+FFFD {:.3}%  \
             私用区 {:.3}%  控制符 {:.3}%\n   分布: ASCII {:.0}%  CJK {:.0}%  其他 {:.0}%",
            stats.pages,
            stats.empty_pages,
            100.0 * stats.empty_pages as f64 / stats.pages.max(1) as f64,
            stats.chars,
            100.0 * stats.ratio(stats.replacement),
            100.0 * stats.ratio(stats.private_use),
            100.0 * stats.ratio(stats.control),
            100.0 * stats.ratio(stats.ascii),
            100.0 * stats.ratio(stats.cjk),
            100.0
                * (1.0
                    - stats.ratio(stats.ascii)
                    - stats.ratio(stats.cjk)
                    - stats.ratio(stats.replacement)
                    - stats.ratio(stats.private_use)
                    - stats.ratio(stats.control)),
        );
        for (page, chars, bad) in &stats.worst_pages {
            if *bad > 0 {
                println!("   可疑页 p{page}: {chars} 字符，其中 {bad} 个替换/私用码位");
            }
        }
    }
}
