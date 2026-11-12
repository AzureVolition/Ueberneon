# 多 provider + 按用途选模型 + 从服务拉模型列表

- 任务 slug：`llm-providers`（接在 `llm-settings` 同一分支上，前一版 7 个 commit 是地基）
- 分支：`agent/llm-settings`（未合并，继续在此分支）
- worktree：`.worktrees/llm-settings`
- 日期：2026-11-12
- 状态：**已实现**（6 个 commit；`cargo test` 全绿；N1–N9 手动验证待跑，见 §14）
- 前情：`docs/changes/2026-11-12-llm-settings.md`（单套 `base_url/model/api_key` 已实现并全绿）
- 评审：`docs/reviews/2026-11-12-llm-providers-plan.md`（第一轮 blocker 5 / concern 5 / suggestion 4，已按 §12 逐条消化）

---

## 1. 用户实测暴露的两件事

### 1.1 「连接测试成功，但没有任何内容返回」

**根因（已按评审改正，三条并列事实，不再是「空 delta」）**：

| # | 事实 | 代码 |
|---|---|---|
| a | `probe` 拿到**第一块** `Chunk::Text` 就 `return`，只显示这一小段（`连接可用：你`） | `model.rs:628-633` |
| b | 首块可能是**纯空白**（`"\n"`）——它非空所以会被转发，`format!("连接可用：{text}")` 渲染出来就是「连接可用：」+ 空 | `model.rs:628-633` + `mod.rs:4058` |
| c | `max_tokens: 16` 对推理模型可能全被 reasoning 吃掉，此时得到的是「连接失败：模型未返回文本」（**不是**成功的空行） | `model.rs:603`、`model.rs:1076` |

评审据此否掉了第一版归因（原写法假定 SSE 层会转发空串 delta，实际 `stream.rs:143` 有
`if !content.is_empty()` 过滤，全仓 `Chunk::Text` 只有两个产生点，都带这个过滤）。
**对话之所以正常**：它累加全部文本再判空（`chat.rs:503-519`），且 `max_tokens = 2000`。

修法（三条一起做）：
1. 累加全部文本块，`trim()` 后非空才算成功；
2. 只有空白 → `Err("已连接，但模型只返回了空白")`；只有推理没有文本 →
   `Err("已连接，但模型未返回文本（只收到推理内容）")`；
3. 结果行带事实：`连接可用（3 块 · 42 字符）：<去空白后的文本>`，`max_tokens` 提到 64
   （**只降低概率，不保证**；保证来自第 1、2 条的判空与文案）。

### 1.2 需求变化：一个模型不够

- 多个 provider（不同网关/账号）；
- 按用途选模型：对话便宜快、后台抽取稳而长；将来 PDF 翻译是第三档；
- 填完 URL+key 后从服务拉模型列表点选，手填保留、优先选列表；
- 旧 `llm.json` 自动迁移。

四条已由用户拍板：两档用途（对话 / 后台抽取）、多 provider + 每用途选 provider+model、
`GET /models` 拉取 + 手填、自动迁移。

## 2. 目标与非目标

### 目标

- **A. 多 provider**：可增删改 `{label, base_url, api_key}`；key 只落 `0600` 文件。
- **B. 按用途解析**：`Purpose::Chat`（对话）与 `Purpose::Extract`（扫描 / 深挖 / 计划）
  各自解析成一套 `LlmConfig`；下游 workflow 签名不变（它们只收 `Arc<dyn Provider>`）。
- **C. 模型列表**：`GET {base_url}/models` 拉 id 点选，手填随时可用；拉不到只影响列表。
- **D. 连接测试说清事实**（§1.1）。
- **E. 旧配置不丢**：扁平 `llm.json` 读入后视为「一个 provider + 两档都指向它」。

### 非目标

- PDF 翻译用途本身（`Purpose` 留扩展位，真做功能时加变体）。
- provider 级自定义模型列表端点（只支持标准 `/models`）。
- 模型能力探测（上下文长度 / vision / 价格）——界面不承诺。
- 每 provider 的「默认模型」；模型只属于用途。
- Keychain、多窗口广播、文件监听（沿用上一轮结论）。

## 3. 数据格式（`~/.ueberneon/llm.json` v2）

```json
{
  "providers": [
    { "id": "p-3f2a…", "label": "OpenAI", "base_url": "https://api.openai.com/v1", "api_key": "sk-..." },
    { "id": "p-9c81…", "label": "百炼",   "base_url": "https://dashscope.aliyuncs.com/compatible-mode/v1", "api_key": "sk-..." }
  ],
  "routes": {
    "chat":    { "provider": "p-3f2a…", "model": "gpt-4o-mini" },
    "extract": { "provider": "p-9c81…", "model": "qwen-max" }
  }
}
```

