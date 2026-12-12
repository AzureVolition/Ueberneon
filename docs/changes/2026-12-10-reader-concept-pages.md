# 2026-12-10 · 阅读窗口打开并编辑概念（一个大 md，不分页）

- 分支：`agent/reader-concept-pages`
- 状态：**待确认**（用户：阅读器可以打开、编辑概念；阅读器展示一个大 md）
- 前置：`agent/editor-swp-draft`（编辑草稿共用同一套 API）、`agent/concept-description`（摘要键要在渲染里被剥掉）

## 0. 一句话

阅读窗口今天只会开 PDF。这一票让它也能开**概念**：整篇 md 一屏滚到底（不分页），
有预览也有编辑，能保存；但**改不了状态**——状态仍然只能在知识页改。

## 1. 目标与验收标准

| 验收项 | 判定 | 证法 |
|---|---|---|
| 阅读窗口能开概念 | 从知识页「在阅读窗口打开」→ 第二个窗口里出现这个概念页签 | `a_concept_opens_in_the_reader_window` |
| 展示是一整个 md | 正文按 Markdown 渲染，滚动到底，没有分页控件 | `the_reader_renders_one_long_concept` |
| 能编辑能保存 | 编辑态改字 → 保存 → `.md` 变了、页签不关 | `editing_a_concept_inside_the_reader_saves_it` |
| 不能改状态 | 阅读窗口里找不到「修改中 / 已保存」的切换 | `the_reader_offers_no_status_switch` |
| 概念页签能恢复 | 关掉应用重开，阅读窗口回到上次的概念页签 | `reader_tabs_restore_concept_tabs` |
| 材料页签不受影响 | 概念与材料页签可以并存，顺序按打开顺序 | `material_and_concept_tabs_coexist` |
| 预览剥掉 frontmatter | 摘要与 id 不显示成正文 | 现有 `rendered_page_never_contains_its_frontmatter`（`ui_tests.rs:4444`） |

## 2. 设计

- **页签类型**：`ReaderTab` 现在是材料专用（`material_id` / `pages` / ……）
  （`apps/desktop/src/app/reader_state.rs:43-56`）。改成带目标的形状：
  `ReaderTarget::Material { id, pages, kind, blocks } | ReaderTarget::Concept { id, title }`，
  或者更小的步子：`target_kind: "material" | "concept"` + `target_id`，`pages` 对概念恒为 0。
  两种都行，选**后者**（改动面小），并在字段注释里写明「pages 只对材料有意义」。
- **窗口**：阅读窗口是第二个 `WorkspaceView`（`apps/desktop/src/app/shell/mod.rs:656-687`，
  `ViewChrome::Reader`、`tabs.clear()`、`restore_reader_tabs`）。新增
  `open_concept_in_reader(concept_id)`，与 `open_material` 同构。
- **渲染**：抽一个 `concept_doc_view`（预览渲染 + 编辑壳 + 摘要行 + 保存），
  知识页与阅读窗口共用。理由：`docs/product/capabilities-spec.md:211`
  「同一条 UI 写两份，修一份漏一份——这已经发生过一次」。
- **不分页**：正文就是一整篇 Markdown，滚动阅读。分页只在 Agent 的工具侧
  （`agent/agent-read-concept`），与这里无关。
- **编辑**：`Textarea` + 保存，写盘走 `save_page_content`；
  未保存草稿走 `.swp`（`agent/editor-swp-draft` 的 API）。恢复/丢弃的询问同样复用。
- **权限**：阅读窗口里没有任何状态切换控件，也没有项目/地址编辑——只有字与摘要。
- **偏好**：`prefs.reader_tabs` 现在是 `Vec<String>`（材料 id，`apps/desktop/src/app/prefs.rs:59`），
  改成 `Vec<{kind, id}>`；旧值按 material 读回（缺 `kind` 就是材料），老偏好不炸。

## 3. 范围 / 非目标

**范围内**：`apps/desktop/src/app/reader_state.rs`（页签目标）、
`apps/desktop/src/app/reading/{tabs,view,load}.rs`（概念渲染分支）、
`apps/desktop/src/app/shell/{mod,reader}.rs`（打开入口）、
`apps/desktop/src/app/knowledge.rs`（抽出共享的 `concept_doc_view`）、
`apps/desktop/src/app/prefs.rs`（页签恢复格式）、`docs/capabilities.md` 一行。

