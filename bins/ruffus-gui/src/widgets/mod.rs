//! UI widget modules for the Ruffus GUI.
//!
//! Each widget encapsulates a distinct piece of the UI:
//!
//! - `device_selector` — Device dropdown with auto-refresh
//! - `image_picker` — File chooser with image inspection
//! - `partition_scheme_selector` — Partition scheme dropdown
//! - `filesystem_selector` — Filesystem dropdown (filtered by image)
//! - `write_progress` — Progress bar with speed/ETA display
//! - `confirmation_dialog` — Destructive operation confirmation

pub mod device_selector;
pub mod image_picker;
pub mod partition_scheme_selector;
pub mod filesystem_selector;
pub mod write_progress;
pub mod confirmation_dialog;
