# OCR 加固：失败可见、策略收口、入口统一

- 任务 slug：`ocr-hardening`
- 分支：`agent/ocr-hardening`
- worktree：`.worktrees/ocr-hardening`
- 日期：2026-11-11
- 状态：已实现（6 commit，测试全绿）

---

## 0. 为什么做这个

上一轮把页 OCR 的字符框改成 CTC 时序映射并加了页块回填。用户的问题是软件工程层面的：
**不要为了功能写依赖性强、泛化能力弱的代码。**

自查发现三处问题，按「是否已经在 main 上」排序：

| | 问题 | 现状 |
|---|---|---|
| **A** | `chars_from_spans` 的 `t → x` 线性映射隐含「rec 是 stride-8 CTC」；换解码器会**静默**输出错位置的框。另外「只填空块」的策略同时写在 SQL 与 service 两处 | 已在 main |
| **B** | OCR 只能从阅读器渲染循环触发：Agent 的 `scan`/`deepen` 遍历 blocks，用户没打开过的扫描页永远搜不到。这是以后「三处各抄一份 OCR」的起点 | 已在 main |
| **C** | 「文字层可用性」判定没有失败样本支撑。凭直觉定阈值（U+FFFD 占比、字符密度…）是猜 | 尚未写，也**不该**盲写 |

目标不是加功能，是让失败可见、让策略只有一处、让入口只有一个。**不新增任何启发式阈值。**

---

## 1. A. 去风险（两个小 commit）

### A1 `fix(page_ocr)`: 字符框自证合理，否则退回均分

`crates/page_ocr/src/lib.rs` 新增：

```rust
/// 字符框必须自证合理：数量、单调、覆盖度、是否落在行框内。
/// 任一条不满足就丢弃，下游按字数均分（旧行为）——而不是留下错位置的框。
fn chars_are_plausible(chars: &[OcrChar], line: (f64, f64, f64, f64)) -> bool
```

判据（全部与模型无关，只看输出几何）：

- 非空、每个框宽高 > 0；
- 行内 `x0` 单调不减（容差 1e-9）；
- 覆盖度 `(last.x1 - first.x0) >= 0.5 * 行宽`；
- 每个框落在行框内（容差 1%）。

`recognize_page_rgba` 在放入 `OcrLine.chars` 前调用；不通过则留空 → `normalized_chars`
自动走均分回退。**这不会让识别变准，只会让「映射错了」从静默变可见。**

测试：合格样本通过；降序 / 覆盖不足 / 越界 三种坏样本都返回 `false`。

### A2 `refactor(storage)`: 「只填空块」策略收口到调用方

- `Store::fill_block_from_ocr(..)` → `Store::replace_block_content(block_id, content, locator_json, only_if_empty: bool)`。
  storage 不再知道「OCR」这回事，只提供「按条件替换块内容」的通用能力。
- `MaterialService::fill_page_text_from_ocr` 内部不再重复判空（策略只保留一处：传 `only_if_empty = true`）。
- 更新既有测试：`only_if_empty = false` 时允许覆盖（新测试），`true` 时挡住（旧断言）。

---

## 2. B. 入口统一（一个中等 commit）

### 问题

`app/mod.rs` 的页面加载闭包里塞着「渲染后 OCR → 回填」，所以：

- Agent 遍历 blocks 时，没被打开过的扫描页是空的；
- 谁想再要 OCR 文本，只能再写一遍这段（含缓存、回填、坐标换算）。

### 方案：material 定义入口，OCR 作为可注入能力

`crates/material/src/page_text.rs`（新模块，不依赖 `ueberneon-page-ocr`）：

```rust
pub enum PageTextSource { TextLayer, Ocr }

pub struct PageChar { pub ch: char, pub x: f64, pub y: f64, pub w: f64, pub h: f64 }

pub struct PageText {
    pub text: String,
    pub lines: Vec<LineBox>,
    pub chars: Vec<PageChar>,   // 页面归一化坐标；空 = 该来源没有字符级位置
    pub source: PageTextSource,
}

pub struct PageTextRequest<'a> {
    pub material_id: &'a str,
    pub source_path: &'a Path,
    pub page_index: u32,                    // 0-based
    pub doc: &'a ueberneon_pdf::PdfDocument,
}

/// OCR 是一种可注入能力：material 定契约，desktop 给实现。
pub trait OcrPageProvider: Send + Sync {
    fn ocr_page(&self, req: &PageTextRequest<'_>) -> Option<PageText>;
}

pub fn set_ocr_provider(provider: Arc<dyn OcrPageProvider>);
pub fn ocr_provider() -> Option<Arc<dyn OcrPageProvider>>;
```