写死的规则：

- **不引入 version**（沿用上一轮 §4.6）。`providers` 与 `routes` 都声明为 `Option<...>`：
  **`None` = 键不存在**（只可能是旧格式），**`Some(vec![])` / `Some({})` = 新的空配置**。
  这一个区分是迁移判据的全部依据——用 `#[serde(default)]` 会把两者压成同一个值，
  从而把「provider 被删光」误判成旧格式（评审 blocker 2）。
- `id` 用 `ueberneon_storage::Store::next_id("p")`（uuid，跨进程唯一，零额外依赖；
  评审 suggestion：不要自己发明「时间戳+序号+冲突重算」）。
- `routes` 的键序列化为 `chat` / `extract`。**反序列化走 `BTreeMap<String, RouteRef>` 再筛**：
  未知 purpose 键直接忽略，而不是让整份文件变 `Unreadable`——沿用「手写多余键不该让配置报废」
  这个已确立的决定（评审二轮 concern 7）。
- **迁移**：`providers` 键不存在 → 用扁平字段造一个 provider（label 取 host）+ 两档都指向它。
  扁平字段缺失时继续走现有的 `ConfigProblem::Incomplete{path, fields}`（一次报全，语义不变）。
  **读路径绝不写文件**，下次保存才写 v2。
- **删除语义统一**：删掉最后一个 provider ≡ 清除全部配置 ≡ 删除文件（回落 env）。
  `validate` 因此拒绝保存 `providers: []`（提示「至少保留一个 provider，要清空请用『清除全部配置』」），
  而 `resolve` 把手工改出来的 `providers: []` 当作文件缺失（回落 env），
  不让一个空壳文件静默废掉 env。

## 4. 类型与解析

```rust
pub enum Purpose { Chat, Extract }              // serde: "chat" / "extract"
                                                // 不叫 Role：`llm::Role` 已是 system/user/assistant/tool

pub struct Provider { pub id: String, pub label: String, pub base_url: String, pub api_key: String }
pub struct RouteRef { pub provider: String, pub model: String }

pub struct ModelSettings {
    pub providers: Vec<Provider>,
    pub routes: BTreeMap<Purpose, RouteRef>,
}

// 手写 `Debug` 脱敏（沿用 `LlmConfig` 的做法）：`Provider` 里有 key，
// 派生 Debug 会把它打进日志、panic 与测试失败输出。`Draft` 同理（它含 Provider）。
// 「留空 ＝ 不修改」在 v2 里的落点是 `merge_provider_form(&FormValues, &Provider) -> Provider`
// （api_key/ label / base_url 各自 trim 后为空才沿用旧值），与 `merge_form` 同一套规则。

pub enum SettingsRead {
    Missing,
    Unreadable { path: PathBuf, error: String },
    Loaded { path: PathBuf, settings: ModelSettings },
}

/// 设置页草稿：可以处于「还没填完」的状态，只有在 `validate` 通过后才写成 `ModelSettings`。
pub struct Draft {
    pub providers: Vec<Provider>,
    pub routes: BTreeMap<Purpose, RouteRef>,
    /// 正在编辑的 provider，用 **id** 而不是下标：删一个 provider 不会让选中项错位。
    /// `None` = 没有任何 provider 可编辑（首次启动 / 只靠 env）。
    ///
    /// 从磁盘建草稿时：`selected` = `providers` 里的**第一个**（文件顺序），
    /// 因为「进设置页」要能立刻看到并改一个 provider，而不是停在空选中态。
    pub selected: Option<String>,
}

pub enum Resolution {           // 形状不变：只描述「某个用途解析出的一套配置」
    config, source, parts, problem, ignored,
}
```

**`Resolution` 不承担设置页草稿的职责**（评审 blocker 3）：一个用途的解析只需要一套值，
设置页需要 N 个 provider + 两条 route + 选中项，`parts` 装不下。所以拆成两个类型：
`resolve_purpose()` 返回 `Resolution`，设置页用 `Draft`。

### 4.0 空草稿的语义（评审二轮 blocker 1）

用户会遇到三种「没有 provider 可编辑」的处境：首次启动（文件不存在）、只靠 env、
手工把文件改成 `providers: []`。三者都表现为 `Draft { providers: [], selected: None }`，
写死：

