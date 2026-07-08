//! # Rufus Core
//!
//! Shared types, trait definitions, and error hierarchy for the Rufus
//! Linux-native bootable USB creator.
//!
//! ## Architecture Role
//!
//! This crate sits at the center of the dependency graph. Every other crate
//! in the workspace depends on `rufus-core` for:
//!
//! - **Type definitions** — `DeviceInfo`, `ImageInfo`, `PartitionScheme`, etc.
//! - **Trait contracts** — `DeviceProbe`, `MediaInspector`, `Partitioner`, etc.
//! - **Error types** — A unified `RufusError` hierarchy with specific variants
//!   for each subsystem.
//! - **Serde-ready plan** — `JobPlan` / `JobStep` / `StepOperation` derive
//!   `Serialize`/`Deserialize`, so the GUI can hand a plan to the
//!   `rufus --helper` re-invocation over stdin without any IPC-specific
//!   types here.
//!
//! ## Design Principle
//!
//! Types and traits here must remain **OS-agnostic at the abstract level**.
//! Concrete Linux implementations live in their respective crates. This crate
//! defines *what* each subsystem must do, not *how* it does it.

pub mod error;
pub mod traits;
pub mod types;

pub use error::RufusError;
pub use types::*;
