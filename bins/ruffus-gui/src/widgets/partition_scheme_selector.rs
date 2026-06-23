//! Partition scheme selector widget.
//!
//! Allows the user to choose between GPT and MBR partition schemes,
//! with the default determined by the selected target system.

use libadwaita as adw;
use libadwaita::prelude::*;

/// Partition scheme selector.
pub struct PartitionSchemeSelector {
    widget: adw::ComboRow,
    #[allow(dead_code)]
    model: gtk4::StringList,
}

impl PartitionSchemeSelector {
    /// Create a new partition scheme selector.
    pub fn new() -> Self {
        let model = gtk4::StringList::new(&["GPT", "MBR"]);

        let widget = adw::ComboRow::builder()
            .title("Partition scheme")
            .subtitle("GPT or MBR")
            .build();

        widget.set_model(Some(&model));

        Self { widget, model }
    }

    /// Get the widget.
    pub fn widget(&self) -> &adw::ComboRow {
        &self.widget
    }

    /// Get the selected partition scheme.
    #[allow(dead_code)]
    pub fn selected(&self) -> ruffus_core::types::PartitionScheme {
        match self.widget.selected() {
            0 => ruffus_core::types::PartitionScheme::Gpt,
            _ => ruffus_core::types::PartitionScheme::Mbr,
        }
    }
}

impl Default for PartitionSchemeSelector {
    fn default() -> Self {
        Self::new()
    }
}