- provider 编辑区的三个输入框**清空并置灰**，上方显示「先点『新增』」；
- 「用途」「模型」「测试连接」「保存」按钮置灰（没有 provider 就没有可校验的对象）；
- 「删除」只对 `selected: Some(id)` 有效；**删掉最后一个 provider = 执行「清除全部配置」**
  （删文件 + 重新解析 + 回填草稿），而不是「保存一个 `providers: []` 的文件」。
  这样 §3 的「删最后一个 ≡ 清除全部配置」与 §4.2 的 `NoProviders` 不再对同一个动作给出两个结果：
  走删除按钮永远走清除路径，`validate` 的 `NoProviders` 只作为防御（手工构造的草稿）。

### 4.1 `resolve_purpose(read: &SettingsRead, purpose: Purpose, env: &EnvView) -> Resolution`

| 情况 | 结果 |
|---|---|
| `Missing` | env 那一套，**两档都用它**（与今天一致，M0/N8 不回归） |
| `Unreadable` | `ConfigProblem::Unreadable`，不回退 env |
| `Loaded` 且 `providers` 为空 | **当作 `Missing`**（回落 env）——见 §3 末条 |
| 该用途没有 route | `ConfigProblem::Unrouted { purpose }`，**绝不拿另一档顶替**（两档是独立承诺） |
| route 指向的 provider 不存在 | `ConfigProblem::UnknownProvider { id }` |
| provider 的 base_url 非法 | `ConfigProblem::BadBaseUrl { value, from: File(path) }` |
| provider 的 api_key 为空 | `ConfigProblem::ProviderUnusable { label, why: "缺少 API Key" }` |
| 全部正常 | `config: Some(LlmConfig{..})`、`source: File(path)`、`parts` = 该 provider 三字段 + 该用途的 model |

`ignored` 只有一条判据（评审二轮 concern 3 + 三轮 blocker 1）：

> **这次解析有没有回落到 env？**
> 没有回落 → `ignored = env.set_var_names()`；回落了（`FileRead::Missing`，
> 或 `providers` 为空）→ `ignored = vec![]`。

按这条展开，**以下每一种都带 `ignored`**（它们全部没有回落到 env）：
正常命中、`Unrouted`、`UnknownProvider`、`ProviderUnusable`、`BadBaseUrl{from: File}`、
`Unreadable`、迁移后仍 `Incomplete`。最后两类尤其重要：README 承诺「文件坏了会说明
哪几个环境变量因此被忽略」，缺了就是违约；而现有测试
`corrupt_file_is_reported_and_does_not_fall_back_to_env` 断言的正是这件事，不许改。

实现上，**返回空 `ignored` 的只有两种情形**（现在代码里是四处 `Vec::new()`）：

- `resolve_from_env` 那一支（回落 env——它正在生效，没有被忽略的东西）；
- `NoHome` 早退（根本没能定位到文件，谈不上「谁的配置被忽略」；这里继续选择直接拒绝
  而不是退到 env，理由沿用上一轮）。`ConfigProblem::NoHome` 因此**不进** §4.1 的
  「带 ignored 的穷举」列表。

`describe()` 只在 `ignored` 非空时追加文案，所以它不需要动。

### 4.2 `validate(draft: &Draft) -> Result<ModelSettings, RejectReason>`

- `providers` 为空 → `RejectReason::NoProviders`；
- 被 route 引用的 provider 不存在 → `RejectReason::UnknownProvider`；
- 被 route 使用的 provider 缺 key / base_url 非法 → `EmptyKey` / `BadBaseUrl`；
- **一条 route 都没有** → `RejectReason::NoRoutes`（两档全空等于写一个把 env 全掐死的空壳）。
  提示文案指向**正确的那一步**：`先给某一档选好模型（用途行），再保存；要彻底清空请用「清除全部配置」`
  ——删掉被两档共用的 provider 之后就是这个状态（provider 还在、route 没了），
  此时按钮可用、保存被拒，提示必须告诉用户去点「设为某用途」，而不是去点清除；
- **允许只配一档**（用户可能暂时只想让对话可用），未配的档在使用时报 `Unrouted`。
  代价写死：保存后文件即权威，另一档若原本靠 env 顶着会变成「未配置」——
  保存结果行**按实际缺失的档生成**（评审二轮 blocker 2：写死两句就等于只覆盖了后台抽取）：
  `已保存；对话未配置，之前的环境变量不再生效` / `…；后台抽取未配置…`，两档都缺则根本存不下去。
  这条警告由纯函数 `saved_notice(&ModelSettings, &EnvView) -> Option<String>` 产出，并有测试
  （§9.17）。

## 5. 设置页

