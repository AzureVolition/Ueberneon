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
mod pdf_view;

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

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            let services = services;
            gpui_kit::open_window(
                WindowOptions {
                    titlebar: Some(gpui::TitlebarOptions {
                        title: Some("UeberNeon".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                cx,
                move |window, cx| app::build(services, window, cx),
            )
            .expect("failed to open window");
        });
}
