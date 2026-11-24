# WE-A 依据链与材料入口（已归档）

日期：2026-11-13
来源 ticket：`docs/wayfinder/tickets/WE-A-evidence.md`（已拆掉）
map：`docs/wayfinder/wiki-evidence.md`
分支：`agent/we-a-evidence-chain` ｜ worktree：`.worktrees/we-a-evidence-chain`

> **归档说明（2026-11-13）**：这张合并票被拆成 A1–A6（`docs/wayfinder/wiki-evidence.md`），
> 本文件不再是实施依据。仍然有效的设计要点已并入:
> `tickets/WE-A2-web-fetch.md`（快照元数据落点、网页段落视图、挂依据选段）、
> `tickets/WE-A3-citation.md`（`[n]` 编号与 linkify 规则）、
> `tickets/WE-A4-escape-hatch.md`（解析器收口、逃生口两个入口）。
> 已落地的部分见 A1（依据表与状态闸门）与 `agent/we-a2` 的两个 commit。

## 0. 一句话

**让「一个概念凭什么」变成库里能查、正文里能点、状态闸门能卡的一件东西；顺便把网页取材料这条路补上。**

## 1. 目标与验收

ticket 给的验收：

> 建概念 → 网页取依据 → 正文出现 `[1]` → 点开跳材料 → 才能转正式。
> 另：解析全挂的材料仍能打开原件。

拆成可核对的小条：

| # | 验收 | 怎么验 |
|---|---|---|
| V1 | 新建概念落 `provisional` | 库里 `concepts.status = 'provisional'`，界面显示「暂定」 |
| V2 | 网页搜索 → 选中一条 → 落成 `web_snapshot` 材料，原件文件与 URL/抓取时间都在 | 材料列表出现该材料，`materials/originals/<id>/original.html` 存在 |
| V3 | 该材料产出段落块，块能被挂成某概念的依据 | `concept_evidence` 有行；依据面板列出「标题 · 第 k 段」 |
| V4 | 正文里 `[1]` 渲染成可点的 chip，点了跳到材料对应位置 | 点击后材料标签激活并定位（PDF: 页 + 高亮；网页: 段落） |
| V5 | 没有依据时无法转正式；有 ≥1 依据且人点了才转 | 按钮在无依据时禁用并给出原因；服务层直接报错 |
| V6 | 解析全挂的材料仍能「用外部程序打开原件」 | 材料页有入口；`partial`/`failed` 的运行也在 |

非验收（写了不算过）：不做 HTML 排版还原、不做网页正文自动摘要、不做批量爬取。

## 2. 现状（每句都核过，`rg` 输出为凭）

