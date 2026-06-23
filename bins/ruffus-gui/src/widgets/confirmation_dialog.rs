//! Confirmation dialog for destructive operations.
//!
//! Displays a modal dialog requiring the user to type the device
//! name (e.g. "/dev/sdb") to confirm they understand the operation
//! will destroy all data on the device.

use gtk4::prelude::*;
use ruffus_core::types::ConfirmationMessage;

/// Confirmation dialog.
pub struct ConfirmationDialog;

impl ConfirmationDialog {
    /// Show a confirmation dialog and return whether the user confirmed.
    pub async fn confirm(message: &ConfirmationMessage) -> bool {
        // TODO: Create a proper libadwaita dialog with:
        // - Warning icon and title
        // - Device identifiers (vendor, model, serial, size)
        // - List of destructive operations
        // - Text entry requiring the user to type the device name
        // - Cancel and Confirm buttons
        //
        // Design reference: Rufus's confirmation dialog with typed confirmation
        let _ = message;
        false
    }
}
