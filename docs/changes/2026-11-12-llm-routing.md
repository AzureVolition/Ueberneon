# 模型管理 v3：Provider / Model / Task Routing，界面照原型

- 任务 slug：`llm-routing`（接在 `agent/llm-settings` 同一分支，v2 未合并，直接改成 v3）
- worktree：`.worktrees/llm-settings`
- 日期：2026-11-12
- 状态：**已实现**（4 个 commit；`cargo test` 全绿；M1–M6 手动验证待跑，见 §14）
- 前情：`docs/changes/2026-11-12-llm-settings.md`（v1 单套）、`docs/changes/2026-11-12-llm-providers.md`（v2 多 provider + 两档用途）

---

## 1. 要解决的三件事

### 1.1 测试连接在烧 token（用户实测抱怨）

现在 `probe` 真的发一条 chat 请求并读回文本（`max_tokens: 64`）。用户的诉求是：
**验连通不该产生生成成本**。

改法（写死）：

1. 先做 `GET {base_url}/models`——它验证域名、TLS、鉴权头、key 是否有效，**不生成任何 token**；
2. 只有 `/models` 明确「不支持」（HTTP 404 / 405 / 501）时，才退化为一次
   `max_tokens: 1` 的极小 chat 请求，结果行写「已连接（网关无 /models，未生成文本以省 token）」；
3. 仍然区分「连通」与「能出内容」：**连通性**由上面两步回答，**能否出文本**由普通对话自然回答，
   不再在测试按钮里假装。

### 1.2 界面太差，照用户给的原型重做

原型（`InsightSeeker · AI Configuration`）的结构是三块，比现在的单页表单清楚得多：

| 原型 | 含义 | 落到本应用 |
|---|---|---|
| **Providers** | 卡片列表：名称 / 协议 / 接口地址 / 状态徽标（Connected · No API Key · Disabled），新增 / 编辑 / 删除 | 同 |
| **Models** | 模型是**独立实体**：属于某个 provider，有 API 名、显示名、**能力标签**（chat / reasoning / translation / embedding / reranking） | 同 |
| **Task Routing** | 每个任务级别选「主模型」+ **独立的翻译模型**，各有开关 | `fast`（对话）/ `advanced`（后台抽取），翻译模型是本轮新增的消费者 |

### 1.3 翻译要真的能用（用户选了「顺手接上」）

阅读器选区动作里加一个**翻译**：用 `fast` 档的翻译模型（没配就用 `advanced` 档的），
结果放进一个覆盖层卡片（含复制）。这样「独立翻译模型」不是摆设。

## 2. 目标与非目标

### 目标

- **A. Provider**：`{name, protocol, base_url, api_key, enabled}`，列表可增删改，状态徽标如实反映「有没有 key」。
- **B. Model**：`{provider, api_name, display_name, capabilities[], enabled}`，独立增删改；
  删除被引用的模型/provider 时**级联**清掉引用（并说明「改了什么」）。
- **C. Task Routing**：`fast` / `advanced` 两档，每档 `{enabled, primary, translation, translation_enabled}`；
  主模型必须带 `chat` 能力，翻译模型必须带 `translation` 能力。
- **D. 解析**：`fast` → 对话（ask）；`advanced` → 扫描 / 深挖 / 计划 / deep。翻译 → 阅读器选区动作。
- **E. 测试连接 0 token**（§1.1）。
- **F. 迁移**：v1 扁平、v2 `providers+routes` 都能读入并转成 v3，**读路径不改文件**。

### 非目标

- 按问题复杂度自动在 fast/advanced 之间分流（用户已选「只改名，不改语义」）。
- 原生 `Select`/下拉组件：本轮用**按钮行 + 对话框**（理由 §5.3）。
- embedding / reranking 能力的**消费者**：标签可以标，但没有检索/重排会用到它们（文档写明这是「先存着」）。
- Keychain、多窗口广播、文件监听（沿用前两轮结论）。
- Toast 组件：沿用状态栏 + 结果行（`window.push_notification` 需要额外初始化，收益不抵风险）。