| # | 现状 | 位置 |
|---|---|---|
| S1 | 概念没有依据表；全仓库 `concept_evidence` 只在 docs 里出现（`.rs`/`.sql` 命中 0） | `rg concept_evidence --include=*.rs --include=*.sql` → 0 |
| S2 | 新建概念默认直接落 `Active` | `crates/storage/src/store.rs:221`、`crates/storage/src/store.rs:297` |
| S3 | 「转正式」没有任何前置检查，直接 `UPDATE` | `crates/storage/src/store.rs:328` |
| S4 | 候选晋升无条件把概念设成 `Active` | `crates/knowledge/src/lib.rs:293` |
| S5 | 概念状态在界面上从不显示；`pages/knowledge.rs` 里没有 `status` 字样 | `apps/desktop/src/app/pages/knowledge.rs` |
| S6 | 正文走 `TextView::markdown`，全仓库没有任何链接点击处理 | `apps/desktop/src/app/mod.rs:4056`；`rg on_link_click apps/ crates/` → 0 |
| S7 | 但宿主组件本身支持拦截链接点击 | `~/.cargo/registry/.../gpui-component-0.9.1/src/text/compat.rs:181` `on_link_click` |
| S8 | 材料服务直接持有 `PdfParser` 具体类型，只有一个调用点 | `crates/material/src/lib.rs:518`、`crates/material/src/lib.rs:714` |
| S9 | `DocumentParser` trait 已存在（`supports` + `parse_with_progress`），但只有一个实现 | `crates/material/src/lib.rs:314`、`crates/material/src/lib.rs:368` |
| S10 | 导入入口只认 PDF，别的一律拒绝 | `crates/material/src/lib.rs:967`（`mime_for`，`:970` 只匹配 `application/pdf`） |
| S11 | 阅读路径绑死 PDF：`page_text` 直接 `ueberneon_pdf::open` | `crates/material/src/lib.rs:571` |
| S12 | 材料页没有「打开原件」入口（`materials.rs` 里 `原件` 命中 0） | `apps/desktop/src/app/pages/materials.rs` |
| S13 | 只有设置页能打开目录，函数是私有的 | `apps/desktop/src/app/pages/settings.rs:1033` |
| S14 | 设置页没有网页获取分区（`网页`/`token` 命中 0） | `apps/desktop/src/app/pages/settings.rs` |
| S15 | 已有的 0600 写入与 Debug 打码可以照抄 | `apps/desktop/src/app/model.rs:744`、`apps/desktop/src/app/model.rs:55` |
| S16 | 候选依据已有「按页码跳材料」的现成路径，可当依据面板的样板 | `crates/storage/src/store.rs:3181`、`apps/desktop/src/app/mod.rs:3046` |
| S17 | `providers` 现有两个实现都是书目来源（公版书/开放教材），不是网页搜索 | `crates/providers/src/lib.rs:33` `default_providers` |
| S18 | 把概念变 `active` 的老路径有两处，都不看依据、也不复制候选依据：① 候选页「沉淀到 Wiki」→ `knowledge.promote_candidate`；② 计划页「提升为概念」→ 提案审批 → `apply_create_concept_proposal`（SQL 里硬写 `'active'`） | ① `apps/desktop/src/app/mod.rs:3054` → `crates/knowledge/src/lib.rs:240` → `:293`；② `apps/desktop/src/app/mod.rs:2455` → `crates/storage/src/store.rs:4064` → `:4365`，`'active'` 在 `:4442` |
| S19 | 删块的唯一路径是 `discard_run`，只被「修复半截导入」调用；已完成的 run 目前没有重建路径 | `crates/storage/src/store.rs:1695`；调用点 `crates/material/src/lib.rs:708` |
| S20 | 批准（= 正文保存生效）今天只发生在提案中心页，**对话里没有**；按 `0001` §3 它属于 C 块 | `apps/desktop/src/app/pages/proposals.rs:922` → `apps/desktop/src/app/mod.rs:2764` |
| S21 | 右侧已有详情检查器（`attributes_pane`，300px、可隐藏），目前只放前置知识 / 前置链 / 学习证据；它是 `0001` §3 里「右侧工作区」的雏形 | `apps/desktop/src/app/pages/knowledge.rs:158`、`apps/desktop/src/app/mod.rs:6189` |

## 3. 范围

**做**：

1. 迁移 `0011_concept_evidence.sql` + Store 的依据读写
2. 概念默认 `provisional`；转正式需要 ≥1 依据且只能人工
3. 解析器选择收口到一处（`Box<dyn DocumentParser>` + `supports`）
4. `HtmlParser` + `web_snapshot` 材料导入（原件文件 + URL + 抓取时间）
5. 网页搜索 provider（DuckDuckGo 无 token / Brave 需 token）+ token 配置（0600、打码、不落 SQLite）
6. 设置页「网页获取」分区
7. 概念页：状态 chip + 「转正式」按钮
8. 概念依据面板：列依据 / 加依据 / 点依据跳材料
9. 正文 `[n]` → 可点 chip
10. 材料页「用外部程序打开原件」；`web_snapshot` 的段落阅读视图

**不做**：

