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
| V8 | `RenderImage` 存的就是 **BGRA**：PNG 解出 RGBA 后 `swap(0,2)` | `gpui-pre/src/platform.rs:3387-3391` |
| V9 | sprite atlas 的条目只由 `Window::drop_image` 移除；`ImageSource::Render` 在 `remove_asset` 里是空实现 | `gpui-pre/src/window.rs:5425`、`elements/img.rs:578` |
| V10 | 现有 ±24 页释放调的是 `image.remove_asset(cx)`，换成 Render 后不再有任何释放作用 | `reading/load.rs:589-604`、`geometry.rs:24-37` |
| V11 | `RenderedPage.png` 的消费者两处：选区公式 OCR、扫描页 OCR | `reader.rs:576-600`、`reader.rs:1700` |

## 决策

| # | 决策 |
|---|---|
| D1 | **raw BGRA 优先**：`crates/pdf` 新增 `render_page_bgra`，`render_page_png` 保留（封面、OCR、3 个集成测试还在用） |
| D2 | 缓存格式换名：`pNNNN@s{档}.bgra`。头部 = `b"PKBG"` + `u8 version(=1)` + 3 字节保留 + `u32 LE width` + `u32 LE height`；magic/version 不符或长度 ≠ `16 + w*h*4` 一律按未命中处理。旧 `.png` 不迁移，靠换名自然失效（符合「派生层可重建」） |
| D3 | 交图走 `ImageSource::Render(RenderImage::new(Frame))`，**不再经过 PNG 解码**；`RenderedPage` 用 `image: Arc<RenderImage>` 取代 `image + png` 两个字节字段 |
| D4 | 两段式位图用**同一套缓存**：低清档 = `min(1.0, render_scale)`（1.0x 落成 `s10`），高清档 = `render_scale`（1.5x 落成 `s15`）。滚动中用低清，停手 200ms 后换高清。`render_scale <= 1.0` 时只渲一档，不做两段式 |
| D5 | 低清档只在「高清还没渲出来」时使用，不写盘两份常驻内存（低清也走磁盘缓存，所以第二次滚动就是读文件） |
| D6 | 不动缩放档位（用户 2026-12-01 决定不做）；不动印刷页码映射（2026-12-02 决定不做） |
| D7 | **纹理回收**：`reader_page_images` 改存 `Arc<RenderImage>`，释放改调 `cx.drop_image(arc, None)`；`PAGE_IMAGE_KEEP` 维持 24（上限 ~110MB） |
| D8 | PNG 的两处消费者（选区公式 OCR、扫描页 OCR）改吃 `RenderImage::as_bytes(0)` 的 BGRA 像素；OCR 侧一次 BGRA→RGBA 交换，只发生在扫描页且一次性 |
| D9 | 低清→高清**原地只换位图**，不走 `load_page_range`：显示尺寸与字形坐标与位图档无关，整条替换会把 `selection` 判为过期 |
| D10 | 高清换档用自己的去抖字段 `reader_highres_task`（200ms），与 `progress_task`（700ms）并列，不复用 |
| D11 | `crop_selection_png` 用**光栅自己的宽高**换算裁切区域，不再假设「位图 = 显示尺寸」；低清档与宽页降采样下都正确 |
| D12 | 退役 `ImageCache`；封面直接 `img(Arc<Image>)`，由 GPUI 资产缓存按内容哈希去重 |

## 计划步骤（一步一个 commit）

| 步 | 做什么 | 提交类型 |
|---|---|---|
| S0 | 本文件 | `docs(scope)` |
| S1 | `crates/pdf`：`render_page_bgra(index, scale) -> (w, h, Vec<u8>)`，复用现有光栅化路径，跳过 BGRx→RGB 与 PNG | `perf(pdf)` |
| S2 | `apps/desktop/src/reader.rs`：`page_cache` 支持 `.bgra`（写/读/指模/prune），`RenderedPage` 只留 `Arc<RenderImage>`，两处 PNG 消费者改吃像素，±24 页释放改 `cx.drop_image` | `perf(desktop)` |
| S3 | 清理：`ImageCache` 退役（封面走 `img(Arc<Image>)`）；`generate_cover` 继续走 PNG | `refactor(desktop)` |
| S4 | 两段式位图：加载时先用低清档上屏，停手 200ms 后用高清档替换（复用 S2 的缓存） | `feat(desktop)` |

## 风险与回滚

| 风险 | 处置 |
|---|---|
| ~~`Frame` 的构造字段是否 public 未核~~ **已核：A 方案成立** | `RenderImage::new(vec![Frame::new(ImageBuffer::<Rgba<u8>,_>::from_raw(..))])` 编译通过，`as_bytes(0)` 原样返回输入字节；`RenderImage` 内部就是 BGRA。B 方案作废 |
| 纹理泄漏：`ImageSource::Render` 不经资产系统，没人 `drop_image` 就永不释放 | D7；由 `touch_page_images` 按 ±24 页兜住 |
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
| `bgra_matches_png_pixels`（pdf） | 同一页同一档（1.0x 与 1.5x 各一次）：`render_page_bgra` 的像素与 `render_page_png` 解出来的像素逐字节相同（防「省时间但画错了」） |
| `render_image_can_be_built_from_raw_bgra`（desktop） | `RenderImage::new(Frame)` 后 `as_bytes(0)` 长度 = w*h*4，且字节与输入一致 |
| `page_cache_roundtrips_bgra`（desktop） | 写→读回同一份，宽高正确；截断/魔数错即未命中；指模变化即失效 |
| `crop_uses_raster_size_not_display_size`（desktop） | 同一个 selection 在 1.0x 与 1.5x 光栅上裁出的相对区域一致（低清档不裁错） |
| `low_res_shows_before_high_res`（ui） | 冷页：先出现低清档（`s10`），`advance_clock(200ms)` 后同一页换成 `s15` |

