# 能力对账

本表记录**现在能不能用**，不记录「我们做了哪些工作」。目标能力见
`docs/product/capabilities-spec.md`。

**空白 ≠ 不存在。** 本表只收 T1–T3 取证过程中拿到证据的条目；没被列出的能力不代表没有，
只代表还没人查过。

## 表格式契约

解析器（`apps/desktop/tests/capabilities_evidence.rs`）按**列名**读，不按列序：

| 列名 | 含义 |
|---|---|
| `工程条目` | 一行一个条目，不合并；页面只是分组标题 |
| `状态` | 5 个字面值之一，由下面两个二值问推导，不得自选 |
| `偏移` | 与规格的差：能做但不对的地方；`不存在` 的行填缺口说明 |
| `证据` | 反引号内的符号 / 路径 / 测试名，每个都必须真实存在 |
| `亲手验证` | 只有人能填：`YYYY-MM-DD` + 点了什么 + 看到什么；空着就是没人跑通过 |

### 状态词怎么推导

| 亲手跑通整条链路？ | 有偏移？ | 状态 |
|---|---|---|
| 是 | 否 | `可用` |
| 是 | 是 | `可用(偏移)` |
| 否 | 否 | `半通` |
| 否 | 是 | `偏移` |
| —— | —— | `不存在`（没有实现，或只有占位/假开关） |

`偏移` 的相容规则分三种（没有例外）：

- 状态是 `可用(偏移)` 或 `偏移` → `偏移` **必非空**
- 状态是 `可用` 或 `半通` → `偏移` **必空**
- 状态是 `不存在` → `偏移` 可空；非空时写的是**缺口说明**（与规格差在哪）

唯一 tiebreak：`偏移` 非空且无人跑通时，状态是 `偏移` 而不是 `半通`；`不存在` 不受这条 tiebreak
约束（它本来就不适用「跑通了吗」这一问）。

### 证据怎么写

只有四种形态算证据，其余内容写在正文里、不加反引号：
路径（`apps/.../x.rs`）、路径加符号（`x.rs::Sym`）、路径加符号组（`x.rs::{a,b}`）、测试名
（能在源码里 grep 到 `fn 名字` 且上方有 `#[test]`）。

> 本批 27 行里没有 `可用` 行，所以“可用必有留痕”与“留痕写了没跑通就降级”两组断言暂无数据可验；
> 它们的有效性靠四次反向验证保证（改错测试名、半通写成可用、留痕写没跑通却标可用、列数错位，
> 四次全部变红）。

## 概念尺度

| 工程条目 | 状态 | 偏移 | 证据 | 亲手验证 |
|---|---|---|---|---|
| Wiki 页型与项目内 ID 解析 | 半通 | | `crates/domain/src/wiki.rs::WikiKind`；`wiki_target_survives_move_and_is_project_local` | |
| Agent 分类型读写与 Wiki 链接校验 | 半通 | | `typed_wiki_tools_check_ids_and_do_not_publish`；`typed_wiki_rejects_cross_project_links_on_edit`；`wiki_prompt_stays_short_and_uses_stable_ids` | |
| 概念身份与别名收敛 | 半通 | | `crates/knowledge/src/lib.rs::SqliteKnowledgeService`；`ensure_concept_resolves_through_aliases`；`aliases_cannot_be_set_on_missing_concept` | |
| 知识页从编辑切回阅读，长短正文和空页提示有可用高度 | 半通 | | `knowledge_reading_has_a_viewport_after_editing_and_switching_pages` | |
| 概念状态二值（修改中 / 已保存） | 半通 | | `crates/domain/src/lib.rs::ConceptStatus`；`a_new_concept_starts_editing`；`saving_is_not_gated_by_evidence` | |
| 概念的依据 | 不存在 | 移除概念依据入口与统计，历史关联数据保留 | `crates/storage/src/store.rs::concept_evidence`、`a_concept_is_saved_without_evidence` | |
| 概念转正式的人工闸门 | 不存在 | 被有意删掉：概念只需普通保存（`docs/decisions/0009`） | `a_concept_is_saved_without_evidence` | |
| Wiki 正文读写（Markdown 是正文权威） | 半通 | | `crates/storage/src/markdown.rs::read_page`；`crates/storage/src/markdown.rs::write_page_atomic`；`atomic_write_replaces_content` | |
| 正文渲染（Markdown 加公式） | 半通 | | `apps/desktop/src/app/mod.rs::renderable_body`；`apps/desktop/src/app/mod.rs::WorkspaceView` | |
| 五项能力打分，空与 0 分开 | 半通 | | `crates/domain/src/lib.rs::AbilityScore`；`ability_score_null_and_range_are_distinct` | |
| 学习证据可挂材料原文 | 半通 | | `crates/domain/src/lib.rs::LearningEvidence`；`crates/learner/src/lib.rs::LearnerService` | |
| 概念检索（中文用 LIKE） | 半通 | | `crates/knowledge/src/lib.rs::search_concepts` | |
| 知识页关联预览与编辑副本分离 | 半通 | | `wiki_saved_copy_survives_draft_move_and_restart`；`sending_flushes_the_concept_edited_inside_the_conversation` | |
| 概念编辑、未保存提示与冲突保护（对话草稿按会话和页面暂存） | 半通 | | `apps/desktop/src/app/concept_text.rs`、`concept_metadata_survives_switching_both_editors_and_conflicts_block_send`、`a_concept_is_saved_without_evidence` | |
| 概念改名与归档 | 半通 | | `crates/knowledge/src/lib.rs::rename_concept`；`crates/storage/src/store.rs::move_page`；`renaming_a_concept_renames_the_file_and_keeps_the_identity`；`moving_a_page_renames_the_file_and_updates_the_path` | |
| 概念地址 = 磁盘路径，可改（= 移动文件） | 半通 | | `crates/storage/src/store.rs::create_page_in`；`crates/storage/src/store.rs::page_abs_path`；`a_title_becomes_a_readable_file_name`；`two_projects_can_each_have_the_same_relative_path`；`a_path_cannot_escape_the_project_root` | |
| 知识页两级：项目列表 → 项目内（项目 = 真实目录） | 半通 | | `crates/storage/src/store.rs::create_project`；`crates/knowledge/src/lib.rs::import_project`；`crates/knowledge/src/lib.rs::create_concept_in`；`the_project_cards_enter_their_project`；`creating_from_the_dialog_writes_into_the_chosen_folder`；`importing_a_folder_turns_markdown_into_concepts`；`projects_cannot_nest_inside_each_other`；`the_parent_of_a_project_cannot_become_a_project` | |
| 左栏分组树（分组可选、可折叠，在选中的分组下新建） | 可用 | | `apps/desktop/src/app/knowledge.rs::group_paths`；`apps/desktop/src/app/knowledge.rs::select_group`；`apps/desktop/src/app/knowledge.rs::toggle_group_collapsed`；`apps/desktop/src/app/pages/knowledge.rs::new_menu_overlay`；`the_plus_opens_a_menu_with_concept_and_group`；`selecting_a_group_does_not_open_a_concept`；`a_collapsed_group_hides_its_children`；`sibling_groups_at_the_same_depth_are_both_clickable`；`creating_a_group_twice_is_refused`；`creating_a_group_twice_reports_it_exists` |  2026-12-11 用户：同一层的第二个分组也能点中、顶部「新建落点」跟着变；建同名分组被拒绝；「ok了」|
| 项目目录被外部改动时库跟着对齐（实时监控） | 半通 | | `crates/storage/src/watch.rs::reconcile_project`；`crates/storage/src/watch.rs::ProjectWatch`；`a_file_dropped_into_the_project_becomes_a_page`；`an_external_rename_keeps_the_same_page`；`an_external_delete_marks_the_page_missing_and_keeps_the_link`；`the_watcher_picks_up_a_file_dropped_while_running` | |
| Wiki 正文版本号随保存递增 | 半通 | | `crates/storage/src/store.rs::save_page_body`；`crates/knowledge/src/lib.rs::KnowledgeService` | |
| 编辑草稿与崩溃恢复（vim 式 `.swp`） | 可用 | | `crates/storage/src/markdown.rs::write_swap`；`crates/storage/src/markdown.rs::read_swap`；`crates/storage/src/store.rs::page_swap`；`apps/desktop/src/app/knowledge.rs::schedule_swap`；`a_swap_lives_next_to_its_page_and_round_trips`；`editing_writes_a_swap_file_and_saving_removes_it`；`opening_a_page_with_a_swap_asks_before_using_it`；`writing_a_swap_file_does_not_trigger_reconcile` |  2026-12-11 用户：改字后项目目录里出现 `.swp`；点保存后 `.swp` 消失、项目里的 `.md` 内容变了；不改字再点保存版本号不动（`save_page` 只写盘一次）|

