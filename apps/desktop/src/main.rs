//! Personal Knowledge OS — desktop entry point.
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
    let material = std::env::args()
        .nth(1)
        .map(std::path::PathBuf::from)
        .or_else(|| {
            let fixture = std::path::Path::new(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/fixtures/sample-cjk.pdf"
            ));
            fixture.is_file().then(|| fixture.to_path_buf())
        });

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
                        title: Some("Personal Knowledge OS".into()),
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