## 3. 数据格式 v3（`~/.ueberneon/llm.json`）

```json
{
  "providers": [
    { "id": "p-…", "name": "DeepSeek", "protocol": "openai-compatible",
      "base_url": "https://api.deepseek.com/v1", "api_key": "sk-…", "enabled": true }
  ],
  "models": [
    { "id": "m-…", "provider": "p-…", "api_name": "deepseek-chat",
      "display_name": "DeepSeek Chat", "capabilities": ["chat", "translation"], "enabled": true }
  ],
  "tasks": {
    "fast":     { "enabled": true, "primary": "m-…", "translation": "m-…", "translation_enabled": true },
    "advanced": { "enabled": true, "primary": "m-…", "translation": "m-…", "translation_enabled": false }
  }
}
```

规则（写死）：

- **不引入 version**（沿用）：三个顶层键都 `Option`——`None` = 键不存在，`Some(空)` = 有文件但没配。
- **缺省值表**（评审 blocker 1：不写死这张表，`bool` 走 serde 默认就是 `false`，v2 文件迁移后会
  「配好了却全停用」）：

  | 字段 | 缺失时 | 为什么 |
  |---|---|---|
  | `Provider.name` | 取 host；同时 `#[serde(alias = "label")]` 兼容 v2 的 `label` | v2 文件里叫 `label`，不兼容就是整份 `Unreadable` |
  | `Provider.protocol` | `openai-compatible` | 本仓库唯一实现的协议 |
  | `Provider.enabled` | `true` | 能读到的 provider 默认就是「想用它」 |
  | `Model.capabilities` | `[chat]` | 老配置里的模型都能聊天 |
  | `Model.enabled` | `true` | 同上 |
  | `TaskRoute.enabled` | `true` | 同上 |
  | `TaskRoute.translation_enabled` | `false` | 翻译是新建的消费者，**不能**因为迁移就让翻译开始烧 token |
  | `TaskRoute.primary` / `translation` | `None` | 没配就是没配（解析时报 `Unrouted`） |

- `protocol` 目前只有 `openai-compatible` 一个真正实现；`anthropic` / `custom` **可以存但不能用**：
  解析时遇到它们报 `ProviderUnusable{why: "该协议尚未实现"}`，而不是悄悄按 OpenAI 打过去。
  （原型的下拉里有它们，但本仓库只有 `src/llm` 的 OpenAI 兼容实现。）
- 能力：`chat` / `reasoning` / `translation` / `embedding` / `reranking`（serde lowercase）。
  未知能力值忽略（手写多余标签不该让文件报废）；未知 `tasks` 键忽略。
- `tasks` 的键序列化为 `fast` / `advanced`。

## 4. 类型与解析

```rust
pub enum TaskLevel { Fast, Advanced }          // serde: "fast" / "advanced"
pub enum Capability { Chat, Reasoning, Translation, Embedding, Reranking }
pub enum Protocol { OpenAiCompatible, Anthropic, Custom }

pub struct Provider { id, name, protocol, base_url, api_key, enabled }
pub struct Model { id, provider, api_name, display_name, capabilities: Vec<Capability>, enabled }
pub struct TaskRoute { enabled, primary: Option<String>, translation: Option<String>, translation_enabled: bool }
pub struct ModelSettings { providers: Vec<Provider>, models: Vec<Model>, tasks: BTreeMap<TaskLevel, TaskRoute> }

pub enum SettingsRead {
    Missing,
    Unreadable { path, error },
    /// 能读、但字段不全（v1 缺 key、v2 有 provider 没 route 等）。
    /// 带上已能解析出的草稿：界面要能继续补，而不是重打一遍。
    Incomplete { path: PathBuf, fields: Vec<&'static str>, draft: Draft },
    Loaded { path, settings: ModelSettings },
}
pub struct Draft { providers, models, tasks, /* 编辑态 */ selected_provider: Option<String>, selected_task: TaskLevel }
```

### 4.1 解析一个任务级别

`resolve_task(read, level, env) -> Resolution`（`Resolution` 形状不变：一套 `LlmConfig`）：

