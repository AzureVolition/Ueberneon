# 计划评审：retro-capabilities

- 计划：`docs/changes/2026-11-13-retro-capabilities.md`
- 结论：**需修改**（blocker 10 / concern 8 / suggestion 3）——0 blocker 才开工

主判断：**方向对（进度真相进仓库、证据可机械校验），但三处量化前提是错的，且新权威的四态在「留痕 / 偏移」之间没有判定规则**。
不改这十条，写出来的是「又一份自称权威、但同样能被扫成绿灯的表」。

## 发现

| # | 级别 | 位置 | 问题 | 依据 | 建议 |
|---|---|---|---|---|---|
| 1 | blocker | §0 事实 1 / D3 / §8 决策点 2 | 「§六（139 个 ✅）」错 30 条：§六 只有 **109** 行 ✅，139 是**全文**数字。D3 的「139 个 ✅ 只有 1 处诚实标注」和 §8.2 的「把 §六 的 139 条逐条搬进来」都建立在这个数上，工作量与说服力都被放大 | `grep -o '✅' docs/prd-v1-alignment.md \| wc -l` = 139（全文）；`NR>=196&&NR<=542` = **109**（§六）；分节：§一 8 / §三 5 / §四 9 / §五 4 / §六 109 / §八 3 + 标题 1 | 全部改成「§六 109 行 ✅（全文 139）」；§8.2 的选项按 109 重估成本 |
| 2 | blocker | §0 事实 1 / D1 | refactor-plan 的 18 个 ✅ **不在 §11–§20**：§6 有 3 个、**§13「当前下一步」有 5 个**。§13 本身就是一份「当前下一步」清单，D1 把它整体「退为决策档案」后，那 5 个 ✅ 和 2 行未标注事项会变成第二份过期权威——正是 D1 要消灭的形态 | `docs/refactor-plan.md` ✅ 分布：§6×3、§11×3、§12×1、§13×5、§18×6；§13 表在 `:489-499`（其中「`learning_events` 时间线」一行未标注） | 改成「§6 / §11–§13 / §18」，并单独写一句 §13 的处置（顶部加「历史，下一步见 `docs/capabilities.md`」） |
| 3 | blocker | §2 非目标第 3 条 | 「`json_extract(locator_json,'$.page')` 只对 PDF 成立，三处」低估 4 倍以上：实际 **14 处调用** + **一个表达式索引** + **一个守卫测试**。而 `0008` 已提交（§2.8 只追加），多类型化必须新写迁移重建索引，且查询里的表达式要逐字一致才命中——这是 schema 级债，不是改 SQL | `crates/storage/src/store.rs` 13 处 + `crates/storage/src/lib.rs:186` 1 处；索引 `migrations/0008_lookup_indexes.sql:27-28`（`idx_blocks_page ON document_blocks(json_extract(locator_json, '$.page'))`）；拼写守卫 `crates/storage/src/lib.rs:181-192`、`store.rs:1767-1768` | 该条改成「14 处调用 + `idx_blocks_page` 表达式索引 + 拼写守卫测试，多类型化需新迁移重建索引」；否则下一张 map 会把它当便宜的改写 |
| 4 | blocker | §2 非目标第 2 条 | 「今天 `ensure_page_render` 只有 PDFium 位图一条路」——**引错符号**。`ensure_page_render` 是 Wiki 页正文的 LaTeX→SVG 渲染，跟 PDF 位图无关。拿它当「非 PDF 阅读路径不存在」的证据，会让 T2 的证据锚点指到错的函数 | `apps/desktop/src/app/mod.rs:4044-4105`（`latex::split(body)` → `math://` 图片，输入是 `page_source` = 编辑器正文）；真正的 PDF 位图路径是 `apps/desktop/src/reader.rs:104-145`（`render_page_png` + `page_text_chars`）；非 PDF 被拒在 `crates/material/src/lib.rs:967-975`（`mime_for` 只认 `.pdf`） | 证据换成 `mime_for` / `PdfParser::supports` / `reader.rs::load_page`；`ensure_page_render` 只在「Wiki 正文可读」那一条里出现 |
| 5 | blocker | D14（表格第 14 行） | 重建触发集合 **(sha256 变 / parser_version 变 / 手动)** 不成立：block 的 `content` 还能被 OCR 事后改写、被 `config_json` 影响，两个输入都不在集合里。照此实现，「手动重建」或 bump `parser_version` 会**静默丢掉 OCR 文本**，而它要重跑慢模型才拿得回来——正是本计划反复引用的「悄悄降级」 | `crates/material/src/lib.rs:529-536`（「OCR 只为正在读的那一页跑，只能事后补」）+ `crates/storage/src/store.rs:1803-1824`（`replace_block_content` 直接 UPDATE，不落 `processing_runs`）；`migrations/0001_init.sql:118` 有 `config_json` | 触发集合改成四元组「`material_versions.sha256` / `parser_name` / `parser_version` / `processing_runs.config_json`」，并写明「OCR 补写的块不能靠重建恢复：重建前保留 `block_type='page' AND content IS NOT NULL` 的块，或把 OCR 结果单独存放」 |
| 6 | blocker | §4 步骤 6 + D14 | 要把「`parser_version` **必填**」写进 AGENTS.md §2.2 这条红线，但 §5 明写「无 migration、无 schema 变更」，`processing_runs.parser_version` 仍然可空。结果是在红线文件里写一条代码不执行的规则——正是本计划要修的毛病（「文档说 X，代码没有」） | `migrations/0001_init.sql:116`（`parser_version TEXT`，无 NOT NULL；`parser_name` 在 `:115` 才是 NOT NULL）；计划 §5「无 migration、无 schema 变更」 | §2.2 那句改成「**目标不变量**：新写入的 `processing_runs.parser_version` 必须非空（尚未由 schema 强制，见 T2/T4）」，或把强制化写进非目标并标为债 |
| 7 | blocker | D1 vs §5 修改项 vs §6 风险表 | 同一件事三种说法：D1「§六 **改成**一行指针」、§5「§六 顶部**加**一行指针（**不改条目内容**）」、§6「§六 **只留**指针 + 历史标记，不复制条目」。前/后是替换，中间是保留 109 条——**保留就还是两处权威，D1 的目标落空**；而替换又与 AGENTS.md 的同步表冲突（该表把 §六 状态标注列为能力落地时必须更新的文档），多份历史 change 文档也以 §六 为同步目标 | 计划 D1 / §5 / §6 三处原文；`AGENTS.md` §0「文档同步」表第 1 行「某阶段的能力落地…`docs/prd-v1-alignment.md`（§六 任务清单的状态标注）」；`docs/changes/2026-11-11-page-ocr-char-boxes.md:139,226`、`2026-11-12-llm-settings.md:390` | 写死一种：§六 保留表格、顶部加「历史，仅供追溯，状态不再更新」横幅，**并在同一次 commit 里**把 AGENTS.md 同步表第 1 行的目标改成 `docs/capabilities.md`。两件事分两步做，中间态就是两处权威 |
| 8 | blocker | D2 + D3 | 四态与「留痕 / 偏移」之间**没有判定规则**：留痕只是**闸门**（没留痕→半通），留痕内容再糟也不降级；偏移独立成列且不降级。于是「状态=可用 + 偏移=非空 + 留痕=我点了整条链路不可用」这一行，扫一眼仍读成「可用」。§0 事实 2 要消灭的误读，换了词表又复现了 | 计划 D2「「偏移」独立成列，可与状态并存」、D3「必须带一行人手留痕…没有就自动是「半通」」；§0 事实 2「`5-D` 是 12 行表、11 行 ✅，读起来像只差一次手动验证」 | 补两条判定规则：① 留痕写明「没跑通 / 与预期不一致」→ 状态直接是「半通」，不论零件级 ✅；② 「偏移」非空时状态不得单独写作「可用」（渲染成 `可用(偏移)` 或直接降为半通）。两条都要能被 `capabilities_evidence` 断言 |
| 9 | blocker | §1 验收标准第 2 条 + §7 验证命令 | 这条验收命令是**假绿**：`cargo test -p ueberneon-desktop capabilities_evidence` 按**测试函数名**过滤，`tests/capabilities_evidence.rs` 里的函数名不含该串时**一个测试都不跑并退出 0**。计划把「每行证据可被它校验」当验收，而它可以空转通过 | 实测（同形状最小 crate）：`tests/alpha.rs` 里 `fn evidence_rows_resolve` → `cargo test alpha` 输出 `running 0 tests / test result: ok / 1 filtered out`，退出码 0；仓库既有约定是 `cargo test -p ueberneon-desktop --test page_ocr_smoke`（`docs/changes/2026-11-11-page-chars-cache.md:152`） | 改成 `cargo test -p ueberneon-desktop --test capabilities_evidence`，并补一句「输出必须显示 `N passed` 且 `N == 表里的被验证行数`」 |
| 10 | blocker | D7 + D17 + §1 验收标准 1 | 防腐剂缺两个前提：① 反引号要判成「路径 / 符号 / 测试名」哪一类，没有规则——`5-D` 现有证据里已经有 `GET /models`、`M1–M6` 这种四类都不是的内容；② 没写测试扫**哪些文件**。两点合起来还与 D17 成环：D17 说唯一代码改动是测试，但验收标准 1 的规格要写 `MaterialType`、`web_snapshots` 等尚不存在的符号——若测试也扫规格，就必须改代码才能绿 | 计划 D7「四类校验…反引号内为唯一证据标记」、D17「本次唯一代码改动 = 测试」、§1 验收标准 1「含 5 种材料类型」；`docs/prd-v1-alignment.md:341`（`` `GET /models` ``）、`:350`（`M1–M6`） | D7 写死判别规则：只有 `path`（含 `/` 且文件存在）、`sym`（能在 `crates/`+`apps/` 里 grep 到定义）、`test`（`fn` 前有 `#[test]`）、`path::{a,b}` 四形态算证据，其余写在正文不加反引号；同时写死「测试只扫 `docs/capabilities.md`，不扫 spec / wayfinder」，环就断了 |
| 11 | concern | D11 | 「`DocumentParser` 加第二个实现，不抽注册表」——但今天**根本没有选择点**：`MaterialService` 的字段是具体类型 `PdfParser`，`DocumentParser::supports` 全仓库零调用，也没有 `dyn DocumentParser`。规格照此写下去，第二个实现上线时只能临时 `if mime == "pdf"`，特例和反向依赖都长在那一行 | `crates/material/src/lib.rs:518`（`parser: PdfParser`）、`:525`（`parser: PdfParser,`）；`rg 'supports'` 只命中定义 `:314,368`，零调用；无 `dyn DocumentParser` 命中 | 规格里点名收口点：`MaterialService` 持有 `Box<dyn DocumentParser>`，选谁**只**由 `supports(mime)` 决定——这就是「不抽注册表」的实际含义；或明写「第二个实现上线前先把这段收敛到一处」及其代价 |
| 12 | concern | §1 验收标准 1「5 种材料类型」+ D11 | 仓库里唯一凑得出 5 个的清单是 `SourceLocator` 的 5 个变体（Pdf/Docx/Epub/Html/PlainText）。若规格的材料类型就是这份清单，等于把「定位方式的枚举」当产品口径：**扫描件**（今天就是有 PDF 无文字层）和 D11 的**网页快照**都不在其中，而 `materials.material_type` 今天只有硬编码 `"pdf"` 一个取值，枚举无从被第二种取值检验 | `crates/material/src/lib.rs:100-126`（5 变体）；`:760`（`create_material(&material_id, &title, "pdf", …)`）；`migrations/0001_init.sql:94`（`material_type TEXT NOT NULL`） | 在规格里逐一点名 5 种，各写「原件保留 / 解析产出 / 定位方式 / 阅读路径」，其中「扫描件」「网页快照」必须出现；若它们落在 Pdf/Html 之下，写明「材料类型 ≠ `SourceLocator` 变体」 |
| 13 | concern | D10 | 「依据 = 指向 `document_blocks` 的**一段原文**」——但 `document_blocks.content` 可 NULL：扫描件的页块在 OCR 之前就是 NULL。于是「block_id 外键存在」和「有一段原文」是两件事，`NULL ≠ 0` 在依据层塌了第二次 | `migrations/0001_init.sql:138`（`content TEXT`，可空）；`crates/material/src/lib.rs:531`（「扫描件导入时页块是空的（`content` 为 NULL）」） | D10 补一句：依据要求「block 存在**且** `content` 非空」；`content IS NULL` 时依据降级为「页级依据（原文未解析）」，与 D16 用同一个标记 |
| 14 | concern | D16 | 「允许部分解析 + 质量标记」读起来像新能力，实际 `ParsedDocument.warnings` 与 `ProcessingStatus::Partial` 已是一等公民。规格若不写成「复用」，会长出第二套质量标记，与 `processing_runs.status` 各说各话（同一件事两个真相） | `crates/material/src/lib.rs:333-339`（`warnings` 会把 run 降级到 `Partial`）、`:875-879`（`Some(_) / 部分 warnings => Partial`） | D16 改成「复用既有 `warnings` / `ProcessingStatus::Partial`；本轮新增的只是把它带到依据展示层（今天没有）」 |
| 15 | concern | D6 | 「一 ticket 一 worktree，扫完立即快进合并」与 AGENTS.md 正面冲突：「用户没明确说合并之前：不合并、不删 worktree、不删分支」。成本也没申报：7 个 worktree 各自冷编译（主 checkout 的 `target` 已 12G） | `AGENTS.md` §0.4「用户确认后：合并 → 删除 worktree → 删除分支」小节原文；`du -sh /Users/linjiageng/code/rust/ueberneon/target` = 12G | D6 改成「一 ticket 一 worktree + 一 commit；`--ff-only` 合并仍在用户说「合并」之后统一做」，并在 §6 风险表里写一次 7× 冷编译的时间成本 |
| 16 | concern | D1 / §4 步骤 2 | 没论证「新建第四份文档」比「给 §六 加两列」更小：§六 的表头已经是 `\| 项 \| 状态 \| 证据 \|`，加「偏移」「亲手验证」两列即可满足 D2/D3/D7 的全部要素；而新造 `docs/capabilities.md` 还额外背上去重、词表并存、测试扫描范围三件事 | `docs/prd-v1-alignment.md:337-339`（表头）、`:341-352`（12 行已是 项/状态/证据 形状） | D1 补一句为什么不选加列（例如「§六 的 5-A/5-D 编号绑在页面上，新主键是工程条目，两者对不齐」）；给不出理由就该改成加列 |
| 17 | concern | D2 / §4 步骤 6 | 四态词表与既有词表并存：`prd-v1-alignment.md:5` 的 ✅/🟡/⬜/⚠️ 还在，AGENTS.md「✅ 的门槛」也还在。这次只改 §2.2，两份词表谁作废、日后能力落地该往哪份文档哪个词上标，没有答案 | `docs/prd-v1-alignment.md:5`；`AGENTS.md` §0「状态标注规则（✅ 的门槛）」 | §4 步骤 6 扩一句：AGENTS.md 那段改成「本仓库只用四态词表（见 `docs/capabilities.md`），`✅/🟡` 只允许出现在历史文档里」 |
| 18 | concern | §1 验收标准 1 / §8 决策点 2 | 两条验收不可断言：「不引用任何现有文档」（规格必然要链 GLOSSARY/ADR）、「每节 ≤ 一屏」；且 §8.2（首批覆盖范围）未拍板，直接决定 `docs/capabilities.md` 第一版够不够用——这条不定，验收标准 2 的「存在」只能靠空表满足 | 计划 §1 第 1 条、§8 第 2 条、§6 风险表第 1 行（「一开始就空/半空」） | 「不引用任何现有文档」改成「不把现有文档当**权威**引用（可链 glossary/ADR）」；「≤ 一屏」改成「每节 ≤ N 行」；覆盖范围在开工前拍板，或写死「首批 = T1–T3 里被亲手验证过的行」 |
| 19 | suggestion | §4 步骤 7 / 步骤 2 | 测试要按列解析 `capabilities.md`，列名与列序没写进文档就会变成「改排版就红、行为没变」的耦合 | 计划 §4 步骤 2「四态图例 + 按尺度分组的对账表 + 每行证据 + 「亲手验证」列」 | 在 `docs/capabilities.md` 自身写一节「表格式契约」（列名与含义），测试只按列名读 |
| 20 | suggestion | §5 新增代码位置 | 证据测试放 `apps/desktop/tests/`，把「文档正确性」绑到全仓库最重的编译单元（GPUI + PDFium）；好处是这条命令本来就要跑、不必新增 crate（根 `tests/` 属于 legacy `ueberneon` 包） | `apps/desktop/tests/` 已有 7 个集成测试；`Cargo.toml` workspace members 含 `""`（legacy 包） | 在 §5 写一句为什么放这里（不新增依赖 + 既有验证命令会跑到），免得日后被当成放错位置 |
| 21 | suggestion | D11（`web_snapshots` 列） | `source_url` 存两处：`web_snapshots.source_url` 与 blocks 的 `SourceLocator::Html { url }`。同一事实两个真相，抓取后改 URL / 跟随重定向时以谁为准没写 | `crates/material/src/lib.rs:118-121`（`SourceLocator::Html { url, selector }`） | 二选一：`web_snapshots` 删 `source_url`（以 locator 为准），或写明「抓取时的 URL 记 `web_snapshots`，locator 里的 url 是解析时快照，冲突以 `web_snapshots` 为准」 |

