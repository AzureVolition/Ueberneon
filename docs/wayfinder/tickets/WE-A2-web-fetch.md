---
ticket: WE
map: wiki-evidence
labels: wayfinder:task
blocked_by: ['WE-A1-concept-evidence.md']
---

# A2 网页获取：按需取一份材料

## Question

概念没有现成材料时，依据从哪来？

要回答：搜索 provider 怎么选、token 怎么存；抓回来的网页怎么变成可引用的材料；
它和模型 provider 为什么不共用任务路由。

## 交付物

- 设置页新增「网页获取」分区：provider 列表（DuckDuckGo / Brave Search）+ token
  （0600、Debug 打码、不落 SQLite）
- 抓取结果落成 `web_snapshot` 材料（快照原件文件 + URL + 抓取时间）
- ~~从概念页发起「找依据」→ 选结果 → 存成材料 → 落成依据~~
  **2026-11-13 用户否决**：界面上的「找依据」与设想不同，撤掉；
  搜索改为 **Agent 的工具**（`web_search` / `web_fetch`，见下）

## 已定（原 WE-A 合并票的设计，2026-11-13 归档时并入）

- 快照元数据**不新增表**：URL 落 `SourceLocator::Html.url`（抓取、重定向之后的最终地址），
  抓取时间由 `materials.created_at` 表示。将来出现「同一材料多版快照」再开专属表
- 网页快照必须能读：材料页对 `web_snapshot` 列段落（点段落定位高亮），
  不做 HTML/CSS 排版还原——只要文字与段落顺序
- 挂依据的选段规则（2026-11-13 用户改口，替代「自动选一段」）：抓完直接进
  **快照段落索引 + 正文（派生文本）**面板——段号 + 段落文字 + 命中词高亮，默认
  **预勾选命中最多的一段**，人可改、可多勾，一次挂多条。排序固定原文顺序（好对照页面位置），
  不做「按命中重排」。面板顶部给两个出口：**打开原网页**（已做）/ 到材料库看
  （「用外部程序打开原件」归 A4，别在这里半做）
- 「原页面」只能做到派生文本：`HtmlParser` 不保留 CSS / 图片 / 脚本，面板标题必须写
  「快照正文（派生文本）」，不许假装排版还原（`AGENTS.md` §2.2）
- 一次列 10 条（2026-11-13 拍板）
- **默认来源改成 Wikipedia**（2026-11-13，用户实测后改口）：原定默认 DuckDuckGo，
  实测它的 HTML 端点整页返回 HTTP 202 反爬挑战页（GET / POST 都一样），零配置用户
  一个结果都拿不到。Wikipedia 走 MediaWiki 公开 API（`list=search`），不要 token、
  不给挑战页，代价是**只搜百科**。DuckDuckGo 保留为第二个来源（换网络/地区可能可用），
  它被挡时明确报「来源拒绝了请求：…换一个来源」，不再伪装成「没搜到」或解析失败

## 验收

从概念页发起一次网页搜索，选中一条结果，它成为该概念的一条依据，点开能跳到快照原文。

## 结论（2026-11-13：代码落地，等亲手验证）

**「一个概念缺依据时去网页取一条」从票面变成了一条能点的路径。**

- 搜索：`crates/providers/src/websearch/`（trait + 注册表 + DuckDuckGo + Brave），
  未知来源报错、不静默换人；抓取记**重定向之后**的地址，超上限不截断
- 快照：`HtmlParser` + `import_web_snapshot`，原件落
  `materials/originals/<id>/original.html`，`material_type = web_snapshot`，
  URL 进 `SourceLocator::Html.url`，抓取时间由 `materials.created_at` 承担（不建专属表）
- 配置：`~/.ueberneon/web-search.json`，0600 + 原子写 + `Debug` 打码，与 `llm.json` 分开
- 界面：设置页「网页获取」分区；概念页「找依据」= 搜索 → 取回 → 段落索引（段号 +
  命中 + 已挂）→ 预勾选一段 → 可改可多勾 → 一次挂多条；材料页按段落读快照
- `capabilities.md`：`网页获取` 从 `不存在` 转 `半通`（工具与来源都有，等亲手验证）；
  `网页快照作为材料` 从 `不存在` 转 `偏移`（解析/导入在，但没有入口调用）

**未做 / 明确的缺口**（2026-11-13 修订：界面已撤掉，下面第 3、4 条不再适用）：



- 触发词高亮只到「命中」标记，不做行内着色（要富文本 span，A3 做 `[n]` 时一起）
- 「用外部程序打开原件」还是没有入口 → A4
- 段落多于一屏时没有虚拟滚动，超过 400 段只显示前 400（如实写出来）
- `可用` 只能由用户亲手填：跑一次
  `cd /Users/linjiageng/code/rust/ueberneon/.worktrees/we-a2 && scripts/dev-desktop.sh`
  然后建一个空概念 → 找依据 → 搜索 → 取回 → 勾一段 → 挂依据

## 范围变更（2026-11-13，用户拍板）

**撤掉**：概念页「找依据」面板、快照段落勾选与「挂 N 条依据」、桌面端的搜索/抓取封装。