| 情况 | 结果 |
|---|---|
| 文件缺失 / `providers` 为空 | 回落 env（两档都用它），`ignored` 为空 |
| 文件不可读（`Unreadable`） | `ConfigProblem::Unreadable{path,error}`，**不回退 env**，带 `ignored` |
| 文件能读但不完整（`Incomplete`） | `ConfigProblem::Incomplete{path, fields}`，**不回退 env**，带 `ignored`；草稿里已有字段仍可用于补全 |
| 该档 `enabled == false` | `ConfigProblem::TaskDisabled { level }` |
| 该档没有 `primary` | `ConfigProblem::Unrouted { level }` |
| primary 指向的 model 不存在 | `ConfigProblem::UnknownModel { level, id }` |
| model 的 provider 不存在 | `ConfigProblem::UnknownProvider { level, id }` |
| provider `enabled == false` | `ConfigProblem::ProviderUnusable { level, label, why: "已停用" }` |
| provider 缺 key | `ConfigProblem::ProviderUnusable { …, why: "缺少 API Key" }` |
| provider 协议未实现 | `ConfigProblem::ProviderUnusable { …, why: "该协议尚未实现" }` |
| model 没有 `chat` 能力 | `ConfigProblem::CapabilityMismatch { level, model, need: "chat" }` |
| 全部正常 | `config: Some(LlmConfig)`，`source: File(path)` |

`ignored` 判据沿用 v2：**没有回落到 env 就报**（含所有 `ConfigProblem` 分支）。

### 4.2 解析翻译

`resolve_translation(read, env) -> Resolution`：优先 `fast.translation`，
fast 没配（或 `translation_enabled == false`/missing）就退 `advanced.translation`；
两者都没有 → `ConfigProblem::NoTranslationModel`。能力必须是 `translation`。

### 4.3 保存校验 `validate(draft)`

- `providers` 为空 → `NoProviders`；
- 每个 enabled 的 model：`api_name` 非空、`provider` 存在、provider 的 `base_url` 合法、provider 有 key；
  否则 `EmptyModel` / `UnknownProvider` / `BadBaseUrl` / `EmptyKey`；
- 每个 enabled 的 task：`primary` 必须是存在且带 `chat` 的 model（`Unrouted` / `CapabilityMismatch`）；
  `translation_enabled` 为真时 `translation` 必须是带 `translation` 的 model；
- **至少一档 enabled 的 task 配好 primary**，否则 `NoRoutes`（沿用 v2 的「不能存一个把 env 全掐死的空壳」）；
- 删除级联：删 provider → 删它的 models → 清掉指向这些 model 的 task 引用；
  删 model → 清掉指向它的任务引用（主/翻译两个位置都要）。

### 4.4 迁移

| 来源 | 转成 |
|---|---|
| v1 扁平（`base_url`/`model`/`api_key`） | 1 个 provider（name 取 host）+ 1 个 model（`capabilities: [chat, translation]`）+ 两档 primary 都指向它，`fast.translation` 也指向它（`translation_enabled: true`） |
| v2（`providers[]` + `routes{chat,extract}`） | providers 原样；每个 route 的 (provider, model) 生成一个 model（若同 provider 同 api_name 已存在则复用），`capabilities: [chat]`；`fast.primary` = chat 那个、`advanced.primary` = extract 那个；翻译未配 |
| v3 | 原样 |

**迁移发生在 `read_settings` 内部，只此一处**（评审二轮 blocker 1+2）：

```rust
/// 纯转换：v1 扁平 / v2 routes → v3。
fn migrate_v1(parts: &ConfigParts, path: &Path) -> SettingsRead;
fn migrate_v2(dto: &V2Dto, path: &Path) -> SettingsRead;

pub fn read_settings(path: &Path) -> SettingsRead;   // 读盘 + 判形状 + 调上面两个之一
```

- `SettingsRead` 只有四种状态，**没有 `LegacyV1/V2`**：旧格式在读完的那一刻就变成 v3 草稿或
  `Incomplete`，`resolve_task` / `resolve_translation` / `Draft::from_read` 都只看这四种。
  这样不会出现「坏文件被当成缺失、静默回退 env」——`Unreadable` 与 `Incomplete` 是**独立两支**，
  都按 §4.1 报告，不回退 env。