```
模型
 ├ 来源      对话      gpt-4o-mini · api.openai.com · 文件
 │           后台抽取  qwen-max · dashscope… · 文件
 │          （未配置/坏配置：显示 ConfigProblem::short；有 env 被忽略时句尾追加
 │            「· 已忽略环境变量 UEBERNEON_LLM_MODEL」）
 ├ 用途      对话      [ OpenAI · gpt-4o-mini ] [设为对话]
 │           后台抽取  [ OpenAI · qwen-max ]    [设为后台抽取]
 │           用途模型  [ gpt-4o-mini              ]   ← 独立输入框
 ├ Provider  [OpenAI] [百炼] [+ 新增] [删除]
 │           label    [ OpenAI                     ]
 │           接口地址  [ https://api.openai.com/v1 ]
 │           API Key  [ •••••••••• ] 👁  已保存 sk-…4f2a，留空表示不修改
 ├ 模型      [获取模型]   列表最多 50 个，点一个即填入上面的「用途模型」
 └           [测试连接] [保存] [清除全部配置]        结果行
```

**两条不能动的约束**（评审 blocker 4 / concern 8）：

1. **「来源」行必须保留**，且是**每个用途一句**：它承载三件今天已在展示、且有对外承诺的事实
   （README「文件存在即为权威」、prd 5-C「设置页会说明哪几个环境变量被忽略」）。
   坏配置时第一行显示 `problem.short()`，不再分用途。
2. **用途行不得回填 provider 表单**：`label` / `接口地址` / `API Key` 三个输入框只由
   「当前选中的 provider」驱动；用途只驱动**独立的**「用途模型」输入框和「设为某用途」按钮。
   否则「刚粘完 key（框里为空＝不修改）就点了用途」会把粘好的 key 静默抹掉。

其它：

- provider 选择用**按钮行**（`Button::toggled` 高亮当前项），不引进 `Select`/popup；
  数量是个位数。
- 模型列表是**可点列表 + 一个始终可编辑的文本框**：点列表 = 填入文本框。
  「优先列表 / 保留手填 / 可切换」由同一个控件满足，不需要显式模式开关。
  **渲染上限 50**（`/models` 可能返回几百个，而 `model_panel` 每帧重建）；截断在纯函数里做。
- 「获取模型」用表单里的 base_url + key（未保存也能拉）。
- 所有网络动作都有进行中标记、10s 超时、句柄入字段（沿用上一轮教训）。

## 6. `/models` 放在协议层，不在 UI 层

`apps/desktop` 没有 `reqwest`，而 `/models` 有三条既有约定必须复用：`Bearer` 头、
`{base_url}/models` 拼法、本机地址强制 `no_proxy`（`src/llm/src/openai/mod.rs:60-66`，
上一轮就是踩过 Ollama + 系统代理的坑才加的）。所以在 `src/llm` 里加：

```rust
pub async fn list_models(base_url: &str, api_key: &str) -> Result<Vec<String>, ProviderError>;
pub(crate) fn parse_models(body: &str) -> Result<Vec<String>, ProviderError>;   // 纯函数，单测
```

desktop 只做「建 runtime + 10 秒超时 + 展示」。解析接受标准
`{"data":[{"id": "..."}]}`，字段缺失/非数组 → `ProviderError::Json`；返回空列表算成功。

`list_models` 放在 `src/llm/src/openai/mod.rs`（**不新开文件**），这样能直接复用同文件的
`is_local_url()`（现在私有，改成 `pub(crate)`）与 client 构造，不会出现第二份 `no_proxy` 规则。
**列表截断 50 落在一个 desktop 侧纯函数 `model::cap_models(Vec<String>) -> (Vec<String>, usize)`**
（返回前 50 个与被丢弃的数量），有断言。

## 7. 计划步骤（每步一个 commit）