- HTML/网页的排版还原（样式、图片、脚本、表格）
- 网页正文抽取的启发式调参（readability 那一套）
- 批量抓取 / 站点地图遍历 / 定时刷新快照
- 依据的自动生成（Agent 猜哪些块支撑哪句话）——本 ticket 只做人工挂
- 依据删除/编辑的历史留痕（用 `created_at` 记「什么时候挂的」）
- `docx` / `epub` / `plain_text`（spec §2.2 已降级）

## 4. 数据与接口

### 4.1 迁移 `0011_concept_evidence.sql`

```sql
CREATE TABLE IF NOT EXISTS concept_evidence (
    concept_id TEXT NOT NULL REFERENCES concepts(id),
    block_id   TEXT NOT NULL REFERENCES document_blocks(id),
    created_at TEXT NOT NULL,
    PRIMARY KEY (concept_id, block_id)
);
CREATE INDEX IF NOT EXISTS idx_concept_evidence_block ON concept_evidence(block_id);
```

- 与 `candidate_evidence`（`migrations/0001_init.sql:186`）同构，只是去掉了 `evidence_type`：概念的依据只有「哪一段」这一种，分类留到真有第二类时再加。
- 主键 `(concept_id, block_id)` 让重复挂同一条依据变成幂等（`INSERT OR IGNORE`）。
- **只追加**，不改 `0001`–`0010`。

### 4.2 迁移 `0012_web_snapshots.sql`

```sql
CREATE TABLE IF NOT EXISTS web_snapshots (
    material_id    TEXT PRIMARY KEY REFERENCES materials(id),
    url            TEXT NOT NULL,
    fetched_at     TEXT NOT NULL,
    content_sha256 TEXT NOT NULL,
    title          TEXT
);
```

为什么单独一张表而不是给 `materials` 加列：`materials` 是所有类型的公共表，塞 HTML 专属字段会让「未知类型读到 NULL」变成常态；而 spec §2.2 说「类型的权威是代码里的枚举，读到未知值必须报错」，所以专属字段放专属表。

### 4.3 Store / 服务接口

| 层 | 新接口 | 作用 |
|---|---|---|
| `storage` | `add_concept_evidence(concept_id, block_id)` | 幂等写入 |
| `storage` | `concept_evidence(concept_id) -> Vec<EvidenceRef>` | 依据列表（含材料标题、页码、locator、片段） |
| `storage` | `concept_evidence_count(concept_id) -> i64` | 闸门用 |
| `storage` | `remove_concept_evidence(concept_id, block_id)` | 挂错了能撤 |
| `storage` | `create_web_snapshot_material(...)` | 写 `web_snapshots` + 复用材料写入 |
| `knowledge` | `set_concept_status` 增加闸门 | `Active` 时要求 `concept_evidence_count > 0` |
| `knowledge` | `promote_candidate` 先复制 `candidate_evidence` → `concept_evidence` | D18 记的「一次性复制」 |
| `material` | `parsers()` / `parser_for(mime)` | 解析器唯一收口点 |
| `material` | `import_web_snapshot(url, html, title, fetched_at)` | 网页落成材料 |
| `providers` | `WebSearch` trait + `DuckDuckGoProvider` / `BraveProvider` | 网页搜索 |

`EvidenceRef` 至少要有：`block_id`、`material_id`、`material_title`、`material_type`、`page: Option<u32>`、`snippet: String`、`locator_json`。这样跳转不需要二次查库。

### 4.4 正文 `[n]` 的编号规则

- `[n]` 的 `n` = 该概念依据按「材料标题 → 页码 → block_order」排序后的序号（1-based），**渲染时算**，不写进 Markdown。
- 渲染顺序：公式替换（现有 `renderable_body`）→ 依据 linkify → 交给 `TextView::markdown`。
- 替换只发生在「非行内代码、非代码块、非已链接文本」的位置；`[1]` → `[1](pkos-evidence:<block_id>)`，`on_link_click` 拦截 `pkos-evidence:` 前缀。
- 依据不足时正文里出现 `[3]` 而只有 2 条依据 → 保留原文并在页头提示「正文引用了不存在的依据 3」。
- 为什么不用自定义语法（如 `[[ev:id]]`）：正文是 Markdown 文件，用户手写；`[n]` 是学术写作里已有的写法，改造成本最低。代价是「重新排序会让编号漂移」，这条写进风险。