- **形状判别顺序写死（自上而下，先命中先算）**：

  | 命中条件 | 判定 |
  |---|---|
  | `models` 或 `tasks` 键存在 | **v3** |
  | `providers` 或 `routes` 键存在（且没有 `models`/`tasks`） | v2 |
  | 三个扁平字段（`base_url`/`model`/`api_key`）任一存在 | v1 |
  | 都没有 | 空配置（等价于「读到一份没内容的文件」） |

  顺序**不能反**：v3 文件里也有 `providers`，先看 `providers` 会把刚保存的 v3 当成 v2 读，
  `models`/`tasks` 被静默丢弃 → 两档全 `Unrouted`，再保存一次就真把它们写没了。
  所以「先认 `models`/`tasks`」，且 v3 的 `ModelSettings` 序列化时**永远写出这两组键**（哪怕是空）。
  测试 `saved_v3_file_is_not_read_as_v2` 守住这条。
- **「键存在」用 `Option` 探针判定**：`{"models": null}` 视为不存在（serde 把显式 `null` 读成
  `None`），继续往下判；`{"providers": []}` 是 `Some(空)` → `Loaded` 但 `providers` 为空，
  解析时回落 env（保住 `empty_v2_file_falls_back_to_environment` 那条语义）。
- v2 的 `routes` 必须在**读盘时**就转成 models + tasks：v3 的 `ModelSettings` 里没有 `routes`，
  若把 v2 的 JSON 直接反序列化成 v3 类型，`routes` 会被 serde 静默丢弃 → 迁移出 0 个 model、
  两档全 `Unrouted`，配好的 v2 文件等于失效。所以 v2 只读 DTO 与 v3 类型**不同名、不共用**。

残缺文件的语义（沿用 v1/v2 已确立的两条）：

- **v1 缺字段**：`parts.missing()` 非空 → 不构造 model 卡片（`api_name` 为空的 model 是脏数据），
  但**仍然构造一个待补全的 provider**（`base_url` 有值就用，`api_key` 空）；
  解析侧继续报 `ConfigProblem::Incomplete{path, fields}`（一次报全）。这条保住
  `flat_file_missing_fields_keeps_incomplete_semantics` 与 `incomplete_file_still_backfills_what_it_can`。
- **v2 缺 providers 或 routes**：`providers` 空 → 视为文件缺失（回落 env，沿用 v2）；
  `routes` 空但 providers 非空 → 迁移出 provider，但没有 model、两档都没 primary
  （解析报 `Unrouted`，与 v2 的 `Unrouted` 一致）。

读路径**绝不写文件**；下次保存才写 v3。`migrate` 是纯函数 + 各有测试。

## 5. 界面

设置页的「模型」区块改成三个子页签（用现有 `Button::toggled` 做 tab），内容照原型：

### 5.1 Providers（卡片列表）

```
API Providers                    [＋ 新增 Provider]
┌────────────────────────────────────────────────────────────┐
│ (D) DeepSeek          openai-compatible · api.deepseek.com │
│                        [Connected]        [编辑] [删除]     │
└────────────────────────────────────────────────────────────┘
```
- 徽标：`Connected`（有 key 且 enabled）/ `No API Key` / `Disabled`；
- 编辑/新增走**对话框**（§5.3）；
- 删除时若仍有 model 引用它：提示「会一并删除 N 个模型」，确认后级联。

### 5.2 Models（列表 + 能力标签）

```
Models                                        [＋ 新增 Model]
DeepSeek / deepseek-chat            [chat] [translation]  [编辑] [删除]
DeepSeek / deepseek-reasoner        [chat] [reasoning]    [编辑] [删除]
```
- 「新增 Model」支持**从服务拉取**：对话框里一个「从服务拉取」按钮 → 列出 `/models` 的 id →
  勾选批量加入（能力默认 `[chat]`，可改）。拉不到就手填（沿用 v2 的列表 + 手填）。