| # | 步骤 | 可核对的产物 |
|---|---|---|
| 1 | `docs(scope)`：本文件 + 评审报告 | 本文件、`docs/reviews/2026-11-12-llm-providers-plan.md` |
| 2 | `fix(desktop)`：`probe_text` 纯函数（累加 + trim + 空白/仅推理两类错误）+ `probe` 包装 + `max_tokens` 64 + 结果行带「N 块 · M 字符」 | 测试 1-3（§9）；`model.rs:1076` 的上界断言同步改 |
| 3 | `feat(llm)`：`llm::list_models` + `parse_models`（协议知识与 `no_proxy` 复用） | `cargo test -p llm`：`parse_models_reads_standard_shape` 等 |
| 4 | `feat(desktop)`：v2 类型 + 迁移 + `resolve_purpose` + `validate` + `saved_notice`。**旧的 `resolve` / `FileRead` / `current_at` 原样保留**（6 个调用点还在用），新旧并存才能单独编译 | 测试 4-11、17 |
| 5 | `feat(desktop)`：切换调用点为 `llm_config(purpose)`（`self.llm_chat` / `llm_extract`），面板头两处（`mod.rs:4582`、`:4907`）改用新的 `describe_sources()`；**删除旧 API**；改写两条 UI 测试（12/13） | 编译期 + 测试 12、13 |
| 6 | `feat(desktop)` 5a：provider 行（选中/新增/删除 + 删最后一个走清除）+ label 框 + v2 读写接上设置页 | 测试 14、18 |
| 7 | `feat(desktop)` 5b：用途行 + 用途模型框 + 「设为某用途」+ 两行来源（用 §4.0 的空草稿规则） | 测试 12（扩展：两档 + 空草稿） |
| 8 | `feat(desktop)` 5c：获取模型 + 列表点选（≤50）+ 失败态 | 手动 N2/N3 |
| 9 | `docs`：README / prd-v1-alignment / refactor-plan§21 | 见 §10 |

编译门（评审二轮 concern 5：这几步最容易出现「单独编不过」）：

- 步骤 4 只**新增**，不删旧函数——否则 `mod.rs` 的 6 个调用点、`settings.rs:353`、
  `model.rs` 里 14 条测试当场编不过。
- 步骤 5 才删旧 API，并**同一步**改掉两处面板头与两条 UI 测试；此时设置页仍读
  `view.llm_chat.describe()`，一直到步骤 7 才换成两行来源。
- 步骤 6/7/8 各自只动 `settings.rs` 的一段，互不依赖，任何一步停下也能编译。
- 步骤 2 独立成 commit：**已复现的 bug 修复**，与新增能力无关，可单独 revert。

## 8. 涉及文件

- `apps/desktop/src/app/model.rs`：`Purpose` / `Provider` / `RouteRef` / `ModelSettings` /
  `SettingsRead` / `Draft`、迁移、`resolve_purpose`、`validate`、`probe_text`、`list_models` 包装
- `apps/desktop/src/app/mod.rs`：字段（`llm_chat` / `llm_extract` / `llm_draft` / `llm_label_input` /
  `llm_model_input` / `llm_purpose` / `llm_models` / `llm_models_error` / `models_task`）、
  `llm_config(purpose)`、设置页动作、两个现有 UI 测试改写
- `apps/desktop/src/app/pages/settings.rs`：模型区块重排
- `apps/desktop/src/app/shell/mod.rs`：`apply_tab` 的 Settings 分支回填草稿
- `src/llm/src/openai/mod.rs`（或 `list_models.rs`）+ `src/llm/src/lib.rs` 导出
- `docs/`：README、prd-v1-alignment、refactor-plan §21
- 依赖表：desktop **不新增**（`futures` / `tokio` 已有；`reqwest` 由 `src/llm` 用）

数据库：无 migration。

## 9. 测试清单

`apps/desktop/src/app/model.rs` 的 `mod tests`：

1. `probe_text_returns_every_chunk`（`[Text("Po"), Text("ng")]` → `"Pong"`）
2. `probe_text_rejects_whitespace_only`（`[Text("\n\n")]` → Err 含「空白」）
3. `probe_text_reports_reasoning_only`（`[Reasoning{..}]` → Err 含「推理」）
4. `legacy_flat_file_migrates_to_one_provider_two_routes`
5. `empty_v2_file_falls_back_to_environment`（`providers: []` → 回落，不报 UnknownProvider）
6. `flat_file_missing_fields_keeps_incomplete_semantics`（一次报全三项）
7. `purposes_resolve_independently`（两档不同 provider + model）
8. `missing_route_is_not_filled_from_the_other_purpose`
9. `route_to_unknown_provider_is_reported`
10. `provider_without_key_is_unusable`
11. `validate_rejects_no_providers_and_unknown_route_refs`；`validate_allows_a_single_purpose`
11b. `validate_rejects_when_no_purpose_is_routed`（两档全空 → `NoRoutes`）
11c. `draft_selected_none_when_there_are_no_providers`（空草稿不会解析出某个 provider 的三字段）
12. `entering_settings_refills_both_purposes`（**改写** `entering_settings_refills_the_model_form`）
13. `saving_persists_the_draft_as_v2`（**改写** `saving_the_form_writes_the_injected_file`）
14. `deleting_a_provider_drops_only_its_routes`（删 A（chat→A，extract→B）→ 只剩 extract，且 model 未变）
15. `ignored_env_vars_listed_per_purpose`（含「只配一档时另一档也带 ignored」）
17. `saved_notice_names_the_purpose_that_lost_its_env`（纯函数：两档缺一档 → 文案点名那一档）
18. `cap_models_keeps_fifty_and_reports_the_rest`

