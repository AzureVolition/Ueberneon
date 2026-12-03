#!/usr/bin/env python3
"""生成 tests/fixtures/sample-two-column.pdf：合成双栏英文页。

真实语料里没有干净的"英文双栏正文页"（Clements 是单栏带双栏页眉，
斯图尔特是同页上下混排），所以这一份手写，专门编码四种判据形状：

  1. 满宽标题 —— 跨栏整行文本，应归"标题带"而不是左栏。
  2. 段距 24pt vs 行距 12pt —— 最强断段证据（P1→P2、P2→P3、D→E、E→F）。
     P2 的首行以逗号结尾（没有句号），用来验"强证据压过标点"。
  3. 左栏末段 P3 跨栏续到右栏首行（不缩进）—— 跨栏续段的唯一正确形态。
  4. 右栏：P3 的末行是**短发冒号行**，紧跟缩进的 D 首行，且行距正常（12）。
     旧世界的 `!line_ends_sentence` 硬豁免会把它并成一段；新判据
     （缩进档 + 上一行填充率偏低）必须在这里断开。这就是
     docs/changes/2026-12-03-pdf-selection-gestures.md §3.3 的"连续选多段"的形状。
  底部另有一行 7pt 脚注，用来验正文/小字分层。

版式（pt，原点左下，612×792）：标题 y=740 / 16pt；左右栏 x0=54 与 316，
宽 242；正文 10pt，行距 12，段距 24；脚注规则线 y=140，脚注 y=132 / 7pt。

期望（供 P3 的 paragraphs_baseline 使用）：
  段首 = P1, P2, P3, D, E, F（左栏 3 + 右栏 3，P3 跨栏）
  P1→P2 靠段距；P2→P3 靠段距（首行以逗号结尾也照断）；
  P3→D 靠"缩进 + 短发冒号行"（行距正常，没有段距可依）
"""

from pathlib import Path

LEFT = 54.0
RIGHT = 316.0
COL_W = 242.0
INDENT = 12.0
BODY = 10.0
LEAD = 12.0
PARA_GAP = 24.0
TOP = 700.0

# 每个正文段落：(首行缩进?, 行文本)。行宽控制在 40–48 字符，
# 使"满行"接近列宽，"短发行"明显更短（填充率判据要用）。
LEFT_PARAS: list[tuple[bool, list[str]]] = [
    (
        True,
        [
            "Alpha begins with an indent on its first line",
            "and the lines that follow start flush at the edge",
            "of the column, which is how these paras are set",
            "in a book, and how the reader should reproduce",
            "them when it walks a column from top to bottom",
            "without ever leaving the column it started in",
            "even when a line is short because a word wraps",
            "to the next line and leaves a ragged right edge",
            "which is completely normal for justified text",
            "and must not be mistaken for a paragraph end.",
        ],
    ),
    (
        True,
        [
            "Beta starts after a double gap above it,",  # 首行以逗号结尾：没有句号
            "which is the strongest geometric sign of a break",
            "and the detector should trust it over punctuation",
            "because a paragraph that ends with a formula or",
            "a list item routinely carries no full stop at all",
            "and a rule keyed on punctuation alone will chain",
            "several paragraphs into one very long selection",
            "which is exactly the failure this fixture locks.",
        ],
    ),
    (
        True,
        [
            "Gamma runs off the bottom of this column here",
            "and the walk must continue in the right column",
            "at the top, because reading order crosses columns",
            "and a column local walk would stop at the bottom",
            "of the left column and silently drop the rest of",
            "the paragraph, which is a different kind of bug",
            "and this paragraph is deliberately long enough to",
            "and its last line ends with no punctuation at",  # 满行、无句号
        ],
    ),
]

RIGHT_HEAD: list[str] = [
    "all, so the first line in the right column has",  # P3 续行：不缩进
    "no indent, so it is the same one:",  # P3 末行：短发、以冒号结尾
]

