# 2026-12-09 · Agent 的材料清单与跨材料检索工具

## 目标与验收标准

**问题**：用户问「我有什么材料」，Agent 答不出来。它并非偷懒——对话里的 7 个工具中，
三个材料工具都必须先解析到**一份具体材料**（`crates/agent/src/tools/material.rs:53`
`resolve_material`；`SearchMaterialParams.material` 是必填字段 `:317-320`），而上下文里
只有「当前正在看的那一页」（`crates/agent/src/chat.rs:119` `build_context`）。它没有任何
获取材料清单的途径。

**验收标准**

1. 新工具 `ListMaterials`（无参数）能让 Agent 回答「工作区里有哪些材料」：标题、id、
   页数、有多少页真的有文本；材料库为空、以及某份材料还没解析出正文时，话术分别不同。
2. 新工具 `SearchMaterials`（`query` 必填）能在**所有材料**里检索，每条命中自带
   `材料 id + 标题 + 页码 + block id + 块内字符区间`，可直接填进 `CiteMaterial`。
3. 一份材料最多占 5 条命中，先输出一行「命中在：A（4）、B（1）」，厚书不能占满预算。
4. 两个工具都只读、免审批（对齐 `apps/desktop/src/app/agent_loop.rs:390-407`）。
5. `docs/capabilities.md` 对应行同步更新，`capabilities_evidence` 通过。

## 范围 / 非目标

**做**

- `crates/agent/src/tools/material.rs`：新增 `ListMaterials`、`SearchMaterials`，注册进
  `register_material_tools`（现在只有三个工具，`:634-638`）。
- `crates/agent/src/chat.rs`：`CHAT_SYSTEM`（`:286-307`）补一句——不知道有哪些材料时先调
  `ListMaterials`，不要在猜的名字上失败。现有第 1 条明写「材料片段不是材料全文，也不能
  代替『材料里有什么』」（`:290-291`），新工具正好补上它留下的空档。
- `crates/agent/src/tools/material.rs`：`SearchMaterial` 的 description 补一句指向
  `ListMaterials`（它与新工具只差一个 `s`，必须靠描述消解）。
- `apps/desktop/src/app/agent_loop.rs`：工具名期望（`:371`）与免审批清单（`:390`）扩两项。
- `docs/capabilities.md:116` 那一行（「Agent 读材料」）扩写为「清单 / 全库检索 / 按页读 /
  搜一份 / 记引用」，并补证据。

**不做**

- 不做材料库界面的全局搜索框（`apps/desktop/src/app/reading/search.rs:37` 仍只搜单份材料；
  这是另一件事，另开 ticket）。
- 不改 `SearchMaterial` 语义（`material` 仍必填），不合并成一个带 `mode` 的工具。理由写在
  `crates/agent/src/tools/material.rs:3-7`：把「读一页」与「搜一份」合成 page/query 二选一
  的工具，模型会在两个参数之间摇摆——这是老世界的教训。
- 不动 storage 层：跨材料检索已经存在（`crates/storage/src/store.rs:3133`
  `search_block_hits`，不带材料参数即全库；想要显式 `None` 用 `:3147`
  `search_block_hits_in`。`BlockHit` 自带 `material_id`/`page`/`snippet`，`:2946`），
  `crates/material/src/lib.rs:1639` `search_hits` 也早暴露了，只是**没有调用方**。
- 无 migration，无新表，无新 crate。

## 计划步骤

每一步一个 commit。

1. **`list-materials`**：新增 `ListMaterials`。
   - 参数：无（空对象 schema）。
   - 数据：`store.list_materials()`（`crates/storage/src/store.rs:1925`）返回
     `(材料, 页数, 块数)`，按 `created_at` 倒序；再对每份材料取
     `store.material_coverage()`（`:2311`）拿到「有文本多少页」。
   - 输出：一行总数 + 每份一行。块数 = 0 或 `pages_with_text` = 0 时明确标
     「还没解析出正文，搜它不会有结果」。
   - 空库：`工作区还没有任何材料`，不给候选、不假装搜过。
   - 测试（先在旧代码上红）：`listing_materials_needs_no_parameters`、
     `an_empty_library_and_an_unparsed_material_say_different_things`。