## 核实过的现状

- **§六 的 ✅ 是 109 行**（全文 139）。计划 §0 / D3 / §8.2 都按 139 算 → 见 blocker 1。
- **`refactor-plan.md` 18 个 ✅ 属实**，但分布是 §6×3 / §11×3 / §12×1 / §13×5 / §18×6，不是「§11–§20」→ 见 blocker 2。
- **对照对象确在仓库外**：`docs/prd-v1-alignment.md:3`「对照对象：`产品与技术总体设计文档 V1.0`（2026-11-10）」；`rg` 全仓库只有这一处提及该文档，仓库内无此文件。计划写 `:4`，实际在 `:3`（偏一行，非实质问题）。
- **「全仓库只有一处登记了手动验证没跑」属实**：`docs/prd-v1-alignment.md:350`「🟡 … **尚未跑**」，`grep '尚未跑\|只能手动验证'` 仅此一处（同一事的标题标记在 `:335`）。
- **`5-D` = 12 行表 / 11 行 ✅ / 1 行 🟡 属实**（`:337-352`，表头 `:337-338`）。
- **`SourceLocator` 5 个变体属实**：`crates/material/src/lib.rs:100-126`（`Pdf` / `Docx` / `Epub` / `Html` / `PlainText`）；`Pdf.page` 注释写明 1-based。
- **`json_extract($.page)` 三处不属实**：`crates/storage/src/store.rs` 13 处 + `crates/storage/src/lib.rs:186` 1 处 = 14；另有表达式索引 `migrations/0008_lookup_indexes.sql:27-28` 与拼写守卫 `crates/storage/src/lib.rs:181-192`。
- **`processing_runs` 列可空性属实**：`parser_name TEXT NOT NULL`（`0001:115`）、`parser_version TEXT`（`0001:116`，可空）、`config_json TEXT`（`0001:118`）；「无判定逻辑」属实——全仓库只有 FTS 的 `rebuild_search_index`（`store.rs:2378`），没有任何按 `parser_version` 决定重建的代码。
- **两处证据表的 `block_id` 都是硬外键且 FK 已开启**：`candidate_evidence.block_id TEXT NOT NULL REFERENCES document_blocks(id)`（`0001:189`）、`knowledge_relation_evidence.block_id TEXT NOT NULL REFERENCES document_blocks(id)`（`0002:19`）；`PRAGMA foreign_keys=ON`（`crates/storage/src/sqlite.rs:12`）。
- **`wiki_pages` 无任何来源列属实**（`0001:16-25`，只有 id/title/path/page_type/status/version/时间戳）。补充：同库有 `material_references(page_id, material_id, locator)`（`0001:44-49`），所以缺口应精确成「页 → block 缺，页 → 材料有」，否则 D10 的「硬规则」会被写成从零开始。
- **`trait DocumentParser { fn parse(&self, input: &Path) }` 存在，但不是唯一要求**：`parse` 是 provided method（`crates/material/src/lib.rs:324-326`），实现方真正要写的是 `supports(&str)` + `parse_with_progress(&Path, …)`（`:313-327`）。且 `parse` / `supports` 全仓库**零调用**——唯一实现 `PdfParser` 被 `MaterialService` 以具体类型持有（`:518`、`:525`）。
- **「非 PDF 材料今天没有阅读路径」这个结论成立，但依据在别处**：`mime_for` 只认 `.pdf` 并直接报错（`crates/material/src/lib.rs:967-975`）；PDF 位图路径是 `apps/desktop/src/reader.rs:104-145`。
- **`D15` 的逃生口今天不存在**：只有 `open_in_file_manager(path)`（`apps/desktop/src/app/pages/settings.rs:1033-1041`，macOS `open` / 其他 `xdg-open`），没有对材料原件开放的入口；原件确实在磁盘上（`originals/<material_id>/original.<ext>`，`crates/material/src/lib.rs:740-756`），所以逃生口可实现。
- **`material_type` 今天只有一个取值**：`create_material(…, "pdf", …)`（`crates/material/src/lib.rs:760`）；`domain::Material` 用 `String` 承载（`crates/domain/src/lib.rs:476`），DB 无 CHECK（`0001:94`）。D12「DB 保持 TEXT」与现状一致。
- **「进度记在两处」这个前提准确**：全仓库带 ✅ 的只有 `prd-v1-alignment.md`（139）与 `refactor-plan.md`（18）；`docs/学习.md` 不是进度记录（0 个 ✅）。
- **D9 的两处审核面属实**：`apps/desktop/src/app/pages/proposals.rs` 存在；`CenterPane::{Candidates, Relations}` 在 `apps/desktop/src/app/mod.rs:76-85`。