## 材料尺度

| 工程条目 | 状态 | 偏移 | 证据 | 亲手验证 |
|---|---|---|---|---|
| PDF 导入保留原件并抽出段落 | 半通 | | `crates/material/src/lib.rs::PdfParser`；`crates/material/src/lib.rs::page_text_and_lines`；`import_stores_original_and_extracts_page_blocks`；`every_non_blank_char_in_the_text_belongs_to_a_line` | |
| 行几何带字符区间（正文＝取文流、行＝坐标，两种顺序靠区间翻译） | 半通 | | `crates/material/src/lib.rs::LineBox`；`crates/material/src/lib.rs::map_span_to_lines`；`crates/pdf/src/lib.rs::PageChar`；`a_page_whose_stream_order_differs_from_its_visual_order_still_maps`；`a_footer_drawn_first_is_still_mapped_to_its_own_line`；`every_non_blank_char_in_the_text_belongs_to_a_line` | |
| 重新解析（从原件重跑派生层；OCR 页保留；老层补回区间） | 不存在 | 服务层仍能重跑（`MaterialService::reparse_with_progress`），但**界面没有入口**：2026-12-04 用户决定「两个窗口都不需要这个按钮」，阅读窗口与对话内阅读器的「重新解析」都已删除 | `crates/material/src/lib.rs::MaterialService`；`reparse_fills_the_line_ranges_back_in`；`reparse_keeps_ocr_text` | |
| 章节树与段落归属 | 半通 | | `outline_becomes_a_section_tree_and_blocks_are_assigned`；`pdf_outline_produces_nested_sections` | |
| 扫描件部分解析与按需 OCR | 半通 | | `scanned_pdf_imports_as_partial_and_says_ocr_is_needed`；`ocr_backfill_makes_a_scanned_page_searchable_and_citable`；`ocr_backfill_never_overwrites_a_text_layer` | |
| 页级检索与跳转（命中列表 / 目录条目） | 可用 | | `apps/desktop/src/app/reading/load.rs::jump_to_page`；`apps/desktop/src/app/reading/geometry.rs::page_for_offset`；`page_offset_roundtrip` | 2026-11-13 我点：命中列表一条 / 目录一条 → 页码停住、页面到位；连点下一页三下前进三页 |
| 非 PDF 材料（docx / epub / html / plain_text） | 偏移 | `HtmlParser` 能解析 html，但**没有导入入口**（导入只认 PDF，`mime_for` 直接拒绝非 PDF）；docx / epub / plain_text 连解析器都没有 | `crates/material/src/lib.rs::mime_for`；`crates/material/src/lib.rs::HtmlParser`；`non_pdf_is_refused_before_anything_is_written` | |
| 网页快照作为材料 | 可用 |  | `crates/material/src/lib.rs::HtmlParser`；`crates/material/src/lib.rs::import_web_snapshot`；`a_web_snapshot_becomes_a_material_with_paragraph_blocks`；`a_web_snapshot_is_read_as_paragraphs_not_as_pdf_pages` | 2026-12-01 我跑 scripts/dev-desktop.sh：分组新建/改名/拖材料、封面、双击进阅读窗口、右键操作栏、关掉重开页签与页码都在、网址导入 → 都可以 |
| 网页获取（搜索 provider + 老工具集里的 `WebSearch` / `WebFetch`） | 半通 | | `crates/providers/src/websearch/mod.rs::WebSearchProvider`；`crates/providers/src/websearch/wikipedia.rs::WikipediaSearch`；`crates/agent-loop/src/tools/web_search.rs::WebSearch`；`crates/agent-loop/src/tools/web_fetch.rs::WebFetch`；`apps/desktop/src/app/websearch.rs::WebConfig`；`apps/desktop/src/app/agent_loop.rs::ask`；`the_conversation_registers_read_tools_and_the_two_concept_writers` | |
| 阅读窗口（材料页签；主窗口不渲染正文） | 可用 |  | `apps/desktop/src/app/shell/reader.rs`；`apps/desktop/src/app/shell/mod.rs::open_in_reader_window`；`apps/desktop/src/app/shell/mod.rs::open_reader_tab`；`the_reader_window_is_a_singleton_with_material_tabs_only`；`reader_open_failure_allows_retry_and_drains_requests_in_order`；`the_main_window_library_does_not_grow_reader_tabs` | 2026-12-01 我跑 scripts/dev-desktop.sh：分组新建/改名/拖材料、封面、双击进阅读窗口、右键操作栏、关掉重开页签与页码都在、网址导入 → 都可以 |
| 阅读进度记忆（存库，重启后回到原处） | 可用 |  | `crates/storage/src/store.rs::set_material_progress`；`crates/storage/src/store.rs::adopt_legacy_positions`；`progress_survives_a_restart`；`never_read_material_has_no_progress_row`；`reading_position_lands_in_the_library_not_in_ui_prefs` | 2026-12-01 我跑 scripts/dev-desktop.sh：分组新建/改名/拖材料、封面、双击进阅读窗口、右键操作栏、关掉重开页签与页码都在、网址导入 → 都可以 |
| 项目与材料的侧栏选择器、历史、当前目录搜索与键盘操作 | 半通 | | apps/desktop/src/app/folder_picker.rs:548、apps/desktop/src/app/folder_picker.rs:657、apps/desktop/src/app/folder_picker.rs:451、`picker_sidebar_resizes_and_history_navigates_real_rows`、`picker_search_focus_disarms_the_previous_pdf_before_enter`、`picker_keyboard_filters_scrolls_and_restores_focus`、`picker_escape_cancels_name_then_filter_then_dialog`、`picker_ime_enter_is_not_folder_creation_and_current_directory_is_selectable`、apps/desktop/src/app/folder_picker.rs:991、`picker_confirm_keeps_blue_in_both_themes`、`picker_confirm_uses_local_colors_only_when_enabled`、`picker_icons_load`、`picker_history_commits_only_readable_paths_and_branches_after_back`、`picker_filter_clears_selection_and_uses_cached_pdf_size` | 待手验 |
| 材料库单一文件入口、共用选择器及命令面板网页导入 | 半通 | | apps/desktop/src/app/ui_tests.rs:5064、apps/desktop/src/app/ui_tests.rs:5113、apps/desktop/src/app/ui_tests.rs:5206、apps/desktop/src/app/ui_tests.rs:11042、`library_picker_opens_directly_and_imports_the_clicked_pdf`、`palette_imports_use_the_picker_or_web_form`、`material_picker_checks_files_without_project_root_restrictions`、`long_material_tree_scrolls_to_the_last_group` | 待手验 |
| 材料库封面区收放分组目录 | 半通 | | apps/desktop/src/app/ui_tests.rs:11018、`library_directory_toggle_stays_reachable_and_persists`、apps/desktop/src/app/ui_tests.rs:11095、`library_directory_opens_from_focus_with_either_preference` | 待手验 |
| 材料分组（材料库自建树，单父、可嵌套） | 可用 |  | `crates/storage/src/store.rs::list_material_folders`；`crates/storage/src/store.rs::set_material_folder`；`apps/desktop/src/app/mod.rs::folder_rows`；`material_moves_between_folders_and_back_to_unfiled`；`folders_and_filing_survive_a_restart`；`deleting_a_folder_needs_a_second_click_and_keeps_the_material` | 2026-12-01 我跑 scripts/dev-desktop.sh：分组新建/改名/拖材料、封面、双击进阅读窗口、右键操作栏、关掉重开页签与页码都在、网址导入 → 都可以 |
| 材料封面（第 1 页缩略图，导入时生成） | 可用 |  | `apps/desktop/src/reader.rs::generate_cover`；`apps/desktop/src/app/library.rs::ensure_covers`；`importing_a_pdf_writes_a_cover_right_away`；`materials_without_pages_get_no_cover_and_are_not_retried` | 2026-12-01 我跑 scripts/dev-desktop.sh：分组新建/改名/拖材料、封面、双击进阅读窗口、右键操作栏、关掉重开页签与页码都在、网址导入 → 都可以 |
| 阅读方式收口点（`MaterialViewer` 注册表） | 半通 | | `crates/material/src/lib.rs::MaterialViewer`；`crates/material/src/lib.rs::MaterialService`；`the_registry_decides_how_a_material_is_read`；`adding_a_viewer_is_a_registry_entry` | |
| 解析器选择收口点 | 不存在 | 材料服务直接持有 PDF 解析器的具体类型，没有按类型分派的一处；阅读侧已有 `MaterialViewer` 注册表（上一行），解析侧还没有 | `crates/material/src/lib.rs::MaterialService` | |
| 解析重建的判定（四元组，`parser_version` 必填） | 不存在 | `parser_version` 列存在但可空，且没有任何代码按它决定重建 | `crates/storage/src/store.rs::start_processing_run` | |
| 从材料详情用外部程序打开原件 | 半通 | | `apps/desktop/src/app/library.rs::open_original`、`original_opens_from_material_detail_without_a_rendered_page` | |
| PDF 页面位图渲染与缩放 | 半通 | | `crates/pdf/src/lib.rs::render_page_bgra`；`crates/pdf/src/lib.rs::render_page_png`；`bgra_matches_png_pixels`；`selecting_real_page_yields_text`；`apps/desktop/src/app/reading/geometry.rs::visible_pages`；`apps/desktop/src/app/reading/load.rs::sync_visible_pages`；`apps/desktop/src/reader.rs::load_cached_page`；`apps/desktop/src/reader.rs::load_page_staged`；`apps/desktop/src/app/reading/load.rs::touch_page_images`；`layout_pass_does_not_reset_the_reader`；`toggling_the_outline_keeps_the_page`；`a_fully_cached_load_clears_the_loading_flag`；`jumping_persists_the_target_page`；`a_cached_page_can_be_read_without_rendering`；`page_cache_roundtrips_bgra`；`crop_uses_raster_size_not_display_size`；`low_res_shows_before_high_res` | |
| 阅读纸文本重排（按页取 `document_blocks` 排成衬线正文） | 不存在 | 阅读器现在只画**页面位图**，原型 §8 的阅读纸是排版过的衬线正文（Noto Serif 17/34 + 公式块）。做它要处理公式 / 图 / 表格 / 分栏 / 跨页段落，并重做选区与页码映射——2026-12-08 决定单开一项（`docs/changes/2026-12-08-ui-redesign.md` D1） | 无 | |
| 跨页选区与复制 | 半通 | | `crates/pdf/src/layout.rs::Layer`；`crates/pdf/src/layout.rs::classify_layers`；`crates/pdf/src/layout.rs::Layout`；`apps/desktop/src/reader.rs::hit_test`；`apps/desktop/src/reader.rs::unit_span`；`apps/desktop/src/reader.rs::layer_of`；`apps/desktop/src/reader.rs::sentence_span`；`apps/desktop/src/reader.rs::paragraph_span`；`apps/desktop/src/reader.rs::continues_paragraph`；`apps/desktop/src/reader.rs::ColumnStats`；`apps/desktop/src/app/reading/geometry.rs::page_at`；`selection_highlight_stays_translucent`；`hit_test_lands_on_the_word_under_the_pointer`；`hit_test_on_punctuation_snaps_to_the_word_not_the_mark`；`hit_test_returns_none_on_blank_page_area`；`a_single_click_on_cjk_selects_one_character`；`a_double_click_selects_one_sentence`；`a_triple_click_selects_the_whole_paragraph`；`click_count_and_shift_choose_the_selection_grain`；`translation_does_not_push_the_page_down`；`a_smaller_line_goes_to_the_small_layer`；`a_page_of_captions_keeps_its_body_layer`；`font_size_reported_as_one_still_finds_the_small_layer`；`an_isolated_margin_line_is_furniture`；`a_chapter_title_above_the_body_stays_body`；`a_selection_skips_rows_of_other_layers`；`a_drag_into_the_footer_keeps_the_selection_where_it_was`；`a_shift_click_in_another_layer_keeps_the_selection`；`a_point_in_the_gap_maps_to_the_nearest_page`；`a_point_beside_a_page_keeps_x_outside`；`dragging_from_one_page_into_the_next_selects_across_pages`；`a_drag_beyond_one_page_stops_at_the_neighbour`；`a_double_click_at_the_page_bottom_reaches_the_next_page`；`a_triple_click_on_a_continued_paragraph_starts_on_the_previous_page`；`a_triple_click_at_the_page_bottom_reaches_the_next_page`；`a_column_without_paragraph_evidence_yields_the_whole_column`；`a_triple_click_on_a_page_without_paragraph_gaps_reaches_the_previous_page`；`a_triple_click_at_the_page_bottom_reaches_a_page_without_paragraph_gaps`；`a_section_heading_is_not_glued_to_the_previous_page`；`a_paragraph_that_ends_at_the_page_bottom_does_not_leak`；`a_colon_at_the_page_bottom_still_continues` | |
| 对话内阅读器（引用、发送、打开回答中的概念时留在同一会话） | 半通 | | `apps/desktop/src/app/chat.rs::chat_reader_view`、`apps/desktop/src/app/chat.rs::open_concept_in_chat_reader`、`ask_flushes_concept_edits_before_running`、`each_conversation_keeps_its_own_reader_tabs`、`a_quote_chip_shows_while_the_reader_is_collapsed` | |
| 引用到对话（右键引用 + 引用卡片在输入框里 + 随请求送出块区间） | 可用 | | `apps/desktop/src/app/chat_quotes.rs::quotes_as_sources`；`apps/desktop/src/app/chat.rs::quote_excerpt_into_chat`；`a_quote_carries_its_block_range`；`a_quote_chip_shows_while_the_reader_is_collapsed`；`the_selection_menu_renders_inside_the_conversation` | 2026-12-05 用户跑 scripts/dev-desktop.sh：`+` 挑书 → 页面右键 → 「引用到对话」→ 卡片带「原文 + 书名 + 页码」出现在输入框里（可点 `×` 撤掉）→ 发送时随请求送出，Agent 按原文回答 → 通过 |
| 公式识别（UniMERNet ONNX） | 半通 | | `crates/ocr/src/lib.rs::FormulaOcrError`；`crates/ocr/src/lib.rs::SingleSlotCache` | |
| 合法来源下载（Gutenberg / OpenStax） | 半通 | | `crates/providers/src/gutenberg.rs::GutenbergProvider`；`crates/providers/src/openstax.rs::OpenStaxProvider` | |

