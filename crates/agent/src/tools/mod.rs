//! 工具集：Agent 能主动做的事。
//!
//! 只放**读**的能力。写正式知识仍然只能走 `ProposalService` + 审批（AGENTS §2.1），
//! 所以这里看不到任何写工具。

pub mod material;

pub use material::{CiteMaterial, ReadMaterial, SearchMaterial, register_material_tools};