## 无法判断

- **D4「尺度 × 三问」是否够用**：计划没有把「三问」写成可核对的措辞（只在 §4 步骤 1 说「Knowledge 侧 / Learner 侧 / Agent 怎么闭合」），也没有一个第二使用方（第二份规格 / 第二个人）能证明这套轴不是只为这次复盘长的。这属于 §8 拍板范围，不是现状错误。
- **T1–T7 的划分**：§1 验收标准要求「每个 ticket 有 destination 依赖与验收」，但计划只给了 7 个名字和一句「T5–T7 blocked-by 取证类」，没有依赖图，无从判断是否存在隐藏顺序耦合。
- **`docs/product/capabilities-spec.md` 与 `docs/wayfinder/` 都在本仓库外无先例**（`docs/` 下只有 changes/reviews/两份进度文档），新目录的组织方式没有既有约定可对照。

---

**结论：不通过（10 blocker / 7 concern / 3 suggestion）。** 改完 blocker 1–10 并只复审改动段落后再开工；每条 concern 需在计划里落成一句「改」或「写明不这么做及其代价」。

---

## 第二轮（修订复审）

- 计划（修订版全文）：`docs/changes/2026-11-13-retro-capabilities.md`（行号均指此文件）
- 复审范围：只核 ① blocker 1–10 是否 closed ② concern 11–21 是否落成「改 / 写明代价」③ 修订是否引入新矛盾 ④ 新写的事实引用是否成立
- 结论：**不通过**（blocker 2 / concern 5 / suggestion 4）——0 blocker 才算通过

### 一、blocker 1–10 逐条对账

| # | 状态 | 证据 |
|---|---|---|
| 1 | **closed** | `:14`「§六 **109 行 ✅**（全文 139 个）」；实测 §六（NR196–542）= 109、全文 = 139，与其一致。D3 依据「108 行」的残余见 suggestion 4 |
| 2 | **closed** | `:14-15`「§6×3 / §11×3 / §12×1 / **§13×5** / §18×6」= 18，逐节实测完全一致；D1（`:72`）另加「`refactor-plan` §13 同样加横幅」。残留见 concern 3（同步表另一半） |
| 3 | **closed** | `:62` 改成「14 处 + `idx_blocks_page`（`0008_lookup_indexes.sql:27-28`）+ 拼写守卫（`storage/src/lib.rs:181-192`）」，四处引用实测成立；计数细节见 suggestion 2 |
| 4 | **closed** | `:61` 换成 `mime_for`（`material/lib.rs:967-975`）+ `reader.rs:104-145`；`ensure_page_render` 已从计划中完全消失（`rg` 零命中） |
| 5 | **closed** | `:99` 四元组 + `:100` D14b。四元组**可计算**：`document_blocks.processing_run_id`（`migrations/0001_init.sql:134`）→ `processing_runs.config_json`（`:118`），`material_versions.sha256`（`:110`）；与 D14b 的「重建前保留 `block_type='page' AND content IS NOT NULL`」不冲突，可同时成立。注：`config_json` 目前全仓库无写入方（`rg 'config_json' crates/ apps/` 零命中），第 4 元今天恒为 NULL——不影响结论，但它在规格里是前瞻项 |
| 6 | **closed** | `:101` D14c 明确「目标不变量，不是现状…本轮无 migration」，与 `:152-162`「无 migration、无 schema 变更」自洽；`0001:116` 可空属实 |
| 7 | **closed** | D1（`:72`）、§5（`:156-157`）、§6（`:170`）三处统一为「§六 保留表格 + 顶部横幅，不改条目 + 同一 commit 改同步表」。同步表第 1 行确有两半，只改了前半 → concern 3 |
| 8 | **未 closed** | 规则补上了（`:75` D2b ①②），但「必须能被测试断言」**没有落点**：§3.5（`:139-150`）的四形态只校验 `证据` 列，§1 验收（`:39-41`）与 §4 步骤 7（`:132`）都没有 `状态`/`偏移`/`亲手验证` 的断言项 → 见 blocker B2 |
| 9 | **closed** | `:179` 改成 `cargo test -p ueberneon-desktop --test capabilities_evidence`，`:184` 显式否掉按函数名过滤的写法；与仓库既有约定（`docs/changes/2026-11-11-page-chars-cache.md:152`）一致。N 的口径问题见 concern 4 |
| 10 | **closed**（带 concern） | `:137-150` 写死四形态 + 「测试只扫 `docs/capabilities.md`」，环断了；但路径解析与跳过规则措辞仍有缺口 → concern 5 / suggestion 1 |

### 二、concern 11–21 逐条对账

| # | 状态 | 落点 |
|---|---|---|
| 11 | **改，但未落地** | `:88` D11c 点名了收口点（`Box<dyn DocumentParser>`，只由 `supports(mime)` 选），但 §4/§5/§2 都没有它的位置 → concern 1 |
| 12 | **未 closed** | `:90` D12b 落成，但个数写成「6 种」却列出 7 个，§4 步骤 1（`:122`）跟随写「6 种」，§1 验收（`:37`）仍是「5 种」→ blocker B1 |
| 13 | **closed** | `:97` D10「且 `content` 非空」+ `:98` D10b 页级降级；`0001:138` 可空、`material/lib.rs:531` 属实 |
| 14 | **closed** | `:104` D16 明确「复用 `warnings` / `ProcessingStatus::Partial`，本轮不新增质量标记」；`material/lib.rs:333-339`、`:875-879` 属实 |
| 15 | **closed** | D6 已删除；§3.4 末行（`:117`）只说「各自独立 worktree」，不再有「扫完立即合并」；§6（`:171`）申报了 cold-build 成本。默认回到 AGENTS.md §0.4 的「用户说合并才合并」 |
| 16 | **closed** | `:73` D1b 给出理由「条目编号（`5-A`/`5-D`/`UI-7-A`）绑在页面上，新主键是工程条目 × 尺度，两者对不齐；且 §六 混了 schema 差异清单与决策记录」，并把 `prd-v1-alignment.md:337-352` 作为对照 |
| 17 | **closed** | `:77` D3b + §4 步骤 6（`:131`）+ §1 验收（`:57-58`）三处一致；`AGENTS.md:167-174`（现状）与 `prd-v1-alignment.md:5` 均在计划处置范围内 |
| 18 | **closed** | `:36-38`「不把任何现有文档当权威引用（可链 `GLOSSARY.md`/`docs/adr/`）」+「每节 ≤ 40 行」（可断言）；`:190-191` 把首批写死为「T1–T3 取证中被亲手验证过的行」 |
| 19 | **closed** | `:125-126` 表格式契约 + 「按**列名**读，不按列序」 |
| 20 | **closed** | `:159-160` 给出放这里的两个理由，且属实：根 `Cargo.toml` 的 package 即 legacy `ueberneon`（members 含 `""`），`apps/desktop/tests/` 已有 7 个集成测试 |
| 21 | **closed** | `:87` D11b 二选一，明确「冲突以 `web_snapshots` 为准」 |

### 三、本轮新发现

