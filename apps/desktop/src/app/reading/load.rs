//! 阅读加载与跳页：区间加载、跳转、缩放、翻页、读到哪儿的记录。
//!
//! 子模块能访问 `WorkspaceView` 的私有字段（可见性范围是定义模块及其后代），
//! 所以这里只换文件、不换数据归属。

use super::super::*;
use super::geometry::*;

/// 本批次（60 帧）里 `load_page_range` 被调用了几次，给帧埋点读。
static LOAD_COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// 取走并清零加载计数（只在帧埋点里调）。
pub(in crate::app) fn take_load_counter() -> u32 {
    LOAD_COUNT.swap(0, std::sync::atomic::Ordering::Relaxed)
}

/// 当前窗口之后预热几页。
///
/// 4 页 ≈ 一次滚动两下的量；再多就是替用户读他可能根本不翻的地方。
/// 预热只写磁盘缓存，不占 `reader_pages`，所以不增加内存。
const PREFETCH_PAGES: u32 = 4;

/// 滚动停手多久之后把低清页换成高清。人眼能容忍的「糊一下」大约就是这么久。
const HIGHRES_DELAY_MS: u64 = 200;

impl WorkspaceView {
    /// Load a window of pages around the current one: previous, current, next.
    ///
    /// Loading three pages is what makes cross-page selection possible while
    /// staying cheap — rendering an 800-page book up front is not an option.
    /// Load the page window *after* the first frame.
    ///
    /// Rendering three pages (bitmap + glyph boxes) takes ~100ms. Doing that
    /// inside `WorkspaceView::new` made startup long enough to collide with a
    /// platform event callback and abort the app ("RefCell already borrowed").
    /// Deferring one frame removes the race and the startup jank.
    pub(in crate::app) fn defer_page_load(&self, cx: &mut Context<Self>) {
        let host = self.reader.host.clone();
        cx.spawn(async move |this, cx| {
            // Yield so the window can finish opening first.
            cx.background_spawn(async {}).await;
            let _ = this.update(cx, |this, cx| {
                this.with_reader(host.clone(), |this| this.load_current_page(cx))
            });
        })
        .detach();
    }

    /// 去第 `page_index` 页（0 起）。**所有跳转的唯一入口**。
    ///
    /// 两条不可协商的约定：
    /// 1. 目标在这里就算好、夹好，作为局部量传进异步闭包；完成时不允许重读自身状态。
    /// 2. 不写 `self.reader.page_index`——它是「现在看到第几页」，由虚拟列表回调独占写入。
    ///    写了就会和列表抢同一个字段，也就是这次 bug 的成因。
    pub(crate) fn jump_to_page(&mut self, page_index: u32, cx: &mut Context<Self>) {
        let pages_total = self.reader.active_pages();
        if self.reader.active_material_id().is_none() {
            self.status = "没有打开的材料，无法跳页".into();
            cx.notify();
            return;
        }
        if pages_total == 0 {
            self.status = "这份材料还没有解析出页面".into();
            cx.notify();
            return;
        }
        let target = page_index.min(pages_total - 1);
        // 进行中的缩放锚点属于被这次跳转顶掉的那次加载，留着会被下一次完成分支取走。
        self.reader.pending_zoom_anchor = None;
        self.reader.requested_page = Some(target);
        let lo = target.saturating_sub(1);
        let hi = (target + 1).min(pages_total - 1);
        self.load_page_range(lo, hi, true, Some(target), cx);
        // 这里**不**写进度：此刻滚动偏移还是跳转前的位置，`reader_top_anchor()` 会把
        // 旧页写进库（而且会冲掉标签的页码哨兵）。目标页由完成分支落——
        // 那里 `scroll_to_item` 刚落地，写的才是用户看到的那页。
    }

    pub(in crate::app) fn load_current_page(&mut self, cx: &mut Context<Self>) {
        let pages_total = self.reader.active_pages();
        if pages_total == 0 {
            return;
        }
        if pages_total == 0 {
            if let Some(material_id) = self.reader.active_material_id().map(str::to_string) {
                self.sections = self.material.sections(&material_id).unwrap_or_default();
            }
            self.reader.reader_pages.clear();
            self.reader.reader_metrics.clear();
            self.reader.pdf_error = Some("这份材料还没有解析出页面".into());
            cx.notify();
            return;
        }
        let page = self.reader.page_index.min(pages_total - 1);
        let lo = page.saturating_sub(1);
        let hi = (page + 1).min(pages_total.saturating_sub(1));
        // 不传跳转目标：重载保持当前位置（例如 OCR 回填后的重渲染）。
        self.load_page_range(lo, hi, true, None, cx);
    }