## 5. 计划步骤（一步一个 commit，每步 HEAD 可编译）

| 步 | commit | 内容 | 验证 |
|---|---|---|---|
| 1 | `schema(storage): concept_evidence 表` | 迁移 0011 + Store 读写 + 测试 | `cargo test -p ueberneon-storage` |
| 2 | `schema(storage): web_snapshots 表` | 迁移 0012 + 写入/读取 + 测试 | 同上 |
| 3 | `feat(knowledge): 概念默认暂定，转正式需要依据` | 默认 `Provisional`；`set_concept_status` 闸门；晋升时复制候选依据 | `cargo test -p ueberneon-knowledge`、`-p ueberneon-storage`、`-p ueberneon-agent` |
| 4 | `refactor(material): 解析器选择收口到一处` | `parsers: Vec<Box<dyn DocumentParser>>` + `parser_for`；`parser_name/version` 由 parser 提供 | `cargo test -p ueberneon-material` |
| 5 | `feat(material): HTML 解析与 web_snapshot 导入` | `HtmlParser` + `import_web_snapshot` + 段落/章节/定位 | 同上 |
| 6 | `feat(providers): 网页搜索 provider 与 token 配置` | `WebSearch` trait、DDG、Brave、`web.json`（0600、打码） | `cargo test -p ueberneon-providers` |
| 7 | `feat(desktop): 设置页网页获取分区` | provider 行 + token 输入 + 状态 | `cargo test -p ueberneon-desktop` |
| 8 | `feat(desktop): 概念状态与转正式闸门` | 右栏检查器里加状态行 + 「转正式」（无依据时禁用并写原因），**不放正文页头** | 同上 |
| 9 | `feat(desktop): 概念依据面板` | 右栏检查器：列依据 / 加依据 / 删 / 点依据跳材料 | 同上 |
| 10 | `feat(desktop): 正文依据 chip 与跳转` | linkify + `on_link_click` + 定位 | 同上 |
| 11 | `feat(desktop): 材料打开原件与网页段落视图` | 逃生口 + `web_snapshot` 文本阅读 | 同上 |
| 12 | `docs: WE-A 收口` | `docs/capabilities.md` 6 行 + spec 偏差回写 + 本文档收尾 | `cargo test -p ueberneon-desktop --test capabilities_evidence` |

步 11 是票面「另：解析全挂的材料仍能打开原件」，所以它不能挪到最后之外的任何位置——它必须在合并前落地。

### 5.1 权限落点（按已拍板的切分，不自己发明）

`docs/decisions/0001-need-review.md` §3 已经把权限切完了，本节只是把 A 的入口摆到对应的格子里：

| 地方 | 能做什么 | A 块要做什么 |
|---|---|---|
| 对话 | 读、改草稿、批注、**批准/拒绝提案**（= 正文保存生效） | 不做（属 C 块；今天批准只在提案中心页，`apps/desktop/src/app/pages/proposals.rs:922`） |
| 独立编辑窗口 | 改字 | 不做（属 D 块） |
| **右侧工作区** | **状态变更（暂定→正式）、结构变更（改关系、**晋升候选**、接受/拒绝关系）** | 把状态行 + 依据面板放进现有右栏检查器（`apps/desktop/src/app/mod.rs:6189`），D 块再把它升级成完整工作区 |

所以「正文页头的状态 chip + 转正式按钮」是我上一版的偏差，已删：正文区只负责改字与 `[n]` 呈现，不承担状态权。

## 6. 涉及文件