| # | 级别 | 位置 | 问题 | 依据 | 建议 |
|---|---|---|---|---|---|
| B1 | blocker | `:37` §1 验收第 1 条 / `:90` D12b / `:122` §4 步骤 1 | 同一份规格的「材料类型个数」出现三个值：验收要求 5、D12b 声称 6、D12b 实际列出 7。照此写规格无法同时满足三处；spec 作者必须临时选一个，「文档描述范围与实现逐字对得上」这条红线也就无从执行。另 §1 让读者「表格见 §3.2」，而 §3.2 里没有材料类型表格（D12b 是一行决策） | `:37`「含 5 种材料类型（表格见 §3.2）」；`:90`「逐一点名 **6 种**：`pdf` / `scanned_pdf` / `docx` / `epub` / `html` / `web_snapshot` / `plain_text`」（计数 = 7）；`:122`「材料格写全 6 种类型」 | 三处统一为 **7 种**；§1 改成「含 §3.2 D12b 列出的 7 种材料类型」；§3.2 补一张 `类型 \| 原件保留 \| 解析产出 \| 定位方式 \| 阅读路径` 的表，把「表格见 §3.2」指向它 |
| B2 | blocker | `:75` D2b / `:139-150` §3.5 / `:39-41` §1 验收 | blocker 8 的判定规则虽然写出来了，但计划里没有任何地方能断言它：唯一测试的契约只覆盖 `证据` 列，`状态`/`偏移`/`亲手验证` 三列不在校验范围。于是「留痕写了没跑通、状态仍标可用」和「偏移非空、状态仍标可用」这两种误读仍只靠人自觉——正是 §0 事实 2 要消灭的形态。且四态里的「偏移」没有入口条件（D2b 只为「可用」「半通」给了规则），同一行既可记成 `可用(偏移)` 也可记成 `偏移` | `:75`「（必须能被测试断言）」；`:141-144` 四形态全是 `证据` 列；`:146-147` 只规定「一行里一条有效证据都没有 → 红」；`:74` D2「`偏移` 独立成列，可与状态并存」 | 二选一写死：(a) §3.5 增两条列断言——「`偏移` 非空 ⇒ `状态` 不得等于 `可用`」「`亲手验证` 首词 ∈ {✅,❌}，首词为 ❌ ⇒ `状态` = 半通」（首词约定是把自由文本变成可机判的最小代价）；并给「偏移」态一句入口条件，或直接把它定位为纯列、从四态里删掉。或 (b) 删掉「必须能被测试断言」，在 §6 风险表写明这两条靠人执行及其代价 |
| C1 | concern | `:88` D11c vs `:122-133` §4 / `:152-162` §5 / `:56-64` §2 | concern 11 的收口点写进了决策表，却**没有任何步骤或 ticket 承接**：§4 八个步骤全是文档 + 一个测试，§5「新增代码」只有测试文件（`:158-160`）、不算 `crates/material`，§2 非目标表也没有这一条。执行者要么擅自改 material crate（与「本轮代码改动 = 一个测试文件」冲突），要么把 D11c 当空话跳过 | `:88`「`MaterialService` **改持** `Box<dyn DocumentParser>`」；`:159` 新增代码仅 `apps/desktop/tests/capabilities_evidence.rs`；现状 `material/lib.rs:518`（`parser: PdfParser`）、`:525` | 把 D11c 明确成债：§2 非目标表加一行「`DocumentParser` 收口到 `Box<dyn>` \| 今天零调用、以具体类型持有（`material/lib.rs:518/:525`），加第二个实现前必须先改这一处 → 决策落在 T6」，D11c 句末补「本轮不动代码」 |
| C2 | concern | `:89` D12 vs `:58` §2 非目标第 1 行 | 同一份计划里一处说「材料类型要枚举，枚举只落 Rust 层（`domain::MaterialType`）」，另一处把「`MaterialType` 枚举」列进不做清单。按 D12 执行会新增 `domain` 类型，直接违反 §5「无代码改动（除测试）」与非目标 | `:89` D12 原文；`:58`「`MaterialType` 枚举 … 落地等于开始材料体系重构，而重构正是 T6 要判决的事」 | D12 改成「规格里枚举取值；`domain::MaterialType` 的落地归 T6」，把「未知值报错」写成规格约束（未来实现的验收），不写成本轮动作 |
| C3 | concern | `:72` D1 vs `AGENTS.md:163` | D1 自己立的标准是「只做前半就等于两处权威」，但同步表第 1 行是两半：`prd-v1-alignment.md`（§六）+ `docs/refactor-plan.md`（对应 Phase 执行记录）。计划只改前半，`refactor-plan` 仍是 AGENTS.md 强制同步的目标，其 §6/§11/§12/§18 的 13 个 ✅ 也仍以现状身份存在（只给 §13 加了横幅） | `AGENTS.md:163` 原文；`:72` D1；`refactor-plan.md` ✅ 分布 §6×3 / §11×3 / §12×1 / §18×6 | 同一次 commit 把第 1 行改成「`docs/capabilities.md`（状态标注）+ `docs/refactor-plan.md`（只记 Phase 执行记录，不再标状态）」，并在 §5 修改项里补上这一行 |
| C4 | concern | `:39-41` §1 验收第 3 条 vs `:146-147` §3.5 | 「N = 表内被校验行数」是测试自己的输出，没有独立的第二口径可核对；§3.5 又给「不存在」态开了免证据口子，「被校验行数」是否包含这些行没定义。于是这条验收唯一的牙齿是「N ≠ 0」 | `:41`「`N passed` 中 **N = 表内被校验行数**（不是 0）」；`:147`「若一行里一条有效证据都没有 → 红（「不存在」态除外）」 | 把口径写成可核对的：「N = `证据` 列含至少一条有效证据的行数，且 N ≥ 首批行数 L（L 在 T1–T3 完成后回填）」，或直接在验收里写一个具体数字 + 反向验证（`：183` 反向验证） |
| C5 | concern | `:141-144` §3.5 形态表 | 「路径存在」没写**怎么解析路径**：`path` 要求「含 `/` 且以扩展名结尾」，但计划自己的 `path::sym` 例子是 `model.rs::ModelSettings`（无目录），现有证据风格又是 `pages/settings.rs::{…}`（也不是仓库相对路径）。实现时必须临时决定「按后缀唯一匹配」还是「必须从仓库根写全」，两种选择对同一张表判红/判绿结果不同 | `:142` 例子；`:143` 例子；`docs/prd-v1-alignment.md:348` 的 `pages/settings.rs::{providers_tab,…}`；`apps/desktop/src/app/model.rs:960`（`pub struct ModelSettings` 确实存在于全路径下） | 写死一行：「`::` 左边当**路径后缀**，在 `crates/` + `apps/` 下匹配；命中 ≠ 1 一律红（0 条=找不到，>1=歧义）」。这样三个例子都成立，且歧义不再由实现者定 |
| S1 | suggestion | `:146` §3.5 跳过规则 | 首句「不含 `/`、不含 `::`、不是测试名 → 不算证据」与它自己的例子冲突：`GET /models` **含** `/`。判定结论能靠 `path` 形态「以扩展名结尾」救回来，但照首句写代码就会把 `GET /models` 当路径去查文件、把一行诚实证据判成红 | `:146` 原文；`docs/prd-v1-alignment.md:345`（`GET /models`）、`:350`（`M1–M6`） | 改成「不满足四种形态中任何一条的反引号内容不算证据，测试跳过」——以形态为准，不用否命题列举 |
| S2 | suggestion | `:62` §2 非目标「多类型定位」 | 「14 处」把 1 处注释算成了调用：`store.rs:1767` 是「表达式必须逐字一致」的注释 | `rg -n 'json_extract' crates/` → `store.rs` 12 处调用 + 1 处注释（`:1767`），`lib.rs:186` 1 处调用，另 `0008:28` 索引、`lib.rs:181-192` 守卫 | 改「**13 处调用**（`store.rs` 12 + `lib.rs:186`）+ 1 处拼写注释 + 索引 + 守卫测试」——数字变小不影响「schema 级债」这个结论 |
| S3 | suggestion | `:43` §1 验收第 5 条 | 「`GLOSSARY.md` 首批 7 词条（§3.3）」指错节：§3.3 是「依据与派生层」（D10–D16），7 个词条列在 §4 步骤 3 | `:43`；`:93-104`（§3.3 全文）；`:127`（步骤 3） | 指针改成「（§4 步骤 3）」 |
| S4 | suggestion | `:21` §0 事实 3 / `:76` D3 依据 | 「其余 108 行」「108 行 ✅ 只有 1 处诚实标注」把 🟡 行算进了 109 行 ✅ 里：唯一那处「尚未跑」所在的 `5-D` 末行是 **🟡**，不属于 109 行 ✅ | `docs/prd-v1-alignment.md:350`（该行为 🟡）；§六 ✅ 行数 = 109；`grep '尚未跑\|只能手动验证'` 仅 `:350` 一处 | 改成「109 行 ✅ 中 **0 处**留痕；唯一一处留痕在一行 🟡 上（`:350`）」——结论更硬，且可被同一 grep 复现 |

### 四、本轮抽查的事实引用（全部成立，除注明处）

- `mime_for` 拒非 PDF → `crates/material/src/lib.rs:967-975`（`".pdf" => Ok(…)`，其余 `Err("目前只支持 PDF 导入…")`），属实
- `reader.rs:104-145` → `render_page_png` + `page_text_chars`（`:102`、`:105`）+ `load_page`（`:119`），属实
- `open_in_file_manager` → `apps/desktop/src/app/pages/settings.rs:1033-1041`（macOS `open` / 其他 `xdg-open`），属实
- `material_references(page_id, material_id, locator)` → `migrations/0001_init.sql:43-49`（计划写 `0001:44-49`，偏一行，非实质）
- `ProcessingStatus::Partial` → `crates/material/src/lib.rs:333-335`（`warnings` 降级注释）+ `:875-879`（`Some(_) / 非空 warnings => Partial`），属实
- `replace_block_content` → `crates/storage/src/store.rs:1803-1824`（直接 UPDATE、只写 `content`/`locator_json`、不落 `processing_runs`），属实
- `0008_lookup_indexes.sql:27-28` → `CREATE INDEX idx_blocks_page ON document_blocks(json_extract(locator_json, '$.page'))`，属实（另注：迁移目录在仓库根 `migrations/`，`crates/storage/migrations/` 不存在——计划用短名引用，不影响判定）
- `domain/src/lib.rs:476` → `pub material_type: String,`，属实
- `material/lib.rs:518`/`:525` → `parser: PdfParser`（字段 + 构造），属实；`supports`/`parse` 零调用亦属实
- `material/lib.rs:529-536`（OCR 只为当前页、事后补）与 `:558`（`replace_block_content(…, true)`）属实
- `model.rs::ModelSettings` → `apps/desktop/src/app/model.rs:960` 存在；`pages/settings.rs::{providers_tab,models_tab}` → `settings.rs:432`/`:516` 存在；`test` 形态例子 `tasks_resolve_independently` → `apps/desktop/src/app/model.rs:1992`，上一行即 `#[test]`，三行窗口成立
- `#[gpui::test]` 全仓库 **0 处**（`rg -c 'gpui::test'` 无命中；`apps/desktop/tests/` 7 个文件都用 `#[test]`）——契约多列了一个不存在的属性，不影响判定，仅记录
- `document_blocks.processing_run_id` → `0001:134`（硬外键指向 `processing_runs`），D14 四元组因此可计算
- AGENTS.md 同步表第 1 行（`:163`）+ 状态标注规则（`:167-174`）+ `prd-v1-alignment.md:5` 均如计划所述

### 五、无法判断

- B2 的 (a)/(b) 二选一属于口径选择，不是现状错误：选 (a) 会扩大测试契约（多两列断言），选 (b) 会把 §0 事实 2 的误读留给人工纪律。计划作者按任一方向写死即可，本报告不预设。
- `config_json` 今天无写入方，故 D14 第 4 元在当前代码上恒等——它是否足以覆盖「解析结果随配置变化」这一未来风险，取决于是否会新增写入方，本仓库内无依据可判。

**第二轮结论：不通过（blocker 2 / concern 5 / suggestion 4）。** B1（材料类型个数 5/6/7 三值）与 B2（D2b 的判定规则无断言落点，即 blocker 8 未 closed）必须改完再进入实现；C1–C5 需在计划里各落一句「改」或「写明不这么做及其代价」。

---

## 第三轮（第二次修订复审）

- 计划：`docs/changes/2026-11-13-retro-capabilities.md`（行号均指此文件）
- 复审范围：只核第二轮未 closed 的 **B1**、**B2**、**concern 11（=C1）**，以及本次修订是否引入新矛盾。
  第二轮其余项（C2–C5、S1–S4）本轮不重判。
- 结论：**不通过**（blocker 1 / concern 1 / suggestion 1）

### 一、逐条对账

