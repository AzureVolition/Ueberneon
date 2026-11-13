---
ticket: WE-A5
map: wiki-evidence
labels: wayfinder:task
blocked_by: ['WE-A1-concept-evidence.md']
---

# A5 Wiki 树面板（文件系统式）

## Question

wiki 该不该有一个"文件系统那样"的面板？它的轴是什么？

已定：轴 = `concepts.domain` 的多级路径（`math/linalg/linear-algebra`），不是 `wiki_pages.path`
（后者按 id 命名，人看不懂）。

## 交付物

- 左侧树面板：按 domain 层级分组，可展开折叠，叶子是概念
- 每行显示状态徽标（暂定 / 正式 / 废弃）与依据数
- 行级右键菜单（与「⋯」按钮同一份菜单），含「转正式」「改 domain」「归档」
- **幽灵节点可见**：`math/linalg` 与 `math/linealg` 并存时能一眼看出并改掉

## 验收

新建一个 `math/linalg/vector-space` → 树上出现三级路径 → 右键把它移到 `math/geometry` →
树上旧路径消失、新路径出现，概念的其他属性不变。