`MaterialService`：

```rust
/// 这一页的文本：文字层 → OCR（已注册 provider 且文字层为空）→ None。
/// 返回 OCR 结果时顺带回填页块（仍然只填空块）。
pub fn page_text(&self, material_id: &str, page_1based: u32) -> Result<Option<PageText>>;
/// 调用方已经打开了 PDF（阅读器）时用它，避免重复 open。
pub fn page_text_with_doc(&self, material_id: &str, page_1based: u32, doc: &PdfDocument)
    -> Result<Option<PageText>>;
```

- **desktop 侧**：`reader::ocr_page()` 保持原样（缓存、字符、行几何都在那里），外面包一层
  `impl OcrPageProvider`，在 app 初始化时 `set_ocr_provider(...)` 注册一次。
- **app 侧**：加载闭包里的 OCR + 回填整段删掉，改成
  `service.page_text_with_doc(&load_material_id, index + 1, &doc)`，拿到 `chars` 填进 `page.chars`。
- **Agent 侧**：不需要改代码就能用 `service.page_text(material, page)`——检索到扫描页、
  `deepen` 需要这一页内容时，同一个入口会自动 OCR 并回填。

验收：
- 阅读器行为不变（字符可选中、命中可高亮、缓存命中不重跑）——现有测试全绿；
- 新增测试：文字层优先（有文字层时**不调** provider，用一个计数 provider 断言 0 次）；
  无文字层时调 provider 并回填、`source == Ocr`；provider 返回 `None` 时返回 `None` 且不写库。

---

## 3. C. 攒失败样本（不改产品代码）

`apps/desktop/tests/text_layer_probe.rs`（`#[ignore]`，手动跑）：

- 对一个 PDF（`PROBE_PDF=<path>`，或扫描 `~/.ueberneon/knowledge-os/materials/originals/*/original.pdf`）
  逐页打印：字符数、`U+FFFD` 数、私用区（PUA）数、替换率、去重率、每千平方点字符数；
- 汇总「可疑页」清单。

然后用本机真实的出版商 PDF（`~/Downloads/*.pdf`、`~/Documents/*.pdf`）跑一遍，
把真实数字写进本文件 §5。**结论只作为证据，不据此写阈值。**

如果数字显示文字层确实坏掉，后续动作是「用户显式触发本页 OCR」而不是自动猜；
这条留给下一个任务，本任务不实现。

---

## 4. 涉及文件

| 文件 | 改动 |
|---|---|
| `crates/page_ocr/src/lib.rs` | `chars_are_plausible` + 调用点 + 3 条测试 |
| `crates/storage/src/store.rs` | `fill_block_from_ocr` → `replace_block_content(.., only_if_empty)` + 测试调整 |
| `crates/material/src/lib.rs` | `fill_page_text_from_ocr` 去重判空；`page_text` / `page_text_with_doc` |
| `crates/material/src/page_text.rs` | 新模块：`PageText` / `PageChar` / `OcrPageProvider` / 注册表 |
| `apps/desktop/src/reader.rs` | `impl OcrPageProvider for ReaderOcr`；注册入口 |
| `apps/desktop/src/app/mod.rs` | 加载闭包改为调 `page_text_with_doc` |
| `apps/desktop/tests/text_layer_probe.rs` | 诊断（`#[ignore]`） |
| `docs/refactor-plan.md`、`docs/prd-v1-alignment.md` | 状态与证据 |

**数据库/migration**：无。

---

## 5. 验证

```bash
cargo fmt  -p ueberneon-page-ocr -p ueberneon-storage -p ueberneon-material -p ueberneon-desktop
cargo test -p ueberneon-page-ocr
cargo test -p ueberneon-storage
cargo test -p ueberneon-material
cargo test -p ueberneon-desktop --bin ueberneon-desktop
cargo test -p ueberneon-desktop --test page_ocr_smoke --test page_ocr_citation
cargo test -p ueberneon-desktop --test text_layer_probe -- --ignored --nocapture   # 手动
cargo check -p ueberneon
```

## 6. 风险与回滚

