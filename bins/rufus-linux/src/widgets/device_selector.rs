//! Device selector widget.
//!
//! Displays a dropdown of removable USB devices, auto-refreshed when
//! devices are connected or disconnected.

use libadwaita as adw;
use libadwaita::prelude::*;

/// State for the device selector widget.
pub struct DeviceSelector {
    /// The combo row widget.
    widget: adw::ComboRow,
    /// String list model bound to the combo row. Kept for a future explicit
    /// "refresh" button that would mutate it in place; the launch path
    /// currently sets a fresh model before the window is mapped (see
    /// `window.rs`), which is what keeps the combo clickable.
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

    /// Get the combo row widget.
    pub fn widget(&self) -> &adw::ComboRow {
        &self.widget
    }

    /// Get the underlying string list, for in-place population by callers.
    /// Mutating this list (clear + append) updates the bound combo row live.
    /// Currently unused (the launch path sets a fresh model before mapping);
    /// retained for a future explicit "refresh" button.
    #[allow(dead_code)]
    pub fn string_list(&self) -> &gtk4::StringList {
        &self.model
    }

    /// Refresh the device list.
    ///
    /// Device enumeration happens in `window.rs` via `Udisks2Probe` on the
    /// system bus (readable by any active user, no helper needed). This widget
    /// is just the view; `window.rs` rebuilds its `gtk4::StringList` model and
    /// Refresh the device list.
    ///
    /// Device enumeration happens in `window.rs` via `Udisks2Probe` on the
    /// system bus (readable by any active user, no helper needed). This widget
    /// is just the view; `window.rs` mutates the shared `gtk4::StringList` in
    /// place (clear + append). This method is retained for a future explicit
    /// "refresh" button but currently no-ops.
    #[allow(dead_code)]
    pub async fn refresh(&self) {}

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