2. **`search-materials`**：新增 `SearchMaterials`。
   - 参数：`query`（必填，语言提示同单材料版）、`max_results`（默认 40，上限 100）、
     `max_chars`（默认 6000，上限 20000）。
   - 取数：`store.search_block_hits(query, pool)`（它内部就是
     `search_block_hits_in(None, …)`，`:3147`，全库；FTS5 trigram / LIKE 回落由 storage
     处理），`pool = (max_results*8)` 且 ≤ 400；然后按材料分组，
     每份最多 5 条，再按全局预算截断。
   - 输出：一行「命中 N 份材料，共 M 处」+ 一行「命中在：材料（条数）」+ 每条命中
     `[材料: 《标题》(id)] 第 p 页 [block: b] #n [start-end]` + 片段。区间用
     `find_spans`（`crates/material/src/lib.rs:485`）算，不让模型自己数字符。
   - 零命中话术沿用单材料版的原则：一次没命中不是结论，换词/换语言再试，并**点名**
     全库还是某一份。
   - 测试：`searching_across_materials_names_the_material_for_every_hit`、
     `a_thick_book_cannot_take_every_slot`、`a_cross_material_span_is_accepted_by_cite`、
     `the_library_search_budget_is_bounded`。
3. **`prompt-and-registration`**：`register_material_tools` 加两个工具；
   `CHAT_SYSTEM` 与 `SearchMaterial` 描述补指认；`apps/desktop/src/app/agent_loop.rs` 的
   工具名期望与免审批清单扩两项。
   - 测试：`the_conversation_registers_read_tools_and_the_two_concept_writers`（改名或
     就地扩为 9 项）、`the_web_tools_do_not_need_approval`、
     `prompt_points_at_the_material_list_before_guessing`。
4. **`docs`**：`docs/capabilities.md:116` 行更新 + 证据；本文件补「实际改动 / 测试结果 /
   未做项」。

## 涉及的文件 / crate / 迁移

| 文件 | 改动 |
|---|---|
| `crates/agent/src/tools/material.rs` | +`ListMaterials` +`SearchMaterials` +注册 +测试；`SearchMaterial` 描述加一句 |
| `crates/agent/src/chat.rs` | `CHAT_SYSTEM` 加一条规则 |
| `apps/desktop/src/app/agent_loop.rs` | 工具名期望、免审批清单 |
| `docs/capabilities.md` | 第 116 行 |

crate：`ueberneon-agent`（主要）、`ueberneon-desktop`（测试）。**无迁移。**

## 风险与回滚

- **模型滥用清单工具**：每轮都先列一遍。缓解：描述里限定「用户问有哪些材料、或你不知道
  材料名时用」；schema 无参数，误调代价只有一次往返。
- **N+1 查询**：`ListMaterials` 对每份材料调一次 `material_coverage()`。个人库是几十份量级，
  可接受；**不得**在持有 `conn()` guard 时调（`AGENTS.md §2.7` 锁不可重入，同线程重入直接
  panic），逐条查必须在独立作用域里。
- **公平性不是保证，是上限**：`pool` 是全局 BM25 top-N，一本书命中极多时仍可能挤满 pool。
  「每份最多 5 条」只是上限，没有「每份保底 1 条」。
- **空库话术退化成「材料里没有」**：扫描件 `pages_with_text = 0` 时，如果不标出来，
  模型会拿零命中当结论。这是本改动最容易犯的错，测试专门钉它。
- **回滚**：整条改动是「多加两个工具」，回滚 = `git revert` 三个 commit；没有数据形状变化，
  没有迁移，老版本读新库、新版本读老库都成立。