**改写时必须保留的断言**（评审二轮 concern 4：这两条是现有不变量，最容易在改写里蒸发）：

- 12：进设置页后 **key 框为空**（不回填明文）+ 占位符给末四位；
- 13：保存后 **key 框被清空**、来源切到「文件」、写出的文件是 `0600`
  （0600 另有独立测试 `saved_file_is_0600`，不要合并掉）。

**步骤 5 删除旧 `resolve(FileRead, …)` 时，这两条必须迁到 `resolve_purpose`**（否则断言失去落点）：

- `ignored_lists_the_env_vars_actually_set`（现在断言「回落 → 空」走的是旧 API）；
- `corrupt_file_is_reported_and_does_not_fall_back_to_env`（现在断言「坏文件必须带 `ignored`」）。

迁完仍需保留的语义不变：回落 env → `ignored` 空；文件权威（含 `Unreadable` / `Incomplete`）
→ `ignored` 列出实际设置过的变量名。

既有**不需要改**的测试：`env_only_matches_today`、`debug_redacts_the_key`、`saved_file_is_0600`、
`save_failure_leaves_the_original_intact_and_returns_write_error`、`clear_returns_ok_and_read_becomes_missing`、
`empty_key_on_save_keeps_the_stored_key`、`default_path_refuses_without_home`、
`base_url_is_trimmed_and_must_be_http`、`probe_request_is_small_and_well_formed`（`max_tokens` 上界随 64 调整）。

`src/llm`：

16. `parse_models_reads_standard_shape`；`parse_models_rejects_non_array`；`parse_models_returns_empty_for_empty_data`

不做：`/models` 与 `probe` 的真实联网测试（归 N2/N3/N5 手动）。
不需要 `async-trait`：`probe_text` 收 `impl Stream`，测试用 `futures::stream::iter` 喂块。

## 10. 验证与手动清单

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/llm-settings
cargo fmt -p ueberneon-desktop -p llm
cargo test -p ueberneon-desktop && cargo test -p llm
cargo check -p ueberneon
```

启动（一行）：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/llm-settings && scripts/dev-desktop.sh
```

- **N1 迁移**：保留现有扁平 `llm.json` 启动 → 来源两行都显示「文件」，provider 行出现
  「默认（host）」；保存一次后文件变 v2，值不丢。
- **N2 拉模型**：填 URL+key → 「获取模型」列出 id；点一个 → 用途模型框被填入。
  不用列表直接改文本框也能保存（手填保留）。
- **N3 拉不到**：换成不支持 `/models` 的端点 → 显示具体错误（HTTP 404 等），
  文本框仍可用，保存与测试连接不受影响。
- **N4 两档真的分开**（评审给了可证伪的判据）：
  ① 后台抽取指向 `http://127.0.0.1:9/v1` → 提问能答、扫描报连接错误；
  ② 反过来把对话指向它 → 扫描能跑、提问报错。
- **N5 空回复修复**：对之前那个网关点测试连接 → 不再出现「连接可用：」空行；
  成功时显示「N 块 · M 字符」+ 文本；只有推理时显示「已连接，但模型未返回文本（只收到推理内容）」。
- **N6 缺用途**：删掉 `routes.chat` 保存 → 对话报「对话未配置模型」，扫描不受影响。
- **N7 删 provider**：删掉被 extract 引用的 provider → 只有 extract 消失，chat 仍在。
- **N8 旧行为不回归**：没有 `llm.json`、只 `export UEBERNEON_LLM_API_KEY=…` → 两档都用它。
- **N9 只配一档的代价可见**：只配对话、后台抽取原本靠 env → 保存后结果行必须提示
  「后台抽取未配置，之前的环境变量不再生效」。

## 11. 风险与回滚

| 风险 | 影响 | 对策 |
|---|---|---|
| 迁移判据写错（`None` vs `Some(empty)`） | 已填配置「消失」 | `Option<Vec<..>>` 判据 + 测试 4/5/6；读路径不改文件，最坏情况是界面报错而文件原样在 |
| 只配一档把 env 挤掉 | 另一档突然不可用 | `validate` 允许但**保存结果行必须警告**（N9）+ 测试 17（`saved_notice`）与 11b（两档全空拒绝） |
| `/models` 返回几百个 id | 每帧渲染开销 | 纯函数里截断到 50 + 提示「仅显示前 50 个」 |
| provider id 冲突 | routes 指错供应商 | `Store::next_id("p")`（uuid），不自造 |
| 两档并发写同一文件 | 最后写者赢 | 沿用原子写；跨窗口陈旧是上一轮声明的已知行为 |
| 回滚 | 旧代码读到 v2 文件 | 已核实：三字段全 `None` → `Incomplete{base_url,model,api_key}`、**不发请求**（宁可报错）。要真回滚就删/备份 `llm.json` |