- 能力标签用主题色小方块。

### 5.3 Task Routing（两档卡片）

```
Level 1 · Fast                          [启用 ✓]
Primary Model        [DeepSeek / deepseek-chat]  ← 按钮行选择（只列 chat 模型）
Translation          [OpenAI / gpt-4o-mini]      ← 只列 translation 模型
☑ Enable translation for this level

Level 2 · Advanced                      [启用 ✓]
Primary Model        [OpenAI / gpt-5]
Translation          [DeepSeek / deepseek-chat]
☑ …
                                  [保存]
```

**选择器用按钮行 + 对话框，不用 `Select`**（写清的取舍）：
`gpui_component::Select` 需要 `SelectState` + 一个 `SearchableListDelegate` 实现 + `SelectEvent`
处理（约百行胶水），而这里的候选集合按能力过滤后只有个位数。按钮行在本仓库已有先例
（provider 行），行为可预测、没有 popup 状态机。**代价**：模型多时要滚动，原型是原生下拉。

**「弹窗」用视图内覆盖层，不用 `window.open_dialog`**（评审 blocker 3，改动与理由都写清）：

- 生产环境**可以**用 `open_dialog`：`main.rs` 走 `gpui_kit::open_window`，它自己包了 `Root`
  （`gpui-kit-0.9.1/src/lib.rs:181-197`）。真正的障碍是**测试**：`ui_tests` 用裸
  `cx.add_window`（`mod.rs:6142`），窗口根就是 `WorkspaceView`，`open_dialog` 会
  `.expect(ROOT_MISSING)` panic。把测试窗口也套上 `Root` 意味着所有
  `WindowHandle<WorkspaceView>` 的 `handle.update` 改写（114 条测试），风险远超收益。
- 因此：`WorkspaceView` 多一个 `llm_editor: Option<LlmEditor>`，在 **`render_shell`**
  （`app/shell/mod.rs:966` 已经是 `.relative()`，末尾已经叠了 `command_palette` 与
  `import_dialog`——后者 `import_dialog.rs:120` 就是 `.absolute()` 的先例）里
  `.when_some(...)` 叠一层遮罩 + 居中卡片，等同原型的 modal。
  卡片里的输入框仍是 `Entity<InputState>`，打开编辑器时 `set_value` 填入；
  Esc / 点遮罩 / 取消 → `llm_editor = None`。
- **与 D3 的偏差**：视觉与交互对齐原型（遮罩 + 居中卡片 + 取消/保存），实现上不是 OS 级 modal。
  好处是不动窗口根、`paint()` 一帧就能断言卡片内容。

### 5.4 状态与刷新（沿用 v2 的教训）

- 回填与刷新仍收口在 `apply_tab` 的 Settings 分支（唯一带 `&mut Window` 的入口）；
- 5 个 LLM 动作点只刷新来源行（`fast` / `advanced` 各一行）；
- 渲染路径不读盘；
- 所有网络动作（拉模型 / 测试连接 / 翻译）都有 10 秒超时、进行中标记、句柄入字段。

## 6. 测试连接改成 0 token（§1.1 的实现）

拆成「决策」与「IO」两半，决策是纯函数，才不用为测试造一个假的 HTTP 客户端：

```rust
pub enum VerifyReport {
    /// GET /models 成功。
    Models { count: usize },
    /// 网关不支持 /models，退化为一次 max_tokens = 1 的请求（结果行要如实说）。
    Chat { note: &'static str },
}

/// 纯决策：拿到 /models 的结果，决定下一步。
pub enum VerifyStep { Done(VerifyReport), FallbackToChat, Fail(String) }
pub fn verify_step(models: Result<Vec<String>, llm::ProviderError>) -> VerifyStep;

/// IO：list_models → verify_step →（必要时）一次 max_tokens = 1 的 chat。
/// 参数是 `LlmConfig`（= 解析好的 provider + model）：退化探测需要 model 名，
/// 而且测试连接本来就该回答「这一档现在能不能用」，不是「这个 key 通不通」。
pub fn verify(config: &LlmConfig) -> Result<VerifyReport, String>;
```