| 项 | 状态 | 证据 |
|---|---|---|
| B1 材料类型个数三处不一致 | **closed** | `:37`「含 **7 种材料类型**（唯一清单：D12b 的表）」、`:92`「唯一清单是紧接本表的 **7 行**表」、`:165`「材料格写全 **D12b 那张表的 7 行**」——三处同值；清单 `:96-104` 逐行数 = **7**（`pdf` / `scanned_pdf` / `docx` / `epub` / `html` / `web_snapshot` / `plain_text`）；`grep -n '5 种\|6 种'` 零命中，旧的 5/6 已清干净。D12b 与清单一并放在 §3.2 内，「表格见 §3.2」的悬空指针随之消失。措辞残留见 suggestion 1 |
| B2 断言落点（四组断言覆盖 D2b 四条） | **closed** | `:140` A ↔ D2b ①（`:77`「合法字面值只有 5 个」，5 个字面值逐字相同）；`:141` B ↔ ②（双条件 iff 与 `:77` 逐字相同）；`:142` C ↔ ③（`可用`/`可用(偏移)` ⇒ `亲手验证` 非空且以 `YYYY-MM-DD` 开头）；`:143` D ↔ ④（关键词 ⇒ 状态不得含「可用」）。§1 `:40-41` 把验收指向这四组、§4 步骤 7 `:178`「契约见 §3.5」承接，§4 步骤 2 `:171-172` 的列名契约含 `状态 \| 偏移 \| 亲手验证`，A–D 因此可实现（第二轮 B2 的「断言无落点」这一半已解决） |
| B2 「偏移」的入口条件 | **未 closed** | 见 R1 |
| concern 11 / C1（D11c 无步骤承接） | **未完全 closed** | §4 步骤 1 `:166-168` 已把收口点点名进规格节点，这一半 closed：`Box<dyn DocumentParser>` + 只由 `supports(mime)` 选、引 `material/lib.rs:518`/`:525` 且 `supports` 零调用——第二轮核过的现状仍属实。但 D11c `:90` 仍是命令式「`MaterialService` **改持**」，§2 非目标表 `:56-66` 没有这一行、§5 `:187` 仍写「新增代码：`capabilities_evidence.rs`」→ C1' |

### 二、本轮新发现

| # | 级别 | 位置 | 问题 | 依据 | 建议 |
|---|---|---|---|---|---|
| R1 | blocker | D2 `:76` / D2b `:77` / A 组 `:140` / §4 步骤 2 `:171`（另 §1 `:49`、D3b `:79`） | 状态词表这一处仍是三套口径，且照 D2 写出的行必被自己的测试判红。①**「四态」vs 5 个字面值**：验收/步骤要求写「四态图例」「只用四态词表」，A 组却接受 5 个（多出复合字面值 `可用(偏移)`），图例与契约不同源，且无测试能发现图例写错（图例是散文）。②**D2 与 B 组直接冲突**：D2 说 `偏移` 列「可与状态并存」，B 组要求 `偏移` 非空 ⇔ 状态 ∈ {`可用(偏移)`,`偏移`}——按 D2 允许的「`半通` + 偏移非空」一行，B 组必红。③**`可用(偏移)` 与 `偏移` 无判别条件**（第二轮 B2 明确要求的那条仍缺）：B 组给二者同一条件，C 组只约束 `可用*`，于是「偏移非空 + 有日期留痕 + 无关键词」的行两种写法都合法 | `:76`「状态词四态：…；`偏移` 独立成列，**可与状态并存**」；`:77`「合法字面值只有 5 个：… `可用(偏移)` …」；`:140` A 组同样列 5 个；`:171`「四态图例」；`:49`/`:79`「只用四态词表」 | 删掉 `:76` 的「可与状态并存」，改成「状态四态：可用 / 半通 / 偏移 / 不存在；**渲染**：状态可用且偏移非空时写作 `可用(偏移)`（唯一复合字面值，见 D2b）」；D2b 补一句入口条件，例如「`可用(偏移)` = 能跑通但有明确偏差；跑不通/无法确认可用时写 `偏移`」；§4 步骤 2 的「四态图例」改为「四态 + `可用(偏移)` 复合写法图例」 |
| C1' | concern | D11c `:90` vs §2 `:56-66` vs §5 `:187` | §4 步骤 1 只要求把收口点写进规格，没写「本轮不动代码」；而 D11c 的命令式读法是让 `MaterialService` 改持 `Box<dyn …>`。执行者两种落地都错：照 D11c 动手 → 违反 §5「新增代码只有测试」与非目标；不动手 → D11c 成为又一条「文档说 X，代码没有」（正是第二轮 concern 11 的原始病症） | `:90`「`MaterialService` **改持** `Box<dyn DocumentParser>`」；`:187`「新增代码：`apps/desktop/tests/capabilities_evidence.rs`」；`:56-66` 无 `DocumentParser` 一行 | 二选一写死：`s:90` 句末补「本轮只写进规格，不动 `crates/material`，落地归 T6」；或 §2 非目标表加一行「`DocumentParser` 收口到 `Box<dyn>` \| 今天零调用、以具体类型持有（`material/lib.rs:518`/`:525`），加第二个实现前必须先改这一处 → T6」 |
| S1 | suggestion | `:92` | 「唯一清单是**紧接**本表的 7 行表」不准确：D12b 之后还隔着 D13（`:105`），表在 `:96-104`。全文档只有这一张 7 行表、§1 `:37` 也直接写「D12b 的表」，可读性不受影响 | `:92` vs `:96-105` | 改「紧随 D12b 的表」，或把材料类型表移到 D13 之前 |

### 三、本轮新矛盾专项核对（第 4 问）

- **§3.5 位置**：`:134` 落在 §3 末、§4 之前，编号自洽；引用方只有 §1 `:40` 与 §4 步骤 7 `:178`，都指向 §3.5，无悬空引用 → 无矛盾。
- **§1 验收第 3 条的 N vs A–D 组**：不冲突。N 统计的是 `证据` 列有效行数，A–D 对**所有行**成立（`:156-157` 只给「不存在」态免证据），两种口径不同、不会互相判红。但「被校验行数」的定义仍含糊（第二轮 C4），本轮未改动，不重判。
- **D2b 双条件 ×「不存在」× 偏移列**：**不存在无法满足的组合**。`:141` 要求 `不存在` ⇒ 偏移为空，`:157` 又对该态免证据，两者可同时满足；唯一受双重约束的是「偏移非空 + 留痕含关键词」——D 组排除 `可用*`、B 组排除 `半通`/`不存在`，落到 `偏移` 仍可满足。故可满足性没问题，问题集中在 R1 的口径定义上。

**第三轮结论：不通过（blocker 1 / concern 1 / suggestion 1）。** R1（状态词表：四态 vs 5 字面值、`可用(偏移)`/`偏移` 判别条件缺失、D2 与 B 组冲突）必须改完；C1' 需在计划里落一句「改」或写明不这么做的代价。

不通过

---

## 第四轮（终审）

- 计划：`docs/changes/2026-11-13-retro-capabilities.md`（行号均指此文件）
- 复审范围：**只核**第三轮剩余的 1 blocker（R1：状态词口径 / `半通 + 偏移非空` / `可用(偏移)` 判别）与 1 concern（C1'：D11c 命令式、无「本轮不动代码」交代）。不重扫全文、不开新战场。
- 结论：**不通过**（blocker 1 / concern 1）

### 一、R1 blocker 三个子项的裁决

| 子项 | 状态 | 证据（本轮实测） |
|---|---|---|
| ② `半通 + 偏移非空` 被 iff 判红 | **closed** | B 组 `:142` 已从 iff 改成逐状态蕴含：「`半通` → `偏移` 可空可非空」，与 `:78` D2b ③ 逐字同义；C 组 `:143` 只约束 `可用*`、D 组 `:144` 只禁「含可用」、A 组 `:141` 只查字面值 → 一行 `半通` + 偏移非空**不会**被任何一组判红 |
| ③ `可用(偏移)` 与 `偏移` 无判别条件 | **closed** | `:78` D2b ①② 给出可核判别轴：① 有人亲手跑通**整条链路**但行为不符 → `可用(偏移)`；② 没人跑通整条链路但有证据不符 → `偏移`。二者在「是否有人跑通」上互斥，且该轴在表里有落点——C 组 `:143` 要求 `可用*` 必带 `YYYY-MM-DD` 留痕，所以「有人跑通」不是纯散文 |
| ① 三套口径（四态 vs 5 字面值；D2 与 B 组冲突） | **未 closed → 见 B1'** | 值集合本身已收敛：`:77` D2 写「唯一权威是 §3.5 A 组那 5 个字面值」，`:80` D3b 写「5 个字面值，见 §3.5 A 组」，均以 A 为准；D2 原「`偏移` 可与状态并存」的冲突句已删。**但词表数量仍是两个值：`四态`（`:29` / `:49` / `:172` / `:178`）vs `5 个字面值`（`:77` / `:80` / `:141`）**，且两处冲突文本正是要写进 `AGENTS.md` 与图例的内容 |

### 二、本轮发现

| # | 级别 | 位置 | 问题 | 依据 | 建议 |
|---|---|---|---|---|---|
| B1' | blocker | `:49` §1 验收第 9 条 / `:178` §4 步骤 6 / `:172` §4 步骤 2 / `:29` | R1 ① 的数量口径未统一，且矛盾文本直接落在**红线文件的替换文案**与**图例**上：`AGENTS.md` 的目标文本在计划里有两个版本（`:49`「本仓库只用四态词表」vs `:80` D3b 的「本仓库只用 `docs/capabilities.md` 的状态词表（5 个字面值，见 §3.5 A 组）」），图例要求写成「四态图例」而测试契约接受 5 个值。执行者三条路都无授权：(a) 按 A 组写 5 条 → 与验收文案/AGENTS.md「四态」冲突；(b) 按「四态图例」写 4 条 → 合法值 `可用(偏移)` 在文档里查不到含义，A 组仍判它合法；(c) 顺手把 A 组对齐成 4 值 → 删掉「跑通但有偏差」的表达位，`可用` 与 `半通` 二选一，R1 ③ 的判别条件回退。图例与 AGENTS.md 都是散文，A–D 四组只读表内单元格，因此这个矛盾**没有任何门禁能发现**——正是 §0 事实 2 要消灭的形态 | `:49`「「✅ 的门槛」一节改成「本仓库只用四态词表」」；`:178`「「✅ 的门槛」→ 只用四态词表（D3b）」；`:172`「四态图例」；`:29`「现状对账（四态）」；对照 `:141` A 组 5 个字面值（自称「唯一列举处」）、`:143` C 组专门约束 `可用(偏移)`、`:80` 同一件事写成「5 个字面值」 | 二选一写死并全文档扫一遍：(a) 统一为「5 个字面值（见 §3.5 A 组）」——改 `:29`/`:49`/`:172`/`:178`；(b) 保留「四态」作状态名，并把 `可用(偏移)` 明确定义为「`可用` + 偏移非空的**渲染写法**」，图例写成「四态 + 复合写法图例」。同时修 D2 `:77` 的自相矛盾（声明「本节不重复列举」却把 5 个值列了一遍）：删括号重复列举或删「不重复列举」，让 A 的「唯一列举处」字面成立 |
| C1'' | concern | `:78` D2b | 「**三条互斥**判别条件」这句话不成立：② 与 ③ 在常见情形重叠。「有代码与测试 + 无人成功跑通 + 发现了偏移」这一行同时满足 ②（`偏移` 必非空）与 ③（`半通` + 偏移非空），两种写法都能过 A–D；唯一区分是 ③ 括号里「发现了但影响不明」这句散文，不可机判。同一事实两种标签，会让「唯一进度权威」在读者面前再次失去权威——代价限于文档一致性，不产生错误代码，故列 concern 而非 blocker | `:78`「**三条互斥判别条件**…② `偏移` = 有证据表明行为与规格不符，但**没人跑通整条链路**；③ `半通` = 有代码与测试、无人跑通，`偏移` 列可空（未发现偏移）也可非空（发现了但影响不明）」；`:142` B 组对 `偏移` 与 `半通` 都不禁止 `偏移` 非空 | 在 D2b ③ 加一句 tiebreak 并同步进 §3.5 注释（断言不变）：「无人跑通且**已确认**行为与规格不符 → `偏移`；仅『疑似 / 影响不明』→ `半通`，且 `偏移` 列写『影响不明：…』」 |