## 12. 评审处理对照表（第一轮）

| # | 级别 | 处理 |
|---|---|---|
| 1 | blocker | §1.1 改成三条并列事实（只取首块 / 首块可能纯空白 / 16 tokens 可能被 reasoning 吃光）；删掉「空 delta」这条不成立的说法；测试换成 1-3；`max_tokens` 提到 64 并同步改上界断言 |
| 2 | blocker | `providers` / `routes` 用 `Option<...>` 区分「键不存在」与「空配置」；扁平缺字段保留 `Incomplete` 语义；新增测试 5、6 |
| 3 | blocker | 新增 `Draft`（§4），`Resolution` 只描述「某用途的一套配置」；设置页回填读 `Draft`；`self.llm` 拆 `llm_chat` / `llm_extract` |
| 4 | blocker | §5 明确保留「来源」行（每个用途一句 + `ignored` 追加），坏配置显示 `problem.short()`；补测试 15 |
| 5 | blocker | 新增 `validate`（§4.2）：拒 `NoProviders` / 悬空 route / 缺 key；允许只配一档但**保存结果行必须警告**；`providers: []` ≡ 文件缺失；删除语义统一 |
| 6 | concern | `/models` 放进 `src/llm`（协议层），复用 Bearer / 拼法 / `no_proxy`；desktop 只做超时与展示 |
| 7 | concern | `probe` 拆纯函数 `probe_text(stream)`，测试用 `futures::stream::iter`，不需要 `async-trait` |
| 8 | concern | 用途行**不碰** provider 三框；用途模型用独立输入框 |
| 9 | concern | 步骤 5 拆成 6/7/8 三个 commit，并改写现有两条 UI 测试（测试 12/13） |
| 10 | concern | 列表渲染上限 50，截断在纯函数里 |
| 11 | suggestion | `Provider.id = Store::next_id("p")`，删掉自造 id 规则 |
| 12 | suggestion | N4 改成「把一档指向不可达地址，看另一档是否仍工作」 |
| 13 | suggestion | `Role` → `Purpose` |
| 14 | suggestion | 级联删除测试断言「另一档的 route 原样保留」（测试 14） |

## 13. 需要用户拍板的决策点

| # | 决策 | 我的建议 |
|---|---|---|
| D1 | 两档命名：`chat`（对话）/ `extract`（扫描·深挖·计划） | 这样 |
| D2 | 模型列表 = 可点列表（≤50）+ 始终可编辑的文本框，不做下拉组件 | 这样 |
| D3 | 用途只用「用途模型框 + 设为某用途」表达，provider 三框只由 provider 行驱动 | 这样（避免抹掉粘好的 key） |
| D4 | 旧文件「读时迁移、下次保存才写 v2」 | 这样（读路径不改用户文件） |
| D5 | 只配一档允许保存，但结果行明确警告「另一档不再走 env」 | 这样 |
| D6 | N1–N9 由你在启动后跑 | 需要你确认 |

### 第二轮（增量复审）

| # | 级别 | 处理 |
|---|---|---|
| 1 | blocker | `Draft.selected: Option<String>`（按 id，不按下标）+ 新增 §4.0 空草稿语义：三框置灰、按钮置灰、「删除最后一个 provider = 清除全部配置」；`NoProviders` 降为防御性校验 |
| 2 | blocker | `validate` 新增 `NoRoutes`（两档全空不能落盘）；保存警告改为按实际缺失的档生成，落成纯函数 `saved_notice()` + 测试 17 |
| 3 | concern | `ignored` 改成「文件里 `providers` 非空即为权威 → 每个用途都报实际设置过的 env 变量名」，`Unrouted` 也带 |
| 4 | concern | §9 明确改写测试必须保留的断言（key 框不回填、保存后清空、0600 独立测试），并列出不需要改的既有测试 |
| 5 | concern | §7 补「编译门」：步骤 4 只新增不删除、步骤 5 才切调用点并删旧 API（含两处面板头）、6/7/8 互不依赖 |
| 6 | concern | `Provider` / `Draft` 手写 `Debug` 脱敏；「留空 = 不修改」在 v2 的落点是 `merge_provider_form()` |
| 7 | concern | `routes` 反序列化走 `BTreeMap<String, _>` 再筛，未知 purpose 键忽略而不是整份文件报废 |
| 8 | suggestion | `list_models` 放 `openai/mod.rs`（复用 `is_local_url`，改 `pub(crate)`），不新开文件；截断 50 落成 `cap_models()` + 测试 18 |