- 判定「不支持 /models」只认 404 / 405 / 501；**401/403 直接报鉴权失败**，不再退化
  （退化掩盖不了鉴权问题，只会多花一次请求）。
- 仍保留「有没有真的出文本」这条信息：**由普通对话回答**，测试按钮不再假装能回答它。
- 结果行：`连接可用（/models 返回 12 个模型，未生成 token）` /
  `已连接（该网关无 /models，用 1 token 探测）`。

## 7. 翻译动作（阅读器选区）

- 选区动作条加「翻译」（`reader::selection_bar`，位置见 `mod.rs:5456`）；
- 目标语言：覆盖层里给**显式选择**（中文 / 英文 / 日文），默认按选区中文字符占比猜一次
  ——猜是「预选」，不是「决定」，用户能改（评审：只靠猜会让人困惑）；
- 调用 `resolve_translation` 得到的配置（**直接用 provider，不经 `crates/agent`**：翻译是单轮、无工具、无检索，套工作流只会多一层）；`max_tokens` 按选区长度估（`字数 × 2`，上限 1024，截断时在结果里说明）；
- 结果放进覆盖层卡片（与 Provider 编辑同一套覆盖层）：原文（截断）/ 译文 / 复制按钮；
- 失败如实说（没配翻译模型 / 网络错 / 超时），**不静默**；
- 在途状态：`translating: bool` + `translate_task` 句柄，防重复点击。

## 8. 计划步骤（每步一个 commit）

| # | 步骤 | 可核对的产物 |
|---|---|---|
| 1 | `docs(scope)`：本文件 + 评审报告 | 本文件、`docs/reviews/2026-11-12-llm-routing-plan.md` |
| 2 | `fix(desktop)`：`verify()` 0 token 探测 + 结果行改写（含「不支持 /models 才退化」的判据） | 测试 1-3 |
| 3 | `feat(desktop)`：**一步换掉数据模型**——v3 类型 + 迁移（v1/v2→v3）+ `resolve_task` / `resolve_translation` / `validate` + 5 个动作点按 `level_for(LlmAction)` 取配置 + 设置页旧渲染换到新草稿 | 测试 4-13；`cargo check` 绿 |
| 4 | `feat(desktop)`：设置页三个子页签骨架（Providers / Models / Task Routing）+ Providers 卡片列表 | 测试 14 |
| 5 | `feat(desktop)`：Provider 编辑覆盖层（新增 / 编辑 / 删除 + 状态徽标） | 测试 14 |
| 6 | `feat(desktop)`：Models 列表 + 能力标签 + 从服务拉取批量加入 | 手动 M3 |
| 7 | `feat(desktop)`：Task Routing 卡片（启用开关 / 主模型 / 翻译模型 / 保存） | 测试 15 |
| 8 | `feat(desktop)`：阅读器「翻译」动作 + 结果覆盖层 | 测试 16 + 手动 M5 |
| 9 | `docs`：README / prd-v1-alignment 5-D / refactor-plan §21 / 本文件收尾 | 见 §10 |

编译门（评审 blocker 5）：**v3 与 v2 同名**（`ModelSettings` / `Provider` / `Draft` / `SettingsRead`），
没法「先新增、后切换」。所以步骤 3 是一步到位的整体替换：类型 + 迁移 + 调用点 + 设置页旧渲染，
一次编译通过；步骤 4 之后每条只动 `settings.rs` 的一段，任何一步停下都能编译。

## 9. 测试清单（`apps/desktop/src/app/model.rs`）

