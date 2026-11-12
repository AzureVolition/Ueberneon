# 计划评审：llm-routing

- 计划：`docs/changes/2026-11-12-llm-routing.md`
- worktree：`.worktrees/llm-settings`（分支 `agent/llm-settings`）
- 第一轮结论：**需修改**（blocker 5 / concern 6 / suggestion 2）
- 第二轮结论：**需修改**（blocker 3）
- 第三轮结论：**需修改**（blocker 1 / concern 2 / suggestion 1）
- 第四轮结论：**通过**（blocker 0 / concern 1，concern 承接三轮未落项，不阻塞开工）

## 第四轮（增量复审）

只核一条 blocker（三轮 #1：v3 与 v2 的形状判别规则没写死）及其与现有读盘代码的相容性。

### 第三轮 blocker 是否清零

| 三轮 # | 状态 | 依据 |
|---|---|---|
| 1 形状判别规则没写死 | **清零** | 计划 §4.4 新增判别表（188-196 行，自上而下：`models`/`tasks` → v3；`providers`/`routes` → v2；扁平三字段 → v1；都没有 → 空配置），并写出反序后果（198-200 行「先看 `providers` 会把刚保存的 v3 当成 v2 读，`models`/`tasks` 被静默丢弃」）与「v3 序列化永远写出这两组键」、「测试 `saved_v3_file_is_not_read_as_v2` 守住这条」（200 行）；测试已落进 §9-3b（349 行），断言「`models`/`tasks` 都在、两档仍解析得到配置」——反序实现在 `migrate_v2` 上会得到 0 model + 两档 `Unrouted`，必红，**可证伪** |

### 与现有形状的相容性（问题 A）

- v1 扁平文件只有三个键：`{"base_url","model","api_key"}`（`docs/changes/2026-11-12-llm-settings.md:99`；
  `model.rs:152-156` 的 `ConfigParts` 同形）。没有 `models`（复数）/`tasks`，**不会误判成 v3**；
  且 v3 判别用的是 `models`，与 v1 的 `model` 不同键名，无前缀混淆。
- v2 文件只有 `providers` + `routes`（`model.rs:1019-1027` 的 `SettingsDto`；写侧 `ModelSettings{providers,routes}`
  `model.rs:763-766`），序列化不带 `base_url`/`model`/`api_key`，**不会误判成 v1**。
- 现有判别只看「键在不在」（`model.rs:1050` `dto.providers.is_none() && dto.routes.is_none()`），新表就是把这一条
  补上 v3 分支并固定顺序，方向与现状一致，没有引入新的读盘约束。
- 结论：判别表与 `SettingsDto` / `read_settings` 的既有形状**相容**，A 项无 blocker。

### 第四轮发现（1 条 concern，不阻塞）

| # | 级别 | 位置 | 问题 | 依据 | 建议 |
|---|---|---|---|---|---|
| 1 | concern | 计划 §4.4 190-196 行「键存在」未定义判定方式 | 「键存在」有两种实现，落到**两种失败语义**：`serde_json::Value` 的 `get(k).is_some()`（`"models": null` 算存在 → 进 v3 分支 → 反序列化 `Vec<Model>` 失败 → `Unreadable`，**会报**）；用 `Option` 探针（沿用 `SettingsDto` 写法，`null` → `None` → 掉到 v2 分支 → 静默丢弃，和本轮修掉的那个 bug 同类）。计划的其它缺口（`providers` 空算 `Missing` 还是 `Loaded`）也取决于同一处实现选择 | 计划 190-196 行；`model.rs:1019-1027`；`model.rs:1050`；既有测试 `empty_v2_file_falls_back_to_environment`（`model.rs:1692-1698`，断言 `matches!(read, Loaded{..})`） | 表下加一句：判别在**原始 JSON 的键集合**上做（`Value::as_object()`），`null` 也算键存在；`providers` 空判 `Loaded{providers: []}`（回落 env 由 §4.1 负责），保住 `draft_at` 的 path 与 1692 行测试。后者是三轮 concern 3 的未落项，一句话即可 |

## 核实过的现状

- 三轮 blocker 1 所依据的代码事实仍成立：`SettingsDto` 只有 `providers`/`routes`/三扁平字段（`model.rs:1019-1027`），
  判别在 `model.rs:1050`，`#[serde(default)]` + 不 `deny_unknown_fields`（`model.rs:1017-1018`）→ 多余键被忽略，
  不会因手写键改变分支。
- v1 写出的键集：`docs/changes/2026-11-12-llm-settings.md:99` 与 `model.rs:152-156` 一致，无 `models`/`tasks`，属实。
- v3 `ModelSettings` 若要「永远写出 `models`/`tasks`」，当前派生方式（`model.rs:761` `#[derive(Serialize)]` 无
  `skip_serializing_if`）天然满足；计划 200 行 + 测试 3b 双重守住，属实。
- 本轮顺手改的三处与正文对得上：`Incomplete` 已无 `Box`（123 行）；§11 首行已无 `open_dialog` / 「页面内展开面板」退路
  （386 行 → 现为「遮罩 / Esc」）；§10 M5 已写「覆盖层出中文」。
- 计划 181 行 `read_settings(..) // 读盘 + 判形状 + 调上面两个之一` 现在由 188-200 行的表承担，注释不再是唯一依据。

## 仍未落地的既有 concern（不扩容，定稿前一句话回应即可）

- C3（三轮 concern 3）`providers` 空 → `Missing` 还是 `Loaded`：见本轮发现 1 的同一句修法。
- C6 `validate` 仍缺 `UnknownModel`、仍不拒 `anthropic` / `custom`（§4.3 vs §3）。
- C7 §6 退化分支仍未写「只判 `stream()` 是否 `Ok`、不排空流」。
- C8 §4.2 与 §5.3 复选框文案两个语义；v1 迁移 `translation_enabled: true`（表默认 `false`）两处理由未统一。
- C9 §4.4 model 复用判据仍只有「同 provider 同 api_name」，没写 trim / 大小写。
- C10 §6 / §11 仍把「`/models` 200 + 空数组」当成功，`settings.rs:463-472` 判据未调整。
- C11 `Draft` 仍只有 `selected_provider` / `selected_task`，`merge_provider_form`「留空 = 不修改」规则未落位。

## 无法判断

- `V2Dto` 是私有还是迁移完成后删除——计划未写，仓库里没有依据。
- M1–M6 手动项的判定人与执行时点（D7 仍写「需确认」）。
