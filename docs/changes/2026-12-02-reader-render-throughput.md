# 阅读器出图吞吐：raw BGRA + 两段式位图

worktree：`.worktrees/reader-render-and-resize`　分支：`agent/reader-render-and-resize`
日期：2026-12-02（承接 `2026-12-01-reader-render-and-resize.md` 的「未做」两项）

## 为什么现在做

上一票已把「掉帧」与「变灰」治完（`render avg` 3.68ms → 0.58ms，内存按 ±24 页释放，
预热把后面 4 页提前渲进磁盘缓存）。剩下两处**每页**的固定开销，与掉帧无关，只影响
「翻到新页第一眼」的速度：

| 环节 | 耗时 | 出处 |
|---|---|---|
| BGRx→RGB 逐像素转换 | 2.4 ms | `crates/pdf/src/lib.rs:507-514` |
| PNG 编码 | 5–11 ms | `crates/pdf/src/lib.rs:731` |
| 读回 PNG 解码 | 6–16 ms | `apps/desktop/src/reader.rs:175`（GPUI 资产系统解码） |
| **合计可省** | **11–27 ms / 页** | 实测（`2026-12-01` 文档） |

## 目标与验收标准

1. 冷页从「渲染完」到「可上屏」不再经过 PNG 编解码：`[frame]` 之外加一条
   `PKOS_FRAME_TRACE=1` 的 `[page] index=… render=…ms cache=hit|miss` 便于人工核对。
2. 滚动过程中先出低清位图，停手 200ms 内换成高清；**不再出现空灰块**。
3. 全部现有测试通过（当前 221 passed），不修改任何既有断言。

## 现状核对

| # | 现状 | 证据 |
|---|---|---|
| V1 | 渲染完立刻 BGRx→RGB + PNG 编码，返回 `Vec<u8>` | `crates/pdf/src/lib.rs:462-520`、`:731` |
| V2 | 页面位图以 `pNNNN@s{档}.png` 落盘，靠 `source.json` 指模失效 | `apps/desktop/src/reader.rs:1213-1245`、`:1193` |
| V3 | 位图交给 GPUI 的方式是 `Image::from_bytes(Png, bytes)`，由资产系统按内容哈希解码并缓存 | `apps/desktop/src/reader.rs:138`、`:175`；`gpui-pre/src/elements/img.rs:548` |
| V4 | `RenderedPage.image: Arc<gpui_kit::Image>`（字节），`png: Arc<Vec<u8>>` 另存一份 | `apps/desktop/src/reader.rs:66-83` |
| V5 | `RenderImage::new(…)` 与 `ImageSource::Render(Arc<RenderImage>)` 都 **public** | `gpui-pre/src/assets.rs:43-69`、`elements/img.rs:38-46` |
| V6 | 渲染档位 = `render_scale_for(页宽, display_zoom)`，默认 zoom 1.5 → 893×1263 | `reader.rs:85`、`app/mod.rs:1525` |
| V7 | 预热只写磁盘缓存、不碰 `reader_pages`，每页前查代号 | `reading/load.rs`（阶段四） |

## 决策

| # | 决策 |
|---|---|
| D1 | **raw BGRA 优先**：`crates/pdf` 新增 `render_page_bgra`，`render_page_png` 保留（封面、OCR、3 个集成测试还在用） |
| D2 | 缓存格式换名：`pNNNN@s{档}.bgra`，头部写 `u32 width, u32 height`；旧 `.png` 不迁移、不删除，靠换名自然失效（符合「派生层可重建」） |
| D3 | 交图走 `ImageSource::Render(RenderImage::new(Frame))`，**不再经过 PNG 解码**；`RenderedPage` 用 `image_source` 取代 `image + png` 两个字节字段 |
| D4 | 两段式位图用**同一套缓存**：低清档 `s=10`（1.0x）、高清档 `s=20`（1.5x）。滚动中用低清，停手 200ms 后换高清 |
| D5 | 低清档只在「高清还没渲出来」时使用，不写盘两份常驻内存（低清也走磁盘缓存，所以第二次滚动就是读文件） |
| D6 | 不动缩放档位（用户 2026-12-01 决定不做）；不动印刷页码映射（2026-12-02 决定不做） |

## 计划步骤（一步一个 commit）

| 步 | 做什么 | 提交类型 |
|---|---|---|
| S0 | 本文件 | `docs(scope)` |
| S1 | `crates/pdf`：`render_page_bgra(index, scale) -> (w, h, Vec<u8>)`，复用现有光栅化路径，跳过 BGRx→RGB 与 PNG | `perf(pdf)` |
| S2 | `apps/desktop/src/reader.rs`：`page_cache` 支持 `.bgra`（写/读/指模），`RenderedPage` 改交 `ImageSource::Render` | `perf(desktop)` |
| S3 | 清理：`ImageCache`（只剩压缩字节的缓存）退役；`generate_cover`/OCR 继续走 PNG | `refactor(desktop)` |
| S4 | 两段式位图：加载时先用低清档上屏，停手 200ms 后用高清档替换（复用 S2 的缓存） | `feat(desktop)` |

## 风险与回滚

| 风险 | 处置 |
|---|---|
| `Frame` 的构造字段是否 public 未核 | S1 第一步先写最小单元测试：构造 1×1 `RenderImage` 并断言 `as_bytes(0)` 长度 = 4；不成立就退回「存 raw + 仍走 `Image::from_bytes`」的 B 方案 |
| 缓存文件从 ~900KB/页 涨到 ~4.5MB/页 | `prune` 上限已有（120 页）；S2 顺带把上限按「低清 + 高清」两份算，避免磁盘翻倍不可控 |
| 低清 → 高清切换时闪动 | 只在「高清就绪」那一帧整体替换同一页，不做交叉淡入；先把功能做对，观感再调 |
| 回滚 | 每步独立 commit；缓存格式换名，回滚后旧 PNG 直接可用，无数据迁移 |

## 验证命令与测试

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/reader-render-and-resize
cargo fmt -p ueberneon-pdf -p ueberneon-desktop
cargo check -p ueberneon-pdf -p ueberneon-desktop
cargo test  -p ueberneon-pdf -p ueberneon-desktop
```

新增测试：

| 测试 | 断言 |
|---|---|
| `bgra_matches_png_pixels`（pdf） | 同一页同一档：`render_page_bgra` 的像素与 `render_page_png` 解出来的像素逐字节相同（防「省时间但画错了」） |
| `render_image_can_be_built_from_raw_bgra`（desktop） | `RenderImage::new(Frame)` 后 `as_bytes(0)` 长度 = w*h*4 |
| `page_cache_roundtrips_bgra`（desktop） | 写→读回同一份，宽高正确；指模变化即失效 |
| `low_res_shows_before_high_res`（ui） | 冷页：先出现低清档（缓存命中 `s=10`），停手后同一页换成 `s=20` |

## 需要用户拍板

- 无（两项均已在 2026-12-02 明确要做）。若 S1 的 `Frame` 构造验证失败，按「风险」一节回退到 B 方案。
