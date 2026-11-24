# A2 网页获取：按需取一份材料

日期：2026-11-13
分支：`agent/we-a2`
ticket：`docs/wayfinder/tickets/WE-A2-web-fetch.md`
来源决策：`docs/decisions/0001-need-review.md` §2.1 第 3 条、`docs/product/capabilities-spec.md` §2.3

## 0. 现状（每句带 `path:line`，写入前已 `rg` 核过）

> **这张表是计划时的现状（提交 `e5c0ea5`，2026-11-13）**，行号会随之后的提交漂移
> （评审已核出两处：`create_material(..., "pdf", ...)` 已到 `:906`、`mime_for` 已到 `:1191`；
> `provider.rs` 的三个常量/函数到 `:91`/`:98`/`:132`）。判断现在怎么样，以代码为准，
> 不要拿这张表当索引。

| 事实 | 证据 |
|---|---|
| 已有 HTTP 客户端与"最多 N 字节"的下载助手 | `crates/providers/src/provider.rs:88`（`MAX_DOWNLOAD_BYTES`）、`:95`（`http_client`）、`:113`（`download_bytes_limited`） |
| 已有两个"材料来源"provider（Gutenberg / OpenStax），走的是 async + 搜索 | `crates/providers/src/gutenberg.rs:27`、`openstax.rs:17`、`agent/src/materials.rs:49` |
| 桌面端调 async 网络时必须自建 runtime（GPUI 的 executor 不是 tokio） | `apps/desktop/src/app/model.rs:504-522`（`list_models` 自建 current_thread runtime + `block_on` + 超时） |
| 材料导入把类型写死 `"pdf"`，并在 `mime_for` 处拒绝非 PDF | `crates/material/src/lib.rs:760`（`create_material(..., "pdf", ...)`）、`:967-975`（`mime_for`） |
| 解析器是可插拔 trait：`supports(mime)` + `parse_with_progress` | `crates/material/src/lib.rs:313-322` |
| 网页类定位已经存在：`SourceLocator::Html { url, selector }` | `crates/material/src/lib.rs:118-121` |
| 概念依据表与挂依据的服务接口（A1 已落地） | `crates/storage/src/store.rs::add_concept_evidence`、`crates/knowledge/src/lib.rs::add_concept_evidence` |
| 设置页已有「provider + token + 0600 + Debug 打码」的成熟范式可借 | `apps/desktop/src/app/model.rs`（`Provider` / `restrict_file` / `restrict_dir`）、`apps/desktop/src/app/pages/settings.rs::{providers_tab,models_tab,routing_tab}` |
| 仓库里**没有任何 HTML 解析依赖** | `Cargo.toml` / `crates/*/Cargo.toml` 里 `scraper|html5ever|html2text` 零命中 |

## 1. 目标与验收

**目标**：概念没有现成材料时，能**按需取一份网页**当依据，且这份材料遵守三层权威
（原件落文件、正文派生、元数据进 SQLite）。

验收（可点）：

```
概念详情 →「找依据」→ 输入查询 → 结果列表 → 选一条 → 抓取并落成材料 →
该概念出现 1 条依据 → 转正式按钮变成可用
```

验收（可测）：

- [ ] DuckDuckGo 结果解析：给定一段固定的 HTML 夹具，解析出 N 条（标题 / URL / 摘要），URL 全是 http(s)
- [ ] Brave：给了 token 才发起请求，没给 token 时**明确报错**而不是静默退到别的 provider
- [ ] 抓取落盘：快照写到 `materials/originals/<material_id>/original.html`，`sha256` 与文件一致
- [ ] `material_type = web_snapshot`，`SourceLocator::Html { url, .. }` 的 url 等于**抓取时**的 URL
- [ ] HTML → blocks：段落级切分，`content` 非空；解析不完整时带 warning（不静默丢）
- [ ] 挂依据：抓完能拿到 block id，走 A1 的 `add_concept_evidence`

## 2. 范围 / 非目标

**做**：搜索 provider（DuckDuckGo / Brave）+ token 配置 + 抓取 + 快照材料 + HTML 解析 +
概念页「找依据」入口。

**不做**：

