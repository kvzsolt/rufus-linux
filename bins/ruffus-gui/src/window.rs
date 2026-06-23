//! Main application window for Ruffus.
//!
//! The window layout follows Rufus's design:
//!
//! ```text
//! ┌─────────────────────────────────────────────────┐
//! │  Ruffus — Bootable USB Creator                  │
//! ├─────────────────────────────────────────────────┤
//! │                                                  │
//! │  Device:     [▼ SanDisk Ultra Fit 32GB     ]    │
//! │  Boot selection: [▼ /path/to/image.iso     ]    │
//! │  Partition scheme: [▼ GPT                 ]     │
//! │  Target system: [▼ UEFI (non-CSM)        ]     │
//! │  File system: [▼ FAT32                   ]     │
//! │                                                  │
//! │  ┌──────────────────────────────────────────┐   │
//! │  │  Device: /dev/sdb                        │   │
//! │  │  Vendor: SanDisk  Model: Ultra Fit       │   │
//! │  │  Size: 32 GB  Serial: 4C530001...        │   │
//! │  │  USB 3.0  │  Current: MBR / FAT32       │   │
//! │  └──────────────────────────────────────────┘   │
//! │                                                  │
//! │  [Show advanced format options]                  │
//! │                                                  │
//! │  ┌────────────────────────────────────────────┐ │
//! │  │  ████████████░░░░░░░░░░░  45%  12.3 MB/s   │ │
//! │  └────────────────────────────────────────────┘ │
//! │                                                  │
//! │              [ START ]                           │
//! │                                                  │
//! └─────────────────────────────────────────────────┘
//! ```

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

use crate::widgets::{
    device_selector::DeviceSelector,
    filesystem_selector::FilesystemSelector,
    image_picker::ImagePicker,
    partition_scheme_selector::PartitionSchemeSelector,
    write_progress::WriteProgress,
};

/// The main application window.
pub struct MainWindow {
    #[allow(dead_code)]
    window: adw::ApplicationWindow,
    device_selector: DeviceSelector,
    image_picker: ImagePicker,
    #[allow(dead_code)]
    partition_scheme_selector: PartitionSchemeSelector,
    #[allow(dead_code)]
    filesystem_selector: FilesystemSelector,
    progress: WriteProgress,
    start_button: gtk4::Button,
    info_row: adw::ActionRow,
}

impl MainWindow {
    /// Create and show the main window.
    pub fn new(app: &adw::Application, advanced: bool) -> Result<(), String> {
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Ruffus")
            .default_width(600)
            .default_height(700)
            .build();

        // Create widget instances
        let device_selector = DeviceSelector::new();
        let image_picker = ImagePicker::new();
        let partition_scheme_selector = PartitionSchemeSelector::new();
        let filesystem_selector = FilesystemSelector::new();
        let progress = WriteProgress::new();

        // START button
        let start_button = gtk4::Button::with_label("START");
        start_button.add_css_class("suggested-action");
        start_button.add_css_class("pill");
        start_button.set_halign(gtk4::Align::Center);
        start_button.set_margin_top(12);
        start_button.set_sensitive(false); // Disabled until device + image selected

        // Device info card
        let info_row = adw::ActionRow::new();
        info_row.set_title("No device selected");
        info_row.set_subtitle("Select a USB drive above to see details");

        // Build the layout
        let content = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        content.set_margin_top(24);
        content.set_margin_bottom(24);
        content.set_margin_start(24);
        content.set_margin_end(24);

        // Header
        let header = adw::HeaderBar::new();

        // Device section
        let device_group = adw::PreferencesGroup::new();
        device_group.set_title("Device");
        device_group.add(device_selector.widget());
        content.append(&device_group);

        // Image section
        let image_group = adw::PreferencesGroup::new();
        image_group.set_title("Boot selection");
        image_group.add(image_picker.widget());
        content.append(&image_group);

        // Options section
        let options_group = adw::PreferencesGroup::new();
        options_group.set_title("Partition scheme and target system");
        options_group.add(partition_scheme_selector.widget());
        options_group.add(filesystem_selector.widget());

        if advanced {
            let write_mode_row = adw::ComboRow::new();
            write_mode_row.set_title("Write mode");
            write_mode_row.set_subtitle("ISO extraction or DD mode");
            options_group.add(&write_mode_row);
        }
        content.append(&options_group);

        // Device info card
        let info_group = adw::PreferencesGroup::new();
        info_group.set_title("Device information");
        info_group.add(&info_row);
        content.append(&info_group);

        // Progress section
        let progress_group = adw::PreferencesGroup::new();
        progress_group.set_title("Progress");
        progress_group.add(progress.widget());
        content.append(&progress_group);

        // Start button
        content.append(&start_button);

        // Assemble window
        let main_box = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        main_box.append(&header);
        main_box.append(&content);

        let scrolled = gtk4::ScrolledWindow::new();
        scrolled.set_child(Some(&main_box));
        scrolled.set_vexpand(true);

        window.set_content(Some(&scrolled));
        window.present();

        let main_window = MainWindow {
            window,
            device_selector,
            image_picker,
            partition_scheme_selector,
            filesystem_selector,
            progress,
            start_button: start_button.clone(),
            info_row: info_row.clone(),
        };

        // Wire up signals
        main_window.connect_signals();

        // Store the main window so it lives as long as the app
        // We leak it intentionally — it lives for the app lifetime
        std::mem::forget(main_window);

        Ok(())
    }

