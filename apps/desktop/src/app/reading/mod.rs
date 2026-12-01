//! 阅读窗口的实现：阅读器相关的 `impl WorkspaceView` 按职责分文件。
//!
//! 这些文件都是 `app` 的子模块，因此仍能访问 `WorkspaceView` 的私有字段——
//! 把代码从一万多行的 `app/mod.rs` 里挪出来只换文件，不换数据归属。

pub mod geometry;
pub mod load;
pub mod search;
pub mod selection;
pub mod tabs;
pub mod view;
