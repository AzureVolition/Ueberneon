//! 工具集：Agent 能主动做的事。
//!
//! 两组：**读**材料（`material`）与**写**概念（`concept`）。
//!
//! 写的边界只有一条：任何一次写都落在「修改中」，定稿是人的动作
//! （`AGENTS.md` §2.1 / `docs/decisions/0009-knowledge-grows-in-conversation.md`）。

pub mod concept;
pub mod material;

pub use concept::{CreateConcept, EditConcept, register_concept_tools};
pub use material::{CiteMaterial, ReadMaterial, SearchMaterial, register_material_tools};
