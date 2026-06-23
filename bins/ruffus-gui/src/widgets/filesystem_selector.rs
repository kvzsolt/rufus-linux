//! Filesystem selector widget.
//!
//! Allows the user to choose the target filesystem. The available
//! options are filtered based on the image classification and
//! target system type (mirrors Rufus's SetAllowedFileSystems logic).

/// Filesystem selector.
pub struct FilesystemSelector {
    widget: libadwaita::ComboRow,
}

impl FilesystemSelector {
    /// Create a new filesystem selector.
    pub fn new() -> Self {
        let widget = libadwaita::ComboRow::builder()
            .title("File system")
            .build();

        Self { widget }
    }

    /// Get the widget.
    pub fn widget(&self) -> &libadwaita::ComboRow {
        &self.widget
    }

    /// Update the available filesystems based on image and target.
    pub fn update_allowed(&self, _allowed: &[ruffus_core::types::FilesystemType]) {
        // TODO: Update the string list model with allowed filesystems
    }
}