## 学习计划尺度

| 工程条目 | 状态 | 偏移 | 证据 | 亲手验证 |
|---|---|---|---|---|
| 计划的阶段与任务 | 半通 | | `crates/domain/src/lib.rs::LearningPlan`；`crates/domain/src/lib.rs::LearningStage` | |
| 阶段与任务依赖（成环拒绝） | 半通 | | `crates/storage/src/learning.rs::add_task_dependency`；`dependencies_gate_actionable_tasks`；`dependency_cycles_are_rejected` | |
| 进度由状态推导而非存储 | 半通 | | `progress_is_derived_not_stored` | |
| 计划关联材料（幂等） | 半通 | | `linking_a_material_is_idempotent` | |
| 删计划不影响已整理的知识 | 半通 | | `deleting_a_plan_leaves_curated_knowledge_alone` | |
| 推导验证（SymPy 侧进程） | 偏移 | 只到 verifier 本身；产出推导的深度整理已删（`docs/decisions/0009`），端到端没有生产者 | `crates/verify/src/lib.rs::SympyVerifier`；`verifies_and_refutes_algebra` | |
| 计划里只允许正式概念作必需项 | 不存在 | 计划不区分概念状态 | | |

## 横切不变量

| 工程条目 | 状态 | 偏移 | 证据 | 亲手验证 |
|---|---|---|---|---|
| 提案中心四种处理状态可查（待审 / 已应用 / 已拒绝 / 冲突） | 不存在 | 被有意删掉：提案整个不要了，概念在对话里诞生、由人保存（`docs/decisions/0009`） | `docs/decisions/0009-knowledge-grows-in-conversation.md` | |
| 提案三分：Agent 建议 / 你的草稿 / 批注 | 不存在 | 提案体系已删，不再有这三种来源 | 无 | |
| 关系审核：只有接受的关系进图谱 | 不存在 | 被有意删掉：审核队列与导航入口一起下线（2026-12-04）。人建的前置关系创建即 accepted；Agent 不再产 proposed 关系（抽取管线已删），所以没有待审这种东西 | `knowledge_relation_rejects_self_loop` | |
| 候选知识低摩擦生成 | 不存在 | 被有意删掉：知识只从对话里长出来（`docs/decisions/0009`） | 无 | |
| Agent 读材料（清单 / 全库检索 / 按页读 / 搜一份 / 记引用；几何拿不到只降级不高亮） | 可用 | | `crates/agent/src/tools/material.rs::ListMaterials`；`crates/agent/src/tools/material.rs::SearchMaterials`；`crates/agent/src/tools/material.rs::ReadMaterial`；`crates/agent/src/tools/material.rs::SearchMaterial`；`crates/agent/src/tools/material.rs::CiteMaterial`；`crates/material/src/lib.rs::map_span_to_lines`；`apps/desktop/src/app/agent_loop.rs::ask`；`listing_materials_needs_no_parameters_and_names_every_material`；`an_empty_library_and_an_unparsed_material_say_different_things`；`searching_across_materials_names_the_material_for_every_hit`；`a_thick_book_cannot_take_every_slot`；`a_cross_material_span_is_accepted_by_cite`；`reading_a_page_carries_its_coverage_and_the_block_id`；`search_hands_out_a_span_that_cite_accepts`；`citing_outside_the_block_or_another_material_is_an_error`；`a_cite_call_is_the_citation`；`a_citation_without_lines_still_lands`；`a_citation_on_stale_lines_keeps_the_reference` | 2026-12-09 我在对话里问「我有什么材料」和「哪本书讲过 X」→ Agent 调了 ListMaterials / SearchMaterials，答对了，没有问题 |
| 阅读气泡悬浮在阅读器内，换边、放大、隐藏不改变正文宽度 | 半通 | | apps/desktop/src/app/chat.rs:886–927、`reading_bubbles_overlay_without_resizing_the_reader` | |
| 用户与 Agent 气泡随阅读、悬停和对话交互统一淡入淡出，交互时底色不透明 | 半通 | | apps/desktop/src/app/theme.rs:192–195、`reading_user_bubble_is_opaque_and_tinted_in_both_themes`、apps/desktop/src/app/dialogue.rs:7–80、apps/desktop/src/app/chat.rs:1027–1045、`reading_bubbles_follow_reader_and_discussion_events`、`bubble_fade_reverses_without_jumping_or_restarting` | |
| 讨论与阅读气泡中的回答折叠与加粗分节标题 | 半通 | | apps/desktop/src/app/dialogue.rs:376–397、`section_titles_show_full_text_without_delayed_overlays`、 `apps/desktop/src/app/dialogue.rs::reply`、`long_discussions_render_only_visible_replies_and_reach_the_tail`、`reply_folds_are_independent_between_discussion_and_reading`、`folding_survives_stream_completion_without_mixing_rounds`、`only_real_headings_fold`、`long_unstructured_text_has_a_safe_preview` | |
| 知识页对照阅读、按类型预览、对话气泡编辑 | 半通 | | `knowledge_previews_publish_only_after_save_and_refresh_on_return`；`saved_wiki_groups_distinct_cards_without_following_cycles`；`saved_wiki_reading_is_read_only_and_editing_uses_the_chat_pane` | |
| Wiki 相对链接原地阅读 | 半通 | | `apps/desktop/src/app/wiki_link.rs::handler`、`wiki_links_resolve_from_the_source_and_stay_in_the_chat_project`、`ambiguous_history_does_not_grant_access_to_unverified_files` | |
| 项目 Wiki 按文件登记与检索，无需关联 | 半通 | | `migrations/0027_wiki_file_index.sql`、`crates/storage/src/store.rs::wiki_files`、`equally_named_imports_keep_english_names_and_pages_in_their_projects` | |
| 概念英文名元数据与检索 | 半通 | | `migrations/0026_concept_english_name.sql`、`crates/storage/src/store.rs::save_page_metadata`、`reopening_a_project_resyncs_english_and_reader_without_touching_drafts`、`external_header_keeps_crlf_body_and_quoted_metadata`、`an_external_rename_keeps_the_same_page`、`equally_named_imports_keep_english_names_and_pages_in_their_projects`、`english_name_upgrade_preserves_old_concepts`、`english_name_survives_rename_restart_and_external_edits`、`agent_fills_missing_english_once_without_overwriting_user_metadata` | |
| 从选区查找相关概念，保持会话页签位置，键盘退出浮动目录 | 半通 | | apps/desktop/src/app/chat.rs:805、apps/desktop/src/app/reading/view.rs:446、`opening_material_preserves_session_strip_and_selection_lookup`、 `reading_controls_fit_compact_and_large_type_windows`、`save_key_only_writes_when_a_wiki_field_has_focus`、`selection_lookup_reads_in_chat_and_directory_closes_with_escape`、`apps/desktop/src/app/directory.rs::related_concepts` | |
| 用户引用随问题保存，流式期间新增的概念修改保留到下一轮 | 半通 | | `a_run_keeps_what_was_sent_and_what_came_back`、`completing_a_reply_keeps_edits_made_while_streaming` | |
| 本轮材料引用编号与工具结果对应 | 半通 | | crates/agent/src/chat.rs:633–658、`citation_numbers_survive_out_of_order_results`、`citation_numbers_are_per_run_and_only_count_valid_spans` | |
| 引用列表紧接回答正文，默认收起，分视图按回答独立展开，用户选文常显 | 半通 | | apps/desktop/src/app/chat.rs:1462–1477、`answer_rows_omit_concept_shortcuts`、apps/desktop/src/app/dialogue.rs:270–286、`citation_lists_start_closed_and_toggle_per_answer_and_view`、`inline_citations_reopen_the_right_page_after_restart` | |
| 回答正文材料编号与下方同号来源跳转到同一页 | 半通 | | apps/desktop/src/app/chat.rs:1545–1574、`only_material_markers_in_prose_become_links`、`inline_citations_reopen_the_right_page_after_restart` | |
| Agent 对话与引用 chip | 半通 | | `apps/desktop/src/app/history.rs::chat_view`；`apps/desktop/src/app/agent_loop.rs::drive`；`clearing_the_box_empties_the_input`；`the_conversation_registers_read_tools_and_the_two_concept_writers` | |
| 思考与工具：一轮一个「过程」块，流式只留状态行、答后可展开 | 半通 | | `apps/desktop/src/app/mod.rs::live_blocks`；`apps/desktop/src/app/mod.rs::process_title`；`apps/desktop/src/app/chat.rs::process_steps_view`；`apps/desktop/src/app/chat.rs::chat_history`；`apps/desktop/src/app/chat.rs::toggle_process`；`apps/desktop/src/app/mod.rs::keep_wheel_inside`；`apps/desktop/src/app/mod.rs::scrollbar_thumb`；`live_blocks_put_thinking_and_tools_in_one_block`；`process_title_says_what_is_happening`；`chat_history_groups_a_round_into_one_process`；`chat_history_keeps_the_answer_that_shared_a_message_with_a_tool_call`；`wheel_stays_inside_until_the_block_hits_its_end`；`scrollbar_thumb_tracks_offset_and_content` | 2026-11-26 我在过程块里滚：滑块出现并跟着走；滚到底继续滚外层接手；回到顶继续滚外层往上 |
| 思考当纯文本渲染（围栏挡住 markdown 与公式） | 半通 | | `apps/desktop/src/app/mod.rs::fenced_markdown`；`fenced_markdown_neutralises_thinking_syntax` | |
| 对话与上下文可选中复制 | 半通 | | `apps/desktop/src/app/mod.rs::chat_markdown_element`；`apps/desktop/src/app/chat.rs::chat_context_view`；`apps/desktop/src/app/mod.rs::context_entries` | |
| 上下文按 message 平铺（一条一块；assistant 的思考/工具/正文拆成子条目） | 半通 | | `apps/desktop/src/app/mod.rs::context_entries`；`apps/desktop/src/app/mod.rs::preview_line`；`apps/desktop/src/app/chat.rs::toggle_context`；`context_displays_stored_rows_and_expands_in_place`；`context_entries_list_one_block_per_message`；`context_entries_preview_is_one_short_line`；`context_entries_show_the_system_prompt`；`context_rows_are_collapsed_until_clicked` | |
| 消息表是对话与请求的唯一真相（system/context 有行、请求由 message 现拼） | 半通 | | `crates/storage/src/store.rs::ensure_system_message`；`crates/storage/src/store.rs::role`；`crates/agent/src/chat.rs::build_chat_request`；`apps/desktop/src/app/agent_loop.rs::ask`；`the_user_row_is_the_question_and_context_is_its_own_message`；`the_system_prompt_is_a_message_row_once`；`chat_bubble_shows_the_original_question` | |
| 候选材料是独立一条 message（原「【来源】」） | 半通 | | `crates/agent/src/chat.rs::build_chat_request`；`apps/desktop/src/app/mod.rs::context_entries`；`apps/desktop/src/app/agent_loop.rs::ask`；`context_entries_show_the_retrieval_as_its_own_row`；`the_first_round_carries_no_material_hits` | |
| 材料检索的语言跟材料走（中文问英文书用英文术语；先搜再答，未搜不得断言材料里没有） | 半通 | | `crates/agent/src/chat.rs::CHAT_SYSTEM`；`crates/agent/src/tools/material.rs::SearchMaterial`；`prompt_requires_searching_before_saying_the_material_lacks_it`；`a_miss_asks_for_another_term_instead_of_concluding_absence`；`the_search_schema_tells_the_model_to_match_the_material_language` | |
| fork 把 context 归给所属轮次 | 半通 | | `crates/storage/src/store.rs::round_bounds`；`forking_keeps_context_rows_with_their_turn` | |
| 会话不挂材料（材料只作为请求上下文进入） | 半通 | | `migrations/0013_session_scope_and_message_raw_content.sql`；`crates/storage/src/store.rs::new_session`；`migrations_drop_the_material_link` | |
| 对话头部只说会话标题（界面不声称「对话属于哪份材料」） | 半通 | | `apps/desktop/src/app/chat_tabs.rs::chat_header_title`；`apps/desktop/src/app/mod.rs::materials_hint`；`the_chat_header_ignores_the_current_material`；`the_materials_page_tells_the_two_empty_states_apart`；`reloading_materials_does_not_pick_one_for_you`；`a_material_page_without_an_open_material_carries_nothing` | |
| 对话正文与思考按 Markdown 渲染（公式落地出图） | 半通 | | `apps/desktop/src/app/chat.rs::chat_markdown`；`apps/desktop/src/app/mod.rs::chat_markdown_element`；`apps/desktop/src/app/mod.rs::markdown_with_formulas`；`markdown_keeps_math_source_until_the_answer_lands` | |
| 模型配置（provider / model / 任务路由） | 半通 | | `apps/desktop/src/app/model.rs::ModelSettings`；`tasks_resolve_independently`；`level_for_action_maps_each_workflow` | |
| 行级右键菜单（与「⋯」按钮同一份菜单） | 可用 | | `apps/desktop/src/app/pages/knowledge.rs::row_menu_overlay`；`apps/desktop/src/app/mod.rs::open_row_menu`；`opening_the_row_menu_selects_that_row_and_reloads_the_editor` | 2026-11-13 我点：⋯/右键 → 菜单浮在鼠标位置不被行遮挡；点菜单外关闭；选中甲点乙行的⋯，菜单标题是乙 |
| 右键图标列表（概念行、历史会话行、阅读正文） | 半通 | | `apps/desktop/src/app/shell/overlay.rs::context_panel`；`context_menus_share_panel_and_icon_rows`；`concept_menu_saves_only_the_target_row`；`chat_menu_click_requires_a_second_delete`；`the_selection_menu_renders_inside_the_conversation`；`menu_clamps_to_the_visible_actions`；`context_menu_icons_load` | |
| 多对话页签（每页签一个独立会话，标题与历史同步） | 半通 | | `chat_tab_titles_follow_history_on_restore_and_reopen`；`the_chat_tab_is_renamed_by_the_first_question`；`apps/desktop/src/app/chat_tabs.rs::new_chat_tab`；`apps/desktop/src/app/chat_tabs.rs::ensure_chat_tab`；`apps/desktop/src/app/chat_tabs.rs::open_chat_session`；`each_chat_tab_keeps_its_own_messages`；`the_app_lands_on_a_chat_tab`；`the_session_list_opens_an_existing_conversation` | |
| 历史会话按问题计轮与正文搜索 | 半通 | | `history_summary_counts_questions_and_searches_visible_text_after_restart`、`crates/storage/src/store.rs::matching_session_ids` | |
| 常驻空间导航与对话内右侧历史、搜索、新建和切换 | 半通 | | apps/desktop/src/app/history.rs:377–412、`history_excludes_out_of_scope_edits_before_and_after_opening`、`right_history_searches_older_answers_and_restores_drafts`、`calendar_groups_respect_mondays_and_month_boundaries`、`persistent_navigation_routes_to_the_library_and_back_without_mixed_tabs`、`session_bar_switches_inside_chat_and_keeps_the_draft`、`reading_controls_fit_compact_and_large_type_windows` | |
| 新建对话是草稿，第一句提问才落库 | 半通 | | `apps/desktop/src/app/chat_tabs.rs::new_chat_tab`；`apps/desktop/src/app/chat.rs::persist_chat`；`crates/storage/src/store.rs::create_session`；`a_new_chat_stays_a_draft_until_the_first_question`；`persisting_a_draft_shows_it_in_the_list_at_once`；`new_chat_jumps_to_the_existing_empty_conversation` | |
| 标签栏：标题限宽 + 悬停看全名 + 菜单不被标签推走 | 可用 | | `apps/desktop/src/app/shell/tabs.rs::workspace_tabs`；`apps/desktop/src/app/shell/tabs.rs::tab_title`；`apps/desktop/src/app/shell/tabs.rs::tab_menu_overlay`；`apps/desktop/src/app/shell/mod.rs::reveal_tab`；`apps/desktop/src/app/shell/reader.rs::material_tabs`；`apps/desktop/src/app/theme.rs::title_tooltip`；`apps/desktop/src/app/theme.rs::ellipsis_line`；`long_tab_titles_stop_at_the_width_cap`；`short_tab_titles_keep_their_own_width`；`the_reader_tab_title_stops_at_the_width_cap`；`closing_the_last_reader_tab_closes_the_reader_window`；`a_library_card_title_stays_inside_the_card`；`the_reader_toolbar_source_has_no_import_button`；`the_tab_menu_button_stays_inside_the_window`；`the_tab_menu_opens_at_the_click_point` | 2026-11-25 主窗口：长标题标签宽度停在上限、以 … 收尾、× 能点；悬停浮出完整标题；连开十几个文档新开那张自己滚进可视区；点 ⋯ 菜单出现在点击处、点外面关闭 → 四处都对。2026-12-03 阅读窗口与材料库（用户：符合预期）：阅读窗口长书名页签截断、悬停提示是 360px 换行的方块、页签多了能横滚且 ⋯ 留在右边缘、工具栏没有「导入」、关掉最后一本书或「关闭全部」整个阅读窗口关掉、主窗口「关闭全部」仍留「概览」；材料库卡片长书名不换行、悬停看全名 |
| 菜单用 Escape 关闭 | 不存在 | 行级 / 会话 / 标签三个菜单都只能点外面关，没有 Escape | | |
| 会话操作：删除对话 / 从某一轮分叉 | 半通 | | `apps/desktop/src/app/shell/navigation.rs::session_menu_overlay`；`apps/desktop/src/app/chat_tabs.rs::delete_chat_session`；`apps/desktop/src/app/chat_tabs.rs::fork_chat_at`；`crates/storage/src/store.rs::delete_session`；`crates/storage/src/store.rs::fork_session_at`；`deleting_a_conversation_closes_its_tab_and_falls_back`；`the_chat_menu_arms_delete_before_deleting`；`forking_at_a_round_copies_up_to_that_round_only`；`forking_at_the_second_round_brings_both_rounds` | |
| 策展三级：何时必须人工介入 | 不存在 | 被有意删掉：三级策略随抽取管线一起下线（`docs/decisions/0009`） | 无 | |
| Agent 只能写「修改中」的概念，不能置为已保存 | 半通 | | `crates/agent/src/lib.rs::AgentTools`；`crates/domain/src/lib.rs::ConceptStatus`；`a_concept_is_saved_without_evidence` | |
| 元数据与知识都在本机 SQLite，断网可用 | 半通 | | `crates/storage/src/sqlite.rs`；`migrations_apply_on_fresh_db` | |
| 对话里选项目（可多选）：概念检索与写概念都在这些项目范围内 | 可用 | | `crates/storage/src/store.rs::session_projects`；`crates/storage/src/store.rs::set_session_projects`；`crates/agent/src/chat.rs::build_context`；`crates/agent/src/tools/concept.rs::resolve_concept`；`apps/desktop/src/app/chat_tabs.rs::chat_project_label`；`a_session_remembers_its_projects`；`editing_is_scoped_to_the_session_project`；`editing_a_concept_from_another_project_is_refused`；`an_unbound_chat_refuses_to_send` |2026-12-11 用户：对话头部「＋项目」勾了项目再问，概念检索只在这些项目里；「通过,合并吧」|
| Agent 读知识（SearchConcepts / ReadConcept，长正文按标题分节） | 可用 | | `crates/agent/src/tools/concept.rs::SearchConcepts`；`crates/agent/src/tools/concept.rs::ReadConcept`；`crates/agent/src/tools/concept.rs::sections`；`searching_lists_the_concepts_in_the_session_projects`；`reading_a_long_concept_returns_an_outline_first`；`editing_refuses_to_drop_a_heading_it_never_read` |2026-12-11 用户：问「知识库里有啥概念」，agent 列出两条并读正文；「可以了,合并吧」|
| 对话内的阅读器打开并编辑概念（整篇 md，不分页；独立窗口不做这一件） | 半通 | | `apps/desktop/src/app/reader_pane.rs::concept_view`；`apps/desktop/src/app/reader_pane.rs::save_concept`；`apps/desktop/src/app/reader_state.rs::ReaderTab`；`apps/desktop/src/app/chat.rs::open_concept_in_chat_reader`；`a_concept_opens_in_the_reader_pane_and_saves_edits`；`the_reader_concept_view_offers_no_status_switch` |2026-12-12 用户：对话里 + → 概念列表 → 点开能看能改，保存后正文变了；「ok」（**这条留痕对应的是旧入口**：2026-12-12 起概念从「＋」清单搬到常驻条，新入口待人验）|
| 对话内仅列已编辑概念、搜索全库材料、共用阅读入口 | 半通 | | `searching_the_whole_library_opens_an_unseen_material_in_chat`、`opening_a_concept_does_not_touch_session_concepts`、`apps/desktop/src/app/directory.rs::reading_switch`、`apps/desktop/src/app/directory.rs::directory_entries`、`the_concept_strip_lists_only_concepts_edited_here`、`the_concept_lane_opens_the_chat_hosted_reader`、`the_plus_lives_in_the_composer_and_shows_before_any_book_is_open`、`a_dirty_concept_tab_shows_the_dot` | |
| 材料库详情按章节进入当前对话 | 半通 | | `apps/desktop/src/app/pages/materials.rs::detail_panel`、`apps/desktop/src/app/directory.rs::read_from_library` | |
| 对话阅读器书单变化后随下一次提问发送，清空时通知一次 | 半通 | | `apps/desktop/src/app/ui_tests.rs::book_updates_compare_with_the_last_successful_send`；`apps/desktop/src/app/agent_loop.rs::book_list_is_a_separate_one_turn_message`（apps/desktop/src/app/ui_tests.rs:6625、apps/desktop/src/app/agent_loop.rs:511） | |
| 对话检索保留 Wiki 概念，排除学习者能力状态 | 半通 | | `crates/agent/src/chat.rs::context_keeps_wiki_without_learner_scores`（crates/agent/src/chat.rs:1584） | |
| 对话内的概念编辑会送进下一轮上下文（别处修改不送） | 可用 | | `crates/storage/src/store.rs::add_session_concept_edit`；`crates/storage/src/store.rs::take_session_concept_edits`；`crates/agent/src/chat.rs::concept_edits_as_source`；`session_concept_edits_are_taken_once`；`concept_edits_become_one_source_with_a_diff`；`only_the_chat_hosted_reader_reports_concept_edits`；`each_context_kind_gets_its_own_message` |2026-12-12 用户：改字不保存直接发问，上下文里出现「(改动) 1 条概念」+ 带行号的 diff；「ok」|
| 概念摘要（frontmatter 为权威，SQLite 列是派生索引，参与搜索） | 可用 | | `crates/storage/src/store.rs::save_page_body`；`crates/storage/src/store.rs::sync_concept_description`；`crates/storage/src/store.rs::page_description`；`saving_writes_the_description_into_frontmatter`；`reconcile_reads_the_description_back_into_sqlite`；`a_missing_description_is_backfilled_into_sqlite_only`；`searching_hits_the_description` |2026-12-11 用户：填摘要保存后 md 的 frontmatter 有 description、用摘要里的词能搜到；「通过,合并吧」|
| 材料正文不进上下文（只由工具取；用户挑的引用除外） | 可用 | | `crates/agent/src/chat.rs::build_context`；`apps/desktop/src/app/chat_quotes.rs::quotes_as_sources`；`materials_never_enter_the_context`；`the_first_round_carries_no_material_hits` |2026-12-11 用户：去掉当前页注入后，问材料内容 agent 会先调 SearchMaterial；「通过,合并吧」|
| 共读工作台顶栏、明暗主题与纯色背景 | 半通 | | `apps/desktop/src/app/shell/navigation.rs::spaces`、`apps/desktop/src/app/theme.rs::apply_mode`、`both_windows_use_a_single_solid_canvas` | |
| 界面颜色与几何只有一个来源（令牌层） | 半通 | | `docs/design/ui-design-spec.md`；`apps/desktop/src/app/theme.rs::DesignTokens`；`apps/desktop/src/app/geometry.rs`；`apps/desktop/src/app/shell/backdrop.rs`；`palettes_match_the_specified_tokens`；`every_token_is_projected_onto_the_component_theme`；`white_is_in_the_palette_but_unusable_on_neon`；`palette_keeps_readable_contrast`；`geometry_matches_the_design_spec`；`concept_material_and_dialogue_have_distinct_inks`；`prefs_default_nav_width_follows_the_contract` | |