- 正文 `[n]` 引用渲染（A3）
- 材料逃生口、解析器选择收口点（A4）
- 抓取去重/增量更新/定时刷新：一次搜索一次抓取，不做站点扫描
- 富文本保真：不做 CSS、图片、脚本；只要**文字与段落顺序**
- 多语言搜索参数调优：先用 provider 默认

## 3. 关键决策

| # | 决策 | 理由 |
|---|---|---|
| D1 | 搜索放 `crates/providers/src/websearch/`，与 Gutenberg/OpenStax 并列 | 它俩已经是"外部材料来源"，同一层的职责；不新开 crate |
| D2 | `trait WebSearch { async fn search(&self, q, limit) -> Vec<WebHit> }`，两个实现：`DuckDuckGo`、`Brave` | provider 选择在设置里，接口必须统一；Brave 用 `X-Subscription-Token`，DuckDuckGo 用公开 HTML 端点不需要 token |
| D3 | token 存 `~/.ueberneon/web-search.json`，0600 + 原子写 + Debug 打码 | 与模型配置同一套做法，但**不塞进模型的任务路由**：一个回答"去哪取"，一个回答"用谁想" |
| D4 | 快照正文**落文件**，`document_blocks` 是派生 | 三层权威：原件在磁盘、可重建、可 diff |
| D5 | 新增 `HtmlParser: DocumentParser`（`supports("text/html")`），块级 = 段落/标题/列表项，`locator = Html { url, selector }` | 复用既有解析管线；`selector` 用 `tag:nth-of-type(n)` 形状，A3 的跳转要靠它 |
| D6 | HTML 解析引入 `scraper`（html5ever） | 手写 HTML 切分在这件事上一定错（转义、嵌套、注释、`<script>` 里的假标签）。代价：多一棵依赖树，首次编译变慢；写进 §5 风险 |

## 4. 计划步骤（分两次提交，第一次不碰 UI）

**① 搜索与抓取（CLI/测试可验）**

1. `crates/providers/Cargo.toml` 加 `scraper`
2. `crates/providers/src/websearch/mod.rs`：`WebHit { title, url, snippet }`、`trait WebSearch`、
   `pub enum WebSearchKind { DuckDuckGo, Brave }`、`search(kind, token, query, limit)`
3. `duckduckgo.rs`：解析 `https://html.duckduckgo.com/html/?q=…` 的结果块
4. `brave.rs`：`https://api.search.brave.com/res/v1/web/search`，`X-Subscription-Token`
5. `crates/material`：`import_web_snapshot(bytes, url, title) -> ImportReport`（写 `original.html`、
   `material_type = "web_snapshot"`、`mime = text/html`、sha256、解析成 blocks）
6. `HtmlParser` 实现 `DocumentParser`，`parse` 产出 `ParsedDocument`（含 warnings）
7. 测试：结果解析夹具、token 缺失报错、快照落盘 + sha256、HTML→块

**② 概念页「找依据」**

8. `apps/desktop/src/app/websearch.rs`（新）：配置读写（0600、原子写、Debug 打码）+ 自建 runtime 调搜索/抓取
9. 设置页新增「网页获取」卡片：provider 选择 + token 输入 + 保存
10. 概念详情「找依据」按钮 → 面板（查询框 + 结果列表 + 「用这条」）→ 抓到后挂依据、刷新依据数

## 5. 风险 / 回滚

| 风险 | 应对 |
|---|---|
| 新增 `scraper` 拖慢首次编译 | 一次性成本；`providers`（搜结果）与 `material`（切正文）各加一次，同一版本号。若不可接受，退路是手写 tokenizer + 明确标注"只支持简单页面" |
| 搜索端点是公开但**非官方 API**（DuckDuckGo HTML） | 解析失败必须报错并用结果数=0 区分"没结果"；Brave 是官方 API，优先推荐 Brave |
| 抓页面可能很大（>256MB 上限） | 复用 `download_bytes_limited`；超限报错，不截断后假装完整 |
| 抓到的页面需要登录/是 SPA | 解析出的块为空 → 明确警告"未解析到正文"，不落一条空依据 |
| 存 token 的文件 | 0600 + 原子写 + Debug 打码；不进 SQLite（与模型配置一致） |
| 网络不可用 | 报错到状态栏，不重试、不阻塞 UI（沿用模型配置的 runtime + 超时） |

