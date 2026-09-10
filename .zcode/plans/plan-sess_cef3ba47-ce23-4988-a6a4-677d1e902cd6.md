修复"开/关对话面板仍跳页"，只改 `src/ui/components/reader_panel.rs`。

根因：面板开合后的落位脚本依赖固定 80ms 延时，若它抢在面板 DOM 补丁之前执行，会按旧几何算出"当前位置"、判定已到位而收工；补丁生效后 `.reader-scroll` 宽度变化、页高整体缩放，无人再纠正 → 跳页。对话要挂载整个 ChatPanel，补丁落地比目录慢，所以唯独对话稳定复现。此外锚点为空时的兜底 `request_jump` 是页顶对齐，本身会丢页内位置。

改动：
1. 锚点增加开合前的 `clientWidth`：`layout_anchor: Option<(u32, f64, f64)>`（page, frac, prev_width）。`begin_panel_transition` 把点击时读到的 `client_width` 一并存入。
2. `scroll_to_anchor` 新增 `prev_width` 参数；脚本先读 `sc.clientWidth`，只要仍等于 `prev_width` 就继续等（上限 ~1.2–2.5s），一旦宽度变化说明补丁已生效、几何已是新值，再落位。无论脚本抢在补丁前还是补丁后执行都正确。
3. 落位后继续用实时几何校正，直到"容器宽度 + 目标位置"连续若干帧稳定，且至少运行 ~400ms 才允许收工（上限 2.5s），覆盖迟到重排；窗口有界，不会长时间与用户滚动冲突。
4. effect 中 `anchor` 为 `None` 时不再调用 `request_jump`（页顶对齐）；改为按当前 `last_scroll`/`client_width` 现场算一次 `frac` 走 `reanchor_to_anchor`；session 尚不存在时直接跳过。
5. 去掉 effect 里的 80ms 固定 sleep，等待逻辑交给 JS 宽度门控。
6. 验证：`cargo check`、`cargo test --lib reader_panel`（现有 `layout_anchor_preserves_position_across_width_change` 继续保证几何），再 `cargo build --release`，请你在页中段反复开/关目录、对话（含"解释"自动打开、✕ 关闭、搜索）确认不再跳页。若仍复现，备选方案：把锚点记录与恢复整体搬进 JS 的 ResizeObserver，彻底摆脱 Rust 侧时序。