    /// 加载 `[lo, hi]` 的页面位图与全书页面尺寸。
    ///
    /// 连续滚动时调用方会按可视范围传入更大的区间；页面尺寸只算一次并落盘，
    /// 未加载的页在视图里用同尺寸占位，滚动条长度因此从一开始就是整本书。
    /// `scroll_to`: 加载完成后要停到哪一页（0 起）。跳转把它当**局部量**捕获进异步闭包，
    /// 完成时绝不回头读 `self.reader.page_index`——那正是「页码瞬跳又回退」的成因。
    pub(in crate::app) fn load_page_range(
        &mut self,
        lo: u32,
        hi: u32,
        notify: bool,
        scroll_to: Option<u32>,
        cx: &mut Context<Self>,
    ) {
        let Some(material_id) = self.reader.active_material_id().map(str::to_string) else {
            return;
        };
        let pages_total = self.reader.active_pages();
        if pages_total == 0 {
            return;
        }
        let lo = lo.min(pages_total - 1);
        let hi = hi.min(pages_total - 1);
        LOAD_COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

        // The selection refers to page/char indices; if the loaded range moves,
        // the old selection is no longer meaningful. Clear it now rather than
        // when the render lands, so a drag cannot start on stale geometry.
        self.reader.selection = None;
        self.reader.sel_anchor = None;
        self.reader.selection_text.clear();
        self.reader.formula_latex = None;

        if self.reader.reader_metrics_material.as_deref() != Some(material_id.as_str()) {
            self.reader.reader_metrics.clear();
            self.reader.reader_item_sizes = None;
            // 换材料了：旧材料的页图句柄按页号索引，混在一起会释放错页。
            self.reader.reader_page_images.clear();
        }

        self.reader.page_load_gen = self.reader.page_load_gen.wrapping_add(1);
        let generation = self.reader.page_load_gen;
        self.reader.page_loading = true;
        self.reader.reader_loading_range = Some((lo, hi));
        if notify {
            cx.notify();
        }

        let service = self.material.clone();
        let zoom = self.reader.reader_zoom;
        let workspace_root = self.workspace_root.clone();
        let pdf_cache = self.reader.pdf_cache.clone();
        let load_material_id = material_id.clone();
        // 只为当前页跑扫描页 OCR；相邻页等成为当前页再处理，避免一次加载卡很久。
        // 跳转时以目标页为准；纯重载（scroll_to 为 None）才读当前可见页。
        let focus_page = scroll_to.unwrap_or(self.reader.page_index);
        // 只复用同一份材料、同一缩放的页面。
        let existing = if self.reader.reader_pages_material.as_deref() == Some(material_id.as_str())
        {
            self.reader.reader_pages.clone()
        } else {
            Vec::new()
        };
        // 页面尺寸只跟材料有关：手里已有同一份材料的就别再读一遍 pages.json
        // （5064 页那份是 77KB / 1.1ms，每次范围变化都重来一次全是白做的）。
        let known_metrics = if self.reader.reader_metrics_material.as_deref()
            == Some(material_id.as_str())
            && !self.reader.reader_metrics.is_empty()
        {
            Some(self.reader.reader_metrics.clone())
        } else {
            None
        };
        let host = self.reader.host.clone();
        self.reader.page_task = Some(cx.spawn(async move |this, cx| {
            // ── 阶段一（后台）：目录 + 页面尺寸 + **已经能看的页** ──
            //
            // 一页一页交给阶段二渲染：谁先好谁先上屏。以前是「整批组好再一次性
            // 交出去」，最慢那页（图文页 20–130ms，扫描页还要加 OCR）决定全部。
            let staged = cx
                .background_spawn(async move {
                    let sections = service.sections(&load_material_id).unwrap_or_default();
                    let Some(file) = service.original_file(&load_material_id).ok().flatten() else {
                        return StagedPages::failure("找不到原始文件");
                    };
                    let doc = match pdf_cache.get_or_open(&load_material_id, &file) {
                        Ok(doc) => doc,
                        Err(e) => return StagedPages::failure(e),
                    };

                    // 目录：优先用导入器解析出的章节；没有章节时用 PDF 书签。
                    let outline: Vec<OutlineEntry> = if sections.is_empty() {
                        doc.bookmarks()
                            .unwrap_or_default()
                            .into_iter()
                            .map(|b| OutlineEntry {
                                title: b.title,
                                page: b.page_index.map(|index| index + 1),
                                level: b.level,
                            })
                            .collect()
                    } else {
                        // 层级必须从 `parent_id` 链算出来。以前这里一律写 `level: 0`，
                        // 于是「有没有子节点」永远是假——大纲退化成平铺列表，
                        // 展开/收起箭头根本不出现。
                        let levels = section_levels(&sections);
                        sections
                            .iter()
                            .zip(levels)
                            .map(|(section, level)| OutlineEntry {
                                title: section
                                    .title
                                    .clone()
                                    .unwrap_or_else(|| format!("第 {} 节", section.order + 1)),
                                page: section.start_page,
                                level,
                            })
                            .collect()
                    };

                    // 全书页面尺寸：手里有 → 磁盘缓存 → 真读一遍并落盘。
                    let metrics = known_metrics
                        .or_else(|| {
                            reader::page_cache::load_metrics(
                                &workspace_root,
                                &load_material_id,
                                &file,
                            )
                        })
                        .unwrap_or_else(|| {
                            let mut metrics = Vec::with_capacity(pages_total as usize);
                            for index in 0..pages_total {
                                let (w, h) = doc.page_size(index).unwrap_or((612.0, 792.0));
                                metrics.push((w, h));
                            }
                            reader::page_cache::save_metrics(
                                &workspace_root,
                                &load_material_id,
                                &file,
                                &metrics,
                            );
                            metrics
                        });

                    // 已经在手里的页 + 磁盘缓存命中的页 = 立刻能看；剩下的才算缺。
                    let mut ready = Vec::new();
                    let mut missing = Vec::new();
                    for index in lo..=hi {
                        if let Some(loaded) = existing
                            .iter()
                            .find(|p| p.index == index && (p.scale - zoom).abs() < 0.001)
                        {
                            ready.push(loaded.clone());
                            continue;
                        }
                        match reader::load_cached_page(
                            &doc,
                            index,
                            zoom,
                            &workspace_root,
                            &load_material_id,
                            &file,
                        ) {
                            Some(page) => ready.push(page),
                            None => missing.push(index),
                        }
                    }
                    let has_missing = !missing.is_empty();
                    StagedPages {
                        sections,
                        outline,
                        metrics,
                        ready,
                        source: has_missing.then_some(PageSource {
                            doc,
                            file,
                            workspace_root,
                            material_id: load_material_id,
                            zoom,
                            focus_page,
                            missing,
                            service,
                        }),
                        error: None,
                    }
                })
                .await;

            // ── 先把元数据与「已经能看的页」交上去，并立刻消费跳转意图 ──
            let Ok(Some(source)) = this.update(cx, |this, cx| {
                this.with_reader(host.clone(), |this| {
                    // A newer range was requested while this one rendered.
                    if this.reader.page_load_gen != generation {
                        return None;
                    }
                    let staged = staged;
                    let missing = staged
                        .source
                        .as_ref()
                        .map(|source| source.missing.clone())
                        .unwrap_or_default();
                    this.sections = staged.sections;
                    this.reader.outline = staged.outline;
                    // 折叠状态不在这里写：默认由 `outline_rows` 每次现算
                    // （当前页那一支展开），用户点过的另存为覆盖。
                    this.reader.reader_metrics = staged.metrics;
                    // 页面尺寸换了：条目尺寸缓存必须失效（键里只有页数，不含高度）。
                    this.reader.reader_item_sizes = None;
                    this.reader.reader_metrics_material = Some(material_id.clone());
                    this.reader.reader_pages = staged.ready;
                    // 上一批的待办高清档不再有意义：那些页已经不在手里了。
                    let live: std::collections::HashSet<u32> =
                        this.reader.reader_pages.iter().map(|p| p.index).collect();
                    this.reader
                        .reader_pending_highres
                        .retain(|page, _| live.contains(page));
                    this.reader.reader_pages_material = Some(material_id.clone());
                    // 缩放：按缩放前记录的页内比例恢复视口；普通跳转对齐页顶。
                    // 跳转优先于缩放锚点：同一帧里既缩放又跳页时，用户要的是跳到那页。
                    let anchor = this.reader.pending_zoom_anchor.take();
                    let jump_target = scroll_to;
                    this.reader.requested_page = None;
                    match (jump_target, anchor) {
                        (Some(target), _) => {
                            // **贴顶**要自己算偏移。`ScrollStrategy::Top` 在这个 gpui 分叉里
                            // 只在目标不可见时滚最小距离，于是目标页落在视口底部——
                            // 就是「跳到第 7 页，看到的是第 6 页」。
                            let offset = reader_offset_for(
                                &this.reader.reader_metrics,
                                target,
                                0.0,
                                this.reader.reader_zoom,
                            );
                            this.reader
                                .reader_scroll
                                .base_handle()
                                .set_offset(point(px(0.), px(-offset.as_f32())));
                            // 跳转落地即落进度：偏移此刻还没被列表夹好，不能靠 anchor 读。
                            this.record_progress_at(target, 0.0, cx);
                        }
                        (None, Some((page, fraction))) => {
                            let offset = reader_offset_for(
                                &this.reader.reader_metrics,
                                page,
                                fraction,
                                this.reader.reader_zoom,
                            );
                            this.reader
                                .reader_scroll
                                .base_handle()
                                .set_offset(point(px(0.), px(-offset.as_f32())));
                        }
                        (None, None) => {}
                    }
                    if let Some(error) = staged.error {
                        this.record_failure("页面渲染", &error);
                        this.reader.pdf_error = Some(error);
                    }
                    cx.notify();
                    // 缺页一页一页补，还没补完时 `page_loading` 保持为真（不抢新范围）。
                    staged.source.filter(|_| !missing.is_empty())
                })
            }) else {
                // 被更新的加载顶掉了：`page_loading` / `reader_loading_range` 归新加载所有，
                // 这里一个也不能清——清了会让 `sync_visible_pages` 再发出第三个请求。
                return;
            };

            // 全命中：这一批到收尾了。必须亲手把标志放下来，否则 `page_loading` 永远为真，
            // `sync_visible_pages` 从此再也发不出加载（滚动到没缓存的页就一直是灰的）。
            let Some(source) = source else {
                let _ = this.update(cx, |this, cx| {
                    this.with_reader(host.clone(), |this| {
                        if this.reader.page_load_gen == generation {
                            this.reader.page_loading = false;
                            this.reader.reader_loading_range = None;
                            cx.notify();
                        }
                    })
                });
                return;
            };

            // ── 阶段二：逐页渲染，落地一页 notify 一次 ──
            let mut first_error: Option<String> = None;
            let mut ocr_job: Option<(u32, Arc<gpui_kit::RenderImage>, f32, f32)> = None;
            for index in source.missing.clone() {
                let stale = this
                    .update(cx, |this, _cx| this.reader.page_load_gen != generation)
                    .unwrap_or(true);
                if stale {
                    return;
                }
                let job = HighResJob {
                    doc: source.doc.clone(),
                    workspace_root: source.workspace_root.clone(),
                    material_id: source.material_id.clone(),
                    file: source.file.clone(),
                };
                let render_source = source.clone();
                let page = cx
                    .background_spawn(async move { render_source.render_one(index) })
                    .await;
                // 扫描页没有文字层：记下这一页的位图，等所有页都上屏后再补 OCR。
                if let Ok(staged) = page.as_ref()
                    && index == source.focus_page
                    && !reader::page_has_text(&staged.page)
                {
                    ocr_job = Some((
                        index,
                        staged.page.image.clone(),
                        staged.page.width,
                        staged.page.height,
                    ));
                }
                let last = index == *source.missing.last().unwrap();
                let _ = this.update(cx, |this, cx| {
                    this.with_reader(host.clone(), |this| {
                        if this.reader.page_load_gen != generation {
                            return;
                        }
                        match page {
                            Ok(staged) => {
                                let page = staged.page;
                                // 低清已上屏、高清还在路上：记成待办，等滚动停手 200ms 再补。
                                match staged.high_res_pending {
                                    Some(scale) => {
                                        this.reader
                                            .reader_pending_highres
                                            .insert(page.index, scale);
                                    }
                                    None => {
                                        this.reader.reader_pending_highres.remove(&page.index);
                                    }
                                }
                                // 只增删同一页，不重排整批：已经上屏的页不能被撤下去。
                                this.reader.reader_pages.retain(|p| p.index != page.index);
                                this.reader.reader_pages.push(page);
                                this.reader.reader_pages.sort_by_key(|p| p.index);
                                this.schedule_highres_swap(job.clone(), cx);
                                cx.notify();
                            }
                            Err(e) => {
                                if first_error.is_none() {
                                    first_error = Some(e);
                                }
                            }
                        }
                        if last {
                            this.reader.page_loading = false;
                            this.reader.reader_loading_range = None;
                            if let Some(error) = first_error.take() {
                                this.record_failure("页面渲染", &error);
                                this.reader.pdf_error = Some(error);
                            }
                            cx.notify();
                        }
                    })
                });
            }

            // ── 阶段四：扫描页 OCR，只补当前页，且**不挡上屏** ──
            //
            // 页面已经在屏幕上了（位图 + 布局），缺的只是字符盒（选区/引用要用）。
            // 所以这一步放在最后、脱离主流程；OCR 慢只是「选区晚点能拖」，
            // 不是「页面晚点出现」。
            // ── 阶段三：预热接下来几页的位图与文字层（只写磁盘缓存） ──
            //
            // 滚动是「到哪才渲染到哪」，所以永远在等：冷页文字页 4–10ms、图文页 20–130ms，
            // 再加 PNG 编码 5–11ms。提前把它们渲进缓存，用户滚过去时只剩读文件 + 解码。
            //
            // 三条纪律：不碰 `reader_pages`（界面状态归阶段一二）、每页前查代号
            // （被新加载顶掉就停）、只往前不往后（回滚由可见范围自己的 ±1 兜）。
            for offset in 1..=PREFETCH_PAGES {
                let stale = this
                    .update(cx, |this, _cx| this.reader.page_load_gen != generation)
                    .unwrap_or(true);
                if stale {
                    return;
                }
                let index = hi + offset;
                if index >= pages_total {
                    break;
                }
                let job = source.clone();
                let _ = cx
                    .background_spawn(async move {
                        // 结果直接丢掉：它的作用就是写进页面缓存。
                        job.prewarm_one(index)
                    })
                    .await;
            }

            // 焦点页也可能**不是**这一批渲染出来的（磁盘缓存命中、或上一轮预热过）：
            // 它同样需要 OCR，否则滚到这种扫描页时选区永远不来。
            if ocr_job.is_none() {
                let focus = source.focus_page;
                let cached = this
                    .update(cx, |this, _cx| {
                        this.reader
                            .reader_pages
                            .iter()
                            .find(|page| page.index == focus && !reader::page_has_text(page))
                            .map(|page| (page.image.clone(), page.width, page.height))
                    })
                    .ok()
                    .flatten();
                if let Some((image, width, height)) = cached {
                    ocr_job = Some((focus, image, width, height));
                }
            }

            if let Some((index, image, width, height)) = ocr_job {
                let job = source.clone();
                let layout = cx
                    .background_spawn(
                        async move { job.ocr_focus_page(index, &image, width, height) },
                    )
                    .await;
                if let Some(layout) = layout {
                    let _ = this.update(cx, |this, cx| {
                        this.with_reader(host.clone(), |this| {
                            if this.reader.page_load_gen != generation {
                                return;
                            }
                            if let Some(page) = this
                                .reader
                                .reader_pages
                                .iter_mut()
                                .find(|page| page.index == index)
                            {
                                page.layout = layout;
                                cx.notify();
                            }
                        })
                    });
                }
            }
        }));
    }

