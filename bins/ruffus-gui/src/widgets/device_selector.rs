//! Device selector widget.
//!
//! Displays a dropdown of removable USB devices, auto-refreshed when
//! devices are connected or disconnected.

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

/// State for the device selector widget.
pub struct DeviceSelector {
    /// The combo row widget.
    widget: adw::ComboRow,
    /// String list model for device names.
    #[allow(dead_code)]
    model: gtk4::StringList,
}

impl DeviceSelector {
    /// Create a new device selector.
    pub fn new() -> Self {
        let model = gtk4::StringList::new(&["No device selected"]);

        let widget = adw::ComboRow::builder()
            .title("Drive")
            .subtitle("Select a USB drive")
            .build();

        widget.set_model(Some(&model));

        Self { widget, model }
    }

    /// Get the widget.
    pub fn widget(&self) -> &adw::ComboRow {
        &self.widget
    }

    /// Refresh the device list.
    #[allow(dead_code)]
    pub async fn refresh(&self) {
        // TODO: Query ruffus-helper over D-Bus for device list
        // For now, just keep the placeholder
    }

    /// Update the device list with real data.
    #[allow(dead_code)]
    pub fn set_devices(&self, devices: &[String]) {
        // Clear existing items
        while self.model.n_items() > 0 {
            self.model.remove(0);
        }

        if devices.is_empty() {
            self.model.append("No device selected");
        } else {
            for dev in devices {
                self.model.append(dev);
            }
        }
    }

    /// Get the index of the currently selected device.
    #[allow(dead_code)]
    pub fn selected_index(&self) -> u32 {
        self.widget.selected()
    }
}

impl Default for DeviceSelector {
    fn default() -> Self {
        Self::new()
    }
}