**非目标**：

- 给 md 做「第 3/12 页」式翻页（用户明确：阅读器展示一个大 md）。
- 在阅读窗口里改状态、改地址、改标题、建/删概念。
- 材料侧任何行为变化。
- 公式渲染的改进（沿用现有 `markdown_with_formulas` 路径）。

## 4. 现状核对（`path:line`，全部 `rg` 过）

- 阅读窗口 = 第二个 `WorkspaceView`：`apps/desktop/src/app/shell/mod.rs:640-687`；
  打开材料后 `view.tabs.clear()`、按偏好 `restore_reader_tabs`（`shell/mod.rs:663-680`）。
- 阅读页签是材料专用的：`ReaderTab { material_id, title, pages, kind, blocks }`
  （`apps/desktop/src/app/reader_state.rs:43-56`），激活判断用 `active_material_id`
  （`reader_state.rs:312-316`）。
- 恢复偏好的入参是 `&[String]`（材料 id）：`apps/desktop/src/app/reading/tabs.rs:34-40`，
  偏好字段 `prefs.reader_tabs: Vec<String>`（`apps/desktop/src/app/prefs.rs:59`）。
- 阅读窗口的渲染核心是 PDF：`apps/desktop/src/app/reading/view.rs:72`（`pdf_error`）。
- 知识页已有 md 预览与编辑器：`PageMode::Read / Edit`（`apps/desktop/src/app/knowledge.rs:309-416`），
  预览渲染入口 `ensure_page_render`（`knowledge.rs:389`）。
- 窗口级页签种类：`TabKind::{Knowledge, Material, Learning, Chat, Settings}`
  （`apps/desktop/src/app/mod.rs:94-109`）——概念不是一种窗口页签（`0012` 的决定）。
- 渲染前剥 frontmatter：`apps/desktop/src/app/mod.rs:341-350`。

## 5. 计划步骤

| # | 步骤 | 提交信息 |
|---|---|---|
| 1 | 本文件 | `docs(scope): 阅读窗口开概念` |
| 2 | 抽出 `concept_doc_view`，知识页改用它（行为不变，测试保持绿） | `refactor(desktop): 概念视图抽成共享件` |
| 3 | `ReaderTab` 加目标种类 + 概念页签的开关与激活 | `feat(reader): 概念页签` |
| 4 | 阅读窗口里的概念渲染（预览 + 编辑 + 保存 + swp） | `feat(reader): 在阅读窗口里读与改概念` |
| 5 | 页签偏好格式升级 + 兼容旧值 | `feat(reader): 概念页签可恢复` |
| 6 | 知识页「在阅读窗口打开」入口 | `feat(desktop): 概念送去阅读窗口` |
| 7 | 文档：capabilities 一行；WE-D 票作废说明 | `docs: 阅读窗口能开概念` |

## 6. 风险与回滚

| 风险 | 处理 |
|---|---|
| `ReaderTab` 字段语义被复用坏（`pages` 对概念无意义） | 只加 `target_kind`，概念页签 `pages = 0`，工具栏计数在概念页签上隐藏 |
| 两处编辑（知识页 / 阅读窗口）写同一文件 | 同一套 `save_page_content` + 同一套 `.swp`；watcher 回环抑制已存在（`crates/storage/src/watch.rs`） |
| 阅读窗口与知识页状态不同步（一个改了字，另一个还显示旧文） | 两个窗口各有独立视图，切回时重读页面正文（`load_into_editor` 现有行为）；不做实时广播（ADR 0012 已列非目标） |
| 偏好格式变更炸老用户 | 解析时缺 `kind` 视为材料 |

回滚：去掉概念页签分支，阅读窗口回到只开材料；偏好新格式对旧代码不可读，但只影响恢复，不影响数据。

## 7. 待确认的小决定

1. **入口文案与位置**：知识页页签条右侧一个「在阅读窗口打开」按钮（推荐），还是行级菜单里加一项？
2. **阅读窗口里新建概念**：不做（推荐）。
3. **`ReaderTarget` 用枚举还是 `kind + id` 两字段**：推荐 `kind + id`（改动面小，先跑通）。