### 三、第三轮 C1'（concern）裁决：**closed**

- `:91` D11c 句首已写「（写进规格，**本轮不动代码**）」，句末「**落地归 T6**」——命令式已降为规格约束
- `:67` §2 非目标表已有独立一行：「解析器选择收口（D11c）｜今天 `MaterialService` 硬持 `PdfParser`、`supports` 零调用；收敛到 `Box<dyn DocumentParser>` 属于重构动作，归 T6」
- 与 §5 `:188`「新增代码：`apps/desktop/tests/capabilities_evidence.rs`」自洽：全文档 `crates/material` **零命中**（`grep` 退出 1），没有任何步骤要求本轮改 material crate；§4 步骤 1 `:167-169` 只是要求规格点名收口点
- 现状复核（本轮实测，非采信计划）：`crates/material/src/lib.rs:518` = `parser: PdfParser,`（字段）、`:525` = `parser: PdfParser,`（`new` 构造），属实；`rg '\.supports\(|\.parse\(' crates/ apps/` 仅命中 `crates/math/js/mathjax_sidecar.cjs:150` 的 `JSON.parse`（无关）→ `DocumentParser::{supports, parse}` 仍零调用；`rg 'dyn DocumentParser'` 零命中

### 四、无法判断

- 无。本轮两项判定所需的现状事实（`PdfParser` 持有方式、`supports`/`parse` 调用数、`dyn DocumentParser` 是否存在）均已在本仓库核实

**第四轮结论：不通过（blocker 1 / concern 1）。** B1'（词表数量 4 vs 5 并存，冲突文本会被原样写进 `AGENTS.md` 与 `capabilities.md` 图例）必须统一；C1'' 需在计划里落一句 tiebreak。R1 的另两个子项（`半通 + 偏移非空` 合法、`可用(偏移)` vs `偏移` 判别条件）**已 closed**，C1' **已 closed**。

不通过

---

## 第五轮（终审二）

- 计划：`docs/changes/2026-11-13-retro-capabilities.md`（行号均指此文件，本轮实测）
- 复审范围：**只核**第四轮遗留的 1 blocker（B1'：`四态` vs `5 个字面值` 两套数量并存、D2「本节不重复列举」又列举）与 1 concern（C1''：D2b ② 与 ③ 在「无测试 + 无人跑通 + 有偏移」行上重叠）。不重扫全文、不开新战场。
- 结论：**通过**（blocker 0 / concern 0）

### 一、B1'（词表数量口径 + 「唯一列举处」）→ closed

| 核对项 | 结果 | 本轮实测证据 |
|---|---|---|
| `四态` 是否已被统一措辞替换 | **是，零命中** | `grep -n 四态 docs/changes/2026-11-13-retro-capabilities.md` 退出 1。第四轮点名的四处现为：`:29`「② 现状对账（5 个状态字面值）」、`:49`「本仓库只用 5 个状态字面值的词表」、`:184`「状态词图例（D2 的二维表）」（原 `:172`）、`:190`「只用 D2 的五个字面值（D3b）」（原 `:178`） |
| 数量口径是否只剩一个值 | **是，全部为 5** | `5 个字面值`：`:77`（D2）、`:80`（D3b）、`:153`（A 组 5 个值）、`:190`；`5 个状态字面值`：`:29`、`:49`。`grep '四个状态\|四种状态\|4 个状态\|四个字面值'` 零命中（退出 1） |
| 组合关系表是否只剩一处 | **是** | 全文唯一的状态组合表是 `:82-90`，标题自带「全文只此一处列举组合关系」，5 行与 A 组 5 个字面值逐行对得上。`:154` B 组用 iff 复述同一映射，但明写「（即 D2 的二维表）」，且与 5 行逐行相容（含「`不存在` ⇒ `偏移` 为空」），是断言不是第二张表 |
| 字面值列举是否只剩一处 | **是** | 唯一完整列举是 A 组 `:153`（5 个值 + 标注「唯一列举处」）。`:154` / `:155` 只出现**子集**（B 组按 `偏移` 空/非空分组、C 组只约束 `可用*`），不构成第二份值集合 |
| D2「不重复列举」自相矛盾 | **已消除** | `grep 不重复列举` 退出 1；`:77` 现写「共 5 个字面值（推导见 §3.1 末的二维表，唯一列举处是 §3.5 A 组）」，不再列值，A 组的「唯一列举处」字面成立 |

残留（不构成发现，无需改）：`AGENTS.md` 的替换文案仍有两份文本——`:49` 简版与 `:80` D3b 详版（多一句「`✅ / 🟡 / ⬜` 只允许出现在历史文档里」）。两份在**数量与指向**上已同源（都是 5 个字面值、都指向 `docs/capabilities.md`），详版是简版超集，照任一份写都不会与 A–D 冲突，故 B1' 的实质（两条互相矛盾的路都"合法"）已 closed。

### 二、C1''（D2b 判别条件重叠 → 每个组合唯一）→ closed

第四轮那条重叠行「有代码与测试 + 无人跑通 + 偏移非空」现在只能落一个状态，两道独立文本同向约束：

| 事实组合 | 唯一落点 | 约束来源 |
|---|---|---|
| 有人跑通 + 无偏移 | `可用` | 推导表 `:86`；C 组 `:155` 要求 `可用*` 必带 `YYYY-MM-DD` 留痕 |
| 有人跑通 + 有偏移 | `可用(偏移)` | 推导表 `:87`；D 组 `:156` 把「留痕含没跑通/不一致」的行排除在 `可用*` 之外 |
| 无人跑通 + 偏移为空 | `半通` | 推导表 `:88`；B 组 `:154` 后件「`偏移` 为空 ⇔ 状态 ∈ {`可用`, `半通`, `不存在`}」 |
| **无人跑通 + 偏移非空** | **只能 `偏移`** | D2b ② `:78`「`偏移` 非空且**无人跑通**时，状态是 `偏移` 而不是 `半通`」；B 组 `:154` 前件「`偏移` 非空 ⇔ 状态 ∈ {`可用(偏移)`, `偏移`}」**已把 `半通` 排除**；`可用(偏移)` 因 C 组要求日期留痕而与「无人跑通」这一事实互斥 |
| 没实现 / 只有占位 | `不存在` | 推导表 `:90`；B 组要求该态 `偏移` 为空；证据豁免规则 `:170`「（『不存在』态除外）」不变 |

- 「`半通` 是否被限定为 `偏移` 为空」→ **是，双重写死且两处一致**：D2b ② 括号「（`半通` 仅限 `偏移` 为空）」(`:78`)；B 组第二个 iff「`偏移` 为空 ⇔ 状态 ∈ {`可用`, `半通`, `不存在`}」(`:154`)。不再出现第四轮那种一处允许、一处禁止的形态
- 与第四轮裁决的关系：第四轮为关闭 R1② 曾把 B 组放宽成「`半通` + 偏移可空可非空」；本轮改成「`半通` 仅限偏移为空」+ D2b ② 兜住「无人跑通 + 有偏移」——放宽的那一格被 tiebreak 抵掉，两处仍自洽。`:78` 依据栏已写明这是第三/四轮的修订结果
- 机械可判性：D2b ①（「不得自选」）是散文，但 ② 完全由 B 组 `:154` 落到测试里，`capabilities_evidence` 的 A–D 断言无需改动即可覆盖

说明（不构成发现，无需改）：A–D 只做**保守方向**约束——真实「跑通且无偏移」的行若被写成 `半通`（`偏移` 为空、留痕不含 D 组四个关键词），四组断言不会报红；反之把「无人跑通」写成 `可用` 需要伪造带日期的留痕，或让留痕刻意避开 D 组关键词。这是第四轮已接受的闸门边界（`:156` D 组仍是关键词匹配），方向是**少报**而非「把不可用误读成可用」，不违反 §0 事实 2 要消灭的误读形态，故本轮不重开。

### 三、无法判断

- 无。本轮两项判定所需的证据全部在计划文本内，行号已逐处实测。

**第五轮结论：通过（blocker 0 / concern 0）。** B1' **closed**（`四态` 零命中、数量口径统一为 5、组合关系表与字面值列举各只剩一处、D2 自相矛盾句已删）；C1'' **closed**（D2b ② + B 组把「无人跑通 + 偏移非空」唯一钉在 `偏移`，`半通` 被双重限定为 `偏移` 为空）。第三轮 R1、第四轮 C1' 的 closed 结论本轮未回退。

通过

---

## 偏差复审（实现后）

- 复审对象：计划 §9 的四条偏差（E1–E4）+ `AGENTS.md` §2.2 三层权威；只核「是否成立且必要 / 是否引入新矛盾」，不重扫全文
- 实测：`cargo test -p ueberneon-desktop --test capabilities_evidence` → `capabilities.md：27 行通过契约校验（共解析 27 行）` / `1 passed`
- 状态分布（`awk` 统计 `docs/capabilities.md` 各对账表的状态列）：`半通` 17 / `不存在` 9 / `偏移` 1 / `可用` **0** / `可用(偏移)` **0**
- 结论：**需要修**（blocker 2 / concern 6 / suggestion 1）

### 一、四条偏差的判定

| 偏差 | 成立？ | 必要？ | 引入的新矛盾 |
|---|---|---|---|
| E1 `偏移` 覆盖 `不存在` 行 | 成立（9 行确实无处可写，见「核实过的现状」） | 必要，但**不需要新列**：缺口说明本身就是「与规格的差」 | **有**：契约 :31 与 :32 自相矛盾；tiebreak 没开例外；反转了第五轮已 closed 的判定且 §9 未记（见 blocker 1） |
| E2 加 `概念`（8 条） | 成立 | 必要（这次最核心的语义，否则无落点） | **有**：与 spec §3.3 的「暂定可出现在计划里」相反；缺第三态 `废弃`（见 concern 7） |
| E3 首批 27 行、上限 `半通` | 成立，且与 D3 不冲突（无留痕 → 不是 `可用`，计划 §1 的「亲手验证过的行」已被 §9 改写，符合 AGENTS §0「偏离要回写」） | 必要（本次会话零人工验证，严按计划是空表） | **有**：C/D 两组断言在本批数据上无法证伪；`半通` 成为默认标签；T1–T4 的交付物已被满足却仍显示未开工（见 concern 4/5/6） |
| E4 统一为 5 字面值 | **部分成立**：`docs/capabilities.md`、`AGENTS.md:172-174`、`docs/wayfinder/map.md:15`、测试 `STATUSES` 已统一为 5，`四态/四个字面值` 在 spec / GLOSSARY 零命中 | 必要 | **有**：`AGENTS.md` 仍在 9 行之后要求用 `✅`；T7 ticket 仍写「四态对账」（见 blocker 2 / concern 3） |

