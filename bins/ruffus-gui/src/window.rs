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

/// The main application window.
pub struct MainWindow {
    window: adw::ApplicationWindow,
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

        // Create the main content area
        let content = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        content.set_margin_top(24);
        content.set_margin_bottom(24);
        content.set_margin_start(24);
        content.set_margin_end(24);

        // Header
        let header = adw::HeaderBar::new();

        // Device selector section
        let device_group = create_device_section();
        content.append(&device_group);

        // Image picker section
        let image_group = create_image_section();
        content.append(&image_group);

        // Options section
        let options_group = create_options_section(advanced);
        content.append(&options_group);

        // Device info card
        let info_card = create_device_info_card();
        content.append(&info_card);

        // Progress section
        let progress_section = create_progress_section();
        content.append(&progress_section);

        // Start button
        let start_button = gtk4::Button::with_label("START");
        start_button.add_css_class("suggested-action");
        start_button.add_css_class("pill");
        start_button.set_halign(gtk4::Align::Center);
        start_button.set_margin_top(12);
        content.append(&start_button);

        // Set up the window content
        let main_box = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        main_box.append(&header);
        main_box.append(&content);

        let scrolled = gtk4::ScrolledWindow::new();
        scrolled.set_child(Some(&main_box));
        scrolled.set_vexpand(true);

        window.set_content(Some(&scrolled));
        window.present();

        Ok(())
    }
}

fn create_device_section() -> gtk4::Widget {
    let group = adw::PreferencesGroup::new();
    group.set_title("Device");

    let row = adw::ComboRow::new();
    row.set_title("Drive");
    row.set_subtitle("Select a USB drive");
    group.add(&row);

    group.upcast()
}

fn create_image_section() -> gtk4::Widget {
    let group = adw::PreferencesGroup::new();
    group.set_title("Boot selection");

    let row = adw::ActionRow::new();
    row.set_title("Image");
    row.set_subtitle("Select a bootable image");

    let button = gtk4::Button::with_label("SELECT");
    button.add_css_class("suggested-action");
    button.set_valign(gtk4::Align::Center);
    row.add_suffix(&button);

    group.add(&row);

    group.upcast()
}

fn create_options_section(advanced: bool) -> gtk4::Widget {
    let group = adw::PreferencesGroup::new();
    group.set_title("Partition scheme and target system");

    let partition_row = adw::ComboRow::new();
    partition_row.set_title("Partition scheme");
    partition_row.set_subtitle("GPT or MBR");
    group.add(&partition_row);

    let target_row = adw::ComboRow::new();
    target_row.set_title("Target system");
    target_row.set_subtitle("UEFI or BIOS");
    group.add(&target_row);

    let fs_row = adw::ComboRow::new();
    fs_row.set_title("File system");
    fs_row.set_subtitle("FAT32, NTFS, exFAT");
    group.add(&fs_row);

    if advanced {
        let write_mode_row = adw::ComboRow::new();
        write_mode_row.set_title("Write mode");
        write_mode_row.set_subtitle("ISO extraction or DD mode");
        group.add(&write_mode_row);
    }

    group.upcast()
}

fn create_device_info_card() -> gtk4::Widget {
    let group = adw::PreferencesGroup::new();
    group.set_title("Device information");

    let card = adw::ActionRow::new();
    card.set_title("No device selected");
    card.set_subtitle("Select a USB drive above to see details");
    group.add(&card);

    group.upcast()
}

fn create_progress_section() -> gtk4::Widget {
    let box_ = gtk4::Box::new(gtk4::Orientation::Vertical, 6);

    let label = gtk4::Label::new(Some("Ready"));
    label.set_halign(gtk4::Align::Start);
    box_.append(&label);

    let progress = gtk4::ProgressBar::new();
    progress.set_fraction(0.0);
    progress.set_show_text(true);
    box_.append(&progress);

    box_.upcast()
}