RIGHT_TAIL: list[tuple[bool, list[str]]] = [
    (
        True,
        [
            "Delta starts after a line that only ended in a colon",
            "and the leading here is normal, not a real gap, so",
            "the only evidence is the indent plus the short line",
            "above it, which is why the punctuation escape hatch",
            "must be bounded: it may cancel the indent once, not",
            "hold the walk open for the rest of the column.",
        ],
    ),
    (
        True,
        [
            "Epsilon is separated by a real leading gap again",
            "which even a fixed threshold can see clearly, so",
            "this one is the easy case for any heuristic that",
            "measures pitch against the median of the column",
            "and it exists so that a regression on the easy",
            "case shows up as a recall drop and not a mystery.",
        ],
    ),
    (
        True,
        [
            "Zeta closes the column and ends with a full stop.",
            "It is short on purpose, so that a paragraph end",
            "can also be recognised from the fill ratio when",
            "the pitch and the indent both look unremarkable",
            "to whoever is reading the geometry of this page.",
        ],
    ),
]


def line(x: float, y: float, text: str, size: float = BODY) -> str:
    """一行绝对定位文本。括号在正文里全部避开，故不做转义。"""
    return f"BT\n/F1 {size} Tf\n1 0 0 1 {x:.2f} {y:.2f} Tm\n({text}) Tj\nET"


def column_lines(
    x0: float, paras: list[tuple[bool, list[str]]], start_y: float
) -> tuple[list[str], float]:
    """按 行距 LEAD / 段距 PARA_GAP 铺一列，返回 (指令, 最后一行 y)。"""
    out: list[str] = []
    y = start_y
    for index, (indented, lines) in enumerate(paras):
        if index > 0:
            # 段距是"上一段末行 → 下一段首行"的距离（不是相对行距的增量）。
            # 以前写成 `PARA_GAP - LEAD`，于是段距实际等于行距，样张里根本没有
            # 段距可言——段落测试一直是靠"标题到正文"那道空档在过关。
            y -= PARA_GAP
        for i, text in enumerate(lines):
            out.append(line(x0 + (INDENT if (i == 0 and indented) else 0.0), y, text))
            if i + 1 < len(lines):
                y -= LEAD
    return out, y


def content_stream() -> bytes:
    left, _ = column_lines(LEFT, LEFT_PARAS, TOP)

    # 右栏：P3 的两行续行（都不缩进）+ 之后的三段
    right: list[str] = []
    y = TOP
    for i, text in enumerate(RIGHT_HEAD):
        right.append(line(RIGHT, y, text))
        if i + 1 < len(RIGHT_HEAD):
            y -= LEAD
    # 关键：P3 末行在 y-LEAD，D 首行紧跟一行（行距 12，没有段距）
    y -= LEAD
    tail, _ = column_lines(RIGHT, RIGHT_TAIL, y)

    parts = [
        line(LEFT, 740.0, "9  Two-Column Layout", size=16.0),
        "0.6 w 54 726 m 558 726 l S",  # 标题下水平线
        *left,
        *right,
        *tail,
        "0.5 w 54 140 m 558 140 l S",  # 脚注上方分隔线
        line(
            54.0,
            132.0,
            "1  This footnote is set in a much smaller size and must never join a body paragraph.",
            size=7.0,
        ),
    ]
    return "\n".join(parts).encode("latin-1")


def build() -> bytes:
    objects: list[bytes] = []

    def add(body: str | bytes) -> int:
        index = len(objects) + 1
        body_bytes = body.encode("latin-1") if isinstance(body, str) else body
        objects.append(f"{index} 0 obj\n".encode("ascii") + body_bytes + b"\nendobj\n")
        return index

    add("<< /Type /Catalog /Pages 2 0 R >>")
    add("<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
    add(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] "
        "/Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>"
    )
    content = content_stream()
    add(
        f"<< /Length {len(content)} >>\nstream\n".encode("ascii")
        + content
        + b"\nendstream"
    )
    add(
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica "
        "/Encoding /WinAnsiEncoding >>"
    )

    out = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
    offsets = []
    for obj in objects:
        offsets.append(len(out))
        out += obj

    xref_offset = len(out)
    out += b"xref\n0 6\n0000000000 65535 f \n"
    for offset in offsets:
        out += f"{offset:010d} 00000 n \n".encode("ascii")
    out += (
        f"trailer\n<< /Size {len(objects) + 1} /Root 1 0 R >>\n"
        f"startxref\n{xref_offset}\n%%EOF\n"
    ).encode("ascii")
    return bytes(out)


def main() -> None:
    dest = Path(__file__).parent / "sample-two-column.pdf"
    dest.write_bytes(build())
    print(f"wrote {dest} ({dest.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
