# 0012 · 项目即目录，路径即地址；知识页有自己的页签

日期：2026-12-09
状态：**已拍板**（用户 2026-12-09：真路径 + 多个项目对应不同真实地址 + 实时监控）

## 决定

1. **项目 = 磁盘上一个真实目录**。`projects.root_path` 存绝对路径且 **UNIQUE**：
   一个目录只能被一个项目登记，否则同一份文件会有两个地址。**项目之间不许嵌套**
   （里面 / 外面 / 相等都拒绝）——内层目录里的每个 md 同时也在外层的树里，
   就等于同一份文件被两个项目各登记一次。**工作区自己（或它的祖先）也不能当项目**：
   那样 `knowledge/`、`materials/` 会被当成人写的笔记扫进来。允许在库外
   （`~/notes/algebra`）——这就是"导入 md 笔记"的落地方式：不改名、不搬动、不删。
2. **概念属于恰好一个项目**。跨项目复用走前置关系与链接，不靠同一份文件出现在两处。
3. **路径即地址**：概念的正文是项目目录里的 `.md` 文件，子目录就是分组。
   `wiki_pages.path` 相对项目根、`UNIQUE(project_id, path)`。
   改标题 = 改名文件，改地址 = 移动文件 —— 同一个操作（`move_page`），概念 id 不变。
4. **分组不再是字段**：删掉 `concepts.domain`。分组 = 正文所在目录，由 `path` 推。
5. **知识页有自己的页签**：窗口页签条在知识页不画；打开的概念在知识页的页签条里
   （`knowledge_tabs`，随界面偏好持久化）。关掉最后一个 → 空态。
6. **知识页两级**：项目列表 → 项目内。顶栏的「新对话 / 导入材料」在知识页不出现；
   右栏属性检查器与「详情」按钮删掉。
7. **实时对账**：项目目录被外部增/删/改名，库要跟上（`crates/storage/src/watch.rs`）。
   外部删除只把页面标 `missing`，**不删行、不删概念、不删文件**。
8. **编辑草稿是 vim 式交换文件**：`<文件名>.swp` 与正文同目录，保存时删掉。
   库不记草稿；watcher 忽略 `*.swp` 与隐藏文件。

## 为什么

- 用户要的是"地址能在 Finder 里对得上"。一个 `domain` 字符串 + 一份 id 命名的文件
  （旧形状 `pages/page-<id>.md`）做不到这件事，而且 `domain` 与真实路径同时存在时，
  迟早有人只改一边。
- 概念是**身份**，文件是**位置**。把两者分开，改名/搬家就不伤身份；反过来，删文件
  也不该连带删身份（所以是 `missing` 而不是删除）。
- 知识页原来的窗口页签是"每个概念一张"，而对话页签是"对话页里自己一套"——
  同一个应用两种页签语义。现在统一成：**窗口页签只表示"开着的空间"，空间内部自己管页签**。

## 代价

- **工作区不再是一个可整体备份的目录**。正文权威层散在各个项目根下，备份 = 逐个项目根
  + 库（`AGENTS.md §2.2` 已补这一句）。
- **一次操作可能动两个地方**：改地址会 rename 文件再写库；失败要能把文件挪回去
  （`move_page` 与 `rename_concept` 都写了回滚路径）。
- **一个目录只能一个项目**：想让两个项目共享同一批笔记，只能靠软链或分叉。
- **外部改动是共享责任**：Finder 里改一个文件名，库会跟上（front-matter 的 `id` 认人）；
  但两台机器同时写同一个同步盘目录不在处理范围内。
- **知识页少了三块信息**（前置知识 / 前置链 / 学习证据）：服务层还在，界面没有入口。

## 守着它的事实

- `crates/storage/src/watch.rs::reconcile_project`：磁盘 ⇄ 库一次全量对齐；
  `an_external_rename_keeps_the_same_page`、`an_external_delete_marks_the_page_missing_and_keeps_the_link`。
- `crates/storage/src/store.rs::move_page`：移动 = rename + 更新行，失败挪回；
  `moving_a_page_renames_the_file_and_updates_the_path`。
- `apps/desktop/src/app/ui_tests.rs`：
  `the_knowledge_page_draws_no_window_tabs`、`closing_the_last_concept_tab_shows_the_empty_state`、
  `creating_from_the_dialog_writes_into_the_chosen_folder`、
  `the_knowledge_page_source_has_no_inspector`。

## 未决

- ~~Agent 建概念时落在哪个项目~~（2026-12-10 已收口）：`RunInput.project_id` 由界面传进
  工具注册，`CreateConcept` 走 `create_concept_in`，落在当前项目的**根目录**下
  （`<项目根>/<标题>.md`，分组由用户事后用「改地址」调整）。没有打开项目时仍退回老路径，
  并且老路径留下的概念会在启动时被 `sweep_orphan_concepts` 收掉。
- **多项目共享**、**同步盘冲突**、**资产（图片）路径**都没做。
- **归档**（把概念移进 `archive/` 并隐藏）只有改名/搬家，没有归档入口。