回滚：新增文件为主；迁移零改动（`material_type` 是 TEXT，`web_snapshot` 只是新取值）。
`git revert` 即可，已抓的快照材料留在磁盘上不影响启动。

## 6. 验证命令

```bash
cargo test -p ueberneon-providers
cargo test -p ueberneon-material
cargo test -p ueberneon-desktop
```

手动（两行）：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/we-a2
scripts/dev-desktop.sh
```

## 7. 需要你拍板

**已拍板（2026-11-13）**：

1. 默认 provider = ~~DuckDuckGo~~ → **Wikipedia**（2026-11-13 实测后改：
   DuckDuckGo 的 HTML 端点整页 202 反爬挑战，零配置拿不到结果；Wikipedia 走 MediaWiki
   公开 API，不要 token。DuckDuckGo 降为第二个来源，Brave 仍要 token）
2. 一次列 **10** 条结果
3. 挂依据不再是「自动选一段」，改成 **段落索引 + 预勾选 + 可多选**，原文顺序、命中词高亮
   （理由与代价见 ticket `WE-A2-web-fetch.md` 的「已定」；工作量反而省——材料页的快照阅读
   视图与它共用一份段落列表）

## 7.1 原始提问（保留，供追溯）


1. **默认 provider**：Brave（要 token，官方 API，稳）还是 DuckDuckGo（不要 token，靠解析 HTML，可能随时坏）？
   我推荐**两个都做、默认 DuckDuckGo**（零配置就能用），Brave 需要 token 时再切。
2. **一次抓几条**：搜索结果限 10 条（我推荐），用户选一条再抓。
3. **挂依据挂哪块**：抓完自动挂"与查询最相关的那一段"（按关键词命中数选），还是让用户在段落列表里自己点？
   我推荐**自动选一个 + 允许再换**，否则"找依据"变成"读整页再挑"，比手动粘链接还慢。

## 8. 进度（收尾回填）

| 计划步骤 | 实际 | 验证 |
|---|---|---|
| ① 搜索与抓取 | `crates/providers/src/websearch/{mod,duckduckgo,brave,fetch}.rs`，`scraper` 进 `providers` 与 `material` 两个 crate | `cargo test -p ueberneon-providers` 23 passed |
| ① 快照导入 + HTML 解析 | `HtmlParser` / `parse_html_document` / `import_web_snapshot`，`parser_name` 参数化 | `cargo test -p ueberneon-material` 23 passed |
| ② 配置读写 | `apps/desktop/src/app/websearch.rs`（0600、原子写、打码、坏文件退回默认值） | 8 条单测 |
| ② 设置页分区 | `ModelTab::WebSearch` + `websearch_tab` | 1 条 UI 测试（写盘 + 清除 + 不回填明文） |
| ② 找依据 | 面板 + `preselect_block` + `hang_picked_evidence` | 预勾选单测 |
| 补（原计划外） | 材料页 `web_snapshot` 段落视图——票面验收要求「点开能跳到快照原文」 | 1 条 UI 测试 |

**偏差**：

- 计划里第 3 条决策（自动选一段）在执行前被用户改成「段落索引 + 预勾选 + 多选」，已回写 §7
- 原计划没料到的：材料页对非 PDF 材料会落进 PDF 管线报「没有可显示的页面」，
  所以补了快照段落视图（也就顺带完成了票面验收里「点开能读」那一半）
- 面板里「打开原件文件」没做，归 A4（解析器收口与逃生口是同一件事，拆开做会做两遍）

**评审后修正（同日，`e12c4ff` / `dbe4a29` / `b42ab36`）**：

- 段序：原来按标签分批选，块序不是原文顺序 → 改成一条合并选择器（`select` 本身按文档序）
- 选择器：全文计数的 `nth-of-type` 会在嵌套页面撞车 → 改成从根到块的完整路径
- 抓取：曾自己抄一份下载逻辑并先缓冲再查上限 → 复用 `download_bytes_with_final_url`
- DuckDuckGo 空结果：曾把「没搜到」与「结构变了」都报成 Parse → 拆成两条路
- 材料页快照段落补上点选高亮（票面要求，上一版漏了）

## 9. 实测后的修正（2026-11-13，用户报错触发）

用户跑起来报错，查到的根因不是代码 bug，是**来源本身不可用**：

```
curl -A "ueberneon/0.1" "https://html.duckduckgo.com/html/?q=vector+space"
→ HTTP 202，15086 字节，页面里是 anomaly / challenge
POST 同端点、加浏览器 UA 也一样 202；lite.duckduckgo.com 同样 202
```

于是：

- 新增 `crates/providers/src/websearch/wikipedia.rs`（`list=search` 公开 API，
  按查询里有无 CJK 决定 en / zh 站点），并**成为默认来源**
- `ProviderError::Blocked` 新变体：202 与挑战页单独报「来源拒绝了请求：换一个来源」，
  不再混进 `Http(202)` 或 `Parse`
- 一条 `#[ignore]` 的联网测试 `the_default_source_answers_a_query`：搜一次 + 抓一页，
  证明**此刻**默认来源真能用。夹具测试抓不到「默认配置一个结果都没有」这类问题
