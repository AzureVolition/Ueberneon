//! 材料库页：分组树、封面墙、封面生成与材料列表。
//!
//! 子模块能访问 `WorkspaceView` 的私有字段（可见性范围是定义模块及其后代），
//! 所以这里只换文件、不换数据归属。

use super::*;

/// 材料库卡片的宽度。测试量标题是否被卡片兜住时也用它——别在测试里手抄一个 104。
pub(in crate::app) const LIBRARY_CARD_W: f32 = 104.0;

impl WorkspaceView {
    pub(in crate::app) fn original_for_open(&self, id: &str) -> anyhow::Result<std::path::PathBuf> {
        let path = self
            .material
            .original_file(id)?
            .ok_or_else(|| anyhow::anyhow!("这份材料没有原件记录"))?;
        anyhow::ensure!(path.is_file(), "找不到原件 {}", path.display());
        Ok(path)
    }

    pub(in crate::app) fn open_original(&mut self, id: &str, cx: &mut Context<Self>) {
        let path = match self.original_for_open(id) {
            Ok(path) => path,
            Err(e) => {
                self.status = e.to_string();
                cx.notify();
                return;
            }
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    #[cfg(target_os = "macos")]
                    let program = "open";
                    #[cfg(target_os = "windows")]
                    let program = "explorer.exe";
                    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
                    let program = "xdg-open";
                    std::process::Command::new(program).arg(path).output()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.status = match result {
                    Ok(res) if res.status.success() => "已请求系统打开原件".to_owned(),
                    Ok(res) => format!(
                        "打开原件失败 {}",
                        String::from_utf8_lossy(&res.stderr).trim()
                    ),
                    Err(err) => format!("打开原件失败 {err}"),
                };
                cx.notify();
            });
        })
        .detach();
    }

    /// 把材料库快照推给所有阅读面板（窗口的 + 每个对话的）。
    ///
    /// 阅读核心不持有材料库；它只需要回答"这本还在库里吗 / 几页"。
    /// 刷新点只有材料库重载这一处，所以没有第二份真相。
    pub(in crate::app) fn sync_reader_library(&mut self, cx: &mut Context<Self>) {
        let library: std::collections::HashMap<String, u32> = self
            .materials
            .iter()
            .map(|row| (row.material.id.clone(), row.pages))
            .collect();
        let panes: Vec<Entity<crate::app::reader_pane::ReaderPane>> =
            std::iter::once(self.reader_pane.clone())
                .chain(self.chat_tabs.values().map(|chat| chat.reader_pane.clone()))
                .collect();
        for pane in panes {
            let library = library.clone();
            pane.update(cx, |pane, _| pane.set_library(library));
        }
    }

    pub(in crate::app) fn reload_materials(&mut self, cx: &mut Context<Self>) {
        match self.material.list() {
            Ok(items) => {
                self.materials = items
                    .into_iter()
                    .map(|(material, pages, blocks)| MaterialRow {
                        material,
                        pages,
                        blocks,
                    })
                    .collect();
                // 这里**不**替人挑一份。「库里排第一」不是「你打开了它」：
                // 早先这里无条件 `current_material = Some(0)`，于是对话页、
                // 候选页、材料页都在说一份用户从来没打开过的材料。
                // 选中只发生在两处：用户点了一份材料，或者刚导入了新书。
            }
            Err(e) => self.status = format!("加载材料失败: {e}"),
        }
        // 阅读进度以**库**为权威：每次重载都从库里刷一次快照。
        //
        // `reading_positions` 以前是「谁写谁更新」的内存副本，而每个窗口各持一份——
        // 阅读窗口写进库的进度，主窗口那份永远看不见（「从库页打开退回旧页」就是这么来的）。
        // 现在它只是一份**只读快照**，刷新时机固定在 `reload_materials`。
        if let Ok(progress) = self.material.all_progress() {
            let positions: std::collections::HashMap<String, u32> = progress
                .into_iter()
                .map(|p| (p.material_id, p.page_index))
                .collect();
            // 面板持有那份快照；宿主只把新值推给它。
            let mut pane = self.reader_pane.as_mut(cx);
            pane.state.reading_positions = positions;
        }
        // 面板不持有材料库：把「库里有哪些书」这份快照推给它（空态提示、
        // 进度落库的前置判断、翻页页数都靠它）。
        self.sync_reader_library(cx);
        // 缺封面的材料在这里排队补（后台渲染，不挡界面）。
        self.ensure_covers(cx);
        cx.notify();
    }

    /// 重新读分组树与「材料→分组」关系。
    ///
    /// 过滤条件指向的分组可能已经被删掉（或它的父被删），指向不存在的分组会让
    /// 材料列表永远空着——所以这里顺手把悬空的过滤退回「全部」。
    pub(in crate::app) fn reload_material_folders(&mut self, cx: &mut Context<Self>) {
        match (self.material.folders(), self.material.folder_items()) {
            (Ok(folders), Ok(items)) => {
                self.material_folders = folders;
                self.material_folder_items = items;
                if let MaterialFilter::Folder(id) = &self.material_filter {
                    if !self.material_folders.iter().any(|f| &f.id == id) {
                        self.material_filter = MaterialFilter::All;
                    }
                }
                if let Some(pending) = &self.folder_pending_delete {
                    if !self.material_folders.iter().any(|f| &f.id == pending) {
                        self.folder_pending_delete = None;
                    }
                }
            }
            (Err(e), _) | (_, Err(e)) => self.status = format!("加载分组失败: {e}"),
        }
        cx.notify();
    }

    /// 输入框里那一个动作：正在改名就改名，否则新建（新建在选中的分组下面）。
    pub(in crate::app) fn submit_folder_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self.folder_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            self.status = "分组名不能为空".into();
            cx.notify();
            return;
        }
        let result = match self.folder_renaming.clone() {
            Some(id) => self.material.rename_folder(&id, &name),
            None => {
                let parent = match &self.material_filter {
                    MaterialFilter::Folder(id) => Some(id.clone()),
                    _ => None,
                };
                self.material
                    .create_folder(parent.as_deref(), &name)
                    .map(|_| ())
            }
        };
        match result {
            Ok(()) => {
                self.status = match &self.folder_renaming {
                    Some(_) => format!("已改名为「{name}」"),
                    None => format!("已新建分组「{name}」"),
                };
                self.folder_renaming = None;
                self.folder_input
                    .update(cx, |state, cx| state.set_value("", window, cx));
                self.reload_material_folders(cx);
            }
            Err(e) => self.status = format!("分组操作失败: {e}"),
        }
        cx.notify();
    }

    pub(in crate::app) fn start_folder_rename(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.material_folders.iter().find(|f| f.id == id) else {
            return;
        };
        let name = folder.name.clone();
        self.folder_renaming = Some(id.to_string());
        // 输入框里先放原名：改名是一次编辑，不是重新打字。
        self.folder_input
            .update(cx, |state, cx| state.set_value(&name, window, cx));
        self.folder_pending_delete = None;
        cx.notify();
    }

    pub(in crate::app) fn cancel_folder_edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.folder_renaming = None;
        self.folder_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        cx.notify();
    }

    /// 删除分组要按两次：子分组会跟着没，材料只是退回未分组。
    ///
    /// 第一步不删，只把按钮变成「确认删除」并说清后果；第二次才真的删。
    pub(in crate::app) fn delete_folder_step(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.folder_pending_delete.as_deref() != Some(id) {
            let children = self
                .material_folders
                .iter()
                .filter(|f| f.parent_id.as_deref() == Some(id))
                .count();
            let placed = self
                .material_folder_items
                .values()
                .filter(|v| v.is_some())
                .count();
            self.folder_pending_delete = Some(id.to_string());
            self.status = if children > 0 {
                format!(
                    "这个分组下有 {children} 个子分组；再点一次确认删除（{placed} 份材料会回到未分组，原件不动）"
                )
            } else {
                format!("再点一次确认删除（材料会回到未分组，原件不动）")
            };
            cx.notify();
            return;
        }
        match self.material.delete_folder(id) {
            Ok(()) => {
                self.status = "已删除分组；材料回到未分组，原件没动".into();
                if self.material_filter == MaterialFilter::Folder(id.to_string()) {
                    self.material_filter = MaterialFilter::All;
                }
                self.folder_pending_delete = None;
                self.reload_material_folders(cx);
            }
            Err(e) => {
                self.folder_pending_delete = None;
                self.status = format!("删除分组失败: {e}");
            }
        }
        cx.notify();
    }

    /// 把材料放进分组（`None` = 退回未分组）。
    pub(in crate::app) fn file_material(
        &mut self,
        material_id: &str,
        folder: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        match self.material.file_material(material_id, folder) {
            Ok(()) => {
                let name = folder
                    .and_then(|id| self.material_folders.iter().find(|f| f.id == id))
                    .map(|f| f.name.clone());
                self.status = match name {
                    Some(name) => format!("已放进「{name}」"),
                    None => "已移出分组".into(),
                };
                self.reload_material_folders(cx);
            }
            Err(e) => self.status = format!("移动失败: {e}"),
        }
        cx.notify();
    }

    pub(in crate::app) fn toggle_folder_collapsed(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.collapsed_folders.remove(id) {
            self.collapsed_folders.insert(id.to_string());
        }
        cx.notify();
    }

    /// 打开「新建分组」的输入行（分组标题栏那一行按钮也走这里）。
    pub(in crate::app) fn start_new_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.folder_renaming = None;
        self.folder_input_open = true;
        self.folder_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        cx.notify();
    }

    /// 当前过滤条件下有几份材料（标题栏用）。
    pub(in crate::app) fn visible_material_count(&self) -> usize {
        self.materials
            .iter()
            .filter(|row| {
                material_passes_filter(
                    &self.material_filter,
                    &row.material.id,
                    &self.material_folders,
                    &self.material_folder_items,
                )
            })
            .count()
    }

    /// 封面墙：库页的主区域。单击选中看详情，双击进阅读窗口。
    pub(in crate::app) fn library_grid(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        // 阅读进度那一列来自面板的只读快照（库是权威，快照每次 reload 刷新）。
        let reader_positions = self.reader_pane.read(cx).state.reading_positions.clone();
        let cards: Vec<(usize, String, String, u32, i64, Option<CoverThumb>, u32)> = self
            .materials
            .iter()
            .enumerate()
            .filter(|(_, row)| {
                material_passes_filter(
                    &self.material_filter,
                    &row.material.id,
                    &self.material_folders,
                    &self.material_folder_items,
                )
            })
            .map(|(ix, row)| {
                let cover = self.covers.get(&row.material.id).cloned().flatten();
                let read_to = reader_positions.get(&row.material.id).copied().unwrap_or(0);
                (
                    ix,
                    row.material.id.clone(),
                    row.material.title.clone(),
                    row.pages,
                    row.blocks,
                    cover,
                    read_to,
                )
            })
            .collect();
        let empty = cards.is_empty();

        let mut grid = h_flex()
            .id("library-grid")
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .items_start()
            .content_start()
            .flex_wrap()
            .gap_3()
            .p_3()
            .overflow_y_scroll();

        for (ix, material_id, title, pages, blocks, cover, read_to) in cards {
            let selected = self.current_material == Some(ix);
            let card_w = LIBRARY_CARD_W;
            let cover_h = cover
                .as_ref()
                .map(|c| (card_w * c.height_for_width).clamp(104.0, 168.0))
                .unwrap_or(140.0);
            let progress = if pages > 0 && read_to > 0 {
                format!("读到 {}/{} 页", (read_to + 1).min(pages), pages)
            } else if pages > 0 {
                format!("{pages} 页 · {blocks} 块")
            } else {
                format!("{blocks} 段")
            };
            grid = grid.child(
                v_flex()
                    .id(("card", ix))
                    .w(px(card_w))
                    .gap_1()
                    .cursor_pointer()
                    .on_drag(MaterialDrag(material_id.clone()), move |drag, _, _, cx| {
                        cx.stop_propagation();
                        cx.new(|_| MaterialDragPreview(drag.0.clone()))
                    })
                    .on_click(
                        cx.listener(move |this, event: &gpui::ClickEvent, _window, cx| {
                            // 单击 = 选中看详情；双击 = 进阅读窗口。
                            this.current_material = Some(ix);
                            if event.click_count() >= 2 {
                                this.open_in_reader_window(&material_id, None, cx);
                            }
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .relative()
                            .w(px(card_w))
                            .h(px(cover_h))
                            .rounded(px(3.))
                            .overflow_hidden()
                            .border_1()
                            .border_color(if selected { theme.accent } else { theme.border })
                            .bg(theme.muted)
                            .children(cover.map(|c| {
                                img(c.image).w(px(card_w)).h(px(cover_h)).into_any_element()
                            }))
                            // 选中 = **整块被填住 + 一圈描边**（规格 §5 规则 2）。
                            // 只把 1px 描边换成星光蓝，在白色封面上几乎看不见
                            // （用户 2026-12-08：「选中的对于白色封面的书不太明显」）。
                            // 所以补一层半透明星光罩 + 2px 描边，深浅封面都读得出。
                            .when(selected, |this| {
                                this.child(
                                    div()
                                        .absolute()
                                        .inset_0()
                                        .bg(theme.accent.opacity(0.16))
                                        .border_2()
                                        .border_color(theme.accent),
                                )
                            }),
                    )
                    .child(
                        // 卡片宽固定（`card_w`）：标题单行省略，长书名不换行、不撑破卡片。
                        // 完整标题挂在悬停上——与页签标题同一种做法（`shell/tabs.rs::tab_title`）。
                        crate::app::theme::ellipsis_line()
                            .id(("card-title", ix))
                            .debug_selector(move || format!("library-card-title-{ix}"))
                            .w_full()
                            .text_xs()
                            .tooltip(crate::app::theme::title_tooltip(title.clone()))
                            .child(title),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(progress),
                    ),
            );
        }

        if empty {
            grid = grid.child(
                div()
                    .p_4()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(if self.materials.is_empty() {
                        "还没有材料。左上角「选择文件…」导入一份 PDF。"
                    } else {
                        "这个分组里还没有材料。把材料拖到左侧分组上。"
                    }),
            );
        }
        grid
    }

    pub(in crate::app) fn materials_pane(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let tree_rows = folder_rows(
            &self.material_folders,
            &self.material_folder_items,
            &self.collapsed_folders,
        );
        let unfiled = self
            .materials
            .iter()
            .filter(|row| {
                self.material_folder_items
                    .get(&row.material.id)
                    .and_then(|f| f.clone())
                    .is_none()
            })
            .count();
        let mut tree = v_flex()
            .px_2()
            .py_1()
            .gap_0p5()
            .border_b_1()
            .border_color(theme.border);
        tree = tree.child(
            h_flex()
                .justify_between()
                .px_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("分组"),
                )
                .child(
                    Button::new("new-folder")
                        .xsmall()
                        .outline()
                        .label("+ 分组")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.start_new_folder(window, cx);
                        })),
                ),
        );

        // 新建 / 改名共用一行输入：位置固定在分组标题下，不跟着行跑。
        if self.folder_input_open || self.folder_renaming.is_some() {
            let renaming = self.folder_renaming.is_some();
            tree = tree.child(
                h_flex()
                    .gap_1()
                    .px_1()
                    .child(div().flex_1().child(Input::new(&self.folder_input).small()))
                    .child(
                        Button::new("folder-submit")
                            .xsmall()
                            .label(if renaming { "改名" } else { "新建" })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.submit_folder_input(window, cx);
                                this.folder_input_open = false;
                            })),
                    )
                    .child(
                        Button::new("folder-cancel")
                            .xsmall()
                            .outline()
                            .label("取消")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.cancel_folder_edit(window, cx);
                                this.folder_input_open = false;
                            })),
                    ),
            );
        }

        let all_active = self.material_filter == MaterialFilter::All;
        tree = tree.child(
            h_flex()
                .id("folder-all")
                .w_full()
                .px_2()
                .py_1()
                .rounded(px(4.))
                .text_sm()
                .cursor_pointer()
                .when(all_active, |this| this.bg(theme.muted))
                .hover(|this| this.bg(theme.surface_hover()))
                .child(div().flex_1().child("全部材料"))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(self.materials.len().to_string()),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.material_filter = MaterialFilter::All;
                    cx.notify();
                })),
        );

        for (row_ix, row) in tree_rows.iter().enumerate() {
            let active = self.material_filter == MaterialFilter::Folder(row.id.clone());
            let collapsed = self.collapsed_folders.contains(&row.id);
            let pending_delete = self.folder_pending_delete.as_deref() == Some(row.id.as_str());
            let drop_id = row.id.clone();
            let filter_id = row.id.clone();
            let rename_id = row.id.clone();
            let delete_id = row.id.clone();
            let toggle_id = row.id.clone();
            let has_children = row.has_children;
            let depth = row.depth;
            let total = row.total;
            let direct = row.direct;
            tree = tree.child(
                h_flex()
                    .id(("folder", row_ix))
                    .w_full()
                    .px_2()
                    .py_1()
                    .gap_1()
                    .rounded(px(4.))
                    .text_sm()
                    .cursor_pointer()
                    .when(active, |this| this.bg(theme.muted))
                    .hover(|this| this.bg(theme.surface_hover()))
                    .on_drop(cx.listener(move |this, drag: &MaterialDrag, _, cx| {
                        this.file_material(&drag.0, Some(&drop_id), cx);
                    }))
                    .child({
                        // 叶子节点没有折叠可点：给个空位占住缩进，点击不出错也不变形。
                        let caret = div()
                            .id(("folder-caret", row_ix))
                            .w(px(12.))
                            .text_xs()
                            .text_color(theme.text_muted())
                            .child(if !has_children {
                                " "
                            } else if collapsed {
                                "▸"
                            } else {
                                "▾"
                            });
                        if has_children {
                            caret.on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_folder_collapsed(&toggle_id, cx);
                            }))
                        } else {
                            caret
                        }
                    })
                    .child(
                        div()
                            .id(("folder-name", row_ix))
                            .ml(px(depth as f32 * 10.))
                            .flex_1()
                            .child(row.name.clone())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.material_filter = MaterialFilter::Folder(filter_id.clone());
                                cx.notify();
                            })),
                    )
                    .child(div().text_xs().text_color(theme.text_muted()).child(
                        if total == direct {
                            total.to_string()
                        } else {
                            format!("{direct}/{total}")
                        },
                    ))
                    .child(
                        div()
                            .id(("folder-rename", row_ix))
                            .px_1()
                            .text_xs()
                            .text_color(theme.text_muted())
                            .hover(|this| this.text_color(theme.foreground))
                            .child("✎")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.start_folder_rename(&rename_id, window, cx);
                            })),
                    )
                    .child(
                        div()
                            .id(("folder-delete", row_ix))
                            .px_1()
                            .text_xs()
                            .text_color(if pending_delete {
                                theme.danger
                            } else {
                                theme.text_muted()
                            })
                            .hover(|this| this.text_color(theme.danger))
                            .child(if pending_delete { "确认删除" } else { "×" })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.delete_folder_step(&delete_id, cx);
                            })),
                    ),
            );
        }

        let unfiled_active = self.material_filter == MaterialFilter::Unfiled;
        tree = tree.child(
            h_flex()
                .id("folder-unfiled")
                .w_full()
                .px_2()
                .py_1()
                .rounded(px(4.))
                .text_sm()
                .cursor_pointer()
                .when(unfiled_active, |this| this.bg(theme.muted))
                .hover(|this| this.bg(theme.surface_hover()))
                .on_drop(cx.listener(|this, drag: &MaterialDrag, _, cx| {
                    this.file_material(&drag.0, None, cx);
                }))
                .child(div().flex_1().child("未分组"))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(unfiled.to_string()),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.material_filter = MaterialFilter::Unfiled;
                    cx.notify();
                })),
        );

        v_flex()
            .size_full()
            .bg(theme.sidebar)
            .border_r_1()
            .border_t_1()
            .border_color(theme.border)
            .child(
                v_flex()
                    .p_2()
                    .gap_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        h_flex()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(format!("MATERIALS · {}", self.materials.len())),
                            )
                            .child(Button::new("pick-pdf").small().label("选择文件…").on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.pick_and_import(cx);
                                }),
                            )),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .child(div().flex_1().child(Input::new(&self.import_path).small()))
                            .child(Button::new("import-pdf").small().label("导入").on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.import_from_field(window, cx);
                                }),
                            )),
                    ),
            )
            .child(tree)
    }

    /// 让库里的封面都就位：能读缓存就读，缺的排进后台补。
    ///
    /// 封面是「第 1 页的缩略图」，属于派生的派生：它缺席只影响好不好找，
    /// 不影响材料能不能读。所以失败一律吞掉，只记在 `cover_failed` 里不重试。
    pub(in crate::app) fn ensure_covers(&mut self, cx: &mut Context<Self>) {
        let mut jobs: Vec<(String, String, PathBuf)> = Vec::new();
        for row in &self.materials {
            let id = row.material.id.clone();
            if self.covers.contains_key(&id) || self.cover_failed.contains(&id) {
                continue;
            }
            let Some(source) = self.material.original_file(&id).ok().flatten() else {
                self.cover_failed.insert(id);
                continue;
            };
            if let Some(png) = reader::load_cover(&self.workspace_root, &id, &source) {
                self.covers.insert(id.clone(), cover_thumb(&png));
                continue;
            }
            // 网页快照没有「页」，也就没有封面。
            // 只有"有页"的材料才有第 1 页可当封面；读法与正文共用同一个收口点。
            if self.material.viewer_kind(&row.material.material_type)
                != Some(ueberneon_material::ViewerKind::Paged)
            {
                self.cover_failed.insert(id);
                continue;
            }
            if !self.cover_jobs.insert(id.clone()) {
                continue;
            }
            jobs.push((id, self.workspace_root.clone(), source));
        }
        if jobs.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            for (id, root, source) in jobs {
                let (root2, source2, id2) = (root.clone(), source.clone(), id.clone());
                let wrote = cx
                    .background_spawn(async move { reader::generate_cover(&root, &id, &source) })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.cover_jobs.remove(&id2);
                    let thumb = if wrote {
                        reader::load_cover(&root2, &id2, &source2).and_then(|png| cover_thumb(&png))
                    } else {
                        None
                    };
                    match thumb {
                        Some(thumb) => {
                            this.covers.insert(id2.clone(), Some(thumb));
                        }
                        None => {
                            this.covers.insert(id2.clone(), None);
                            this.cover_failed.insert(id2.clone());
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

impl WorkspaceView {
    /// 从输入框里的网址抓一份网页快照并导入。
    ///
    /// 抓回来的原始 HTML 就是原件（`web_snapshot`），解析出的段落是派生——
    /// 和 PDF 一样，解析挂了也能用外部程序打开原件。
    pub(in crate::app) fn import_web_url(&mut self, cx: &mut Context<Self>) {
        let url = self.web_url.read(cx).value().trim().to_string();
        if url.is_empty() {
            self.status = "先填一个网址".into();
            cx.notify();
            return;
        }
        if self.importing {
            self.status = "上一份材料还在导入，请等一下".into();
            cx.notify();
            return;
        }
        self.importing = true;
        self.status = format!("正在抓取 {url} …");
        cx.notify();

        let service = self.material.clone();
        self.import_task = Some(cx.spawn(async move |this, cx| {
            let fetched = cx
                .background_spawn(async move {
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .map_err(|e| format!("创建运行时失败: {e}"))?;
                    runtime.block_on(ueberneon_providers::fetch_page(&url))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.importing = false;
                match fetched {
                    Ok((bytes, final_url)) => {
                        let title = final_url
                            .trim_start_matches("https://")
                            .trim_start_matches("http://")
                            .to_string();
                        match service.import_web_snapshot(&bytes, &final_url, Some(&title)) {
                            Ok(report) => {
                                this.status = report.summary();
                                this.reload_materials(cx);
                                this.reload_material_folders(cx);
                            }
                            Err(e) => this.record_failure("导入网页", e.to_string()),
                        }
                    }
                    Err(e) => this.record_failure("抓取网页", e),
                }
                cx.notify();
            });
        }));
    }
}