**改成工具**（当时落在 `crates/agent/src/web.rs`；下一轮已随循环整体搬进
`crates/agent-loop/src/tools/`，见本票「范围再变」）：

| 工具 | 干什么 | 副作用 |
|---|---|---|
| `web_search` | 搜一次，返回标题 / URL / 摘要（JSON） | 无（`read_only() == true`） |
| `web_fetch` | 抓一页 → 落成 `web_snapshot` 材料（原件留盘 + 派生段落）→ 返回材料 id 与前 40 段 | 往材料库写一份快照；**不写正式知识**（`AGENTS.md` §2.1） |

- 工具实现 `llm::tool::ToolMeta`，`schemas()` 直接给出 `Request.tools` 要的形状
- 唯一入口 `web::call(search, fetch, name, arguments)`：ReAct 循环拿到
  `Chunk::ToolCallComplete` 后只调它；认不出的工具名报错（不返回空对象）
- 落成材料而不是只回文本：材料是证据的载体，原件在磁盘上、可重新解析、可引用

**为什么这么改**（用户原话「依据的部分暂时不要，这个和我设想的不同，只保留搜索作为
agent 的 tool」）：谁是依据、哪一句支撑哪一句，应该由 Agent 在对话里判断并提议，
而不是让用户在一张段落清单上手动勾选。

**接线（同日补上）**：对话里加了最小的 ReAct 循环——`chat::ask_with_tools`：

- 请求带上两个工具；模型要工具就执行，结果以 `role: tool` + `tool_call_id` 回给它，
  直到它给出文字答案或到 `MAX_TOOL_ROUNDS`（3）
- 工具报错不中断对话：错误当成工具结果交回去，让它自己换查询或承认不知道
- `reply.fetched` 带上这次取回的材料；对话框里显示成「取回 · 标题」chip，点开到材料库
- 取回后立刻刷新材料库（不然材料是有了，界面看不见）

## 范围再变（2026-11-13 夜，用户拍板）：用**老 agent 循环**，不另写一套

用户原话：「agent 循环老代码不是有吗，我想用那个。」

查证结果：老循环在 `src/state_agent/`（`AgentCore` + `Running<Streaming>` /
`Running<Executing>` 状态机，约 2k 行），**`running.rs` 里没有任何 `crate::db` 调用**，
所以它本身不绑旧库；绑旧库的只有 `AgentCore::push_message` / `persist_usage`。
老工具集里**已经有 `WebFetch`**（`src/tools/internal/web_fetch.rs`，带 SSRF 防护），
缺的只有「去哪找 URL」那一步。

于是这一批的最终形状：

| 部分 | 落点 | 说明 |
|---|---|---|
| 循环 | `src/state_agent/`（不新增） | `apps/desktop/src/app/agent_loop.rs` 只做驱动：塞消息、注册工具、推到 Done |
| 搜索工具 | `src/tools/internal/web_search.rs`（新） | `WebSearch`，只读；来源与 token 由调用方注入 |
| 抓取工具 | `src/tools/internal/web_fetch.rs`（复用） | 老工具原样用，一行为没改 |
| 配置 | `apps/desktop/src/app/websearch.rs`（保留） | `~/.ueberneon/web-search.json`，0600 + 打码 |
| 手写循环 | **删除** | `crates/agent/src/chat.rs::ask_with_tools` 与 `crates/agent/src/web.rs` 全部删掉 |

为了让「用老循环、但不用旧库」成立，在老代码里加了一个开关：
`AgentCore.history: Option<Arc<dyn HistorySink>>`（`crates/agent-loop/src/agent/mod.rs`）：
默认 `None` = 只有内存历史，旧 App 用 `.with_history(Arc::new(SqliteHistorySink))` 接上旧库。
新桌面端不接——否则新对话会顺手在 `~/.ueberneon/data.db` 里建表并写一份历史，两套库各存一半。
（抽 crate 之前这里是 `persist_history: bool`，那个开关已经不存在了。）

~~代价：`apps/desktop` 依赖根 crate，链接进来整个老 App（dioxus / ort）。~~
**已解决（同日，用户要求「现在就抽成 crate」）**：循环 + 工具集搬进
`crates/agent-loop`，新旧两个 App 共用；`apps/desktop` 不再依赖根 crate。
详见 `docs/changes/2026-11-13-agent-loop-crate.md`。

## 现状修订（2026-11-13 晚，合入 main 前）

上面「结论」一节写于界面还在的时候，已经不准了。**以这一节为准**：

- 界面上的「找依据」面板、勾选段落、挂依据：**已删除**（用户要求）
- 搜索：`crates/agent-loop/src/tools/web_search.rs` 的 `WebSearch`（只读）
- 抓取：`crates/agent-loop/src/tools/web_fetch.rs` 的 `WebFetch`（老工具，只读，回文本不落材料）
- 循环：老 `src/state_agent` 抽成 `crates/agent-loop`，桌面端 `agent_loop.rs` 驱动
- 快照材料：`import_web_snapshot` / `HtmlParser` 与材料页段落视图都在，但**没有入口调用**，
  所以 `docs/capabilities.md` 那一行是 `偏移` 而不是 `半通`
- 亲手验证怎么做：对话框里问一个本地没有的问题，看它是否先 `WebSearch` 再回答
