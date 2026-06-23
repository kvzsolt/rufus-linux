//! # Ruffus Core
//!
//! Shared types, trait definitions, error hierarchy, and D-Bus protocol types
//! for the Ruffus Linux-native bootable USB creator.
//!
//! ## Architecture Role
//!
//! This crate sits at the center of the dependency graph. Every other crate
//! in the workspace depends on `ruffus-core` for:
//!
//! - **Type definitions** — `DeviceInfo`, `ImageInfo`, `PartitionScheme`, etc.
//! - **Trait contracts** — `DeviceProbe`, `MediaInspector`, `Partitioner`, etc.
//! - **Error types** — A unified `RuffusError` hierarchy with specific variants
//!   for each subsystem.
//! - **D-Bus protocol** — Request/response types that travel between the
//!   unprivileged GUI and the privileged helper.
//!
//! ## Design Principle
//!
//! Types and traits here must remain **OS-agnostic at the abstract level**.
//! Concrete Linux implementations live in their respective crates. This crate
//! defines *what* each subsystem must do, not *how* it does it.

pub mod error;
pub mod protocol;
pub mod traits;
pub mod types;

pub use error::RuffusError;
pub use protocol::{HelperRequest, HelperResponse, JobProgress};
pub use types::*;