| 文件 / crate | 改什么 |
|---|---|
| `migrations/0011_concept_evidence.sql` | 新表 |
| `migrations/0012_web_snapshots.sql` | 新表 |
| `crates/storage/src/lib.rs` | `MIGRATIONS` 追加两条 |
| `crates/storage/src/store.rs` | 依据读写、`create_concept` 默认状态、快照写入 |
| `crates/domain/src/lib.rs` | 需要的话加 `EvidenceRef` / `WebSnapshot`（优先放 storage，别把纯 IO 结构塞进 domain） |
| `crates/knowledge/src/lib.rs` | 状态闸门、晋升复制依据 |
| `crates/material/src/lib.rs` | 解析器收口、`import_web_snapshot`、类型参数化 |
| `crates/material/src/html.rs` | 新：`HtmlParser` |
| `crates/providers/src/web.rs` | 新：`WebSearch` + DDG + Brave |
| `apps/desktop/src/app/webcfg.rs` | 新：`web.json` 读写（0600、打码），照 `model.rs` 的写法 |
| `apps/desktop/src/app/pages/settings.rs` | 网页获取分区 |
| `apps/desktop/src/app/pages/knowledge.rs` | 右栏子页签只调入口；状态与依据落在 `attributes_pane` |
| `apps/desktop/src/app/mod.rs` | `attributes_pane` 加状态行与依据面板；linkify、`on_link_click`、事件处理 |
| `apps/desktop/src/app/pages/materials.rs` | 打开原件、网页段落视图 |
| `docs/capabilities.md` | 6 行状态与证据 |
| `docs/product/capabilities-spec.md` | 若实现与 spec 有偏差，回写偏差 |
| `docs/wayfinder/tickets/WE-A-evidence.md` | 结论一节 |

依赖变化：`crates/material` 需要 HTML 解析（建议 `scraper`，已在依赖树里的 `html5ever` 之上）。`crates/providers` 已有 `reqwest`（`crates/providers/Cargo.toml:12`），网页抓取不需要新依赖。

## 7. 风险与回滚

| 风险 | 说明 | 缓解 |
|---|---|---|
| **将来加重建时依据会被一起打掉** | 删块的唯一路径是 `discard_run`（`crates/storage/src/store.rs:1695` `DELETE FROM document_blocks`），今天只被「重复导入同一份文件、且上次 run 卡在 pending/running/failed」的修复分支调用（`crates/material/src/lib.rs:708`、`crates/storage/src/store.rs:1676`）。已 `completed`/`partial` 的 run 的块，今天没有任何代码会删——**重建本身还不存在**（`docs/capabilities.md` 「解析重建的判定」= 不存在）。风险的是将来实现重建时 | 迁移里不写 `ON DELETE CASCADE`：删块被外键 RESTRICT 挡住，宁可报错也不静默丢依据；将来重建实现时必须先查依据并提示「这份材料上有 N 条依据」（与 `AGENTS.md` §2.2 OCR 例外同性质） |
| `[n]` 编号漂移 | 依据增删会让正文里的 `[n]` 指到别处 | 页头显示引用数与依据数的差；「重新编号」不做自动写回 |
| `[n]` 误伤 | 数学下标 `x[1]`、代码 `arr[0]` 会被替换 | 只在行内非代码区域替换；单测覆盖代码块、行内代码、公式 |
| 网页抓取的法律/边界 | 抓的是搜索结果页，可能是动态站点 | 只抓用户点选的那一条，限大小（复用 `MAX_DOWNLOAD_BYTES`）、限超时；不做批量 |
| token 泄漏 | 新配置文件 | `0600` + `Debug` 打码 + 不落 SQLite（照 `model.rs`） |
| DuckDuckGo 端点变动 | HTML 端点非官方 API，随时可能变 | provider 失败只影响该 provider；错误显式回给设置页；Brave 作为有 token 的稳定替代 |
| 迁移写错 | 只追加，出错不能改 | 0011/0012 都写成幂等；`migrations_apply_on_fresh_db` 与新测试同时跑 |

回滚：每个 commit 独立可 revert。迁移文件一旦合并就不能回退（`AGENTS.md` §2.8），所以第 1、2 步的 SQL 必须先在本 worktree 的空库上跑过两遍（幂等验证）。