1. `verify_step_returns_models_count_on_success`（`Ok(vec![…])` → `Done(Models{count})`，**不再走 chat**）
2. `verify_step_falls_back_only_for_404_405_501`（三种状态 → `FallbackToChat`；400/401/500 → `Fail`）
3. `verify_step_reports_auth_failure_without_fallback`（401 的 body 要出现在错误里）
3b. `saved_v3_file_is_not_read_as_v2`（写一份 v3 → 读回 → `models`/`tasks` 都在，两档仍解析得到配置）
4. `v1_migrates_to_provider_model_and_both_tasks`
5. `v2_migrates_routes_to_models_and_tasks`（同 provider 同 model 复用，不产生重复 model）
6. `task_resolves_through_model_and_provider`（Fast/Advanced 各自解析到正确 provider+model）
7. `disabled_task_is_reported_not_routed`
8. `capability_mismatch_is_reported`（primary 用了不带 chat 的模型）
9. `protocol_that_is_not_implemented_is_rejected`（anthropic → ProviderUnusable）
10. `translation_falls_back_from_fast_to_advanced`
11. `deleting_a_provider_cascades_models_and_task_refs`；`deleting_a_model_clears_task_refs`
12. `validate_rejects_empty_providers_and_unrouted_tasks`；`validate_allows_one_task_level`
13. `level_for_action_maps_each_workflow`（`ask` → Fast；`scan`/`deepen`/`plan`/`deep_curate` → Advanced）——
    映射写成函数 `model::level_for(LlmAction)`，而不是把 `Fast`/`Advanced` 硬编码在 5 个动作点里
14. `provider_editor_round_trips`（ui_tests：打开覆盖层 → 填 → 保存 → 文件里多一个 provider，且遮罩消失）
15. `routing_switch_persists_and_survives_reload`（ui_tests：关掉 Advanced → 扫描报 TaskDisabled；重开窗口后仍是关着的）
16. `translation_requires_a_translation_model`（未配置时报出具体原因，不发请求）

不需要改的既有测试：`probe_text_*`、`debug_redacts_*`、`saved_file_is_0600`、
`save_failure_leaves_the_original_intact_*`、`env_only_matches_today`、`ignored_*`。

## 10. 验证与手动清单

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/llm-settings
cargo fmt -p ueberneon-desktop -p llm
cargo test  -p ueberneon-desktop && cargo test -p llm
cargo check -p ueberneon
```

启动（一行）：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/llm-settings && scripts/dev-desktop.sh
```

- **M1 迁移**：保留现有 v1 文件启动 → Providers 里出现一个（你的 DeepSeek），Models 里出现
  `deepseek-flash`（`[chat] [translation]`），两档 primary 都指向它；Providers 徽标是
  `Connected`。保存一次后文件变 v3。
- **M2 0 token 测试连接**：点「测试连接」→ 结果行显示 `/models 返回 N 个模型，未生成 token`
  （或「该网关无 /models，用 1 token 探测」）。**这一条是本次抱怨的验收**。
  负向：把 key 改成错的再点 → 必须报鉴权失败（401/403），**不能**说「已连接」。
- **M3 从服务建模型**：Models → 新增 → 「从服务拉取」→ 勾几个 → 保存，列表里出现多条。
- **M4 两个 provider**：再加一个 provider（指向 `http://127.0.0.1:9/v1`），把 Advanced 的主模型
  指到它 → 对话能用、扫描报连接错误；反过来再验一次。
- **M5 翻译**：在阅读器里选一段英文 → 「翻译」→ 对话框出中文；把翻译模型清空后
  → 明确报「未配置翻译模型」。
- **M6 停用**：把 Advanced 的启用开关关掉 → 扫描报「后台抽取已停用」，对话不受影响。

## 11. 风险与回滚

| 风险 | 影响 | 对策 |
|---|---|---|
| 覆盖层挡住主工作区交互 | 用户以为卡死 | 遮罩点击 / Esc 都能关；打开期间主区不可交互是 modal 的应有行为 |
| 级联删除误删 | 用户丢配置 | 删除前对话框里列出「将一并删除 N 个模型 / M 处引用」，不做静默级联 |
| `/models` 被部分网关实现成「返回空数组」 | 徽标/列表误导 | 空数组如实显示「服务返回 0 个模型」，不当作失败 |
| 翻译乱花 token | 选区很长 | `max_tokens` 上限 1024，超过就按 1024 截断并说明「已截断」 |
| 回滚 | —— | 步骤 2 可单独 revert（0 token 探测）；v3 文件被 v2 代码读到会报「缺 providers/routes」且不发请求 |

