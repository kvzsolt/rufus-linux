//! Partition scheme selector widget.
//!
//! Allows the user to choose between GPT and MBR partition schemes,
//! with the default determined by the selected target system.

/// Partition scheme selector.
pub struct PartitionSchemeSelector {
    widget: libadwaita::ComboRow,
}

impl PartitionSchemeSelector {
    /// Create a new partition scheme selector.
    pub fn new() -> Self {
        let widget = libadwaita::ComboRow::builder()
            .title("Partition scheme")
            .build();

        Self { widget }
    }

    /// Get the widget.
    pub fn widget(&self) -> &libadwaita::ComboRow {
        &self.widget
    }
}