### 二、发现

| # | 级别 | 位置 | 问题 | 依据 | 建议 |
|---|---|---|---|---|---|
| 1 | blocker | `docs/capabilities.md:31-33` + 计划 §9 E1 | 契约**自相矛盾**，E1 只改了一半：`:31` 写「`偏移` 非空 ⇒ 状态是 `可用(偏移)` 或 `偏移`」，`:32` 紧接着写「`不存在` 可空可非空」。测试实现的是 `:32`，`:31` 把 `不存在` 排除了。后果不是「表写错」而是**后续写表的人拿不到单一规则**：照 `:31` 写就不敢给 `不存在` 行填缺口（本批 9 行里全部依赖这条例外，等于 1/3 的表突然非法），照 `:32` 写又以为自己违反 `:31`。另外 `:33` 的 tiebreak 没有为 `不存在` 开例外，字面上 9 行 `不存在`（`偏移` 非空 + 无人跑通）应当读成 `偏移`。这一改还**反转了本报告已 closed 的判定**（「C1'' closed」表末行：「没实现 / 只有占位 → `不存在`｜B 组要求该态 `偏移` 为空」），§9 只写了「契约缺一条规则」，没写这条反转 | `docs/capabilities.md:31`、`:32`、`:33`；`apps/desktop/tests/capabilities_evidence.rs:347-352`（`"不存在" => true`）；本报告 `## 偏差复审` 之前的「C1''」表；9 行 `不存在` 全带缺口说明：`capabilities.md:47,48,63,64,65,66,74,81,86` | 把 `:31` 改成三段式、删掉排他表述：「`可用(偏移)`/`偏移` 的该列必非空；`可用`/`半通` 必空；`不存在` 的该列只放缺口说明，不参与前两条」；`:33` tiebreak 补「（`不存在` 除外）」；§9 E1 补一句「同时反转了第五轮 closed 的『`不存在` ⇒ 偏移为空』」。**不要加第六列**：9 行的缺口说明本身就是「与规格的差」，加列会让 `不存在` 行有两个格子说同一件事 |
| 2 | blocker | `AGENTS.md:173` vs `:183`、`:95` | E4 的「全文统一」在**定义词表的那一节里**不成立：`:173-174` 规定「`✅ / 🟡 / ⬜` **只允许**出现在历史文档里，新改动一律不用」，9 行之后 `:183` 仍以命令式写「没有证据的 `✅` 一律当作文档 bug 修掉」——两条互斥规范同处一节、都没标作废。下一个人照 `:183` 写 Phase 清单就会重新长出第二份词表，这正是 D3b / 评审 concern 17 要消灭的形态。`:95`「`✅` 门槛的 UI 验证」指向已被改名的小节（现名「状态词表（唯一）」），是悬空指针。禁令措辞本身也不成立：同一文件 §2.1 权限矩阵 `:208-211` 用 `✅/❌` 表达「可否」，不是进度 | `AGENTS.md:172-174`、`:183`、`:95`、`:208-211` | `:183` 改「没有证据的条目一律当作文档 bug 修掉」；`:95` 改「人工验证的 UI 检查」；`:173` 限定作用域「不得用作进度 / 能力状态标记（§2.1 的权限矩阵除外）」 |
| 3 | concern | `docs/wayfinder/tickets/T7-process.md:12` | E4 的残留：T7 的 Question 仍写「一任务一 worktree、变更文档、plan-review 门禁、**四态对账**、证据测试」，而 `docs/wayfinder/map.md:15` 已写「5 个状态字面值」。T7 的读者正是要判「流程要不要改」的人，会带着旧数量进去 | `T7-process.md:12` vs `map.md:15` | 改成「5 字面值对账」 |
| 4 | concern | 计划 §9 E3 + `apps/desktop/tests/capabilities_evidence.rs:364-393` | E3 的必要代价之一：27 行里 `可用` 为 0，于是 C 组（可用必有留痕）、D 组（留痕写了没跑通必须降级）与 B 组的 `可用(偏移)` 分支在本批数据上**一次也没执行过**——它们恰是「不许把没跑通写成可用」的唯一机械保证。计划 §1 要求的反向验证只覆盖了证据路径；C/D 第一次真正生效的那一行，正是最需要它正确的一行 | 实测状态分布：`半通` 17 / `不存在` 9 / `偏移` 1 / `可用` 0；`capabilities_evidence.rs:364`（C）、`:379-393`（D）；计划 §1「反向验证：把某个符号名改错」 | §9 写明这三处分支尚未被任何数据触发；把 C/D 判据抽成对 `Row` 的函数、各加一条正反 fixture（同一文件内，不新增文件），否则「0 blocker 的绿灯」只证明了 A 组和证据存在性 |
| 5 | concern | 计划 §9 E3（状态上限 `半通`） | E3 的必要代价之二：`半通` 同时承载「有人跑通了个别零件」与「根本没人碰过整条链路」。区分只在另一小节的一行说明里（`capabilities.md:19`「空着就是没人跑通过」），跨表读数时看不到。用户最初的问题是「11 行 ✅ 读起来像只差一次手动验证」；`半通` 读起来像「一半能用」，是同一种误读形态换了个词 | `capabilities.md:19`、`:27`（推导表第 3 行「否/否 → `半通`」）、17 行 `半通` 的 `亲手验证` 全空 | 在推导表下补一句「`半通` + 空 `亲手验证` = 证据在源码里存在、整条链路无人跑通，读数按未知处理」；表头声明「本批 0 行 `可用`」 |
| 6 | concern | 计划 §9 E3 的波及面 / `docs/wayfinder/` | E3 把首批从「被亲手验证过的行」扩到「四个尺度各拿得到证据的行」，于是 T1–T4 的交付物**已经被本批满足**，但 map 仍把它们当未开工：`T1-concept.md` 交付物②「概念分组每一行都有真实证据」（已有 9 行）、`T3-plan.md`「计划分组每行带证据」（3 行）、`T4-invariants.md`「横切分组每行带证据」（7 行），spec §1–§4 也已写完（各自的交付物①）。进度又出现两处说法——ADR-0001 要消灭的形态 | `T1-concept.md` 交付物、`T3-plan.md` 交付物、`T4-invariants.md` 交付物；`capabilities.md` 四组共 27 行；`docs/product/capabilities-spec.md` §1–§5 | 在 `map.md` 的 Notes（或每张 T1–T4 文件头）加一行「2026-11-13 已有 27 行初稿与 spec 草案，本 ticket 只做复核与补漏」，否则 T5 判决会以为对账还没开始 |
| 7 | concern | `GLOSSARY.md:9-10`（E2 新增的 `概念`） | 与 spec 冲突两处：① glossary 说暂定「**不参与学习路径**」，spec §3.3 说「暂定概念**可以出现在计划里**，但必须标记且不能成为必需项」（D10e 同后者）——而 spec 第 4 行声明「词义以 `GLOSSARY.md` 为准」，词权在 glossary，照它实现会把暂定概念整个挡在计划外，正好做成 §3.3 禁止的方向；② `概念` 只列两态，`capabilities.md:46` 记「三值齐全（暂定 / 正式 / 废弃）」、`crates/domain/src/lib.rs:23-27` 确有 `Deprecated` → 词权威缺第三态，而同一份对账表把它算进「三值齐全」 | `GLOSSARY.md:9-10`、`docs/product/capabilities-spec.md:4`、`spec §3.3` 末条、`capabilities.md:46`、`crates/domain/src/lib.rs:23-27` | 改成「暂定（可缺依据，不进前置遍历；可出现在计划里但只能是被标记的非必需项）与正式（必须有 ≥1 依据）；废弃（不再作为知识）」，或明说「`废弃` 是管理动作而非知识状态」并同步 `capabilities.md:46` 的措辞 |
| 8 | concern | `AGENTS.md:219` vs `:228-229`（§2.2 抽查） | 同一小节两条相反：`:219` 说任何文本化结果（含 OCR 文本）都是「**派生：可重建**，允许长期缓存」，`:228-229` 说「OCR 事后补写的段落**不能靠重建恢复**」。第一条没写例外，而它正是实现「重建」的人会照做的那一条——按它重建就会静默丢掉 OCR 文本，与计划 D14b / 本报告 blocker 5 记下的失败模式同一个。另：`:228`「见 T2/T4 的欠账」是悬空指针，`grep -rn parser_version docs/wayfinder/` 零命中，两张 ticket 都没承接这条欠账 | `AGENTS.md:219`、`:228-229`；`grep parser_version docs/wayfinder/` → 0 命中 | `:219` 改「原则上可从原件重建（唯一例外：OCR 事后补写的段落，见下）」；`:228` 的「见 T2/T4」要么在 `T4-invariants.md` 补一行欠账，要么删掉 |
| 9 | suggestion | `docs/capabilities.md:17`/`:35-41` vs 测试 | 契约漏了两条测试已在执行的规则：① `:347` 把 `—` 当空值处理（文档未写这个约定）；② `:397-400` 对 `不存在` 行豁免「零条有效证据」（计划 §3.5 有、文档的「证据怎么写」没有）。照文档写不会知道 `—` 合法、也不会知道 `不存在` 行可以只有 `—` | `capabilities_evidence.rs:347`、`:397-400`；`capabilities.md:17`、`:35-41`；计划 §3.5「（`不存在` 态除外）」 | 在「证据怎么写」补两句：「`—` 表示本列没有内容」「`不存在` 的行可以没有任何证据」 |

### 三、核实过的现状

