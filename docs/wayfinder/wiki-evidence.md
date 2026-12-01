---
map: wiki-evidence
labels: wayfinder:map
created: 2026-11-13
---

# Wiki 的依据与对话工作台

## Destination

**概念的每句断言都能追到依据；agent 能在对话里与你一起改 wiki，而你随时能拒绝。**

具体到可验证：建一个概念 → 从网页取一条依据 → 正文里出现 `[1]` → 点开跳到材料对应位置 →
你把它转正式 → 下次对话里 agent 改两处 wiki，你中途改一处，它看得见 → 你否决一步，它继续。

## Notes

- 词义以 `GLOSSARY.md` 为准；「提案」= 一次文本变更提交，不改变状态
- 权限切分（`docs/decisions/0001-need-review.md` §3）：
  对话（可批准，不改状态）｜独立编辑窗口（改字，**无状态权**）｜右侧工作区（改状态与结构）
- 顺序：A1 → A2 → A3 → A4 → B → C → D；**一次只有一条分支**（`docs/decisions/0003-process.md` §5）
- A 拆成五张：A1 依据与状态闸门（不联网）/ A2 网页获取 / A3 正文 `[n]` 引用 /
  A4 逃生口与解析器收口点 / A5 wiki 树面板（按 `concepts.domain` 多级路径）/
  A6 新建弹窗与文件夹（依赖 A5）
- 写工具只能写草稿，不能写正式知识（`AGENTS.md` §2.1）
- 交付门：`/skill:code-review`；`ub-mode` 三闸门尚未安装

## Decisions so far

- [A1 依据与状态闸门](tickets/WE-A1-concept-evidence.md)：概念依据表落地；新建默认暂定；
  转正式只有一个窗口（先数依据再改、同一事务）；晋升只复制依据不转正式；
  界面有状态徽标与「依据 N」，行级菜单在顶层浮层。用户已亲手验证，两行转 `可用`
- [A2 网页获取](tickets/WE-A2-web-fetch.md)：provider（Wikipedia 为默认）+ 配置分文件；
  **界面上的「找依据」按用户要求撤掉**，搜索做成 agent 工具；循环用老代码，已抽成
  `crates/agent-loop`（`tools::WebSearch` / `tools::WebFetch`），桌面端
  `apps/desktop/src/app/agent_loop.rs` 驱动它。`网页获取` 转 `半通`；
  `网页快照作为材料` 是 `偏移`——解析与导入都在，但没有入口调用（对话只用 `WebFetch` 读文本）
- [旧合并票 WE-A 归档](../archive/2026-11-13-we-a-evidence-chain.md)：它把依据链/网页/[n]/逃生口
  装在一张票里，已被 A1–A6 取代；仍有效的设计要点已并入 A2 / A3 / A4 三张票，
  `agent/we-a-evidence-chain` 不再按它实现

## Not yet specified

- **对话内的撤销**：你否决 agent 的一步之后，它已经改过的多处草稿怎么回退
- **一个 step 里跨多个 wiki 的边界**：一次能改几个页面、超了要不要拆 step
- **批注的行号如何随正文变化重定位**
- **状态工作区与编辑窗口之间的一致性**：编辑窗口保存后，右侧状态工作区何时刷新

## Out of scope

- 实时协同合并（CRDT / OT）
- 跨窗口事件广播（`fork_services` 之后各窗口独立，靠重读库）
- docx / epub / plain_text / 公式识别 / 来源下载（已降级）
- **`app/mod.rs` 的拆分（已关）**：2026-12-01 拆完，14227 → 2612 行。阅读器进
  `app/reading/{load,view,selection,search,geometry,tabs}.rs`，页面进
  `app/{chat,chat_tabs,knowledge,learning,library,proposals,settings,services}.rs`，
  界面测试进 `app/ui_tests.rs`。剩下的是状态类型、`WorkspaceView::new`、`build()`、
  `persist_ui` 这类横切方法——再降就得拆类型与工具函数，收益不大，停在这里。
  证据：`docs/changes/2026-12-01-material-library-reader-window.md` §12 P2-9 / P2-10。
