//! Filesystem selector widget.
//!
//! Allows the user to choose the target filesystem. The available
//! options are filtered based on the image classification and
//! target system type (mirrors Rufus's SetAllowedFileSystems logic).

use libadwaita as adw;
use libadwaita::prelude::*;

/// Filesystem selector.
pub struct FilesystemSelector {
    widget: adw::ComboRow,
    #[allow(dead_code)]
    model: gtk4::StringList,
}

impl FilesystemSelector {
    /// Create a new filesystem selector.
    pub fn new() -> Self {
        let model = gtk4::StringList::new(&["FAT32", "NTFS", "exFAT", "ext4", "UDF"]);

        let widget = adw::ComboRow::builder()
            .title("File system")
            .subtitle("FAT32, NTFS, exFAT")
            .build();

        widget.set_model(Some(&model));

        Self { widget, model }
    }

    /// Get the widget.
    pub fn widget(&self) -> &adw::ComboRow {
        &self.widget
    }

    /// Update the available filesystems based on image and target.
    #[allow(dead_code)]
    pub fn update_allowed(&self, allowed: &[ruffus_core::types::FilesystemType]) {
        // Clear existing items
        while self.model.n_items() > 0 {
            self.model.remove(0);
        }

        for fs in allowed {
            let name = match fs {
                ruffus_core::types::FilesystemType::Fat32 => "FAT32",
                ruffus_core::types::FilesystemType::Ntfs => "NTFS",
                ruffus_core::types::FilesystemType::Exfat => "exFAT",
                ruffus_core::types::FilesystemType::Ext4 => "ext4",
                ruffus_core::types::FilesystemType::Udf => "UDF",
            };
            self.model.append(name);
        }
    }
}

impl Default for FilesystemSelector {
    fn default() -> Self {
        Self::new()
    }
}