## 验证命令与测试

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/material-search-tools
cargo fmt -p ueberneon-agent
cargo test  -p ueberneon-agent
cargo test  -p ueberneon-desktop --lib agent_loop
cargo test  -p ueberneon-desktop --test capabilities_evidence
cargo test  -p ueberneon-desktop --test docs_hygiene
cargo check --workspace
```

新增测试（都会先在未改动代码上跑红）：

- `listing_materials_needs_no_parameters`
- `an_empty_library_and_an_unparsed_material_say_different_things`
- `searching_across_materials_names_the_material_for_every_hit`
- `a_thick_book_cannot_take_every_slot`
- `a_cross_material_span_is_accepted_by_cite`
- `the_library_search_budget_is_bounded`
- `prompt_points_at_the_material_list_before_guessing`

`cargo test -p ueberneon-desktop` 全量会跑 PDFium 渲染，交付前跑一次。

## 实际改动、测试结果与偏差

**commit**

| commit | 内容 |
|---|---|
| `a91bb1f` | `feat(agent)`：`ListMaterials` + `SearchMaterials` + `has_searchable_text` + 6 条测试 |
| `9531c10` | `feat(agent)`：`CHAT_SYSTEM`、`SearchMaterial` 描述、工具名期望、免审批清单 |
| 本文档所在 commit | `docs`：`docs/capabilities.md` 第 116 行 + 本节 |

**偏差一：步骤 1 与 2 合成一个 commit**。两个工具在同一文件里相邻，拆开只能靠部分暂存，
价值低于出错风险。计划里的四个 commit 实际是三个（工具 / 接线与提示词 / 文档）。

**偏差二：`has_searchable_text()` 是计划外新增的**。原计划说「块数 = 0 时标未解析」，
**这是错的**：扫描件照样有页块，只是 `content = NULL`。测试
`an_empty_library_and_an_unparsed_material_say_different_things` 第一次跑就红了——
正好是本文档「风险」那节预言的错。现在判断改为 `blocks > 0 && pages_with_text > 0`，
清单与零命中话术共用这一处。

**测试结果**（全部在本 worktree 跑过）

```
cargo test -p ueberneon-agent                                   70 passed
cargo test -p ueberneon-desktop --bin ueberneon-desktop agent_loop   7 passed, 1 ignored（需网络）
cargo test -p ueberneon-desktop --test capabilities_evidence     1 passed
cargo test -p ueberneon-desktop --test docs_hygiene              1 passed
```

**红/绿验证**（把 bug 形状改回去，测试必须红）

- `has_searchable_text` 改回「只看块数」→ `an_empty_library_and_an_unparsed_material_say_different_things` 红。
- 去掉每份材料 5 条上限 → `a_thick_book_cannot_take_every_slot` 红。

**未做**

- 材料库界面的全局搜索框（本就不在范围）。
- `pages_with_text` 对每份材料是一次单独查询（材料几十份量级可接受）；没有批量覆盖度接口，
  如果以后材料数上百，应该加一条 SQL 一起取。
- 两个工具在真实对话里的行为（模型会不会滥用清单）只能人眼看，见下。

**要人眼看的部分**

`docs/capabilities.md` 那行仍是 `半通`：agent 只把它写成 `半通`，`可用` 要用户亲手留痕。
启动：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/material-search-tools
scripts/dev-desktop.sh
```

值得点的三条：① 对话里问「我有什么材料」，它应该调 `ListMaterials` 而不是猜书名；
② 问「哪本书讲过 X」，它应该调 `SearchMaterials` 并给出材料名；③ 对一份扫描件问里面的内容，
它应该说「这份还没有正文」，而不是「材料里没有」。

## 需要拍板的决策点（对话中已定，这里是签核）

1. **两个新工具而非合并**：`ListMaterials`（清单）+ `SearchMaterials`（全库检索），
   不把范围塞进现有 `SearchMaterial` 的可选参数里。
2. **清单内容 = id + 标题 + 页数 + 有文本页数 + 块数**，不含分组、不含阅读进度。
3. **跨材料命中自带可引用定位**（material id + 标题 + 页 + block id + 区间），
   不做「先给材料名，让模型再补一次 SearchMaterial」的退让。
4. **预算**：默认 40 条 / 6000 字；每份材料最多 5 条；先输出「命中在哪些材料」。
5. **命名**：`ListMaterials` + `SearchMaterials`（复数=全库），并靠描述消解与
   `SearchMaterial` 的一字之差。
