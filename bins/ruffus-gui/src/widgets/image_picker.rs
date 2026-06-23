//! Image file picker widget.
//!
//! Allows the user to select an ISO/IMG file and displays
//! inspection results (bootability, classification, size).

use gtk4::prelude::*;
use libadwaita::prelude::*;

/// State for the image picker widget.
pub struct ImagePicker {
    /// The action row widget.
    widget: libadwaita::ActionRow,
    /// Currently selected image path.
    image_path: Option<String>,
}

impl ImagePicker {
    /// Create a new image picker.
    pub fn new() -> Self {
        let widget = libadwaita::ActionRow::builder()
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
        }
    }

    /// Get the widget.
    pub fn widget(&self) -> &libadwaita::ActionRow {
        &self.widget
    }

    /// Set the selected image path and update the subtitle.
    pub fn set_image(&mut self, path: &str) {
        self.image_path = Some(path.to_string());
        self.widget.set_subtitle(path);
    }
}
