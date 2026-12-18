//! UeberNeon — desktop entry point.

//!
//! Phase 1: a working local knowledge workbench.
//!
//! * Left: knowledge tree (Concept row + its page version), search, create
//! * Centre: Markdown page editor, or the raw material (PDF) page
//! * Right: concept attributes — direct prerequisites, transitive prerequisite
//!   chain, learning evidence
//!
//! Storage is local-first under `~/.ueberneon/knowledge-os/`, beside the legacy
//! ueberneon data which is never rewritten.

mod app;
mod reader;

use app::Services;
use gpui_kit::*;

fn main() {
    // Import only what the user asks for: no surprise material in the library
    // on first launch. Files can also be imported from the UI.
    let material = std::env::args().nth(1).map(std::path::PathBuf::from);

    let services = match Services::local(material) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[pkos] 无法打开本地工作区: {e}");
            std::process::exit(1);
        }
    };
    eprintln!("[pkos] workspace: {}", services.workspace_root);

    // A panic inside a platform callback aborts before the message can be read.
    // Keep a copy on disk so the next crash is diagnosable instead of "直接崩溃".
    let crash_dir = std::path::Path::new(&services.workspace_root)
        .join(".app")
        .to_path_buf();
    std::panic::set_hook(Box::new(move |info| {
        let report = format!(
            "=== {} ===\n{info}\n\n{}\n",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
            std::backtrace::Backtrace::force_capture()
        );
        eprintln!("{report}");
        if let Err(e) = app::append_crash_log(&crash_dir, &report) {
            eprintln!("[pkos] 写崩溃日志失败: {e}");
        }
    }));

    gpui_kit::application()
        .with_assets(app::assets::UeberNeonAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            // `KeyBinding::new` parses without an OS context, so "secondary-*"
            // is rejected. Bind the concrete modifier for each platform instead.
            cx.bind_keys([
                KeyBinding::new("cmd-s", app::SaveConcept, None),
                KeyBinding::new("ctrl-s", app::SaveConcept, None),
                KeyBinding::new("cmd-k", app::ToggleCommandPalette, None),
                KeyBinding::new("ctrl-k", app::ToggleCommandPalette, None),
                KeyBinding::new("cmd-shift-f", app::ToggleFocusAction, None),
                KeyBinding::new("ctrl-shift-f", app::ToggleFocusAction, None),
            ]);
            // 字体先注册，主题再引用家族名（`theme.rs` 的常量就是这三个）。
            app::fonts::install(cx);
            app::theme::apply(cx);
            let services = services;
            let opening = gpui_kit::open_window(
                WindowOptions {
                    // 显式给一个默认窗口尺寸。不给的话，从终端直接跑
                    // （`scripts/dev-desktop.sh`）窗口只有 107×131——GPUI 让窗口
                    // 去量内容，而根视图没有固有尺寸。1440×900 是设计稿的基准。
                    window_bounds: Some(gpui::WindowBounds::Windowed(gpui::Bounds {
                        origin: gpui::point(gpui::px(60.), gpui::px(60.)),
                        size: gpui::size(gpui::px(1440.), gpui::px(900.)),
                    })),
                    // 透明标题栏由一处提供，三个窗口共用（见 `app::frameless_window_options`）。
                    ..app::frameless_window_options("UeberNeon")
                },
                cx,
                move |window, cx| app::build(services, window, cx),
            );
            cx.spawn(async move |cx| {
                if let Err(error) = opening.await {
                    eprintln!("[pkos] 无法打开主窗口: {error:#}");
                    cx.update(|app| app.quit());
                }
            })
            .detach();
        });
}
