---
ticket: WE
map: wiki-evidence
labels: wayfinder:task
blocked_by: ['WE-A1-concept-evidence.md']
---

# A4 逃生口与解析器收口点

## Question

解析挂了还能不能读到原件？加第二种材料要动哪里？

要回答：材料"用外部程序打开原件"的入口放哪；解析器选择怎么从"材料服务硬持 PDF 解析器"
收敛成一处。

## 交付物

- 材料页/材料条目提供「打开原件」（`open_in_file_manager` 已有，接上材料路径）
- `MaterialService` 改持 `Box<dyn DocumentParser>`，选谁只由 `supports(mime)` 决定，
  调用点唯一

## 已定（原 WE-A 合并票的设计，2026-11-13 归档时并入）

- `MaterialService` 改持 `parsers: Vec<Box<dyn DocumentParser>>`，选谁只看 `supports(mime)`，
  调用点唯一；`parser_name` 由 parser 自己给（今天硬写 `"ueberneon-pdf/pdfium"`，
  `crates/material/src/lib.rs:818`；A2 起已有第二个实现 `"ueberneon-html/scraper"`）
- 逃生口两个入口：材料列表行 + 材料详情，都调 `open_in_file_manager`
  （今天是 `apps/desktop/src/app/pages/settings.rs:1033` 的私有函数，要提出来公用）
- `partial` / `failed` 的材料也必须有逃生口——半成品正是最需要它的时候
- 收口后 `parser_version` 要跟着 parser 走（`AGENTS.md` §2.2 的「四元组」里它是必填项）

## 验收

把一个解析失败的材料仍能用外部程序打开；新增一种材料实现时只改一处选择逻辑。