    /// 滚动停止后写一次进度。
    ///
    /// 每次滚动都换掉上一个任务——任务被丢弃就等于取消，所以只有"最后一次滚动
    /// 之后 700ms"那一次会真的执行。逐帧写库既慢又没意义：滚动的中间位置没人要。
    pub(in crate::app) fn schedule_progress_write(&mut self, cx: &mut Context<Self>) {
        let host = self.reader.host.clone();
        self.reader.progress_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(700))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.with_reader(host.clone(), |this| this.record_progress(cx))
            });
        }));
    }

    /// 停手 200ms 后把低清页换成高清。
    ///
    /// 与 `progress_task` 同形（换任务即取消），但**不复用**：写进度是 700ms，
    /// 换画质是 200ms，共用一个字段会让写进度被换画质顶掉。
    ///
    /// 只换位图、原地改 `image`：显示尺寸与字形坐标与位图档无关，整条替换
    /// 会把正在拖的 `selection` 判成过期（`load_page_range` 开头就清它）。
    pub(in crate::app) fn schedule_highres_swap(
        &mut self,
        job: HighResJob,
        cx: &mut Context<Self>,
    ) {
        if self.reader.reader_pending_highres.is_empty() {
            self.reader.reader_highres_task = None;
            return;
        }

        let host = self.reader.host.clone();
        self.reader.reader_highres_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(HIGHRES_DELAY_MS))
                .await;

            // 定时器到点才取待办：这 200ms 里可能又落地了几页（或用户又滚走了）。
            //
            // 这里**不**按 `page_load_gen` 一刀切：同一份材料在滚动的每一小步里都会
            // 再发一次 `load_page_range`（可见范围变化），代号一路往上走，一刀切就等于
            // 永远补不上高清。真正的判据是「这一页还在手里、还在等这一档」。
            let pending = this
                .update(cx, |this, _cx| {
                    let current = this
                        .reader
                        .active_row(&this.materials)
                        .map(|row| row.material.id.clone());
                    if current.as_deref() != Some(job.material_id.as_str()) {
                        return Vec::new();
                    }
                    let mut pending: Vec<(u32, f32)> = this
                        .reader
                        .reader_pending_highres
                        .iter()
                        .map(|(page, scale)| (*page, *scale))
                        .collect();
                    pending.sort_by_key(|(page, _)| *page);
                    pending
                })
                .unwrap_or_default();
            if pending.is_empty() {
                return;
            }

            for (page, scale) in pending {
                let doc = job.doc.clone();
                let root = job.workspace_root.clone();
                let id = job.material_id.clone();
                let file = job.file.clone();
                let rendered = cx
                    .background_spawn(async move {
                        reader::load_page_bitmap_at(&doc, page, &root, &id, &file, scale)
                    })
                    .await;
                let Ok(image) = rendered else {
                    continue;
                };
                let _ = this.update(cx, |this, cx| {
                    this.with_reader(host.clone(), |this| {
                        // 待办已被别的档位顶掉（换页/换缩放）就别再套旧的。
                        if this.reader.reader_pending_highres.get(&page) != Some(&scale) {
                            return;
                        }
                        this.reader.reader_pending_highres.remove(&page);
                        if let Some(target) = this
                            .reader
                            .reader_pages
                            .iter_mut()
                            .find(|p| p.index == page)
                        {
                            target.image = image;
                            this.touch_page_images(cx);
                            cx.notify();
                        }
                    })
                });
            }
        }));
    }

    /// 视口顶部所在的页与页内比例。
    pub(in crate::app) fn reader_top_anchor(&self) -> (u32, f32) {
        let zoom = self.reader.reader_zoom;
        let offset = (-self.reader.reader_scroll.offset().y).max(px(0.)).as_f32();
        page_for_offset(&self.reader.reader_metrics, offset, zoom)
    }

    pub(in crate::app) fn turn_page(&mut self, delta: i64, cx: &mut Context<Self>) {
        let Some(pages) = self.reader.active_row(&self.materials).map(|m| m.pages) else {
            return;
        };
        if pages == 0 {
            return;
        }
        // 以「上一次请求的目标」为基准：连击时不至于每一击都从旧可见页算起。
        let next = stepped_page(
            self.reader.requested_page.unwrap_or(self.reader.page_index),
            delta,
            pages,
        );
        self.jump_to_page(next, cx);
        self.persist_ui(cx);
    }

    /// 阅读缩放。重新渲染当前页窗口，范围 100%–250%。
    pub(in crate::app) fn set_reader_zoom(&mut self, delta: f32, cx: &mut Context<Self>) {
        let next = (self.reader.reader_zoom + delta).clamp(1.0, 2.5);
        if (next - self.reader.reader_zoom).abs() < 0.001 {
            return;
        }
        // 缩放前记住视口顶部落在哪一页、页内多少比例，加载完成后恢复。
        if self.reader.active_material_id().is_some() && !self.reader.reader_metrics.is_empty() {
            self.reader.pending_zoom_anchor = Some(self.reader_top_anchor());
        }
        self.reader.reader_zoom = next;
        self.status = format!("缩放 {:.0}%", next * 100.0);
        self.load_current_page(cx);
    }

    /// 记下「现在露出来的是哪几页」，并在需要时补齐加载。
    ///
    /// 调用点只有一个：`material_view` 算完可视范围、构建列表**之前**（`view.rs:134`）。
    /// 那里拿到的是滚动偏移 + 视口高度算出来的真范围；不再从绘制回调里拿——
    /// 那个位置会收到 `measure_item` 的单元素区间 `0..1`，写进去的页码与加载范围都是假的。
    ///
    /// 这里不 notify：写 `page_index` 本身不需要重绘（下一帧工具栏自然会读到新值），
    /// 而一旦在绘制路径上 notify，就是一帧排下一帧——阅读器将永远不收敛。
    /// 进度落盘交给 `on_scroll` 的 700ms 防抖（`schedule_progress_write`）与翻页/跳转。
    pub(in crate::app) fn sync_visible_pages(
        &mut self,
        first: usize,
        last: usize,
        cx: &mut Context<Self>,
    ) {
        let total = self.reader.reader_metrics.len();
        if total == 0 || first >= total {
            return;
        }
        let last = last.min(total - 1);
        // 「现在第几页」= **视口顶上的那一页**，不是可视范围的中点。
        //
        // 取中点时，只要上一页还露着 1px（跳页后夹取的偏移差一个像素就会这样），
        // 中点就落到上一页上：跳到第 7 页、页码显示 6。而且它和
        // `reader_top_anchor()`（进度、恢复位置都用它）不是同一个口径，
        // 两套口径必然对不上。这里统一成「顶页」。
        self.reader.page_index = first as u32;

        let lo = (first as u32).saturating_sub(1);
        let hi = ((last as u32) + 1).min((total - 1) as u32);
        let covered = self
            .reader
            .reader_pages
            .iter()
            .filter(|p| p.index >= lo && p.index <= hi)
            .count()
            == (hi - lo + 1) as usize;
        // 有加载在飞行时不要用「补齐可见范围」去顶掉它：
        // 那个加载可能正是用户刚点的跳转（带 scroll_to）。
        if !covered
            && !self.reader.page_loading
            && self.reader.reader_loading_range != Some((lo, hi))
        {
            self.load_page_range(lo, hi, false, None, cx);
        }
        self.touch_page_images(cx);
    }

    /// 登记手里这几页的位图句柄，并把离当前页太远的纹理还给 GPU。
    ///
    /// 交图走的是 `ImageSource::Render`，不经 GPUI 的资产系统：sprite atlas 里
    /// 那一格只由 `Window::drop_image` 移除，`remove_asset` 对 `Render` 是空实现
    /// （`gpui-pre` `elements/img.rs:578`）。所以这本账单得自己结：不调
    /// `drop_image`，一本 500 页的书就是 500 × 4.5MB 的显卡内存，永不回收。
    pub(in crate::app) fn touch_page_images(&mut self, cx: &mut Context<Self>) {
        for page in &self.reader.reader_pages {
            self.reader
                .reader_page_images
                .insert(page.index, page.image.clone());
        }
        let current = self.reader.page_index;
        let held: Vec<u32> = self.reader.reader_page_images.keys().copied().collect();
        for page in pages_to_release(&held, current) {
            if let Some(image) = self.reader.reader_page_images.remove(&page) {
                cx.drop_image(image, None);
            }
        }
    }

    /// 记下读到哪儿。写库，不写界面偏好：两个窗口同时开也不会互相覆盖。
    ///
    /// 只在值真的变了才写（翻页会频繁触发）；失败静默——进度不是关键路径，
    /// 不能因为它弹错。
    pub(in crate::app) fn record_progress(&mut self, cx: &mut Context<Self>) {
        if self.reader.active_row(&self.materials).is_none() {
            return;
        }
        let (anchor_page, fraction) = if self.reader.reader_metrics.is_empty() {
            (self.reader.page_index, 0.0)
        } else {
            self.reader_top_anchor()
        };
        self.record_progress_at(anchor_page, fraction, cx);
    }

    /// 按**给定的**页码落进度。
    ///
    /// 两个调用者：`record_progress`（从滚动偏移读，滚动静止后）与跳转完成分支
    /// （偏移还没夹好，只能用目标页）。分开是因为「页码从哪来」必须由调用点决定——
    /// 拼成一个入口，跳转就会把跳转前的位置写进库。
    pub(in crate::app) fn record_progress_at(
        &mut self,
        anchor_page: u32,
        fraction: f32,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self
            .reader
            .active_row(&self.materials)
            .map(|m| m.material.id.clone())
        else {
            return;
        };
        let scale = self.reader.reader_zoom;
        if self.reader.progress_last.get(&id).copied() == Some((anchor_page, fraction, scale)) {
            return;
        }
        self.reader
            .progress_last
            .insert(id.clone(), (anchor_page, fraction, scale));
        self.reader
            .reading_positions
            .insert(id.clone(), anchor_page);
        if let Err(e) = self
            .material
            .set_progress(&id, anchor_page, scale, fraction)
        {
            eprintln!("[pkos] 写阅读进度失败: {e}");
        }
        // 页签页码跟着走：切回来时用的是同一个数。
        let active = self.active_tab;
        if let Some(tab) = self.tabs.get_mut(active) {
            if matches!(tab.kind, TabKind::Material { .. }) {
                tab.page_index = anchor_page;
            }
        }
        let _ = cx;
    }
}