    fn connect_signals(&self) {
        // Device selector: update info card when selection changes
        let info_row = self.info_row.clone();
        let start_button = self.start_button.clone();
        self.device_selector.widget().connect_notify_local(
            Some("selected-item"),
            move |_widget, _pspec| {
                let idx = _widget.selected();
                if idx > 0 {
                    info_row.set_title("Device selected");
                    info_row.set_subtitle("Ready to write");
                    start_button.set_sensitive(true);
                } else {
                    info_row.set_title("No device selected");
                    info_row.set_subtitle("Select a USB drive above to see details");
                    start_button.set_sensitive(false);
                }
            },
        );

        // Image picker: file chooser dialog on SELECT button
        let image_picker_widget = self.image_picker.widget().clone();
        let start_button_clone = self.start_button.clone();
        let info_row_clone = self.info_row.clone();

        self.image_picker.button().connect_clicked(move |_| {
            let filter = gtk4::FileFilter::new();
            filter.set_name(Some("Disk images"));
            filter.add_pattern("*.iso");
            filter.add_pattern("*.img");
            filter.add_pattern("*.bin");
            filter.add_pattern("*.ISO");
            filter.add_pattern("*.IMG");
            filter.add_pattern("*.BIN");

            let dialog = gtk4::FileChooserDialog::new(
                Some("Select bootable image"),
                None::<&gtk4::Window>,
                gtk4::FileChooserAction::Open,
                &[("Cancel", gtk4::ResponseType::Cancel), ("Open", gtk4::ResponseType::Accept)],
            );

            dialog.add_filter(&filter);

            let row = image_picker_widget.clone();
            let button = start_button_clone.clone();
            let info = info_row_clone.clone();

            dialog.connect_response(move |dlg, response| {
                if response == gtk4::ResponseType::Accept {
                    if let Some(file) = dlg.file() {
                        if let Some(path) = file.path() {
                            let path_str = path.to_string_lossy().to_string();
                            row.set_subtitle(&path_str);
                            button.set_sensitive(true);
                            info.set_subtitle("Image selected — ready to write");
                        }
                    }
                }
                dlg.close();
            });

            dialog.present();
        });

        // START button: show confirmation dialog
        let progress_widget = self.progress.widget().clone();
        let info_row_clone2 = self.info_row.clone();

        self.start_button.connect_clicked(move |_| {
            // Build a confirmation message dialog
            let dialog = gtk4::MessageDialog::builder()
                .modal(true)
                .message_type(gtk4::MessageType::Warning)
                .buttons(gtk4::ButtonsType::Cancel)
                .text("Write to device")
                .secondary_text(
                    "WARNING: This will destroy all data on the selected device.\n\nAre you sure you want to proceed?"
                )
                .build();

            // Add a "Write" button with destructive styling
            let write_button = dialog.add_button("Write", gtk4::ResponseType::Accept);
            write_button.add_css_class("destructive-action");

            let progress = progress_widget.clone();
            let info = info_row_clone2.clone();

            dialog.connect_response(move |dlg, response| {
                if response == gtk4::ResponseType::Accept {
                    // User confirmed — start the job
                    tracing::info!("User confirmed write operation");
                    // TODO: Send job plan to ruffus-helper over D-Bus
                    // For now, simulate progress
                    progress.queue_allocate();
                    info.set_title("Writing...");
                    info.set_subtitle("Job submitted to helper");
                }
                dlg.close();
            });

            dialog.present();
        });
    }
}