- **E1 的「9 行 `不存在`」属实**：概念 2（`capabilities.md:47,48`）+ 材料 4（`:63-66`）+ 计划 1（`:74`）+ 横切 2（`:81,86`），共 9 行，且**全部**带缺口说明（`偏移` 非空）——例外规则支撑着 1/3 的表，不是边角
- **测试与文档在 B 组上一致的是 `:32` 那一半**：`capabilities_evidence.rs:351` 的 `"不存在" => true` 允许空或非空，与 `capabilities.md:32` 一致、与 `:31` 冲突
- **E3 的「不是亲手验证过的行」属实**：27 行 `可用` 为 0、`亲手验证` 全空；计划 §1 的「首批覆盖亲手验证过的行」被 §9 改写，符合 `AGENTS.md` §0「实现中偏离计划的部分要回写文档」
- **E2 的 `概念` 与 spec §1.1 正面一致**：两态、括号内语义（暂定可缺依据 / 正式必须有依据）逐字对得上；不一致出现在 §3.3 与 `capabilities.md:46`（见 concern 7）
- **`docs/capabilities.md:80`「提案中心四态可查」不是 E4 残留**：这里的「四态」指 `ProposalSub` 的 4 个页签（`apps/desktop/src/app/mod.rs:237-243`：Pending / Applied / Rejected / Conflict），与进度词表无关，无需改
- **E4 在 spec / GLOSSARY 无残留**：`grep '四态|四个字面值|🟡'` 在这两份文件零命中；`AGENTS.md` 之外唯一残留是 `T7-process.md:12`
- **`AGENTS.md:172-174` 已是 5 字面值 + 指向 `docs/capabilities.md`**，D3b 的替换确实落地；`parser_version` 那句也按评审 blocker 6 改写成了「目标不变量」

### 四、无法判断

- 无。四条偏差与 §2.2 的判定所需证据全部落在仓库内，行号已实测
- 附注（不构成发现）：计划 §1 那条「输出 `N passed` 中 N = 表内被校验行数」的写法与实现不符——实测 `1 passed`（一个测试函数），行数在 `--nocapture` 的 eprintln 里。这是计划原措辞的问题，不是本次偏差，未计入

**偏差复审结论：需要修**（blocker 2 / concern 6 / suggestion 1）。E1/E2/E3 的方向都立得住，但 E1 只改了实现没改完契约（且反转了已 closed 的判定），E4 在 `AGENTS.md` 自身就没统一——两条都在「文档说 X、代码说 Y」这个本次要修的病灶上，改完可合并。

---

## 偏差复审第二轮

- 计划：`docs/changes/2026-11-13-retro-capabilities.md`（行号均指 HEAD `7537eb9`）
- 复审范围：**只核**上一轮的 2 条 blocker（① 偏移规则三段式 / tiebreak 例外 / §9 反转；② `AGENTS.md` 词表禁令作用域）+ §2.2 的「派生可重建 × OCR 不可重建」是否讲通。不重扫全文。
- 实测：`cargo test -p ueberneon-desktop --test capabilities_evidence` → `1 passed`（HEAD，未改任何文件）
- 结论：**可以合并**（blocker 0 / concern 2 / suggestion 1）

### 一、blocker 1（偏移规则自相矛盾 + tiebreak 缺例外 + §9 未记反转）→ closed

| 子项 | 状态 | 本轮实测证据 |
|---|---|---|
| 三段式是否无例外 | **closed** | `docs/capabilities.md:31` 自称「分三种（没有例外）」，`:33-35` 三条对 5 个字面值构成**划分**：`可用(偏移)`/`偏移` 必非空、`可用`/`半通` 必空、`不存在` 可空——5 个全覆盖、互不重叠，`没有例外` 字面成立；`:29` 二维表把 `不存在` 放独立行，与三段式不冲突 |
| tiebreak 是否开了 `不存在` 例外 | **closed** | `:37-38`「`偏移` 非空且无人跑通时，状态是 `偏移` 而不是 `半通`；`不存在` 不受这条 tiebreak 约束（它本来就不适用「跑通了吗」这一问）」——上一轮「9 行 `不存在` 字面上应读成 `偏移`」的漏洞被这条例外堵住 |
| B 组断言与之逐字对应 | **closed（断言层面）** | `apps/desktop/tests/capabilities_evidence.rs:348-353`：`可用`/`半通` → `!has_offset`；`可用(偏移)`/`偏移` → `has_offset`；`不存在` → `true`，与 `:33-35` 逐条对应；报错文案 `:356` 复述同一规则；`:346` 注释亦写明「`不存在` 行…可空也可非空」。9 行 `不存在`（`capabilities.md:56,57,72,73,74,75,83,90,95`）全带缺口说明，实跑通过 |
| §9 末是否记了反转 | **closed** | `docs/changes/2026-11-13-retro-capabilities.md:262-269`「E1 的连带反转（必须记）」写明「第一轮评审曾要求「`不存在` ⇒ `偏移` 必空」；E1 把这条**反转**了」，并记三段式 + tiebreak 例外 + 「若将来出现第六个状态字面值，必须重新审这条」；E1 行 `:255` 同步改成三段式描述 |

残留（不重开 blocker，见下表 1 与 3）：测试文件头 `:7` 与计划 §3.5 `:155` 仍是 E1 之前那版 `⇔`。

### 二、blocker 2（`AGENTS.md` 词表禁令自相矛盾）→ closed

| 位置 | 状态 | 本轮实测证据 |
|---|---|---|
| `:183` 命令式 | **closed** | HEAD 中已不存在；`grep '当作文档 bug'` 退出 1。现 `:184-186` 改为陈述式「每条能力记录都要带一行「证据」…历史文档里的 `✅` 不再回填证据，也不修」，作用域收窄到「能力记录」，不再命令修掉一切 `✅` |
| `:95` 悬空改名 | **closed** | `:95` 现为「（`可用` 门槛的 UI 验证、M 项手动清单…）」，不再引用旧小节标题；`grep '✅.*门槛'` 退出 1；`:170` 小节标题「状态词表（唯一）」与 `:172-174` 的 5 字面值自洽 |
| §2.1 的 `✅/❌` 与禁令冲突 | **closed** | `:172-175` 禁令限定为「**新增内容不得**再用 `✅/🟡/⬜` 表达进度」，并以括号显式开例外「（§2.1 权限表里的 `✅ / ❌` 不是进度，是「可否」，不在此禁令内。）」；§2.1 表在 `:209-214`，无第二套进度语义 |
| §2.2「派生可重建」× 「OCR 不能靠重建恢复」 | **讲通** | `:229-233` 同一条硬要求内先讲「派生层可以缓存、可以重建，但触发是四元组」，紧接「**例外**：OCR 事后补写的段落…重建之前必须先保留或单独存放，否则会静默丢掉」；原先那句无条件的「可重建，允许长期缓存」（`git show HEAD -- AGENTS.md` 的删除行）已移除，实现重建的人读到的是规则 + 同段例外 + 失败模式 |

### 三、残留（不阻塞合并）

| # | 级别 | 位置 | 问题 | 依据 | 建议 |
|---|---|---|---|---|---|
| 1 | concern | `apps/desktop/tests/capabilities_evidence.rs:7` | 测试文件头的契约摘要仍是 E1 之前那版 `⇔`：「`偏移` 非空 ⇔ 状态是 `可用(偏移)` 或 `偏移`」。它与同一文件 340 行后的断言（`:351` `"不存在" => true`）以及 `capabilities.md:35` 相反，于是同一文件里出现两套规则：读文件头的和读断言的各拿一套。代价有限——照文件头去删 `:351` 会被 9 行 `不存在` 立即判红 | `capabilities_evidence.rs:7` vs `:346-353`；`docs/capabilities.md:33-35`；HEAD `7537eb9` 的 diff **未触及**该文件 | 改成「`偏移` 与状态相容：`可用`/`半通` 必空；`可用(偏移)`/`偏移` 必非空；`不存在` 可空（非空即缺口说明）」 |
| 2 | concern | `AGENTS.md:231-232` | 悬空指针只换了个目标：原「见 T2/T4 的欠账」被改成「这条欠账记在 `docs/capabilities.md` 的材料分组」，但该分组没有这一行。结果「`parser_version` 必须非空」这条 schema 未强制的红线，在唯一进度权威里查不到，欠账等于没登记（即上一轮 finding 8 的同一项） | `grep -n 'parser_version\|欠账' docs/capabilities.md` 零命中；`docs/capabilities.md:64-75` 材料尺度共 8 行，无一条涉及 `parser_version`；`grep -rn 'parser_version' docs/wayfinder docs/product` 零命中；`migrations/0001_init.sql:116` 仍可空 | 二选一：在材料尺度加一行「`processing_runs.parser_version` 强制非空 \| 不存在 \| schema 未强制（`0001:116` 可空），新写入靠约定 \| `migrations/0001_init.sql`」；或把 `:232` 括号改成「schema 尚未强制，归 T6」并同步 ticket |
| 3 | suggestion | `docs/changes/2026-11-13-retro-capabilities.md:155` | 计划 §3.5 的 B 组表格仍是被 E1 推翻的那一版（「`偏移` 为空 ⇔ 状态 ∈ {`可用`, `半通`, `不存在`}」），与实现及 `capabilities.md:35` 相反。§9 `:255` 已记偏差，故不构成第二份权威，但读 §3.5 的人要翻到 §9 才知道这条已废 | `:155` vs `apps/desktop/tests/capabilities_evidence.rs:351`、`docs/capabilities.md:35`、计划 `:255` | 在 `:155` 规则后加「（已被 §9 E1 改为三段式：`不存在` 可空）」；上一轮只要求补 §9，故不计 blocker |

### 四、核实过的现状

- 9 行 `不存在` 全部带缺口说明且被判绿：`capabilities.md:56,57,72,73,74,75,83,90,95`；`cargo test -p ueberneon-desktop --test capabilities_evidence` → `1 passed`（HEAD `7537eb9`，工作区干净）
- HEAD `7537eb9` 只改 `AGENTS.md` / `GLOSSARY.md` / `docs/capabilities.md` / 计划 / 本报告，**未改** `apps/desktop/tests/capabilities_evidence.rs` → 残留 1 属漏改，不是有意保留
- `git show HEAD -- AGENTS.md` 里上一轮点名的三处旧文本（`✅` 门槛、`没有证据的 ✅ 一律…`、`见 T2/T4 的欠账`）全部消失，替换为 `:95`、`:184-186`、`:231-232`
- `migrations/0001_init.sql:116` 仍是 `parser_version TEXT`（可空），故 `AGENTS.md:231`「schema 尚未强制」属实；`git diff` 无 schema 变更
- `capabilities.md:17` 的列义「`不存在` 的行填缺口说明」与 `:35` 三段式同向，表头契约与相容规则不再互斥

### 五、无法判断

- 无。本轮五个判定点（三段式、tiebreak、B 组代码、§9 反转、AGENTS 三处 + §2.2）所需证据全部在仓库内并已实测。

**第二轮偏差复审结论：可以合并（blocker 0 / concern 2 / suggestion 1）。** 上一轮 2 条 blocker 的每个子项均已 closed；残留三条都只是一两行文本，其中 concern 2（`AGENTS.md:232` 的欠账指针）建议合并前顺手改掉，其余可随后续 commit 处理。

可以合并
