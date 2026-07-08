//! Image file picker widget.
//!
//! Allows the user to select an ISO/IMG file and displays
//! inspection results (bootability, classification, size).

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

/// State for the image picker widget.
pub struct ImagePicker {
    /// The action row widget.
    widget: adw::ActionRow,
    /// Currently selected image path.
    #[allow(dead_code)]
    image_path: Option<String>,
    /// The select button.
    button: gtk4::Button,
}

impl ImagePicker {
    /// Create a new image picker.
    pub fn new() -> Self {
        let widget = adw::ActionRow::builder()
            .title("Boot selection")
            .subtitle("Click SELECT to choose an image")
            .build();

        let button = gtk4::Button::with_label("SELECT");
        button.add_css_class("suggested-action");
        button.set_valign(gtk4::Align::Center);
        widget.add_suffix(&button);

        Self {
            widget,
            image_path: None,
            button,
        }
    }

    /// Get the widget.
    pub fn widget(&self) -> &adw::ActionRow {
        &self.widget
    }

    /// Get the select button (for connecting signals).
    pub fn button(&self) -> &gtk4::Button {
        &self.button
    }

    /// Set the selected image path and update the subtitle.
    #[allow(dead_code)]
    pub fn set_image(&mut self, path: &str) {
        self.image_path = Some(path.to_string());
        self.widget.set_subtitle(path);
    }

    /// Get the currently selected image path.
    #[allow(dead_code)]
    pub fn path(&self) -> Option<&str> {
        self.image_path.as_deref()
    }
}

impl Default for ImagePicker {
    fn default() -> Self {
        Self::new()
    }
}
