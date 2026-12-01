//! 临时探针：拿真实库里那本 Lehninger 重解析一遍，统计行区间的覆盖情况。
//! 只读原件，写临时工作区。
use std::sync::Arc;
use ueberneon_material::{MaterialService, SourceLocator, map_span_to_lines};
use ueberneon_storage::Store;

#[test]
#[ignore = "读真实库里的 PDF，几十秒"]
fn probe_real_book() {
    let src = std::env::var("PROBE_PDF").expect("PROBE_PDF");
    let dir = std::env::temp_dir().join(format!("probe-{}", Store::next_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
    let store = Arc::new(Store::open(ws).unwrap());
    let service = MaterialService::new(store.clone());

    let started = std::time::Instant::now();
    let report = service.import(std::path::Path::new(&src)).unwrap();
    println!(
        "导入：{} 页 / {} 块 / {:.1}s",
        report.page_count,
        report.block_count,
        started.elapsed().as_secs_f64()
    );

    let mut pages = 0;
    let mut with_text = 0;
    let mut all_covered = 0;
    let mut missing_chars = 0u64;
    let mut chars_total = 0u64;
    let mut sample_ok = 0;
    let mut sample_bad = 0;
    for page in 1..=report.page_count {
        let Some(stored) = service.parsed_page(&report.material.id, page).unwrap() else {
            continue;
        };
        pages += 1;
        with_text += 1;
        let mut covered: Vec<u32> = stored
            .lines
            .iter()
            .flat_map(|line| line.ranges.iter())
            .flat_map(|(from, to)| *from..*to)
            .collect();
        covered.sort_unstable();
        covered.dedup();
        let mut all = true;
        for (index, ch) in stored.text.chars().enumerate() {
            if ch.is_whitespace() {
                continue;
            }
            chars_total += 1;
            if covered.binary_search(&(index as u32)).is_err() {
                missing_chars += 1;
                all = false;
            }
        }
        if all {
            all_covered += 1;
        }
        // 抽样：正文中间取 8 个字符，能映射到行吗
        let chars: Vec<char> = stored.text.chars().collect();
        if chars.len() > 40 {
            let mid = chars.len() / 2;
            match map_span_to_lines(&stored.text, &stored.lines, mid, mid + 8) {
                Ok(_) => sample_ok += 1,
                Err(_) => sample_bad += 1,
            }
        }
    }
    println!(
        "有正文的页：{pages}（{with_text}）；整页字符全被行覆盖：{all_covered}；\
         未覆盖字符 {missing_chars}/{chars_total}；中段抽样映射成功 {sample_ok} / 失败 {sample_bad}"
    );
    assert_eq!(sample_bad, 0, "抽样映射必须全部成功");
    let _ = std::fs::remove_dir_all(&dir);
}
