//! 字符 → 行 → 词的排版几何。
//!
//! 阅读器的选区、双击选词、三击选句、选段全部建立在这一层上：先把 PDFium 的
//! 字符盒按内容顺序切成**行**，再把行内的字符切成**词**。切词的粒度决定了
//! 拖选的手感，切行的粒度决定了复制出来的换行。
//!
//! 这套算法从遗留世界搬过来（`src/pdf/mod.rs:79` `build_text_overlay`、
//! `:266` `group_words`、`:349` `word_gap_threshold`），但**坐标换了单位**：
//! 那边用 `cqw`（相对页宽的百分比）和"距页顶百分比"，这里一律用页内 pt、
//! 原点左上。理由是阅读器本身按 pt 排版（`RenderedPage.scale` 把 pt 换成
//! 像素只做一次），两套单位并存是高亮整体偏移这类 bug 的温床。
//!
//! 搬过来保留的三条关键性质：
//!
//! * **分行按 PDFium 内容顺序贪心做**，不按坐标重排——多栏页的内容顺序本身
//!   就是对的，按坐标重排反而会把整行标题塞进左栏（桌面端旧的
//!   `in_reading_order` 就是这个毛病，`apps/desktop/src/reader.rs:520`）。
//! * **空格字符是独立的词**，不是分隔符：复制时靠它还原词间距，选词时靠它
//!   当"词边界停靠点"。所以中文页（没有空格字形）里每一行会聚成一个词，
//!   而英文页里词是词——这正是旧世界"点一下选一个词"的来源。
//! * **断词阈值自适应**（[`word_gap_threshold`]）：宽字距的书不会被拆碎，
//!   小字号的行也不会把整行粘成一个词。

/// 零宽字符的最小宽度：给它们一个可点中的面积。
const MIN_WIDTH_PT: f64 = 0.3;

/// 词里一个字符的横向范围（页内 pt）。中文"选一个字"要靠它。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CharCell {
    pub ch: char,
    pub left: f64,
    pub right: f64,
}

/// 行内的一个词（页内 pt，原点左上）。
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub text: String,
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
    /// 是否纯空格词。空格词用来还原词间距，选中时不单独画高亮。
    pub is_space: bool,
    /// 是否纯标点词（`,`、`。`、`(`, `)` …）。
    ///
    /// 标点**不粘进词**：这样"点一个词"选到的是光秃秃的词，不带尾巴上的逗号；
    /// 而整段选择时标点仍在阅读顺序里，不会丢。命中测试优先跳过标点词
    /// （点在 `(` 上会吸附到旁边的词），见 `apps/desktop/src/reader.rs::hit_test`。
    pub is_punct: bool,
    /// 词内每个字符的横向范围（页内 pt）。空格词为空。
    pub chars: Vec<CharCell>,
}

impl Word {
    /// 可以被"点选"的词：既不是空格，也不是纯标点。
    pub fn is_word(&self) -> bool {
        !self.is_space && !self.is_punct
    }

    /// 这一串是否以中日韩字符为主。
    ///
    /// 决定"最小可选单位"：拉丁文按词，中文按字。中文没有空格字形，
    /// 一整行会聚成一个词，按词选就会出现"点一下选一句"。
    pub fn is_cjk_run(&self) -> bool {
        let mut cjk = 0usize;
        let mut total = 0usize;
        for c in self.text.chars() {
            if c.is_whitespace() {
                continue;
            }
            total += 1;
            if matches!(c, '\u{4e00}'..='\u{9fff}' | '\u{3400}'..='\u{4dbf}' | '\u{f900}'..='\u{faff}')
            {
                cjk += 1;
            }
        }
        total > 0 && cjk * 2 >= total
    }

    /// 点在 `x` 上落在第几个字符（就近，返回 0..=chars.len()）。
    pub fn char_at(&self, x: f64) -> usize {
        if self.chars.is_empty() {
            return 0;
        }
        for (i, cell) in self.chars.iter().enumerate() {
            if x < cell.right {
                // 落在字形左半边 → 这个字；右半边 → 下一个字，拖选更跟手。
                let mid = (cell.left + cell.right) / 2.0;
                return if x < mid { i } else { i + 1 };
            }
        }
        self.chars.len()
    }

