//! Device selector widget.
//!
//! Displays a dropdown of removable USB devices, auto-refreshed when
//! devices are connected or disconnected.

use gtk4::prelude::*;

/// State for the device selector widget.
pub struct DeviceSelector {
    /// The combo row widget.
    widget: libadwaita::ComboRow,
}

impl DeviceSelector {
    /// Create a new device selector.
    pub fn new() -> Self {
        let widget = libadwaita::ComboRow::builder()
            .title("Drive")
            .subtitle("Select a USB drive")
            .build();

        Self { widget }
    }

    /// Get the widget.
    pub fn widget(&self) -> &libadwaita::ComboRow {
        &self.widget
    }

    /// Refresh the device list.
    pub async fn refresh(&self) {
        // TODO: Query ruffus-helper over D-Bus for device list
        // Update the string list model
    }
}