| # | 风险 | 对策 |
|---|---|---|
| R1 | 一致性检查误杀好结果，导致字符框整体退回均分 | 覆盖度阈值取 50%（实测两行分别为 90% / 87%），并有实测测试锁住 |
| R2 | 注册表是进程级全局状态 | 与既有 `page_ocr::backend_arc()` 同模式；只写一次、只读多次；测试用注入后清理 |
| R3 | B 改了阅读器主路径，可能引入回归 | 阅读器原有 66 条测试是契约；`page_text` 路径逐步替换，先加新入口再切调用点 |
| R4 | provider 每次调用重新 open PDF | 阅读器走 `page_text_with_doc` 复用句柄；`page_text` 仅给非 UI 调用方（每页一次，不是每帧） |

回滚：`git revert` 对应 commit。

## 7. 执行记录

### commit

| commit | 内容 |
|---|---|
| `81bec1d` | `docs(scope)` 变更文档 |
| `21089d2` | A1 `fix(page_ocr)` `chars_are_plausible` + 调用点 + 测试 |
| `137fa4f` | A2 `refactor(storage)` `replace_block_content(.., only_if_empty)`，策略收口 |
| `77c37af` | C `test(desktop)` 文字层健康度诊断（手动） |
| `d3488c3` | B `feat(material)` `page_text` 入口 + `OcrPageProvider` + reader provider + app 切换 |
| 本提交 | docs：refactor-plan §18、prd §六、本文档 |

### 偏差

- **B 的实现比计划少了「全局注册表改成实例注入」这一步**：注册表仍是进程级
  `OnceLock`（与既有 `page_ocr::backend_arc()` 同模式）。做成实例注入需要给
  `MaterialService` 加字段并改掉所有构造点（含 20 个测试），收益是「同进程多
  provider」——当前不存在这个需求。
- `OcrResult.fresh` 在 B 之后没有消费者（回填搬进了 material），已删除，不留
  dead code。
- `reader::ocr_page` 不再返回屏幕像素的 `CharBox`，改成返回归一化字符；像素换算
  挪到 `reader::scale_page_chars`，只给 UI 用。

### C 的实测数字（本机真实 PDF，`text_layer_probe`）

| 文件 | 页数 | 空文字层 | 字符 | U+FFFD | 私用区 |
|---|---|---|---|---|---|
| Analysis III (Amann) | 476 | 1 | 789,384 | 0.000% | 0.000% |
| Modern Processor Design | 658 | 7 | 1,724,539 | 0.000% | 0.000% |
| Pearls in Graph Theory | 293 | 1 | 287,125 | 0.000% | 0.000% |
| Clean Code | 462 | 1 | 863,515 | 0.000% | 0.000% |
| Computer Architecture (MK) | 1074 | 4 | 2,522,832 | 0.000% | 0.004% |
| Linear Algebra (Lax) | 488 | 0 | 669,539 | 0.000% | 0.000% |
| **线性代数与几何（中文）** | **412** | **412（100%）** | 0 | — | — |
| 学籍在线验证报告 | 1 | 0 | 407 | 0.000% | 0.000% |

结论：
1. 出版商 PDF 的文字层是健康的（`U+FFFD` 全为 0），**没有**「有字符但全是乱码」
   的样本 —— 之前担心的失败模式在这批样本里不存在，判定器不做。
2. 唯一真实的缺口是「整本扫描」：中文那本 412 页全无文字层。现有触发条件
   （字符为空才 OCR）正好覆盖；`page_text` 入口让它在被 Agent 读到时也能补上。

### 测试

```
cargo test -p ueberneon-page-ocr                         7 passed
cargo test -p ueberneon-storage                         72 passed
cargo test -p ueberneon-material                        20 passed
cargo test -p ueberneon-desktop --bin ueberneon-desktop 67 passed（含真实模型用例）
cargo test -p ueberneon-desktop --test page_ocr_smoke        3 passed
cargo test -p ueberneon-desktop --test page_ocr_citation     1 passed
cargo check -p ueberneon（遗留代码）                       通过
```

### 未做 / 后续

- 「用户显式触发本页 OCR」的 UI 入口（如果将来真遇到坏文字层再做，用结构性信号
  `U+FFFD` 而不是统计阈值）。
- Agent 侧目前只是**具备**调用 `page_text` 的能力，`scan`/`deepen` 还没有改成用它
  ——那是下一个任务，且应该只改调用点，不再碰 OCR 实现。