    /// 复制用的文本：**字符之间的大间隙补一个空格**。
    ///
    /// 扫描件/OCR 文本层常常没有空格字形（"Watermoleculesin the
    /// immediatevicinity…"），靠 `text` 直接拼出来就是连字。这里按词内字符盒的
    /// 间隙判：间隙 > max(0.18 × 行高, 2.2 × 中位字符间隙) 就补一个空格。
    ///
    /// 两道门槛缺一不可：
    /// * 0.18 × 行高挡住"宽字距"的书（间距 0.1em 也不会被切碎）；
    /// * 2.2 × 中位间隙挡住中文（字距均匀，中位数就等于字距本身）。
    pub fn spaced_text(&self) -> String {
        if self.chars.len() < 2 {
            return self.text.clone();
        }
        // **零间隙也要算**：正常排版里相邻字形的间隙常常正好是 0，
        // 把它们滤掉会让"中位间隙"变成那个唯一的空格间隙本身，阈值跟着放大，
        // 结果反而补不出空格（实测 "Water molecules" 就是这样缩回去的）。
        let mut gaps: Vec<f64> = self
            .chars
            .windows(2)
            .map(|w| (w[1].left - w[0].right).max(0.0))
            .collect();
        gaps.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let median_gap = gaps
            .get(gaps.len().saturating_sub(1) / 2)
            .copied()
            .unwrap_or(0.0);
        let threshold = (self.height * 0.18).max(median_gap * 2.2);

        let mut out = String::with_capacity(self.text.len() + 8);
        for (i, cell) in self.chars.iter().enumerate() {
            if i > 0 {
                let gap = cell.left - self.chars[i - 1].right;
                // 标点前面不补空格（`word ,` 很丑），已经有空格也不重复补。
                let before_punct = is_punct(cell.ch);
                if gap > threshold && !before_punct && !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            out.push(cell.ch);
        }
        out
    }

    /// 第 `ch` 个字符的左缘与第 `end` 个字符的右缘；越界时退化成整词。
    pub fn span_x(&self, from: usize, to: usize) -> (f64, f64) {
        if self.chars.is_empty() {
            return (self.left, self.right());
        }
        let lo = from.min(self.chars.len());
        let hi = to.min(self.chars.len()).max(lo);
        let left = self
            .chars
            .get(lo)
            .map(|c| c.left)
            .unwrap_or_else(|| self.right());
        let right = if hi == 0 {
            self.chars.first().map(|c| c.left).unwrap_or(self.left)
        } else {
            self.chars
                .get(hi - 1)
                .map(|c| c.right)
                .unwrap_or_else(|| self.right())
        };
        (left, right)
    }
}

impl Word {
    pub fn right(&self) -> f64 {
        self.left + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.top + self.height
    }
}

/// 一行文本（页内 pt，原点左上）。
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub top: f64,
    pub bottom: f64,
    /// 行内非空格字符的字号中位数（pt）。
    ///
    /// 用**字号**而不是字形盒高度来判"小字层"：全小写的正文行字形盒偏矮，
    /// 拿高度判定会把正文判成脚注。
    pub font_size: f64,
    /// 行内词，按 PDFium 内容顺序排列（正常书里也就是从左到右）。
    pub words: Vec<Word>,
}

impl Line {
    pub fn height(&self) -> f64 {
        (self.bottom - self.top).max(0.001)
    }

    /// 行左缘。优先用非空格词；整行只有空格词时退回全部词——
    /// 那种行也是行（对齐留下的空行），它仍需要有几何才能归到某一栏。
    pub fn left(&self) -> f64 {
        let content = || self.words.iter().filter(|w| !w.is_space);
        let words = content();
        if words.clone().next().is_none() {
            return self
                .words
                .iter()
                .map(|w| w.left)
                .fold(f64::INFINITY, f64::min);
        }
        words.map(|w| w.left).fold(f64::INFINITY, f64::min)
    }

    /// 行右缘。与 [`Line::left`] 同口径。
    pub fn right(&self) -> f64 {
        let words = self.words.iter().filter(|w| !w.is_space);
        if words.clone().next().is_none() {
            return self
                .words
                .iter()
                .map(|w| w.right())
                .fold(f64::NEG_INFINITY, f64::max);
        }
        words.map(|w| w.right()).fold(f64::NEG_INFINITY, f64::max)
    }

    /// 这行有哪些字（空格保留）。
    pub fn text(&self) -> String {
        self.words.iter().map(|w| w.text.as_str()).collect()
    }

    /// 行内最后一个非空白字符（判段末句读用）。
    pub fn last_char(&self) -> Option<char> {
        self.words
            .iter()
            .rev()
            .flat_map(|w| w.text.chars().rev())
            .find(|c| !c.is_whitespace())
    }

    /// 非空格词的个数（判"这行有没有内容"用）。
    pub fn word_count(&self) -> usize {
        self.words.iter().filter(|w| !w.is_space).count()
    }
}

/// 页内的一栏。
#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    /// 栏内行的左缘最小值。
    pub left: f64,
    /// 栏内行的右缘最大值。
    pub right: f64,
    /// 属于这一栏的行下标（指向 [`Layout::lines`]），按垂直顺序排列。
    pub lines: Vec<usize>,
}

impl Column {
    pub fn width(&self) -> f64 {
        (self.right - self.left).max(0.001)
    }
}

/// 一页的排版：行、栏，以及"每一行属于哪一栏"。
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    /// 全部行，按内容顺序（与 [`page_lines`] 一致）。
    pub lines: Vec<Line>,
    /// 栏，按左缘从左到右排列。
    pub columns: Vec<Column>,
    /// `per_line[i]` = `lines[i]` 所属的栏（`columns` 的下标）。
    pub per_line: Vec<usize>,
}

impl Layout {
    /// 本页有几栏（含只有标题的整行栏）。
    pub fn column_count(&self) -> usize {
        self.columns.len()
    }
}

/// 字符 → 行 → 栏。阅读器与段落判定都用这一个入口。
pub fn page_layout(chars: &[super::TextChar], page_width_pt: f64, page_height_pt: f64) -> Layout {
    let lines = page_lines(chars, page_width_pt, page_height_pt);
    let (columns, per_line) = cluster_columns(&lines, page_width_pt);
    Layout {
        lines,
        columns,
        per_line,
    }
}