## 8. 验证命令

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/we-a-evidence-chain
cargo fmt -p ueberneon-storage -p ueberneon-knowledge -p ueberneon-material -p ueberneon-providers -p ueberneon-desktop
cargo check -p ueberneon-storage -p ueberneon-knowledge -p ueberneon-material -p ueberneon-providers
cargo test  -p ueberneon-storage
cargo test  -p ueberneon-knowledge
cargo test  -p ueberneon-material
cargo test  -p ueberneon-providers
cargo test  -p ueberneon-desktop
cargo test  -p ueberneon-desktop --test capabilities_evidence
```

硬要求（`docs/decisions/0003-process.md` §4）：

- 每条「已修」都要对得上一条 `rg` 输出
- 「修好了」必须附一条**在 bug 形状下会红的测试**：闸门测试要能在把闸门删掉后变红；linkify 测试要能在把替换关掉后变红

手动验证（合并前请你自己点一遍，我这边只能做到 `半通`）：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/we-a-evidence-chain
scripts/dev-desktop.sh
```

## 9. 需要你拍板的决策点

| # | 问题 | 我的建议 | 备选 |
|---|---|---|---|
| **D0** | **存量概念怎么处理**（`0002` §4 列为「阻断 A 落地」） | 全降 `provisional`，并在迁移里把降过的 id 写进 `audit_logs`，可回滚 | 惰性校验（只在下次编辑/引用时要求补依据），代价是「名义正式、实际无依据」长期存在 |
| D1 | 网页搜索的 token 存哪 | 新文件 `~/.ueberneon/web.json`（与 `llm.json` 同款：0600、打码、不落库）。spec §2.3 明确「抓取 provider 与模型 provider 不混」，文件分开才不会一次误改两样 | 塞进 `llm.json` 的一个新字段，少一个文件 |
| D2 | `web_snapshot` 这轮怎么「读」 | 材料页右侧列段落，点段落高亮；不做 HTML 排版。符合 spec §2.2「文本渲染」 | 现在就做 HTML → Markdown 渲染（工作量大、收益低） |
| D3 | 两条老晋升路径怎么处理 | **只改落点，不改入口**：两条都落 `provisional` + 复制 `candidate_evidence` → `concept_evidence`；入口收敛（候选子页/提案页 → 对话里「待你拍板」）属 C/D 块，A 不动 | 删掉候选页直写路径（跨到 C/D 的范围） |
| D4 | `[n]` 的语义 | 渲染时按依据顺序算；正文只写 `[n]` | 编辑器插入带 id 的引用语法（`[[ev:<id>]]`），稳但正文可读性差 |
| D5 | 范围 | 12 步全做（一个分支，按表顺序提交） | 拆成两张票：先做 1–5 + 8–10（库与依据链），网页搜索 provider 与设置页另开一张（对应 6–7） |

## 9.1 本文档里每句话的来处

| 内容 | 来源 |
|---|---|
| 交付物清单（表、`[n]`、网页、闸门、逃生口、收口点） | `docs/decisions/0002-refactor.md` §1.A 与 §完成判据；`tickets/WE-A-evidence.md` |
| 「依据/闸门/网页三段必须一起做」 | `0002` §1.A 「1–3 是同一件事的三段」；`0001` §2.1 |
| 权限落点（对话 / 编辑窗口 / 右侧工作区各能做什么） | `0001` §3，用户 2026-11-13 拍板 |
| 「对话即工作面」「提案页退为审计历史」 | `0001` §1 / §2.2，属 C 块，本文不碰 |
| 存量概念这个阻断 | `0002` §4 |
| S1–S21 的现状断言 | 本次 `rg` / `sed` 核过的代码行号（见 §2） |
| 新表结构、`[n]` 编号、风险与缓解 | 本文档提出，待你拍板（§9） |

## 10. 进度

（实现过程中回填：实际改动、测试结果、偏差、未做项）

- [ ] 待你确认后开始