/// 阶段一的产物：元数据 + **已经能看的页** + 还缺哪几页。
///
/// 「已经能看」= 已经在手里（同材料同缩放的 `reader_pages`）或磁盘缓存命中。
/// 缺的那几页交给 [`PageSource::render_one`] 一页一页渲染。
struct StagedPages {
    sections: Vec<ueberneon_storage::store::DocumentSection>,
    outline: Vec<OutlineEntry>,
    metrics: Vec<(f32, f32)>,
    ready: Vec<reader::RenderedPage>,
    source: Option<PageSource>,
    error: Option<String>,
}

impl StagedPages {
    /// 连原件都拿不到：元数据全空，只带一条错误。
    fn failure(message: impl Into<String>) -> Self {
        Self {
            sections: Vec::new(),
            outline: Vec::new(),
            metrics: Vec::new(),
            ready: Vec::new(),
            source: None,
            error: Some(message.into()),
        }
    }
}

/// 渲染一页需要的一切。`Clone` 便宜（`Arc` + 几个小字段），
/// 阶段二每页克隆一份丢进 `background_spawn`。
#[derive(Clone)]
struct PageSource {
    doc: Arc<ueberneon_pdf::PdfDocument>,
    file: std::path::PathBuf,
    workspace_root: String,
    material_id: String,
    zoom: f32,
    /// 只有这一页才跑扫描页 OCR：相邻页等成为当前页再处理。
    focus_page: u32,
    missing: Vec<u32>,
    service: Arc<MaterialService>,
}

