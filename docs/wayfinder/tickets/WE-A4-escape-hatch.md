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

## 验收

把一个解析失败的材料仍能用外部程序打开；新增一种材料实现时只改一处选择逻辑。
