//! 页面模块。
//!
//! 概览 / 设置 / Agent / 知识 / 学习者 / 材料 / 学习计划 / 提案中心各自一个
//! 页面模块。剩下的旧工作区视图只在 `mod.rs` 里维护 handler，不再渲染页面。

pub mod agent;
pub mod knowledge;
pub mod learner;
pub mod learning;
pub mod materials;
pub mod overview;
pub mod proposals;
pub mod settings;