## 需要用户拍板

- 无（两项均已在 2026-12-02 明确要做）。若 S1 的 `Frame` 构造验证失败，按「风险」一节回退到 B 方案。

## 收尾（2026-12-02 实做记录）

### 实际改动

| 步 | 落地 | commit |
|---|---|---|
| S1 | `crates/pdf`：光栅化抽成 `rasterize()`，`render_page_png` 与 `render_page_bgra` 同源；新增彩色样张 `tests/fixtures/sample-color.pdf`（+ `make_color_pdf.py`） | `041ff75` |
| S2 | `page_cache` 换 `.bgra`（16 字节头：魔数/版本/宽/高）；`RenderedPage` 只留 `Arc<RenderImage>`；`Raster` 供 OCR 与裁切；±24 页释放改 `cx.drop_image`；`[page]` 埋点 | `be906aa` |
| S3 | `ImageCache` 删除；封面交 `img(Arc<Image>)` 由 GPUI 资产系统解码 | `df56450` |
| S4 | `low_stage_scale` + `load_page_staged` + `schedule_highres_swap`（200ms 去抖，原地换位图） | `e6c4500` |

偏离计划的两处，均已写进上面的决策表：

1. **`.bgra` 头是 16 字节不是 12**（4 魔数 + 1 版本 + 3 保留 + 4 宽 + 4 高），D2 已更正。
2. **补渲高清不按 `page_load_gen` 一刀切**：滚动每一小步都会再发一次
   `load_page_range`（可见范围变化），代号一路往上走，一刀切等于永远补不上高清。
   判据改成「这一页还在手里、还在等这一档」+ 材料一致。

### 测试结果

```
cargo test -p ueberneon-pdf        # 2 passed
cargo test -p ueberneon-desktop    # 226 passed, 1 ignored
cargo check -p ueberneon           # 旧代码不回归
```

反向验证（每条都真的跑过、真的红过）：

| 测试 | 反向改动 | 结果 |
|---|---|---|
| `bgra_matches_png_pixels` | PNG 路径不换通道 | 30000 个像素不一致，红 |
| `page_cache_roundtrips_bgra` | `file_name` 忽略档位 | 红（两档串味） |
| `page_cache_rejects_corrupt_rasters` | 去掉魔数校验 | 红（坏文件被当像素） |
| `crop_uses_raster_size_not_display_size` | `kx` 改回 1.0 | 红（裁出 8×6 且越界） |
| `render_image_can_be_built_from_raw_bgra` | 构造时换通道 | 红（字节不再原样） |
| `low_res_shows_before_high_res` | `low_stage_scale` 恒 `None` | 红（第一眼就是 918×1188） |
| `low_res_shows_before_high_res` | `schedule_highres_swap` 直接返回 | 红（停在 612×792） |

一条过程中的教训：`bgra_matches_png_pixels` 第一版用 `sample-cjk.pdf`，
反向改通道仍然全绿——白底黑字三通道恒等，断言是恒真的。换成彩色样张后才有牙。
用 perl 做反向改动的那一次也静默没匹配上，差点当成「验证过了」。

### 未做（缺口，留档）

- **印刷页码映射**：用户 2026-12-02 明确不做。
- **缩放档位调整**：用户 2026-12-01 明确不做。
- **手感验证**：`可用` 门槛要人手留痕（翻页是否真的更快、换档有没有闪动），
  只能由用户在 `scripts/dev-desktop.sh` 里验；agent 最多标到 `半通`。
  用户 2026-12-02 实测：连翻三次无问题，跳页与换档均正确。
- **远距离跳页仍有一段灰块**：跳到很远的页时，低清位图落地之前仍是占位块
  （`reading/view.rs:reader_page_slot` 的 `theme.muted` 分支）。两段式解决的是
  「已开始渲染的那一页第一眼有多清晰」，不是「渲染开始前的空白」。
  用户 2026-12-02 判定：可接受，本票不修。
  真要修的话是另一件事——落页前先显示上次的低清缩略图（或封面），
  那需要一份与页面缓存分开的「最小图」存储，不在本票范围。
- **磁盘占用实测**：raw BGRA 每页约 4.5MB（原 PNG 约 900KB），上限仍是
  `MAX_PAGES = 120` 个文件。没做实际目录大小的前后对比。

### 后续建议

1. `prune` 的上限按文件数算，两档（低清 + 高清）各占一份；如果实测目录过大，
   把低清档单独给一个小得多的上限，而不是把总数砍半。
2. 低清 → 高清是整帧替换，没有交叉淡入；「闪一下」若被用户判定为问题，
   再考虑在换档那一帧做一次 60ms 的透明度过渡。
