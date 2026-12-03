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
    /// 词的字号中位数（pt）。`spaced_text` 用它当 em 参照。
    pub font_size: f64,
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

    /// 复制用的文本：**词内混着的词间空隙补一个空格**。
    ///
    /// 扫描件/OCR 文本层常常没有空格字形（"Watermoleculesin the
    /// immediatevicinity…"），靠 `text` 直接拼出来就是连字。这里用与断词
    /// **同一个**分布判据（`bimodal_threshold`）：把这个词自己的字符间隙
    /// 分成两簇，双峰才补空格；单峰（真的是一整个词、或中文）原样返回。
    ///
    /// 判据里唯一的常数是 `0.15 em`（薄空格的量级）与"两簇均值差 1.5 倍"，
    /// 位置由数据定。
    pub fn spaced_text(&self) -> String {
        if self.chars.len() < 2 {
            return self.text.clone();
        }
        // 用这个**词自己的**间隙分布定分界：双峰（说明这串里混进了词间空隙）
        // 才补空格；单峰（真的是一整个词，或中文）原样返回。
        let gaps: Vec<f64> = self
            .chars
            .windows(2)
            .map(|w| w[1].left - w[0].right)
            .collect();
        let em = if self.font_size > 4.0 {
            self.font_size
        } else {
            self.height * 1.35
        };
        let Some(threshold) = bimodal_threshold(&gaps, em.max(1.0) * 0.15) else {
            return self.text.clone();
        };

        let mut out = String::with_capacity(self.text.len() + 8);
        for (i, cell) in self.chars.iter().enumerate() {
            if i > 0 {
                let gap = cell.left - self.chars[i - 1].right;
                // 标点前面不补空格（`word ,` 很丑），已经有空格也不重复补。
                if gap > threshold && !is_punct(cell.ch) && !out.ends_with(' ') {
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

/// 一页文本的**文字层**。
///
/// 同一页上有三类可选性不同的内容：正文、小字（脚注/图注/角标）、页眉页脚。
/// 选区永远只在一层里成立——跨层拼出来的文本没有意义（正文中间会插进一句脚注），
/// 所以层是选区的属性，不是渲染的图层。
///
/// 判别在**开页时**算一次（[`page_layout`]），是“这一页的行几何 → 层”的纯函数；
/// 不做跨页证据（那会让一页的层依赖邻居，破坏缓存与可测性）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Layer {
    /// 正文。也是其它两类的“参照物”。
    #[default]
    Body,
    /// 小字：脚注、图注、角标、公式编号。字号明显小于本页正文。
    Small,
    /// 页眉、页脚、页码：在主正文块之外、孤立的那一行。
    Furniture,
}

/// 一页的排版：行、栏、“每一行属于哪一栏”，以及“每一行属于哪一层”。
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    /// 全部行，按内容顺序（与 [`page_lines`] 一致）。
    pub lines: Vec<Line>,
    /// 栏，按左缘从左到右排列。
    pub columns: Vec<Column>,
    /// `per_line[i]` = `lines[i]` 所属的栏（`columns` 的下标）。
    pub per_line: Vec<usize>,
    /// `layers[i]` = `lines[i]` 所属的文字层，与 `lines` 一一对齐。
    pub layers: Vec<Layer>,
    /// 本页正文的代表**尺寸**（与 [`Layout::line_size`] 同一种量）。
    ///
    /// 字号可信时就是字号；不可信（≤4pt，实测 Hatcher 类一律报 1.0）时退成行高中位。
    /// 0 表示量不出来。段落跨页续接用它判“这一行是不是标题”。
    pub body_size: f64,
    /// 本页正文代表**字号**（0 = 本页字号不可信）。`line_size` 用它选量纲。
    pub body_font: f64,
}

impl Layout {
    /// 本页有几栏（含只有标题的整行栏）。
    pub fn column_count(&self) -> usize {
        self.columns.len()
    }

    /// 第 `line` 行属于哪一层。越界当成正文（调用方拿到的一定是真实行号）。
    pub fn layer_of_line(&self, line: usize) -> Layer {
        self.layers.get(line).copied().unwrap_or_default()
    }

    /// 这一行的尺寸，与 [`Layout::body_size`] 是同一种量。
    pub fn line_size(&self, line: &Line) -> f64 {
        line_size(line, self.body_font)
    }

    /// 第 `col` 栏第 `row` 行（`row` 是 `column.lines` 的下标）。
    ///
    /// 端点定位与“整行选”都走这一处，免得每处各写一遍
    /// `columns.get(col)?` + `lines.get(row)?` + `layout.lines.get(line)?`。
    pub fn line_at(&self, col: usize, row: usize) -> Option<&Line> {
        let line = *self.columns.get(col)?.lines.get(row)?;
        self.lines.get(line)
    }

    /// 第 `col` 栏第 `row` 行属于哪一层。越界当成正文。
    pub fn layer_at(&self, col: usize, row: usize) -> Layer {
        let line = self
            .columns
            .get(col)
            .and_then(|c| c.lines.get(row))
            .copied();
        line.map(|line| self.layer_of_line(line))
            .unwrap_or_default()
    }

    /// 第 `col` 栏中属于 `layer` 的行，按从上到下；返回的是 `column.lines` 的下标。
    ///
    /// 句子/段落的走位要在“本层的行序列”上做：跨层就意味着选区换了一份文本。
    pub fn rows_in_layer(&self, col: usize, layer: Layer) -> Vec<usize> {
        self.columns
            .get(col)
            .map(|column| {
                (0..column.lines.len())
                    .filter(|row| self.layer_of_line(column.lines[*row]) == layer)
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// 字符 → 行 → 栏 → 层。阅读器、段落判定与选区都用这一个入口。
pub fn page_layout(chars: &[super::TextChar], page_width_pt: f64, page_height_pt: f64) -> Layout {
    let lines = page_lines(chars, page_width_pt, page_height_pt);
    // 正文代表字号只算一次：栏检测（小字不参与栏缝投票）与分层共用，
    // 两处各算一份会出现“栏检测认为的大字”与“分层认为的小字”打架。
    let body_font = representative_body_font(&lines);
    let (columns, per_line) = cluster_columns(&lines, body_font);
    let body_height = representative_body_height(&lines, &columns, body_font);
    let layers = classify_layers(&lines, &columns, body_font, body_height);
    let body_size = if body_font > TRUSTWORTHY_FONT_PT {
        body_font
    } else {
        body_height
    };
    Layout {
        lines,
        columns,
        per_line,
        layers,
        body_size,
        body_font,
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
fn cluster_columns(lines: &[Line], body_font: f64) -> (Vec<Column>, Vec<usize>) {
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

    // 文本区：所有行的左缘最小值到右缘最大值。
    let text_left = body
        .iter()
        .map(|i| lines[*i].left())
        .fold(f64::INFINITY, f64::min);
    let text_right = body
        .iter()
        .map(|i| lines[*i].right())
        .fold(f64::NEG_INFINITY, f64::max);
    let text_width = (text_right - text_left).max(1.0);

    // 正文字号由 `page_layout` 算一次传进来（与行分层共用同一份代表字号）。
    // 小字层不参与栏缝判定——它按栏宽排版，常常跨过栏缝（实测样张那条 7pt 脚注
    // 就横跨栏缝，把两栏粘连成一栏）。
    let body_lines: Vec<usize> = body
        .iter()
        .copied()
        .filter(|i| {
            let line = &lines[*i];
            // 小字层：字体明显小于正文。
            let small = is_small_by_font(line, body_font);
            // 跨栏元素：覆盖大半个文本区（满宽标题、跨栏图注、整宽表格行）。
            // 它们本来就要跨过栏缝，不能拿来否决栏缝。
            let spanning = line.right() - line.left() > text_width * 0.6;
            !small && !spanning
        })
        .collect();

    // 栏缝的最小宽度：**1.5 em**（em 取本页正文字号的中位数；字号不可靠时用
    // 行高中位数 ×1.35）。以前是"页宽的 2%"，那是把页面尺寸当排版单位：
    // 同一套 10pt 正文，A4 上算出 11.9pt、小开本上 8.4pt，宽窄差一倍。
    let em = if body_font > 4.0 {
        body_font
    } else {
        let heights: Vec<f64> = body.iter().map(|i| lines[*i].height()).collect();
        (median_of(&heights) * 1.35).max(1.0)
    };
    let min_gap = (em * 1.5).max(2.0);

    // 候选边界：所有正文行的左缘与右缘。栏缝只可能落在这些点上。
    let mut edges: Vec<f64> = Vec::with_capacity(body_lines.len() * 2);
    for i in &body_lines {
        edges.push(lines[*i].left());
        edges.push(lines[*i].right());
    }
    edges.retain(|x| x.is_finite());
    edges.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    edges.dedup_by(|a, b| (*a - *b).abs() < 0.5);

    // 每条候选带：够宽，且**没有一条正文行跨过去** → 栏缝。
    let mut gutters: Vec<f64> = Vec::new();
    for pair in edges.windows(2) {
        let (lo, hi) = (pair[0], pair[1]);
        if hi - lo < min_gap {
            continue;
        }
        let crossings = body_lines
            .iter()
            .filter(|i| {
                let line = &lines[**i];
                line.left() <= lo + 0.5 && line.right() >= hi - 0.5
            })
            .count();
        // **两侧都要有正文行**才可能是栏缝。少了这一条，正文末尾那些短行右边的
        // 空白也会被当成栏缝（实测中文书 p1 被判成 3 栏）。
        let left_side = body_lines
            .iter()
            .filter(|i| lines[**i].right() < lo + 0.5)
            .count();
        let right_side = body_lines
            .iter()
            .filter(|i| lines[**i].left() > hi - 0.5)
            .count();
        if std::env::var_os("PKOS_LAYOUT_DEBUG").is_some() {
            eprintln!(
                "[cols] band {lo:.1}..{hi:.1} w={:.1} min={min_gap:.1} crossings={crossings} left={left_side} right={right_side} body={}",
                hi - lo,
                body_lines.len()
            );
            for i in &body_lines {
                let line = &lines[*i];
                if line.left() <= lo + 0.5 && line.right() >= hi - 0.5 {
                    eprintln!(
                        "   crossing: x={:.1}..{:.1} w={:.1} {:?}",
                        line.left(),
                        line.right(),
                        line.right() - line.left(),
                        line.text().chars().take(40).collect::<String>()
                    );
                }
            }
        }
        // 栏缝两侧都得是**实打实的文本块**，不是三五行碎片：各占正文行数的 10% 以上。
        // 少了这一条，正文里一小段短行（列表、代码块）右边的空白也算栏缝。
        let side_floor = (body_lines.len() / 10).max(2);
        if crossings != 0 || left_side < side_floor || right_side < side_floor {
            continue;
        }

        gutters.push((lo + hi) / 2.0);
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

    // 窄栏合并：宽度不到中位栏宽一半的"栏"，实际是边注/图注/行内标签，
    // 不是排版意义上的栏。把它们并进最近的一栏，否则阅读顺序会被切碎
    // （实测某些书页被切成 3–4 个两三行的"栏"）。
    loop {
        if columns.len() < 2 {
            break;
        }
        let widths: Vec<f64> = columns.iter().map(|c| c.width()).collect();
        let widest = widths.iter().copied().fold(0.0_f64, f64::max);
        let total_lines: usize = columns.iter().map(|c| c.lines.len()).sum();
        let line_floor = (total_lines * 15 / 100).max(3);
        // 一栏要同时满足"够多行"（≥15%）与"够宽"（≥最宽栏的 40%）。
        // 两者都不满足的是碎片：边注、图注、公式编号、图片旁的零散标签。
        // 实测 Hatcher 的图注页会被切出 42 + 9 + 13 三个"栏"，加这两条之后回到 1 栏。
        let Some(narrow) = columns
            .iter()
            .position(|c| c.lines.len() < line_floor || (widest > 0.0 && c.width() < widest * 0.4))
        else {
            break;
        };
        if columns.len() < 2 {
            break;
        }
        // 并进水平距离最近的邻栏。
        let target = if narrow == 0 {
            1
        } else if narrow + 1 == columns.len() {
            narrow - 1
        } else {
            let left_gap = columns[narrow].left - columns[narrow - 1].right;
            let right_gap = columns[narrow + 1].left - columns[narrow].right;
            if left_gap <= right_gap {
                narrow - 1
            } else {
                narrow + 1
            }
        };
        let mut merged = columns.remove(narrow);
        let into = if target > narrow { target - 1 } else { target };
        columns[into].lines.append(&mut merged.lines);
        columns[into].lines.sort_by(|a, b| {
            lines[*a]
                .top
                .partial_cmp(&lines[*b].top)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        columns[into].left = columns[into].left.min(merged.left);
        columns[into].right = columns[into].right.max(merged.right);
    }

    let mut per_line = vec![usize::MAX; lines.len()];
    for (col_index, column) in columns.iter().enumerate() {
        for line_index in &column.lines {
            per_line[*line_index] = col_index;
        }
    }
    (columns, per_line)
}

/// 一列数的中位数（空集返回 0）。
fn median_of(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut v = values.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    v[(v.len() - 1) / 2]
}

/// “小字”的字号下界比例（相对本页正文代表字号）。
///
/// 这是“明显更小”的下界，不是拟合参数：脚注/图注普遍是正文的 0.6–0.85，
/// 而全小写正文行的字形盒会偏矮——所以判小字看**字号**，不看字形盒。
const SMALL_FONT_RATIO: f64 = 0.9;

/// 一行“还算正文尺寸”的上界比例（相对本页正文代表尺寸）。
///
/// 两个使用者共用这一条判据：
/// * 页眉页脚：超过它的页边孤立行是**标题**，不是书眉；
/// * 段落跨页续接：下一栏首行超过它 → 那是章标题，不接（`reader.rs` 用它）。
pub const BODY_SIZE_CEILING: f64 = 1.05;

/// 正文字号的可靠下限：低于它的报告值不可信（实测 Hatcher/Amann/Axler 一律报 1.0）。
const TRUSTWORTHY_FONT_PT: f64 = 4.0;

/// 本页的**正文代表字号**（pt）；`0.0` = 本页没有任何可信字号。
///
/// 取“非空格字符数加权的**众数档**”（0.5pt 分箱），不是中位数：
/// 整页图注/整页脚注的页，中位数会跟着图注走，于是层会整个翻过来
/// （旧世界 `is_small_line` 用列中位字号，就是这个毛病，
/// `src/ui/components/reader_panel.rs:825`）。
///
/// 同票时取**较大**的字号：正文通常是较大的那个，图注要能被排除。
fn representative_body_font(lines: &[Line]) -> f64 {
    let mut bins: std::collections::BTreeMap<i64, usize> = std::collections::BTreeMap::new();
    for line in lines {
        if line.font_size <= TRUSTWORTHY_FONT_PT || line.word_count() == 0 {
            continue;
        }
        let bin = (line.font_size * 2.0).round() as i64;
        // 权重 = 这一行的非空白字符数：整页图注的页，图注字数压过一两个正文行。
        *bins.entry(bin).or_insert(0) += line
            .text()
            .chars()
            .filter(|c| !c.is_whitespace())
            .count()
            .max(1);
    }
    bins.iter()
        .max_by_key(|(bin, weight)| (**weight, **bin))
        .map(|(bin, _)| *bin as f64 / 2.0)
        .unwrap_or(0.0)
}

/// 这一行是否按字号属于小字层。
///
/// 栏检测（小字不参与栏缝投票）与分层共用这一条判据，不然同一页会出现
/// “栏检测认为它是正文、分层认为它是脚注”。
fn is_small_by_font(line: &Line, body_font: f64) -> bool {
    body_font > TRUSTWORTHY_FONT_PT
        && line.font_size > TRUSTWORTHY_FONT_PT
        && line.font_size < body_font * SMALL_FONT_RATIO
}

/// 比较行长时用的量：字号可信就用字号，否则用行高（字形盒）。
///
/// “可信”只有一条：`> 4pt`。实测 Hatcher/Amann/Axler 一律报 1.0，拿它比大小必然错。
fn line_size(line: &Line, body_font: f64) -> f64 {
    if body_font > TRUSTWORTHY_FONT_PT {
        line.font_size
    } else {
        line.height()
    }
}

/// 本页的**正文代表行高**（字号不可信时当作尺寸的替身）；字号可信时返回 0。
fn representative_body_height(lines: &[Line], columns: &[Column], body_font: f64) -> f64 {
    if body_font > TRUSTWORTHY_FONT_PT {
        return 0.0;
    }
    let heights: Vec<f64> = columns
        .iter()
        .flat_map(|c| c.lines.iter())
        .map(|i| lines[*i].height())
        .filter(|h| *h > 0.0)
        .collect();
    median_of(&heights)
}

/// 给一页的每一行定层。`layers[i]` 与 `lines[i]` 一一对应。
///
/// 顺序不能变：先认小字，再从剩下的“正文”里认页眉页脚。
fn classify_layers(
    lines: &[Line],
    columns: &[Column],
    body_font: f64,
    body_height: f64,
) -> Vec<Layer> {
    let mut layers = vec![Layer::Body; lines.len()];

    // ① 小字：字号明显小于正文。
    for (i, line) in lines.iter().enumerate() {
        if line.word_count() > 0 && is_small_by_font(line, body_font) {
            layers[i] = Layer::Small;
        }
    }

    // ② 字号全体不可信时，退回“本栏行高”判小字（行高噪声比字号大一个档，
    //    所以只在没有字号可用时才用）。
    if body_height > 0.0 {
        for column in columns {
            // 证据不足就不判：两行的“中位”就是其中一行，闸值会恒真。
            if column.lines.len() < 3 {
                continue;
            }
            for &i in &column.lines {
                let line = &lines[i];
                if line.word_count() > 0 && line.height() < body_height * SMALL_FONT_RATIO {
                    layers[i] = Layer::Small;
                }
            }
        }
    }

    // ③ 页眉/页脚：栏内**最上/最下**那一段，孤立且不比正文大。
    //
    // 判据只有两条，全部是页内证据：
    //   1. 它在栏的两端，且与邻行的间距超过段距下界（正文里不会有这么大的空档）；
    //   2. 它不比正文大——大字号那是章标题，拖选跨页时标题本来就应该能选。
    //
    // 为什么不用"主正文块之外只有一行"：正文块会被插图、标题、代码块切碎，
    // 一旦碎掉，"块外只有一行"就永远不成立，于是整页的页码都认不出来
    // （实测中文技术书 p1 的页脚 "32" 就是这么漏掉的）。
    //
    // 失败方向：页底恰好是一个孤立单行段落（段距 > 下界、且没有缩进差异）时，
    // 它会被当成页脚。这是"少选"方向的错，且那一行仍可双击选中（它自成一层的句子）。
    for column in columns {
        let body_size = if body_font > TRUSTWORTHY_FONT_PT {
            body_font
        } else {
            body_height
        };
        if body_size <= 0.0 {
            continue;
        }
        let rows: Vec<usize> = (0..column.lines.len())
            .filter(|row| {
                let line = &lines[column.lines[*row]];
                layers[column.lines[*row]] == Layer::Body && line.word_count() > 0
            })
            .collect();
        // 两端 + 邻行，至少要四行才谈得上"页边"。
        if rows.len() < 4 {
            continue;
        }
        let pitches: Vec<f64> = rows
            .windows(2)
            .map(|w| lines[column.lines[w[1]]].top - lines[column.lines[w[0]]].top)
            .filter(|p| *p > 0.0)
            .collect();
        let leading = median_of(&pitches);
        if leading <= 0.0 {
            continue;
        }
        let cut = paragraph_gap_cut(leading);
        let extremes = [(0usize, 1usize), (rows.len() - 1, rows.len() - 2)];
        for (edge, neighbour) in extremes {
            let row = rows[edge];
            let line = &lines[column.lines[row]];
            let gap = (lines[column.lines[rows[neighbour]]].top - line.top).abs();
            if gap <= cut {
                continue;
            }
            let size = if body_font > TRUSTWORTHY_FONT_PT {
                line.font_size
            } else {
                line.height()
            };
            if size > 0.0 && size <= body_size * BODY_SIZE_CEILING {
                layers[column.lines[row]] = Layer::Furniture;
            }
        }
    }

    layers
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
            // 按 x 插到它**该在的位置**，而不是一律追加到行尾。
            // 这些零宽字形（隐形字符、装饰笔画）常常属于行中间某个词；
            // 追加到末尾会让"行内按 x 有序"这条不变量失败（实测 Dummit 的
            // 一个 0.1pt 高的 `i` 被甩到了 x=112 的正常词后面）。
            let at = line_glyphs[idx]
                .iter()
                .position(|g| g.left > glyph.left + 0.01)
                .unwrap_or(line_glyphs[idx].len());
            line_glyphs[idx].insert(at, *glyph);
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
        fonts: Vec<f64>,
    }
    /// 正在累计的空格串。
    struct Spaces {
        text: String,
        left: f64,
        right: f64,
        top: f64,
        bottom: f64,
    }

    // 分界由这一行自己的间隙分布定；单峰（中文行、宽字距）时只在**空格字形**
    // 处断词，不在行内切。
    let threshold = bimodal_threshold(&glyph_gaps(glyphs), em_size(glyphs).max(1.0) * 0.15)
        .unwrap_or(f64::INFINITY);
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
        fonts: Vec<f64>,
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
                font_size: {
                    let mut f = r.fonts;
                    f.sort_by(|a: &f64, b: &f64| {
                        a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal)
                    });
                    f.get(f.len().saturating_sub(1) / 2).copied().unwrap_or(0.0)
                },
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
                font_size: {
                    let mut f = p.fonts;
                    f.sort_by(|a: &f64, b: &f64| {
                        a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal)
                    });
                    f.get(f.len().saturating_sub(1) / 2).copied().unwrap_or(0.0)
                },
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
                font_size: 0.0,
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
                        p.fonts.push(g.font_size);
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
                            fonts: vec![g.font_size],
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
                        fonts: vec![g.font_size],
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
                    r.fonts.push(g.font_size);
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
                    fonts: vec![g.font_size],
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

/// 一维二分类（Otsu）：把一串量分成两组，返回两组之间的**分界值**（中点）。
///
/// 一行之内"字间"与"词间"两种空隙的分界线；**从这一行自己的间隙分布里推**，
/// 不用写死的比例（既不是 0.22 行高，也不是全书的常数）。
///
/// 做法是经典的一维二分类（Otsu）：在排序后的间隙上试每个切点，取"两类均值
/// 差距最大"的那个。切点本身来自这一行的数据，比例只用来判断"算不算两种空隙"：
///
/// * [`CLUSTER_SEPARATION`]：两类的均值至少要差这么多倍，否则算单峰；
/// * 调用方给的 `floor`：上类的下界至少要有"薄空格"的量级（词间空隙传
///   `0.15 em`，见 `group_words`），
///   否则那是字距/字偶距，不是词间空隙。参照是**字号**而不是字形盒高度：
///   16pt 标题的字形盒高只有 15pt，用盒高当 em 会把 1.8pt 的字距算成空格
///   （实测样张标题 "Two-Column" 被拆成了 "Two-Co" + "l" + "u" + …）。
///
/// 这两条是**判据**，不是排版常数：真正的位置由 Otsu 从数据里定。实测：
/// Sheldon 散文（字距 1.0–1.9 / 词距 2.3–3.9，行高 10.4）切在 2.0；
/// arXiv 双栏（0.33 / 2.5–4.3）切在 1.2；OCR 的 Lehninger（0.9 / 4.0，行高 15.1）
/// 切在 2.4。同一个 0.22×行高 在 Sheldon 上切得动、在 Lehninger 上切不动，
/// 所以必须按分布算。
pub fn bimodal_threshold(values: &[f64], floor: f64) -> Option<f64> {
    /// 两类的均值差到这个倍数才算"两种量级"。
    const CLUSTER_SEPARATION: f64 = 1.5;
    /// 两类之间还要有空隙：上类最小值 ≥ 下类最大值 × 这个倍数。
    const CLUSTER_GAP: f64 = 1.25;

    let mut sorted: Vec<f64> = values.iter().copied().filter(|g| *g > 0.0).collect();
    if sorted.len() < 2 {
        return None;
    }
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

    // 取**最小的可行切点**，不是方差最大的那个。
    //
    // 排版里"两种量级"通常有多层：字距 12 / 段距 24 / 标题与正文之间 44。
    // 方差最大的切点会落在 24 与 44 之间，于是真正的段距（24）反而判不出来
    // （实测双栏样张的 pitch_cut 被推到 28–34，Alpha 与 Beta 粘成一段）。
    // 从小到大扫，第一个同时满足三条判据的切点才是"最小的那一级分辨"。
    let total: f64 = sorted.iter().sum();
    let mut lower_sum = 0.0;
    let mut lower_max = 0.0_f64;
    for split in 1..sorted.len() {
        let value = sorted[split - 1];
        lower_sum += value;
        lower_max = lower_max.max(value);
        let lower_n = split as f64;
        let upper_n = (sorted.len() - split) as f64;
        let lower_mean = lower_sum / lower_n;
        let upper_mean = (total - lower_sum) / upper_n;
        let upper_min = sorted[split];

        if upper_min < floor {
            continue;
        }
        if lower_mean <= 0.0 || upper_mean / lower_mean < CLUSTER_SEPARATION {
            continue;
        }
        if upper_min < lower_max * CLUSTER_GAP {
            continue;
        }
        return Some((lower_max + upper_min) / 2.0);
    }
    None
}

/// 行内字形的 em 大小：优先用 PDFium 报的字号，报不出来（有些书一律给 1.0）
/// 时用字形盒高度 ×1.35 近似（字形盒 ≈ 0.74 em）。
fn em_size(glyphs: &[Glyph]) -> f64 {
    let mut fonts: Vec<f64> = glyphs
        .iter()
        .filter(|g| g.font_size > 4.0)
        .map(|g| g.font_size)
        .collect();
    if !fonts.is_empty() {
        fonts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        return fonts[(fonts.len() - 1) / 2];
    }
    let mut heights: Vec<f64> = glyphs.iter().map(|g| g.height().max(0.0)).collect();
    if heights.is_empty() {
        return 0.0;
    }
    heights.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    heights[(heights.len() - 1) / 2] * 1.35
}

/// 把一行的字形间隙收出来（跳过空格字形：它本身就是词边界）。
fn glyph_gaps(glyphs: &[Glyph]) -> Vec<f64> {
    let mut gaps = Vec::new();
    let mut prev_right: Option<f64> = None;
    for g in glyphs {
        if g.ch == ' ' {
            prev_right = None;
            continue;
        }
        if let Some(prev) = prev_right {
            let gap = g.left - prev;
            if gap > 0.0 {
                gaps.push(gap);
            }
        }
        prev_right = Some(g.effective_right());
    }
    gaps
}

/// 段距的下界比例：行距中位数的多少倍以上才算“下一段”。
///
/// 这是个**下界**，不是拟合出来的参数：段距的定义就是“明显大于行距”，小于 1.6 倍的
/// 差别读者看不出来（行距 12 → 段距 24 是 2 倍，很典型）。
///
/// 放在这个 crate 里，是因为它有两个使用者：桌面端的段落判据
/// （`apps/desktop/src/reader.rs::ColumnStats`）与行分层（页眉页脚要判“主正文块”）。
/// 同一判据写两份，基准迟早走散（`ea88b2f`）。
pub const PARAGRAPH_GAP_RATIO: f64 = 1.6;

/// 行距中位数为 `median_pitch` 的一栏，段落之间的距离下界（页内 pt）。
pub fn paragraph_gap_cut(median_pitch: f64) -> f64 {
    median_pitch * PARAGRAPH_GAP_RATIO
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

    /// 造一行字：`size` 是字形盒高、`font` 是 PDFium 报的字号（两者可以不一致——
    /// Hatcher 这类书字号恒报 1.0，但字形盒是真实的）。
    fn push_line(
        chars: &mut Vec<super::super::TextChar>,
        x: f64,
        y_top: f64,
        size: f64,
        font: f64,
        text: &str,
        page_h: f64,
    ) {
        let mut cursor = x;
        for ch in text.chars() {
            let w = if ch == ' ' { size * 0.3 } else { size * 0.55 };
            chars.push(super::super::TextChar {
                ch,
                left: cursor,
                right: cursor + w,
                top: page_h - y_top,
                bottom: page_h - y_top - size,
                font_size: font,
            });
            // 字间留一点空隙，词间也够断词（分层不看词，但别把整行粘死）。
            cursor += w + size * 0.12;
        }
    }

    /// 一页的层：`(层, 行首几字)`，便于断言。
    fn layer_rows(layout: &Layout) -> Vec<(Layer, String)> {
        layout
            .lines
            .iter()
            .enumerate()
            .map(|(i, line)| {
                (
                    layout.layer_of_line(i),
                    line.text().chars().take(12).collect::<String>(),
                )
            })
            .collect()
    }

    /// 正文 6 行 + 脚注 2 行：脚注按字号进小字层。
    #[test]
    fn a_smaller_line_goes_to_the_small_layer() {
        let page_h = 300.0;
        let mut chars = Vec::new();
        for row in 0..6 {
            push_line(
                &mut chars,
                72.0,
                40.0 + row as f64 * 12.0,
                10.0,
                10.0,
                "body text here",
                page_h,
            );
        }
        for row in 0..2 {
            push_line(
                &mut chars,
                72.0,
                160.0 + row as f64 * 9.5,
                8.0,
                8.0,
                "footnote text",
                page_h,
            );
        }
        let layout = page_layout(&chars, 612.0, page_h);
        let rows = layer_rows(&layout);
        assert_eq!(rows.len(), 8, "八行：{rows:?}");
        assert!(
            rows[..6].iter().all(|(layer, _)| *layer == Layer::Body),
            "正文行都该是正文层：{rows:?}"
        );
        assert!(
            rows[6..].iter().all(|(layer, _)| *layer == Layer::Small),
            "脚注行该进小字层：{rows:?}"
        );
    }

    /// 整页都是图注（字号一样）时，代表字号跟着图注走，而不是把图注写成正文、
    /// 把真正的正文写成小字（旧世界拿列中位字号做参照，就会翻过来）。
    #[test]
    fn a_page_of_captions_keeps_its_body_layer() {
        let page_h = 300.0;
        let mut chars = Vec::new();
        for row in 0..6 {
            push_line(
                &mut chars,
                72.0,
                40.0 + row as f64 * 11.0,
                8.0,
                8.0,
                "figure caption line",
                page_h,
            );
        }
        let layout = page_layout(&chars, 612.0, page_h);
        assert!(
            layout.layers.iter().all(|l| *l == Layer::Body),
            "整页同字号就没有小字层：{:?}",
            layer_rows(&layout)
        );
    }

    /// 字号不可信（全部报 1.0，实测 Hatcher/Amann/Axler）时，靠**行高**兜底。
    ///
    /// 旧世界这条写的是一串 `if / else if`（`reader_panel.rs:825`），字体恒为 1.0
    /// 时第一个分支永远成立、`else if` 永远进不去——小字层在该书上恒为空。
    #[test]
    fn font_size_reported_as_one_still_finds_the_small_layer() {
        let page_h = 300.0;
        let mut chars = Vec::new();
        for row in 0..6 {
            push_line(
                &mut chars,
                72.0,
                40.0 + row as f64 * 12.0,
                10.0,
                1.0,
                "body text here",
                page_h,
            );
        }
        for row in 0..2 {
            push_line(
                &mut chars,
                72.0,
                160.0 + row as f64 * 9.0,
                8.5,
                1.0,
                "footnote text",
                page_h,
            );
        }
        let layout = page_layout(&chars, 612.0, page_h);
        let rows = layer_rows(&layout);
        assert!(
            rows[..6].iter().all(|(layer, _)| *layer == Layer::Body),
            "正文行仍该是正文：{rows:?}"
        );
        assert!(
            rows[6..].iter().all(|(layer, _)| *layer == Layer::Small),
            "靠行高把脚注认出来：{rows:?}"
        );
    }

    /// 页眉与页脚：都是“主正文块之外、孤立的一行”。
    #[test]
    fn an_isolated_margin_line_is_furniture() {
        let page_h = 300.0;
        let mut chars = Vec::new();
        push_line(&mut chars, 72.0, 30.0, 9.0, 9.0, "running header", page_h);
        for row in 0..6 {
            push_line(
                &mut chars,
                72.0,
                90.0 + row as f64 * 12.0,
                10.0,
                10.0,
                "body text here",
                page_h,
            );
        }
        push_line(&mut chars, 72.0, 200.0, 9.0, 9.0, "page 42", page_h);
        let layout = page_layout(&chars, 612.0, page_h);
        let rows = layer_rows(&layout);
        assert_eq!(rows[0].0, Layer::Furniture, "书眉进页眉页脚层：{rows:?}");
        assert_eq!(
            rows[rows.len() - 1].0,
            Layer::Furniture,
            "页码同理：{rows:?}"
        );
        assert!(
            rows[1..rows.len() - 1]
                .iter()
                .all(|(layer, _)| *layer == Layer::Body),
            "正文块不受影响：{rows:?}"
        );
    }

    /// 页边孤立行如果**比正文大**，那是章标题，不是书眉——拖选跨页时标题该能选。
    #[test]
    fn a_chapter_title_above_the_body_stays_body() {
        let page_h = 300.0;
        let mut chars = Vec::new();
        push_line(&mut chars, 72.0, 20.0, 18.0, 18.0, "Chapter 3", page_h);
        for row in 0..6 {
            push_line(
                &mut chars,
                72.0,
                90.0 + row as f64 * 12.0,
                10.0,
                10.0,
                "body text here",
                page_h,
            );
        }
        let layout = page_layout(&chars, 612.0, page_h);
        assert_eq!(
            layout.layers[0],
            Layer::Body,
            "大字号页边行留在正文层：{:?}",
            layer_rows(&layout)
        );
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

    /// 拉丁文按间隙断词：字间 0.5、词间 20，跳变点就是词边界。
    #[test]
    fn a_latin_line_breaks_on_a_wide_gap() {
        // 真实 PDF 的字形盒互相不接触，字间有 0.3–1pt 的空隙；这里用 0.5。
        let mut chars = Vec::new();
        for (i, ch) in "ab".chars().enumerate() {
            let x = 72.0 + i as f64 * 10.5;
            chars.push(glyph(x, 100.0, 10.0, 10.0, ch, 792.0));
        }
        for (i, ch) in "cd".chars().enumerate() {
            let x = 72.0 + 2.0 * 10.5 + 20.0 + i as f64 * 10.5;
            chars.push(glyph(x, 100.0, 10.0, 10.0, ch, 792.0));
        }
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

    /// 字距里混着一次词间空隙时，按**这一行自己的分布**断词。
    ///
    /// 用"最小的可行切点"（Otsu 从小到大扫）：字距 12 / 段距 24 / 标题空档 44
    /// 这种多层结构里，方差最大的切点会落在 24 与 44 之间，真正的词/段边界
    /// 反而判不出来。
    #[test]
    fn the_smallest_valid_split_wins() {
        // 字间 0.5、词间 2.0、另有一处 20 的大空档。
        let gaps = [0.5, 0.5, 0.5, 2.0, 0.5, 0.5, 20.0];
        let cut = bimodal_threshold(&gaps, 1.5).expect("双峰");
        assert!(
            (cut - 1.25).abs() < 0.01,
            "该切在 0.5 与 2.0 之间，实得 {cut}"
        );
    }

    /// 单峰（中文行、宽字距）返回 `None`：行内不该被切开。
    #[test]
    fn a_unimodal_distribution_has_no_split() {
        assert!(bimodal_threshold(&[0.8, 0.9, 1.0, 1.1, 1.2], 1.0).is_none());
        assert!(bimodal_threshold(&[0.5], 1.0).is_none());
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

    /// 段距下界是**判据**，钉死它：改动要同步文中注与两处使用者
    /// （段落判定 `ColumnStats`、行分层的主正文块）。
    #[test]
    fn the_paragraph_gap_ratio_is_a_pinned_judgement() {
        assert_eq!(PARAGRAPH_GAP_RATIO, 1.6, "段距下界不是拟合参数，改要改文档");
        // 下界必须高于行距本身，否则每一行都成段。
        assert!(paragraph_gap_cut(12.0) > 12.0);
        assert_eq!(paragraph_gap_cut(12.5), 20.0);
        // 行距量不到（0）时切点是 0，调用方必须自己挡这个值——
        // 两个使用者都要求 `leading > 0.0`。
        assert_eq!(paragraph_gap_cut(0.0), 0.0);
    }
}