- 教训写进 ticket：非官方端点的 provider 不能当默认值，默认值必须有联网守卫

回归：`cargo test -p ueberneon-providers`（30 passed）、
`cargo test -p ueberneon-desktop --bin ueberneon-desktop the_default_source -- --ignored`（真联网，passed）。

## 10. 范围再变（2026-11-13，用户拍板）：界面撤掉，只留 Agent 工具

「依据的部分暂时不要，这个和我设想的不同，只保留搜索作为 agent 的 tool。」

- 删：`WebPick` / `SnapshotPick` / `open_web_pick` / `run_web_search` / `fetch_web_hit` /
  `hang_picked_evidence` / `preselect_block`，`pages/knowledge.rs` 的面板与「找依据」按钮，
  以及桌面端不再需要的同步网络封装（`websearch::{search,fetch,run,open_in_browser}`）
- 加：`crates/agent/src/web.rs` 的 `WebSearchTool` / `WebFetchTool`（`ToolMeta`）、
  `schemas()`、唯一入口 `call(...)`；5 条夹具测试 + 1 条 `#[ignore]` 联网端到端
- 留：providers（三个来源）、`import_web_snapshot` / `HtmlParser`、材料页的快照段落视图
  （网页快照是材料，材料必须能读）、设置页「网页获取」配置
- 未接：对话里的 ReAct 循环（C 票）。今天这两个工具没有被任何代码调用，
  这一点写在 ticket 的「范围变更」里，不假装能用

**同日再补（接线）**：`chat::ask_with_tools` —— 对话带两个工具往返，
`MAX_TOOL_ROUNDS = 3`，工具错误回灌给模型，取回的材料进 `reply.fetched` 并在对话框里
显示成 chip。三条测试：失败的调用回灌、轮数上限、真联网搜一次（`--ignored`）。

## 11. 再变：用老 agent 循环（用户拍板）

「agent 循环老代码不是有吗，我想用那个。」

- 删：`crates/agent/src/web.rs`、`chat::ask_with_tools` / `run_tool_loop` / `stream_once` /
  `WebTools` / `MAX_TOOL_ROUNDS`、`ChatReply.fetched` 与对话里的「取回」chip
- 加：`apps/desktop/src/app/agent_loop.rs`（驱动老状态机）、
  `src/tools/internal/web_search.rs`（老工具集里唯一的缺口：搜索）、
  `AgentCore::without_persistence()`（新桌面端不写旧库）
- 复用：`src/state_agent/running.rs` 整个循环、`src/tools/internal/web_fetch.rs`
- ~~影响：`apps/desktop` 依赖根 crate；增量编译 ~36s~~
  **已解决**：同日把循环抽成 `crates/agent-loop`，桌面端不再依赖根 crate
  （见 `docs/changes/2026-11-13-agent-loop-crate.md`）

验证：

```
cargo test -p ueberneon                      618 passed（老 App 不回归）
cargo test -p ueberneon-desktop              139 passed + 文档校验
cargo test ... --ignored (desktop agent_loop) 真联网：WebSearch 执行 → 结果回灌 → 第二轮答案
cargo test -p ueberneon --lib web_search -- --ignored  真联网搜索，通过
```