/// 按"整栏高的空白带"把行聚成栏。
///
/// 判据不是"左缘间隙有多大"，而是**这条竖带铺满整栏高度之后还是空的**：
/// 每一行的 `[left, right]` 区间里，凡是没被任何行覆盖、宽度 ≥ 页宽 2% 的带子
/// 就是栏缝。行被缩进时左缘会移动，但右缘仍然铺满本栏，所以缩进不会造出栏缝；
/// 而真栏缝几乎没有行跨过去。
///
/// 允许少数行跨过栏缝（满宽标题、跨栏图表题）：跨过的行数不超过 15% 也算栏缝。
/// 这条容差是必须的——满宽标题会把"字符投影"式的栏检测直接抹平（桌面端
/// `detect_gutters` 就是那样，`apps/desktop/src/reader.rs:466`）。
///
/// 为什么不用"全书一个列间距常数"：旧世界是 `column_gap_cqw`（全书一份、
/// 只采样前 5 页，`src/pdf/calibration.rs:24`）。双栏页的栏缝只有页宽的 3%，
/// 缩进也有 2%，常数不可能同时适配单栏与双栏。
///
/// 已知取舍：**跨栏的行按左缘归栏**，所以满宽标题进最左一栏。它本来就在最前，
/// 阅读顺序不受影响；但那一栏的 `right` 会被标题撑大，所以 `Column::width()`
/// 不适合当"正文栏宽"用——段落判定要的是 `left` 与行距，不受影响。
fn cluster_columns(lines: &[Line], page_width_pt: f64) -> (Vec<Column>, Vec<usize>) {
    const MIN_GAP_RATIO: f64 = 0.02;
    /// 跨过栏缝的行占比上限：再多就不算栏缝了，这页就是单栏。
    const CROSSING_PERCENT: usize = 15;

    // 所有行都要归栏（纯空格行也有几何），但只有**有词的行**参与"栏缝否决"：
    // 一行只有空格，它不该把栏缝投否决票。
    let all: Vec<usize> = (0..lines.len())
        .filter(|i| lines[*i].left().is_finite() && lines[*i].right().is_finite())
        .collect();
    let body: Vec<usize> = all
        .iter()
        .copied()
        .filter(|i| lines[*i].word_count() > 0)
        .collect();
    if body.is_empty() {
        return (Vec::new(), vec![0; lines.len()]);
    }

    let min_gap = (page_width_pt * MIN_GAP_RATIO).max(2.0);

    // 候选边界：所有行的左缘与右缘。栏缝只可能落在这些点上。
    let mut edges: Vec<f64> = Vec::with_capacity(body.len() * 2);
    for i in &body {
        edges.push(lines[*i].left());
        edges.push(lines[*i].right());
    }
    edges.retain(|x| x.is_finite());
    edges.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    edges.dedup_by(|a, b| (*a - *b).abs() < 0.5);

    // 每条候选带：宽度够，且跨过去的行不超过 15% → 栏缝。
    let mut gutters: Vec<f64> = Vec::new();
    for pair in edges.windows(2) {
        let (lo, hi) = (pair[0], pair[1]);
        if hi - lo < min_gap {
            continue;
        }
        let crossings = body
            .iter()
            .filter(|i| {
                let line = &lines[**i];
                line.left() <= lo + 0.5 && line.right() >= hi - 0.5
            })
            .count();
        if std::env::var_os("PKOS_LAYOUT_DEBUG").is_some() {
            eprintln!(
                "[cols] band {lo:.1}..{hi:.1} w={:.1} crossings={crossings}/{}",
                hi - lo,
                body.len()
            );
        }
        if crossings * 100 <= body.len() * CROSSING_PERCENT {
            gutters.push((lo + hi) / 2.0);
        }
    }

    // 栏缝切出栏区间，按行的左缘归栏。
    let mut bounds: Vec<f64> = Vec::with_capacity(gutters.len() + 2);
    bounds.push(f64::NEG_INFINITY);
    bounds.extend(gutters);
    bounds.push(f64::INFINITY);

    let mut groups: Vec<Vec<usize>> = vec![Vec::new(); bounds.len() - 1];
    for i in &all {
        let left = lines[*i].left();
        let bucket = bounds
            .windows(2)
            .position(|w| left >= w[0] && left < w[1])
            .unwrap_or(0);
        groups[bucket].push(*i);
    }

    let mut columns: Vec<Column> = groups
        .into_iter()
        .filter(|members| !members.is_empty())
        .map(|mut members| {
            // 栏内按垂直顺序排（段落行走就按这个顺序走）。
            members.sort_by(|a, b| {
                lines[*a]
                    .top
                    .partial_cmp(&lines[*b].top)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let left = members
                .iter()
                .map(|i| lines[*i].left())
                .fold(f64::INFINITY, f64::min);
            let right = members
                .iter()
                .map(|i| lines[*i].right())
                .fold(f64::NEG_INFINITY, f64::max);
            Column {
                left,
                right,
                lines: members,
            }
        })
        .collect();
    columns.sort_by(|a, b| {
        a.left
            .partial_cmp(&b.left)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut per_line = vec![usize::MAX; lines.len()];
    for (col_index, column) in columns.iter().enumerate() {
        for line_index in &column.lines {
            per_line[*line_index] = col_index;
        }
    }
    (columns, per_line)
}

/// 页内坐标（原点左上）的一个字形。
#[derive(Debug, Clone, Copy)]
struct Glyph {
    ch: char,
    left: f64,
    right: f64,
    top: f64,
    bottom: f64,
    font_size: f64,
}

impl Glyph {
    fn effective_right(&self) -> f64 {
        self.right.max(self.left + MIN_WIDTH_PT)
    }

    fn height(&self) -> f64 {
        self.bottom - self.top
    }
}

/// 一页的行（按内容顺序）。
pub fn page_lines(chars: &[super::TextChar], page_width_pt: f64, page_height_pt: f64) -> Vec<Line> {
    if page_width_pt <= 0.0 || page_height_pt <= 0.0 {
        return Vec::new();
    }

    // 控制字符丢掉，但空格留着——它是词距与换行的证据。
    let glyphs: Vec<Glyph> = chars
        .iter()
        .filter(|c| !c.ch.is_control())
        .map(|c| Glyph {
            ch: c.ch,
            left: c.left,
            right: c.right,
            // PDF 用户空间原点在左下、y 向上：翻成页内左上原点。
            top: page_height_pt - c.top,
            bottom: page_height_pt - c.bottom,
            font_size: c.font_size,
        })
        .collect();
    if glyphs.is_empty() {
        return Vec::new();
    }

    // 零宽/零高（空格字形、零宽连字）不参与分行，之后按垂直中心挂到最近的行。
    // 注意：只用"零面积"判退化，不用"是空白字符"——真实存在的空格字形
    // 往往有正面积，它必须留在自己的行里。
    let degenerate: Vec<bool> = glyphs
        .iter()
        .map(|g| g.right <= g.left || g.bottom <= g.top)
        .collect();

    let mut line_glyphs: Vec<Vec<Glyph>> = Vec::new();
    let mut line_top: Vec<f64> = Vec::new();
    let mut line_bottom: Vec<f64> = Vec::new();

    for (glyph, &degenerate) in glyphs.iter().zip(&degenerate) {
        if degenerate {
            continue;
        }
        let height = glyph.height();
        if !line_glyphs.is_empty() {
            let idx = line_glyphs.len() - 1;
            let overlap = line_bottom[idx].min(glyph.bottom) - line_top[idx].max(glyph.top);
            // 与当前行垂直带重叠 ≥ 25% 就并进这一行。
            if overlap > 0.0 && overlap >= 0.25 * height {
                line_top[idx] = line_top[idx].min(glyph.top);
                line_bottom[idx] = line_bottom[idx].max(glyph.bottom);
                line_glyphs[idx].push(*glyph);
                continue;
            }
        }
        line_glyphs.push(vec![*glyph]);
        line_top.push(glyph.top);
        line_bottom.push(glyph.bottom);
    }

    // 退化字形挂到垂直中心最近的行（空格常常是零宽度盒，落在这里）。
    for (glyph, &degenerate) in glyphs.iter().zip(&degenerate) {
        if !degenerate {
            continue;
        }
        let center = (glyph.top + glyph.bottom) / 2.0;
        let mut best: Option<usize> = None;
        let mut best_dist = f64::INFINITY;
        for idx in 0..line_glyphs.len() {
            let dist = if center >= line_top[idx] && center <= line_bottom[idx] {
                0.0
            } else if center < line_top[idx] {
                line_top[idx] - center
            } else {
                center - line_bottom[idx]
            };
            if dist < best_dist {
                best_dist = dist;
                best = Some(idx);
            }
        }
        if let Some(idx) = best {
            line_top[idx] = line_top[idx].min(glyph.top);
            line_bottom[idx] = line_bottom[idx].max(glyph.bottom);
            line_glyphs[idx].push(*glyph);
        }
    }

    // 整页都是退化字形（极少见）：当成一行，总比什么都不给强。
    if line_glyphs.is_empty() {
        let top = glyphs.iter().map(|g| g.top).fold(f64::INFINITY, f64::min);
        let bottom = glyphs
            .iter()
            .map(|g| g.bottom)
            .fold(f64::NEG_INFINITY, f64::max);
        if top.is_finite() {
            line_glyphs.push(glyphs.clone());
            line_top.push(top);
            line_bottom.push(bottom);
        }
    }

    let mut lines = Vec::with_capacity(line_glyphs.len());
    for (idx, glyphs) in line_glyphs.into_iter().enumerate() {
        let words = group_words(&glyphs, page_width_pt);
        if words.is_empty() {
            continue;
        }
        let mut fonts: Vec<f64> = glyphs
            .iter()
            .filter(|g| !g.ch.is_whitespace() && g.font_size > 0.0)
            .map(|g| g.font_size)
            .collect();
        fonts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let font_size = fonts
            .get(fonts.len().saturating_sub(1) / 2)
            .copied()
            .unwrap_or(0.0);
        lines.push(Line {
            top: line_top[idx],
            bottom: line_bottom[idx],
            font_size,
            words,
        });
    }
    lines
}

/// 把一行内的字形按内容顺序合并成词。
///
/// * 空格字形累计成独立的空格词（复制时靠它还原间距）。
/// * 非空格字形与上一个词的水平间隙超过阈值时断词——公式、排版的碎片
///   本来就没有空格字形，靠间隙断。
fn group_words(glyphs: &[Glyph], page_width_pt: f64) -> Vec<Word> {
    /// 正在累计的非空格词。
    struct Run {
        text: String,
        left: f64,
        right: f64,
        top: f64,
        bottom: f64,
        cells: Vec<CharCell>,
    }
    /// 正在累计的空格串。
    struct Spaces {
        text: String,
        left: f64,
        right: f64,
        top: f64,
        bottom: f64,
    }

    let threshold = word_gap_threshold(glyphs);
    // 空格词的宽度上限：对齐/两端对齐产生的空格字形可能非常宽，不封顶会盖住
    // 相邻列的文字。取页宽的 2%（与旧世界 `make_space_word` 同口径）。
    let space_cap = (page_width_pt * 0.02).max(MIN_WIDTH_PT);

    /// 正在累计的标点串。
    struct Punctuation {
        text: String,
        left: f64,
        right: f64,
        top: f64,
        bottom: f64,
        cells: Vec<CharCell>,
    }

    let mut words: Vec<Word> = Vec::new();
    let mut run: Option<Run> = None;
    let mut spaces: Option<Spaces> = None;
    let mut punct: Option<Punctuation> = None;

    let flush_run = |run: &mut Option<Run>, words: &mut Vec<Word>| {
        if let Some(r) = run.take() {
            words.push(Word {
                text: r.text,
                left: r.left,
                top: r.top,
                width: (r.right - r.left).max(MIN_WIDTH_PT),
                height: (r.bottom - r.top).max(0.01),
                is_space: false,
                is_punct: false,
                chars: r.cells,
            });
        }
    };
    let flush_punct = |punct: &mut Option<Punctuation>, words: &mut Vec<Word>| {
        if let Some(p) = punct.take() {
            words.push(Word {
                text: p.text,
                left: p.left,
                top: p.top,
                width: (p.right - p.left).max(MIN_WIDTH_PT),
                height: (p.bottom - p.top).max(0.01),
                is_space: false,
                is_punct: true,
                chars: p.cells,
            });
        }
    };
    let flush_spaces = |spaces: &mut Option<Spaces>, words: &mut Vec<Word>| {
        if let Some(s) = spaces.take() {
            words.push(Word {
                text: s.text,
                left: s.left,
                top: s.top,
                width: (s.right - s.left).max(MIN_WIDTH_PT).min(space_cap),
                height: (s.bottom - s.top).max(0.01),
                is_space: true,
                is_punct: false,
                chars: Vec::new(),
            });
        }
    };

    for (i, g) in glyphs.iter().enumerate() {
        let right = g.effective_right();
        if g.ch == ' ' {
            flush_run(&mut run, &mut words);
            // 空格之前挂着的标点要先落地，否则 `all, so` 会变成 `all ,so`。
            flush_punct(&mut punct, &mut words);
            match spaces.as_mut() {
                Some(s) => {
                    s.text.push(' ');
                    s.right = s.right.max(right);
                    s.top = s.top.min(g.top);
                    s.bottom = s.bottom.max(g.bottom);
                }
                None => {
                    spaces = Some(Spaces {
                        text: " ".to_string(),
                        left: g.left,
                        right,
                        top: g.top,
                        bottom: g.bottom,
                    });
                }
            }
            continue;
        }

        flush_spaces(&mut spaces, &mut words);

        // 标点自成一段：不粘进词，也不和相邻标点分开（`)` + `.` 合成 `).`）。
        // 例外是"连接符"（`.` `,` `'` `-` `/` `:`）夹在两个字母数字之间时，
        // 它属于这个词本身（`3.14`、`well-known`、`don't`）。
        if is_punct(g.ch) {
            let connector = is_connector(g.ch)
                && i > 0
                && i + 1 < glyphs.len()
                && glyphs[i - 1].ch.is_alphanumeric()
                && glyphs[i + 1].ch.is_alphanumeric()
                && !run.is_none();
            if !connector {
                flush_run(&mut run, &mut words);
                match punct.as_mut() {
                    Some(p) => {
                        p.text.push(g.ch);
                        p.right = p.right.max(right);
                        p.top = p.top.min(g.top);
                        p.bottom = p.bottom.max(g.bottom);
                        p.cells.push(CharCell {
                            ch: g.ch,
                            left: g.left,
                            right,
                        });
                    }
                    None => {
                        punct = Some(Punctuation {
                            text: g.ch.to_string(),
                            left: g.left,
                            right,
                            top: g.top,
                            bottom: g.bottom,
                            cells: vec![CharCell {
                                ch: g.ch,
                                left: g.left,
                                right,
                            }],
                        });
                    }
                }
                continue;
            }
        } else {
            flush_punct(&mut punct, &mut words);
        }

        match run.as_mut() {
            Some(r) => {
                if g.left - r.right > threshold {
                    flush_run(&mut run, &mut words);
                    run = Some(Run {
                        text: g.ch.to_string(),
                        left: g.left,
                        right,
                        top: g.top,
                        bottom: g.bottom,
                        cells: vec![CharCell {
                            ch: g.ch,
                            left: g.left,
                            right,
                        }],
                    });
                } else {
                    r.text.push(g.ch);
                    r.right = r.right.max(right);
                    r.top = r.top.min(g.top);
                    r.bottom = r.bottom.max(g.bottom);
                    r.cells.push(CharCell {
                        ch: g.ch,
                        left: g.left,
                        right,
                    });
                }
            }
            None => {
                run = Some(Run {
                    text: g.ch.to_string(),
                    left: g.left,
                    right,
                    top: g.top,
                    bottom: g.bottom,
                    cells: vec![CharCell {
                        ch: g.ch,
                        left: g.left,
                        right,
                    }],
                });
            }
        }
    }

    flush_run(&mut run, &mut words);
    flush_punct(&mut punct, &mut words);
    flush_spaces(&mut spaces, &mut words);
    words
}

/// 标点：词边界就落在这里。中日韩标点与常见全角符号也算。
fn is_punct(c: char) -> bool {
    c.is_ascii_punctuation()
        || matches!(
            c,
            '，' | '。'
                | '、'
                | '；'
                | '：'
                | '？'
                | '！'
                | '“'
                | '”'
                | '‘'
                | '’'
                | '（'
                | '）'
                | '【'
                | '】'
                | '《'
                | '》'
                | '〈'
                | '〉'
                | '「'
                | '」'
                | '『'
                | '』'
                | '…'
                | '—'
                | '～'
                | '·'
        )
}

/// 夹在两个字母数字之间时仍然算"词的一部分"的符号：`3.14`、`well-known`、`don't`。
fn is_connector(c: char) -> bool {
    matches!(c, '.' | ',' | '\'' | '-' | '/' | ':')
}

/// 按行统计出一个自适应断词阈值：
/// * 字母间隙中位数 ×3（宽字距的书不把词拆散）；
/// * 下限为字号中位数 ×0.3（防止小间隙也误拆）；
/// * 至少 1pt，封顶 12pt（避免整行合成一个词）。
fn word_gap_threshold(glyphs: &[Glyph]) -> f64 {
    const BASE_GAP_PT: f64 = 1.0;
    const GAP_MULT: f64 = 3.0;
    // 0.22 而不是 0.3：OCR 文本层常常没有空格字形，词间只有 0.25–0.3em 的
    // 视觉间隙。0.3 会让整行粘成一两个"词"（"Watermoleculesin the …"），
    // 点一下选一大片。0.22 在 10pt 正文上是 2.2pt，空格（2.5–3pt）能断开，
    // 而宽字距的书由下面的 `median_gap * 3` 兜住。
    const HEIGHT_RATIO: f64 = 0.22;
    const MAX_GAP_PT: f64 = 12.0;

    let mut gaps: Vec<f64> = Vec::new();
    let mut heights: Vec<f64> = Vec::new();
    let mut prev_right: Option<f64> = None;
    for g in glyphs {
        if g.ch == ' ' {
            prev_right = None;
            continue;
        }
        heights.push(g.height().max(0.0));
        if let Some(prev) = prev_right {
            let gap = g.left - prev;
            if gap > 0.0 {
                gaps.push(gap);
            }
        }
        prev_right = Some(g.effective_right());
    }

    let median = |mut v: Vec<f64>| -> Option<f64> {
        if v.is_empty() {
            return None;
        }
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        Some(v[(v.len() - 1) / 2])
    };
    let from_gap = median(gaps).unwrap_or(0.0) * GAP_MULT;
    let from_height = median(heights).unwrap_or(0.0) * HEIGHT_RATIO;
    (from_gap.max(from_height).max(BASE_GAP_PT)).min(MAX_GAP_PT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures")).join(name)
    }

    fn lines_of(name: &str, page: u32) -> Vec<Line> {
        let doc = super::super::open(&fixture(name)).expect("打开样张");
        let (w, h) = doc.page_size(page).expect("页尺寸");
        let chars = doc.page_text_chars(page).expect("字符");
        page_lines(&chars, w as f64, h as f64)
    }

    /// 页内坐标（原点左上）的一个字形 → `TextChar`（PDF 用户空间，原点左下）。
    ///
    /// 造测试数据用：只关心几何时不必真造一份 PDF。
    fn glyph(x: f64, y_top: f64, w: f64, h: f64, ch: char, page_h: f64) -> super::super::TextChar {
        super::super::TextChar {
            ch,
            left: x,
            right: x + w,
            top: page_h - y_top,
            bottom: page_h - y_top - h,
            font_size: h,
        }
    }

    fn cjk_chars(page_h: f64) -> Vec<super::super::TextChar> {
        // 一行中文：字宽 10、无人为间隙（相邻字紧挨着），PDF 里也没有空格字形。
        "空间结构与线性映射"
            .chars()
            .enumerate()
            .map(|(i, ch)| glyph(72.0 + i as f64 * 10.0, 100.0, 10.0, 10.0, ch, page_h))
            .collect()
    }

    /// 中文行没有空格字形，所以**一行就是一个词**。
    ///
    /// 这正是桌面端按空白符断词会把整页吞掉的原因：`snap_to_word` 一路走到
    /// 页首/页尾（`apps/desktop/src/reader.rs:596`）。词表里它只是"这一行是一个词"，
    /// 语义完全不同。
    #[test]
    fn a_cjk_line_collapses_into_one_word() {
        let lines = page_lines(&cjk_chars(792.0), 612.0, 792.0);
        assert_eq!(lines.len(), 1, "一行中文就是一行");
        assert_eq!(
            lines[0].word_count(),
            1,
            "中文行只有一个词：{:?}",
            lines[0].text()
        );
        assert_eq!(lines[0].text(), "空间结构与线性映射");
        // 每个字都还在，没有被断词丢掉。
        assert_eq!(lines[0].words[0].text.chars().count(), 9);
    }

    /// 拉丁文按间隙断词：同一行里间距超过阈值就断。
    #[test]
    fn a_latin_line_breaks_on_a_wide_gap() {
        let mut chars = Vec::new();
        // "ab" 紧挨着，然后空 20pt（远大于阈值），再 "cd"。
        chars.push(glyph(72.0, 100.0, 10.0, 10.0, 'a', 792.0));
        chars.push(glyph(82.0, 100.0, 10.0, 10.0, 'b', 792.0));
        chars.push(glyph(112.0, 100.0, 10.0, 10.0, 'c', 792.0));
        chars.push(glyph(122.0, 100.0, 10.0, 10.0, 'd', 792.0));
        let lines = page_lines(&chars, 612.0, 792.0);
        assert_eq!(lines.len(), 1);
        let words: Vec<&str> = lines[0]
            .words
            .iter()
            .filter(|w| !w.is_space)
            .map(|w| w.text.as_str())
            .collect();
        assert_eq!(words, vec!["ab", "cd"], "宽间隙要断词");
    }

    /// 零宽的空格字形（PDF 里很常见）要挂到同一行，不能自成一页。
    #[test]
    fn a_zero_width_space_stays_on_its_line() {
        let mut chars = Vec::new();
        chars.push(glyph(72.0, 100.0, 10.0, 10.0, 'a', 792.0));
        // 零宽空格：right == left。
        let mut space = glyph(82.0, 100.0, 0.0, 10.0, ' ', 792.0);
        space.right = space.left;
        chars.push(space);
        chars.push(glyph(84.0, 100.0, 10.0, 10.0, 'b', 792.0));
        let lines = page_lines(&chars, 612.0, 792.0);
        assert_eq!(lines.len(), 1, "零宽空格不该另起一行");
        assert!(lines[0].words.iter().any(|w| w.is_space));
    }

    /// 英文页：一行里有多个词，且空格词单独存在（复制时靠它还原间距）。
    #[test]
    fn a_latin_line_splits_into_words_and_keeps_its_spaces() {
        let lines = lines_of("sample-two-column.pdf", 0);
        let body: Vec<&Line> = lines
            .iter()
            .filter(|l| l.text().starts_with("Alpha begins"))
            .collect();
        let line = body.first().expect("该找到 Alpha 那一行");
        assert!(
            line.word_count() >= 4,
            "英文行该切成多个词，实得 {}",
            line.word_count()
        );
        assert!(
            line.words.iter().any(|w| w.is_space),
            "空格词要留着：{:?}",
            line.words
        );
        // 词拼回去等于整行文本（空格词带的就是那个空格）。
        assert_eq!(
            line.text().trim(),
            "Alpha begins with an indent on its first line"
        );
    }

    /// 双栏样张：左栏的行不越到右栏，右栏的行不回到左栏。
    ///
    /// 这一条锁的是"分行按内容顺序做，不按坐标重排"——重排会把满宽标题塞进左栏，
    /// 也会把两栏的第一行并成一行。
    #[test]
    fn two_columns_keep_their_own_x_ranges() {
        let lines = lines_of("sample-two-column.pdf", 0);
        assert!(
            lines.len() >= 45,
            "样张该有 45 行以上，实得 {}",
            lines.len()
        );

        let left_max = lines
            .iter()
            .filter(|l| l.right() < 300.0)
            .map(|l| l.right())
            .fold(f64::NEG_INFINITY, f64::max);
        let right_min = lines
            .iter()
            .filter(|l| l.left() > 300.0)
            .map(|l| l.left())
            .fold(f64::INFINITY, f64::min);
        assert!(
            left_max.is_finite() && right_min.is_finite(),
            "两栏都该有行"
        );
        assert!(
            left_max < right_min,
            "左栏右缘 {left_max:.1} 必须小于右栏左缘 {right_min:.1}"
        );

        // 标题是满宽的一行：它必须**单独**是一行，不能和左栏第一行并在一起。
        let title = lines
            .iter()
            .find(|l| l.text().contains("Two-Column Layout"))
            .expect("标题那一行");
        assert_eq!(
            title.word_count(),
            3,
            "标题是 9 / Two-Column / Layout 三个词"
        );
    }

    /// 字号走 `Line.font_size`，脚注行明显小于正文行。
    #[test]
    fn line_font_size_separates_the_footnote_from_the_body() {
        let lines = lines_of("sample-two-column.pdf", 0);
        let body = lines
            .iter()
            .find(|l| l.text().starts_with("Alpha begins"))
            .expect("正文行");
        let footnote = lines
            .iter()
            .find(|l| l.text().contains("footnote is set"))
            .expect("脚注行");
        assert!(
            footnote.font_size < body.font_size * 0.8,
            "脚注字号 {:.1} 该明显小于正文 {:.1}",
            footnote.font_size,
            body.font_size
        );
    }

    /// 双栏样张：两栏，标题归最左一栏，每行都有着落。
    #[test]
    fn a_two_column_page_yields_two_columns() {
        let doc = super::super::open(&fixture("sample-two-column.pdf")).expect("打开样张");
        let (w, h) = doc.page_size(0).expect("页尺寸");
        let chars = doc.page_text_chars(0).expect("字符");
        let layout = page_layout(&chars, w as f64, h as f64);

        assert_eq!(layout.column_count(), 2, "双栏样张该判成两栏");
        assert!(
            layout.per_line.iter().all(|c| *c != usize::MAX),
            "每一行都该有着落"
        );

        let left = &layout.columns[0];
        let right = &layout.columns[1];
        assert!(
            left.right < right.left,
            "左栏右缘 {:.1} 必须小于右栏左缘 {:.1}",
            left.right,
            right.left
        );
        // 栏内行按垂直顺序排列。
        let tops: Vec<f64> = left.lines.iter().map(|i| layout.lines[*i].top).collect();
        assert!(
            tops.windows(2).all(|w| w[0] <= w[1]),
            "栏内行该按从上到下排序"
        );
    }

    /// 单栏页带段首缩进：缩进不能把行拆成两栏。
    ///
    /// 这条锁的是"阈值从本页分布推"——旧世界用全书常数（页宽 1%），缩进 12pt
    /// 在双栏页上就超过阈值了，于是每一行缩进都变成"新的一栏"。
    #[test]
    fn an_indent_does_not_create_a_column() {
        let mut chars = Vec::new();
        // 三行：第一行缩进 12pt，后两行齐头。
        for (row, indent) in [(0, 12.0), (1, 0.0), (2, 0.0)] {
            for (i, ch) in "abcdefghij".chars().enumerate() {
                chars.push(glyph(
                    72.0 + indent + i as f64 * 10.0,
                    100.0 + row as f64 * 12.0,
                    10.0,
                    10.0,
                    ch,
                    792.0,
                ));
            }
        }
        let layout = page_layout(&chars, 612.0, 792.0);
        assert_eq!(layout.lines.len(), 3);
        assert_eq!(layout.column_count(), 1, "缩进不是分栏");
    }

    /// 三栏页也能判对（栏间隙远大于缩进的普遍情形）。
    #[test]
    fn a_three_column_page_yields_three_columns() {
        let mut chars = Vec::new();
        for col in 0..3 {
            for row in 0..4 {
                let x0 = 40.0 + col as f64 * 170.0;
                for (i, ch) in "abcde".chars().enumerate() {
                    chars.push(glyph(
                        x0 + i as f64 * 10.0,
                        100.0 + row as f64 * 12.0,
                        10.0,
                        10.0,
                        ch,
                        792.0,
                    ));
                }
            }
        }
        let layout = page_layout(&chars, 612.0, 792.0);
        assert_eq!(layout.column_count(), 3);
        assert!(
            layout.columns.windows(2).all(|w| w[0].left < w[1].left),
            "栏该按左缘排序"
        );
    }

    /// 标点不粘进词：`one:` 拆成 `one` + `:`，`(proof.)` 拆成 `(` + `proof` + `.)`。
    ///
    /// 这条是用户提的"括号逗号不该吸附进词"：点一个词要拿到光秃秃的词，
    /// 而不是带尾巴的 `one:`。
    #[test]
    fn punctuation_does_not_glue_into_words() {
        let chars = |text: &str| -> Vec<super::super::TextChar> {
            text.chars()
                .enumerate()
                .map(|(i, ch)| glyph(72.0 + i as f64 * 6.0, 100.0, 6.0, 10.0, ch, 792.0))
                .collect()
        };
        let words: Vec<(String, bool)> = page_lines(&chars("one:"), 612.0, 792.0)[0]
            .words
            .iter()
            .map(|w| (w.text.clone(), w.is_punct))
            .collect();
        assert_eq!(
            words,
            vec![("one".to_string(), false), (":".to_string(), true)],
            "冒号要自成一段"
        );

        // 连续标点合成一段，别拆成一堆单字符。
        let words: Vec<String> = page_lines(&chars("(proof.)"), 612.0, 792.0)[0]
            .words
            .iter()
            .map(|w| w.text.clone())
            .collect();
        assert_eq!(words, vec!["(", "proof", ".)"]);
    }

    /// 连接符夹在两个字母数字之间时属于词本身：`3.14`、`well-known`、`don't`。
    #[test]
    fn connectors_inside_a_word_stay_in_the_word() {
        let chars = |text: &str| -> Vec<super::super::TextChar> {
            text.chars()
                .enumerate()
                .map(|(i, ch)| glyph(72.0 + i as f64 * 6.0, 100.0, 6.0, 10.0, ch, 792.0))
                .collect()
        };
        for text in ["3.14", "well-known", "don't", "a/b"] {
            let lines = page_lines(&chars(text), 612.0, 792.0);
            let words: Vec<&str> = lines[0].words.iter().map(|w| w.text.as_str()).collect();
            assert_eq!(words, vec![text], "{text} 不该被拆开");
        }
    }

    /// 中文标点也是词边界：`句号。` → `句号` + `。`。
    #[test]
    fn cjk_punctuation_ends_a_word() {
        let text = "这是一句。下一句";
        let chars: Vec<super::super::TextChar> = text
            .chars()
            .enumerate()
            .map(|(i, ch)| glyph(72.0 + i as f64 * 10.0, 100.0, 10.0, 10.0, ch, 792.0))
            .collect();
        let lines = page_lines(&chars, 612.0, 792.0);
        let words: Vec<&str> = lines[0].words.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(words, vec!["这是一句", "。", "下一句"]);
    }

    /// OCR 文本层缺空格、且间隙够大：直接断成两个词（点一下只选一个词）。
    #[test]
    fn a_space_sized_gap_splits_into_two_words() {
        // "Water" 之后空 2.5pt（10pt 正文里的一个空格），词内其余间隙 0.5pt。
        let mut chars = Vec::new();
        let mut x = 72.0;
        for (i, ch) in "Watermolecules".chars().enumerate() {
            if i == 5 {
                x += 2.5;
            }
            chars.push(glyph(x, 100.0, 5.0, 10.0, ch, 792.0));
            x += 5.5;
        }
        let lines = page_lines(&chars, 612.0, 792.0);
        let words: Vec<&str> = lines[0]
            .words
            .iter()
            .filter(|w| !w.is_space)
            .map(|w| w.text.as_str())
            .collect();
        assert_eq!(words, vec!["Water", "molecules"], "空格大小的间隙要断词");
    }

    /// 间隙不够断词时（窄字号 + 窄空格），复制仍靠 `spaced_text` 补空格。
    #[test]
    fn a_gap_below_the_split_threshold_still_copies_with_a_space() {
        // 字号 14、字距 5.5/字宽 5（字间间隙 0.5），缺一个空格 → 那道间隙 2.8pt：
        // 断词阈值 = max(0.5×3=1.5, 14×0.22=3.08) → 2.8 不够断；
        // 补空格阈值 = max(14×0.18=2.52, 0.5×2.2=1.1) → 2.8 够补。
        let mut chars = Vec::new();
        let mut x = 72.0;
        for (i, ch) in "Watermolecules".chars().enumerate() {
            if i == 5 {
                x += 2.3;
            }
            chars.push(glyph(x, 100.0, 5.0, 14.0, ch, 792.0));
            x += 5.5;
        }
        let lines = page_lines(&chars, 612.0, 792.0);
        let word = lines[0].words.iter().find(|w| !w.is_space).expect("有词");
        assert_eq!(word.spaced_text(), "Water molecules");
    }

    /// 中文不补空格：字距均匀，中位数就等于字距本身。
    #[test]
    fn cjk_never_gets_invented_spaces() {
        let text = "空间结构与线性映射";
        let chars: Vec<super::super::TextChar> = text
            .chars()
            .enumerate()
            .map(|(i, ch)| glyph(72.0 + i as f64 * 10.0, 100.0, 10.0, 10.0, ch, 792.0))
            .collect();
        let lines = page_lines(&chars, 612.0, 792.0);
        assert_eq!(lines[0].words[0].spaced_text(), text);
    }

    /// 空页/坏页参数不能 panic，返回空。
    #[test]
    fn a_page_without_geometry_yields_no_lines() {
        let chars = super::super::open(&fixture("sample-cjk.pdf"))
            .expect("打开样张")
            .page_text_chars(0)
            .expect("字符");
        assert!(page_lines(&chars, 0.0, 0.0).is_empty());
        assert!(page_lines(&[], 612.0, 792.0).is_empty());
    }
}