## 8. 验证

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/reader-concept-pages
cargo fmt -p ueberneon-desktop
cargo check -p ueberneon-desktop
cargo test  -p ueberneon-desktop
```

只能人眼看的：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/reader-concept-pages
scripts/dev-desktop.sh
```

知识页打开一个概念 → 「在阅读窗口打开」→ 滚动读完一篇长正文（不分页）→ 切编辑改一句 →
保存 → 回到知识页看是不是同一份文字；顺带确认阅读窗口里找不到状态切换。

## 9. 实际结果（实施后回写，2026-12-10）

用户追加了一条更窄的规则：**只有「对话内打开的概念编辑器」里的改动要送进上下文，
知识页 / 独立阅读窗口的修改不送。**

| 位置 | 改动 |
|---|---|
| `apps/desktop/src/app/reader_state.rs` | `ReaderTab` 多一个 `target_kind`（`material` / `concept`）、`ReaderTab::concept()`、`active_is_concept` / `active_concept_id` |
| `apps/desktop/src/app/reader_pane.rs` | 概念页签的渲染分支（预览用 `markdown_with_formulas`，编辑用 `Textarea`）、载入/脏标记/保存；保存时**只有 `ReaderHost::Chat` 才**把改动记进 `session_concept_edits` |
| `apps/desktop/src/app/shell/mod.rs` | `open_concept_in_reader`：复用已开的阅读窗口，没有就新开一个 |
| `apps/desktop/src/app/pages/knowledge.rs` | 知识页页签条右侧「在阅读窗口打开」 |
| `migrations/0024` + `store` | `session_concept_edits`（一次性事件）、`add_session_concept_edit` / `take_session_concept_edits`（取走即删） |
| `crates/agent/src/chat.rs` | `SourceKind::ConceptEdited` + `concept_edits_as_source`：小改动给 diff（≤40 行），大改动给改后的全文（≤4000 字符） |
| `apps/desktop/src/app/agent_loop.rs` | 提问时先把这轮攒下的改动取出来插在 sources 最前面，编号重排 |

### 两个实现上的坑（都写进代码注释了）

1. **草稿对话也能改概念**：`session_concept_edits.session_id` 一开始挂了
   `REFERENCES agent_sessions(id)`，于是还没落库的草稿对话里保存会被**静默丢掉**
   （外键失败 + 我们忽略了错误）。改成不挂外键，删会话时显式清。
2. **`save_concept` 不碰 shell**：测试里从宿主更新里调进来，`set_status` 会重入
   同一个借用直接 panic。改成返回 `Result<i64>`，状态栏那句话由监听器说。

### 与计划的偏差

- 计划里写「抽出共享的 `concept_doc_view`」，实际先在阅读面板里落了一份概念视图，
  知识页那份没动。两处的差别是**可接受的**（阅读器没有状态切换、没有依据区），
  但「同一份 UI 写两份」的账记在这里，下次动概念视图要一起看。
- 概念页签的正文不分页、不检索、不显示依据——阅读器里只是"读和改这一篇"。

### 验证

```
cargo check --workspace      0 error
cargo test  --workspace      771 passed / 0 failed
```

新增测试：`a_concept_opens_in_the_reader_pane_and_saves_edits`、
`the_reader_concept_view_offers_no_status_switch`（源码守卫）、
`only_the_chat_hosted_reader_reports_concept_edits`、
`session_concept_edits_are_taken_once`、`concept_edits_become_one_source_with_a_diff`。

## 10. 按 grill 的答案重做（2026-12-10）

用户答完五问，落点从"独立阅读窗口"改成"对话里的概念列表"：

| # | 结论 | 落地 |
|---|---|---|
| Q1 | 对话里给一个「这段对话碰过的概念」列表，点开能看能改 | 新表 `session_concepts`（0025）；对话 dock 的选择器顶部多一节「这段对话里的概念」；点一条 → 在**对话自己的**阅读面板里打开（`open_concept_in_chat_reader`） |
| Q2 | 只发「用户改过的概念列表」 | `concept_edits_as_source` 改成清单：每行 `- 标题（+N −M 行）`，**不给 diff、不给全文**；正文让模型 `ReadConcept` 现读 |
| Q3 | 下一轮提问时告知 | `ask_with_provider` 里取走（不变） |
| Q4 | 独立窗口不做这一件 | 删掉 `open_concept_in_reader` 与知识页「在阅读窗口打开」；知识页的编辑本来就不记 |
| Q5 | 取走即删 | `take_session_concept_edits`（不变） |

