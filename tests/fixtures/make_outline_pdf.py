#!/usr/bin/env python3
"""生成一个带书签目录（outline）的 4 页 PDF，用于测试章节树提取。

三级结构：
  第 1 章 向量空间
    1.1 线性组合
  第 2 章 线性映射
这样能同时验证 level -> parent 的归属逻辑。
"""
import zlib

def obj(n, body):
    return f"{n} 0 obj\n{body}\nendobj\n"

pages = []
contents = []
texts = [
    "Chapter 1 Vector Spaces",
    "1.1 Linear Combinations",
    "Chapter 2 Linear Maps",
    "2.1 Matrix Representation",
]

for i, text in enumerate(texts):
    stream = f"BT /F1 18 Tf 72 720 Td ({text}) Tj ET"
    contents.append(stream)

objs = {}
# 1 catalog, 2 pages, 3..6 page objects, 7..10 content, 11 font, 12 outline root, 13.. bookmarks
n_pages = len(texts)
first_page_obj = 3
first_content_obj = first_page_obj + n_pages
font_obj = first_content_obj + n_pages
outline_root = font_obj + 1

kids = " ".join(f"{first_page_obj + i} 0 R" for i in range(n_pages))
objs[1] = obj(1, "<< /Type /Catalog /Pages 2 0 R /Outlines %d 0 R >>" % outline_root)
objs[2] = obj(2, f"<< /Type /Pages /Count {n_pages} /Kids [{kids}] >>")

for i in range(n_pages):
    pnum = first_page_obj + i
    cnum = first_content_obj + i
    objs[pnum] = obj(pnum, (
        f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] "
        f"/Resources << /Font << /F1 {font_obj} 0 R >> >> /Contents {cnum} 0 R >>"
    ))
    data = contents[i].encode()
    objs[cnum] = obj(cnum, f"<< /Length {len(data)} >>\nstream\n{contents[i]}\nendstream")

objs[font_obj] = obj(font_obj, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")

# Outline tree (sibling links must never cross a parent boundary, or readers
# walk the same entry twice):
#   root
#   ├── 0: Chapter 1 Vector Spaces   (page 1)
#   │     └── 1: 1.1 Linear Combinations (page 2)
#   └── 2: Chapter 2 Linear Maps     (page 3)
#         └── 3: 2.1 Matrix Representation (page 4)
bm = outline_root + 1
#   bm+0 Chapter 1, bm+1 subsection, bm+2 Chapter 2, bm+3 subsection

def dest(page_index):
    return f"[{first_page_obj + page_index} 0 R /Fit]"

objs[outline_root] = obj(outline_root,
    f"<< /Type /Outlines /First {bm} 0 R /Last {bm + 2} 0 R /Count 4 >>")

# bm+0: Chapter 1 — top level, one child, next is Chapter 2
objs[bm] = obj(bm, (
    f"<< /Title (Chapter 1 Vector Spaces) /Parent {outline_root} 0 R"
    f" /Prev null /Next {bm + 2} 0 R"
    f" /First {bm + 1} 0 R /Last {bm + 1} 0 R /Count 1 /Dest {dest(0)} >>"
))
# bm+1: 1.1 — only child of Chapter 1
objs[bm + 1] = obj(bm + 1, (
    f"<< /Title (1.1 Linear Combinations) /Parent {bm} 0 R"
    f" /Prev null /Next null /Dest {dest(1)} >>"
))
# bm+2: Chapter 2 — top level, one child, prev is Chapter 1
objs[bm + 2] = obj(bm + 2, (
    f"<< /Title (Chapter 2 Linear Maps) /Parent {outline_root} 0 R"
    f" /Prev {bm} 0 R /Next null"
    f" /First {bm + 3} 0 R /Last {bm + 3} 0 R /Count 1 /Dest {dest(2)} >>"
))
# bm+3: 2.1 — only child of Chapter 2
objs[bm + 3] = obj(bm + 3, (
    f"<< /Title (2.1 Matrix Representation) /Parent {bm + 2} 0 R"
    f" /Prev null /Next null /Dest {dest(3)} >>"
))

out = "%PDF-1.7\n"
offsets = {}
for n in sorted(objs):
    offsets[n] = len(out)
    out += objs[n]

xref_pos = len(out)
out += f"xref\n0 {max(objs) + 1}\n"
out += "0000000000 65535 f \n"
for n in range(1, max(objs) + 1):
    out += f"{offsets[n]:010d} 00000 n \n"
out += f"trailer\n<< /Size {max(objs) + 1} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n"

with open("sample-outline.pdf", "w") as f:
    f.write(out)
print("wrote sample-outline.pdf", len(out), "bytes")