### 第四轮（增量复审，结论：通过）

| # | 级别 | 处理 |
|---|---|---|
| 1 | concern | `ignored` 的空值情形补全：`resolve_from_env` 与 `NoHome` 早退各一处，其余（含 `Unreadable` / `Incomplete`）都带 `ignored` |
| 2 | concern | 步骤 5 删除旧 `resolve` 时，把 `ignored_lists_the_env_vars_actually_set` 与 `corrupt_file_is_reported_and_does_not_fall_back_to_env` 迁到 `resolve_purpose`，写进 §9 |

---

## 14. 收尾记录（实现完成后的实际结果）

| # | commit | 内容 |
|---|---|---|
| — | `cb89f8f` | `docs(scope)`：本文件定稿 |
| 2 | `8760fb6` | `fix(desktop)`：`probe_text` 累加 + 空白/仅推理两类错误 + `max_tokens` 64 + 「N 块 · M 字符」 |
| 3 | `296ba42` | `feat(llm)`：`list_models` / `parse_models`，client 构造收成一处 |
| 4 | `29889b9` | `feat(desktop)`：v2 类型 + 迁移 + `resolve_purpose` + `validate` + `saved_notice`（旧 API 保留） |
| 5 | `559700e` | `refactor(desktop)`：五个动作点按 `Purpose` 分流，删掉单套配置的旧 API |
| 6+7 | `2dc913c` | `feat(desktop)`：provider 行 + 用途行 + 表单回填 |
| 8 | `8a11d4c` | `feat(desktop)`：获取模型 + 列表点选（≤50）+ 失败态 |
| 9 | 本 commit | `docs`：README / prd 5-D / refactor-plan §21 / 本文件收尾 |

### 与计划的偏差

1. **步骤 6/7 合并成一个 commit**（原计划 5a / 5b 分开）：只做 5a 会让 `select_purpose`
   没有调用方（多一个 dead-code 警告），而两者共用同一组输入框，拆开要写两遍回填逻辑。
2. **`Resolution` 去掉 `parts` 字段**：设置页回填改用 `Draft`，`parts` 成了只写不读的字段。
   `ConfigParts` 只留在 `SettingsRead::Legacy` 里，仍承担「旧格式缺哪些字段」的判据。
3. **旧格式半成品也会生成草稿**：`Draft::from_read(Legacy{parts})` 只要填过任意一项就带出
   一个待补全的 provider（解析侧仍报 `Incomplete`）。这是 v1 时代「缺字段也能回填」那条
   性质的延续，否则用户手改坏一个字段就得整份重打。
4. **`FormValues` 增加 `label`**：provider 需要一个可读名字，名称留空也沿用旧值。
5. **`validate` 会把 `base_url` 规范化后再落盘**：文件是权威，写进去的应当是规范值。
6. **`Purpose` 的 `Unrouted` 也带 `ignored`**：文件权威但这一档没配，正是用户最需要知道
   「`.zshrc` 里那个变量为什么没用了」的时刻。
7. **`5-C` 编号改为 `5-D`**：`prd-v1-alignment.md` 里的 5-C 已被「多栏 / 复制 / 公式识别」占用，
   第一版计划误用了这个编号，本次一并纠正。

### 验证结果

```
cargo fmt -p ueberneon-desktop -p llm                    # 无 diff
cargo check -p ueberneon-desktop                          # 0 warning
cargo test  -p ueberneon-desktop                          # 115 单元 + 16 集成，全绿（2 ignored 为手动诊断）
cargo test  -p llm                                        # 11 通过
cargo check -p ueberneon                                  # 旧代码不回归
cargo check -p ueberneon-agent && cargo test -p ueberneon-agent   # 81 通过（接口未动）
```

### 仍未做

- **§10 的 N1–N9 手动验证没有跑**（需要真实 key + 窗口），所以 `prd-v1-alignment.md` 的 5-D
  仍是 🟡：`✅` 的门槛（能在 UI 里真正验证）没达到。
- PDF 翻译用途、provider 级自定义模型端点、模型能力探测、Keychain、
  文件监听与跨窗口广播（§2 非目标）。