「碰过」怎么记：Agent 的 `CreateConcept` / `EditConcept` 成功后写一行
（`register_concept_tools` 多一个 `session` 参数，来源是 `input.session_id`）；
人在 dock 里打开一条也写一行。同一个概念只占一行（主键 `(session_id, concept_id)`）。

顺带：`session_concepts` 与 `session_concept_edits` 都不挂外键（草稿对话也有 id），
删会话时两张表显式清。

测试：`creating_and_editing_record_the_concept_on_the_conversation`、
`the_dock_lists_the_concepts_this_conversation_touched`（真去点列表项，断言不开独立窗口）、
`only_the_chat_hosted_reader_reports_concept_edits`、
`concept_edits_become_one_source_with_a_diff`（改成清单断言）。

## 11. 没点保存就发消息：先把对话里的改动落盘（2026-12-10）

用户：「我没有保存,他回复 能看到当前保存的正文,看不到编辑历史」。

原来只有**点保存**才记一条改动事件。于是"改了没存就发消息"这种最自然的动作下，
agent 读到的还是旧正文，而清单里什么都没有——用户看到的正是这句。

改法：`ask` 在发送前调 `flush_chat_concept_edits`——

- 只看**对话自己的**阅读面板，而且只在那条是概念页签且 `concept_dirty` 时动手；
- 落盘（`save_concept`，它自己会在 Chat 宿主上记一条改动事件）；
- 状态栏说一句「已保存你在对话里改的「X」 vN」。

知识页、独立阅读窗口里的未保存改动**不动**——它们本来就不该进对话。

测试：`sending_flushes_the_concept_edited_inside_the_conversation`、
`ask_flushes_concept_edits_before_running`（源码守卫：这一步真的挂在 `ask` 上）。

## 12. 清单里加一小段 diff（2026-12-10）

用户问：只留"改过的文件列表"够不够，有没有必要带 diff。

**必须带一段**，理由是**改前状态没有第二条路能拿到**：`ReadConcept` 只读得到
改后的正文，磁盘上没有版本历史（`save_page_body` 只把 version 加一）。
所以只给清单的话，用户问「我刚改了什么」，模型只能读出"现在是这样"，
答不出"你把哪句换掉了"——那正是这种情况下最常问的问题。

但也**只带一小段**，三条限制都在 `concept_edits_as_source` 里写死：

| 限制 | 值 | 为什么 |
|---|---|---|
| 带 diff 的概念条数 | 前 3 条 | 其余只报 `+N −M 行` |
| 每条概念的行数 | 12 行，超出写「…… 还有 N 行」 | 概念正文本来就短，超过就是大改 |
| 一次最多列 | 8 条（其余报总数） | 上下文预算 |

仍然**不灌整篇正文**：要全文让模型 `ReadConcept` 现读（那读的是最新版）。

另一条路是把正文历史存进库，让 `ReadConcept` 能读旧版本——那是另一张表、另一套
重建规则，代价远大于这 12 行 diff，这次不做。

测试改成断言「有 -/+ 行、超大改动只给 12 行 + 还有多少行」。

## 13. 清单压缩 + 行号（2026-12-12）

用户看到注入的内容后提了两点：前两句冗余、diff 能不能带行号。

现在模型收到的是：

```
[1] (改动) 1 条概念
- 生物化学的五条中心原则（Lehninger Ch.1）（+1 −1 行）
    -7 是不是太多了
    +7 是不是太多了 我想减少些
（要完整正文就用 ReadConcept，它读的是最新版。）
```

- 标题只说「N 条概念」，`SourceKind` 的标签从「你改过的」改成「改动」——
  原来 `[1] (你改过的) 你在对话里改过 1 条概念` 一句话说了两遍。
- 正文直接进列表，开头不再有一句引言。
- **行号**：`DiffLine` 本来就带 1 起的 `old_line` / `new_line`，直接印出来
  （`-7` 是改前第 7 行，`+7` 是改后第 7 行）。模型因此能说「第 7 行」。
- 结尾一句提示（`ReadConcept` 读最新版）留在最后，不再挤进标题。