/// 补渲高清档需要的一切：与 `PageSource` 里那几项同源，只是活得更久一点
/// （要活到 200ms 定时器到点之后）。
#[derive(Clone)]
pub(in crate::app) struct HighResJob {
    doc: Arc<ueberneon_pdf::PdfDocument>,
    workspace_root: String,
    material_id: String,
    file: std::path::PathBuf,
}

impl PageSource {
    /// 要上屏的一页：冷页先给低清档，高清记成待办（停手后补）。
    fn render_one(&self, index: u32) -> Result<reader::StagedPage, String> {
        reader::load_page_staged(
            &self.doc,
            index,
            self.zoom,
            &self.workspace_root,
            &self.material_id,
            &self.file,
        )
    }

    /// 预热：**只写高清**。
    ///
    /// 预热的目的就是「滚过去时立刻是最终画质」。走两段式的话预热会把低清档
    /// 写进缓存，滚过去照样得再等 200ms，等于白预热。
    fn prewarm_one(&self, index: u32) -> Result<(), String> {
        reader::load_page(
            &self.doc,
            index,
            self.zoom,
            &self.workspace_root,
            &self.material_id,
            &self.file,
        )
        .map(|_| ())
    }

    /// 扫描页 OCR：**不挡任何页上屏**，只在页都渲染完之后补一次。
    ///
    /// 两件事分开做，各自失败都不影响页面本身：
    ///   1. 字符盒（渲染侧）：页面缓存优先，取不到就没有选区；
    ///   2. 文本（内容侧）：交给 page_text 走 OCR 并回填页块。
    ///
    /// 返回字符盒；需要合并进 `reader_pages` 的游标由调用方做
    /// （那里才知道代号有没有变）。以前这段挡在「整批页面返回」之前，
    /// 扫描页一慢，整批页都不出现。
    fn ocr_focus_page(
        &self,
        index: u32,
        image: &Arc<gpui_kit::RenderImage>,
        _width: f32,
        _height: f32,
    ) -> Option<Arc<ueberneon_pdf::layout::Layout>> {
        let (pw_pt, ph_pt) = self.doc.page_size(index).unwrap_or((612.0, 792.0));
        let size = image.size(0);
        let layout = reader::ocr_page_layout(
            &self.workspace_root,
            &self.material_id,
            &self.file,
            index + 1,
            reader::Raster {
                width: size.width.0.max(0) as u32,
                height: size.height.0.max(0) as u32,
                bgra: image.as_bytes(0).unwrap_or(&[]),
            },
            pw_pt,
            ph_pt,
        );
        if let Err(e) = self
            .service
            .page_text_with_doc(&self.material_id, index + 1, &self.doc)
        {
            eprintln!("[pkos] 扫描页文本获取失败（第 {} 页）: {e}", index + 1);
        }
        layout
    }
}

/// 章节树的层级（0 起）：沿 `parent_id` 往上走。
///
/// 大纲要靠它判断「这一条有没有子节点」，进而决定要不要画展开箭头。
/// 环或悬空 parent 都夹住（`guard`），坏数据不能让这里死循环。
fn section_levels(sections: &[ueberneon_storage::store::DocumentSection]) -> Vec<u32> {
    use std::collections::HashMap;
    let parent: HashMap<&str, Option<&str>> = sections
        .iter()
        .map(|section| (section.id.as_str(), section.parent_id.as_deref()))
        .collect();
    sections
        .iter()
        .map(|section| {
            let mut level = 0u32;
            let mut cursor = section.parent_id.as_deref();
            let mut guard = 0usize;
            while let Some(id) = cursor {
                level += 1;
                guard += 1;
                if guard > sections.len() {
                    break;
                }
                cursor = parent.get(id).copied().flatten();
            }
            level
        })
        .collect()
}
