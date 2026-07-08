//! Write progress widget.
//!
//! Displays a progress bar with speed, ETA, and step description
//! during the write operation.

use gtk4::prelude::*;

/// Write progress display.
pub struct WriteProgress {
    box_widget: gtk4::Box,
    #[allow(dead_code)]
    progress_bar: gtk4::ProgressBar,
    #[allow(dead_code)]
    status_label: gtk4::Label,
    #[allow(dead_code)]
    speed_label: gtk4::Label,
}

impl WriteProgress {
    /// Create a new progress display.
    pub fn new() -> Self {
        let box_widget = gtk4::Box::new(gtk4::Orientation::Vertical, 4);

        let status_label = gtk4::Label::new(Some("Ready"));
        status_label.set_halign(gtk4::Align::Start);
        status_label.add_css_class("heading");

        let progress_bar = gtk4::ProgressBar::new();
        progress_bar.set_show_text(true);

        let speed_label = gtk4::Label::new(Some(""));
        speed_label.set_halign(gtk4::Align::Start);
        speed_label.add_css_class("dim-label");

        box_widget.append(&status_label);
        box_widget.append(&progress_bar);
        box_widget.append(&speed_label);

        Self {
            box_widget,
            progress_bar,
            status_label,
            speed_label,
        }
    }

    /// Get the widget.
    pub fn widget(&self) -> &gtk4::Box {
        &self.box_widget
    }

    /// Get the progress bar (for direct fraction updates from signal handlers).
    pub fn progress_bar(&self) -> &gtk4::ProgressBar {
        &self.progress_bar
    }

    /// Get the status label (for direct text updates from signal handlers).
    pub fn status_label(&self) -> &gtk4::Label {
        &self.status_label
    }

    /// Update the progress display.
    #[allow(dead_code)]
    pub fn update(&self, progress: f64, status: &str, speed: &str) {
        self.progress_bar.set_fraction(progress);
        self.status_label.set_text(status);
        self.speed_label.set_text(speed);
    }

    /// Reset the progress display.
    #[allow(dead_code)]
    pub fn reset(&self) {
        self.progress_bar.set_fraction(0.0);
        self.status_label.set_text("Ready");
        self.speed_label.set_text("");
    }
}

impl Default for WriteProgress {
    fn default() -> Self {
        Self::new()
    }
}