## 12. 已拍板的决策（用户 2026-11-12）

| # | 决策 | 结论 |
|---|---|---|
| D1 | 原型 fast/advanced 与现有两档的关系 | `fast` = 对话，`advanced` = 后台抽取，**只改名不改语义** |
| D2 | 翻译模型 | schema + 界面 + **接上阅读器翻译动作** |
| D3 | 新增/编辑方式 | 原型要求弹窗 modal；实现为**视图内覆盖层**（视觉/交互一致），原因见 §5.3 |
| D4 | v2 去留 | 同一分支上直接改成 v3（v2 不单独合并） |
| D5 | 测试连接 | `/models` 优先（0 token），仅 404/405/501 才退化到 1 token |
| D6 | 选择器 | 按钮行 + 对话框，不引 `Select`（代价：模型多时要滚动） |
| D7 | M1–M6 手动验证由你在启动后跑 | 需确认 |

### 各轮评审处理

| 轮 | 结论 | 处理 |
|---|---|---|
| 一 | blocker 5 / concern 6 / suggestion 2 | 缺省值表、`migrate` 单入口、弹窗理由、`verify(&LlmConfig)`、步骤 3 合并、测试改写 |
| 二 | blocker 3 | `SettingsRead` 四态（删 `LegacyV1/V2`）、迁移下沉 `read_settings`、v2 DTO 与 v3 类型不共用、§5.3 理由改为「测试没有 Root」 |
| 三 | blocker 1 | **形状判别顺序写死**（先认 `models`/`tasks`）+ 测试 `saved_v3_file_is_not_read_as_v2`；去掉 `Box<Draft>`；清掉 §11 残留的 Dialog 退路 |

---

## 14. 收尾记录（实现完成后的实际结果）

| # | commit | 内容 |
|---|---|---|
| — | `0773178` | `docs(scope)`：本文件定稿（四轮评审） |
| 2 | `76a6984` | `fix(desktop)`：测试连接 0 token（`/models` 优先 + 仅 404/405/501 退化） |
| 3 | `86fcaaa` | `feat(desktop)`：v3 数据模型 + 迁移 + `resolve_task` / `resolve_translation` / `validate` + 动作分流 |
| 4–8 | `ca6ee96` | `feat(desktop)`：三页签 + 卡片 + 覆盖层编辑 + 任务路由 + 选区翻译 |

### 与计划的偏差

1. **步骤 4–8 合并成一个 commit**：它们共用同一批输入框与草稿，逐步拆分只会反复重写同一段
   渲染代码；测试 14/15/16 也在同一步里补齐。
2. **翻译结果就地显示，不放进覆盖层**：用户刚选完就在看结果，少一次关闭动作；
   覆盖层只用于 Provider / Model 的增删改。
3. **「用途模型」空输入不再清空主模型**：任务路由已经能直接选模型，把空框解释成
   「删掉主模型」会让保存莫名失败（实现时踩到，见 `draft_from_form` 注释）。
4. **`TaskRoute` 的 `Default` 与 serde 的 `default_true` 对齐**：不一致的后果是草稿里新建的
   任务处于停用态，保存会被 `validate` 静默拒掉（同样踩到过）。
5. **`Draft::from_read` 取代了计划里的 `migrate(&SettingsRead)`**：迁移已在 `read_settings`
   里做完，`SettingsRead` 只剩四态，草稿直接读 `Incomplete` 里的半成品。

### 验证结果

```
cargo fmt -p ueberneon-desktop -p llm      # 无 diff
cargo check -p ueberneon-desktop          # 0 warning
cargo test  -p ueberneon-desktop          # 120 单元 + 16 集成，全绿
cargo test  -p llm                        # 11 通过
cargo check -p ueberneon                  # 旧代码不回归
```

### 仍未做

- **§10 的 M1–M6 手动验证没有跑**（需要真实 key + 窗口），所以 `prd-v1-alignment.md` 的 5-D
  仍是 🟡。
- embedding / reranking 的消费者、Fast/Advanced 自动分流、Keychain、文件监听（§2 非目标）。
