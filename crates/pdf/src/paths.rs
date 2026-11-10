//! Minimal path helpers for the standalone PDFium crate.
//!
//! The legacy `ueberneon` crate had a `layout` module with the whole workspace
//! layout; this crate only needs the home directory, so it carries its own
//! tiny copy instead of depending on the app crate.

use std::path::PathBuf;

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"))
}
