//! Main application window for Ruffus.
//!
//! Single-binary architecture: the window holds an optional JobExecutor
//! that directly performs device operations when running as root.

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::sync::Arc;
use tokio::sync::Mutex;

use crate::executor::JobExecutor;
use crate::widgets::{
    device_selector::DeviceSelector,
    filesystem_selector::FilesystemSelector,
    image_picker::ImagePicker,
    partition_scheme_selector::PartitionSchemeSelector,
    write_progress::WriteProgress,
};
use ruffus_core::types::*;
use ruffus_core::traits::{JobPlanner, MediaInspector};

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
    executor: Arc<Mutex<Option<JobExecutor>>>,
    selected_device: Arc<Mutex<Option<DeviceInfo>>>,
    selected_image_path: Arc<Mutex<Option<String>>>,
}

impl MainWindow {
    /// Create and show the main window.
    pub fn new(app: &adw::Application, args: &crate::Args) -> Result<(), String> {
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Ruffus")
            .default_width(600)
            .default_height(700)
            .build();

        let is_root = nix::unistd::geteuid().is_root();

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
        start_button.set_sensitive(false);

        // Device info card
        let info_row = adw::ActionRow::new();
        info_row.set_title(if is_root { "Scanning for devices..." } else { "No device selected" });
        info_row.set_subtitle(if is_root { "Probing removable drives" } else { "Run as root to write to devices" });

        // Build layout
        let content = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        content.set_margin_top(24);
        content.set_margin_bottom(24);
        content.set_margin_start(24);
        content.set_margin_end(24);

        let header = adw::HeaderBar::new();

        // Show privilege badge if not root
        if !is_root {
            let banner = adw::Banner::builder()
                .title("Not running as root — click START to elevate via pkexec")
                .revealed(true)
                .button_label("Restart as root")
                .build();

            // Wire banner button to relaunch via pkexec
            let banner_clone = banner.clone();
            banner.connect_button_clicked(move |_| {
                relaunch_as_root();
                banner_clone.set_revealed(false);
            });

            // Can't add banner directly to content box — add to main_box in window
            // We'll handle this below
            content.append(&banner);
        }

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

        if args.advanced {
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

        // Pre-select image if provided via CLI
        if let Some(ref image_path) = args.image {
            image_picker.widget().set_subtitle(image_path);
        }

        // Initialize executor if root
        let executor: Arc<Mutex<Option<JobExecutor>>> = Arc::new(Mutex::new(None));
        let selected_device: Arc<Mutex<Option<DeviceInfo>>> = Arc::new(Mutex::new(None));
        let selected_image_path: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

        if is_root {
            let executor_clone = executor.clone();
            let device_selector_clone = device_selector.widget().clone();
            let info_row_clone = info_row.clone();

            glib::idle_add_local_once(move || {
                let executor_clone = executor_clone.clone();
                let device_selector_clone = device_selector_clone.clone();
                let info_row_clone = info_row_clone.clone();
                glib::spawn_future_local(async move {
                    match JobExecutor::default_linux().await {
                        Ok(exec) => {
                            // List devices
                            match exec.list_devices().await {
                                Ok(devices) => {
                                    if devices.is_empty() {
                                        info_row_clone.set_title("No removable devices found");
                                        info_row_clone.set_subtitle("Insert a USB drive and click refresh");
                                    } else {
                                        let names: Vec<String> = devices.iter().map(|d| {
                                            format!("{} — {} ({})",
                                                d.vendor.as_deref().unwrap_or("Unknown"),
                                                d.model.as_deref().unwrap_or(""),
                                                format_size(d.size_bytes))
                                        }).collect();
                                        // Store devices for selection lookup
                                        // For now just update the combo row
                                        let model = gtk4::StringList::new(
                                            &names.iter().map(|s| s.as_str()).collect::<Vec<_>>()
                                        );
                                        device_selector_clone.set_model(Some(&model));
                                        info_row_clone.set_title(&format!("Found {} device(s)", devices.len()));
                                        info_row_clone.set_subtitle("Select a device above");
                                    }
                                }
                                Err(e) => {
                                    info_row_clone.set_title("Device probe failed");
                                    info_row_clone.set_subtitle(&e.to_string());
                                }
                            }
                            *executor_clone.lock().await = Some(exec);
                        }
                        Err(e) => {
                            info_row_clone.set_title("Failed to initialize");
                            info_row_clone.set_subtitle(&e.to_string());
                        }
                    }
                });
            });
        }

        let main_window = MainWindow {
            window,
            device_selector,
            image_picker,
            partition_scheme_selector,
            filesystem_selector,
            progress,
            start_button: start_button.clone(),
            info_row: info_row.clone(),
            executor,
            selected_device,
            selected_image_path,
        };

        main_window.connect_signals();
        std::mem::forget(main_window);

        Ok(())
    }

    fn connect_signals(&self) {
        // Device selector: update info when selection changes
        let info_row = self.info_row.clone();
        let start_button = self.start_button.clone();
        let _selected_device = self.selected_device.clone();

        self.device_selector.widget().connect_notify_local(
            Some("selected-item"),
            move |widget, _pspec| {
                let idx = widget.selected();
                if idx > 0 {
                    info_row.set_title("Device selected");
                    info_row.set_subtitle("Ready to write");
                    start_button.set_sensitive(true);
                } else {
                    info_row.set_title("No device selected");
                    info_row.set_subtitle("Select a USB drive above");
                    start_button.set_sensitive(false);
                }
            },
        );

        // Image picker: file chooser dialog
        let image_picker_widget = self.image_picker.widget().clone();
        let start_button_clone = self.start_button.clone();
        let info_row_clone = self.info_row.clone();
        let selected_image_path = self.selected_image_path.clone();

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
            let img_path = selected_image_path.clone();

            dialog.connect_response(move |dlg, response| {
                if response == gtk4::ResponseType::Accept {
                    if let Some(file) = dlg.file() {
                        if let Some(path) = file.path() {
                            let path_str = path.to_string_lossy().to_string();
                            row.set_subtitle(&path_str);
                            button.set_sensitive(true);
                            info.set_subtitle("Image selected — ready to write");

                            // Store path and spawn inspection
                            let img_path = img_path.clone();
                            glib::spawn_future_local(async move {
                                *img_path.lock().await = Some(path_str);
                            });
                        }
                    }
                }
                dlg.close();
            });

            dialog.present();
        });

        // START button: confirm and execute
        let executor = self.executor.clone();
        let progress = self.progress.widget().clone();
        let info_row = self.info_row.clone();
        let selected_device = self.selected_device.clone();
        let selected_image_path = self.selected_image_path.clone();
        let partition_scheme = self.partition_scheme_selector.widget().clone();
        let filesystem = self.filesystem_selector.widget().clone();
        let is_root = nix::unistd::geteuid().is_root();

        self.start_button.connect_clicked(move |_| {
            if !is_root {
                // Relaunch as root via pkexec
                relaunch_as_root();
                return;
            }

            // Show confirmation dialog
            let dialog = gtk4::MessageDialog::builder()
                .modal(true)
                .message_type(gtk4::MessageType::Warning)
                .buttons(gtk4::ButtonsType::Cancel)
                .text("Write to device")
                .secondary_text("WARNING: This will destroy all data on the selected device.\n\nAre you sure you want to proceed?")
                .build();

            let write_button = dialog.add_button("Write", gtk4::ResponseType::Accept);
            write_button.add_css_class("destructive-action");

            let executor = executor.clone();
            let progress = progress.clone();
            let info = info_row.clone();
            let selected_device = selected_device.clone();
            let selected_image_path = selected_image_path.clone();
            let partition_scheme = partition_scheme.clone();
            let filesystem = filesystem.clone();

            dialog.connect_response(move |dlg, response| {
                if response == gtk4::ResponseType::Accept {
                    tracing::info!("User confirmed write operation");
                    info.set_title("Preparing job...");
                    info.set_subtitle("Planning and validating");

                    let executor = executor.clone();
                    let _progress = progress.clone();
                    let info = info.clone();
                    let selected_device = selected_device.clone();
                    let selected_image_path = selected_image_path.clone();
                    let partition_scheme = partition_scheme.clone();
                    let filesystem = filesystem.clone();

                    glib::spawn_future_local(async move {
                        // Get selected device and image
                        let device = selected_device.lock().await.clone();
                        let image_path = selected_image_path.lock().await.clone();

                        let Some(device) = device else {
                            info.set_title("Error");
                            info.set_subtitle("No device selected");
                            return;
                        };
                        let Some(image_path) = image_path else {
                            info.set_title("Error");
                            info.set_subtitle("No image selected");
                            return;
                        };

                        // Inspect image
                        let inspector = ruffus_media_inspector::IsoInspector::new();
                        let image_info = match inspector.inspect_image(&image_path).await {
                            Ok(info) => info,
                            Err(e) => {
                                info.set_title("Image inspection failed");
                                info.set_subtitle(&e.to_string());
                                return;
                            }
                        };

                        // Plan job
                        let planner = ruffus_job_planner::Planner::new();
                        let scheme = match partition_scheme.selected() {
                            0 => PartitionScheme::Gpt,
                            _ => PartitionScheme::Mbr,
                        };
                        let fs = match filesystem.selected() {
                            0 => FilesystemType::Fat32,
                            1 => FilesystemType::Ntfs,
                            2 => FilesystemType::Exfat,
                            3 => FilesystemType::Ext4,
                            _ => FilesystemType::Udf,
                        };

                        let selections = ruffus_core::traits::UserSelections {
                            partition_scheme: scheme,
                            target_system: if scheme == PartitionScheme::Gpt {
                                TargetSystem::Uefi
                            } else {
                                TargetSystem::Bios
                            },
                            filesystem: fs,
                            write_mode: None,
                            persistence: false,
                            persistence_size: None,
                        };

                        let plan = match planner.plan_job(&device, &image_info, selections).await {
                            Ok(plan) => plan,
                            Err(e) => {
                                info.set_title("Job planning failed");
                                info.set_subtitle(&e.to_string());
                                return;
                            }
                        };

                        // Execute
                        info.set_title("Writing...");
                        info.set_subtitle(&format!("{} steps", plan.steps.len()));

                        let mut exec_guard = executor.lock().await;
                        if let Some(ref mut exec) = *exec_guard {
                            match exec.execute_job(plan).await {
                                Ok(()) => {
                                    info.set_title("Complete");
                                    info.set_subtitle("Image written successfully");
                                }
                                Err(e) => {
                                    info.set_title("Failed");
                                    info.set_subtitle(&e.to_string());
                                }
                            }
                        } else {
                            info.set_title("Error");
                            info.set_subtitle("Executor not initialized");
                        }
                    });
                }
                dlg.close();
            });

            dialog.present();
        });
    }
}

/// Relaunch the current binary as root via pkexec.
///
/// Preserves display server environment variables so the GUI can
/// connect to the same Wayland/X11 session.
fn relaunch_as_root() {
    let current_exe = match std::env::current_exe() {
        Ok(path) => path,
        Err(e) => {
            tracing::error!("Cannot determine current executable: {}", e);
            return;
        }
    };

    let exe_str = current_exe.to_string_lossy().to_string();

    // Collect current args to pass through (minus --privileged which we'll add)
    let mut args: Vec<String> = std::env::args().skip(1).filter(|a| a != "--privileged").collect();
    args.push("--privileged".to_string());

    // pkexec runs in a minimal environment — we need to preserve display
    // server variables so GTK can connect to the user's session.
    let display_env_keys = [
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "XAUTHORITY",
        "XDG_RUNTIME_DIR",
        "XDG_SESSION_TYPE",
        "XDG_SESSION_DESKTOP",
        "DBUS_SESSION_BUS_ADDRESS",
        "LANG",
        "LC_ALL",
    ];

    let mut env_vars: Vec<(String, String)> = Vec::new();
    for key in &display_env_keys {
        if let Ok(val) = std::env::var(key) {
            env_vars.push((key.to_string(), val));
        }
    }

    tracing::info!("Relaunching as root via pkexec: {} {}", exe_str, args.join(" "));

    // Build the pkexec command with environment preservation.
    // pkexec itself doesn't support --env passthrough directly, so we use
    // `env` as a wrapper: pkexec env KEY=VAL ... ruffus --privileged
    let mut cmd = std::process::Command::new("pkexec");
    cmd.arg("env");
    for (k, v) in &env_vars {
        cmd.arg(format!("{}={}", k, v));
    }
    cmd.arg(&exe_str);
    cmd.args(&args);

    match cmd.spawn() {
        Ok(child) => {
            tracing::info!("pkexec spawned child PID {}", child.id());
            // Don't exit immediately — wait for the pkexec child to finish.
            // The pkexec dialog will show, user authenticates, and the
            // privileged ruffus instance runs. When it exits, we exit.
            // We do this in a background thread so the GTK main loop can
            // continue running until the privileged instance appears.
            std::thread::spawn(move || {
                let _ = child.wait_with_output();
            });
            // Exit the current unprivileged instance after a short delay
            // to give pkexec time to show its dialog
            glib::timeout_add_local_once(std::time::Duration::from_millis(500), move || {
                std::process::exit(0);
            });
        }
        Err(e) => {
            tracing::error!("Failed to relaunch via pkexec: {}", e);
        }
    }
}

/// Format bytes as human-readable size.
fn format_size(bytes: u64) -> String {
    const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];
    let mut size = bytes as f64;
    let mut unit_idx = 0;
    while size >= 1024.0 && unit_idx < UNITS.len() - 1 {
        size /= 1024.0;
        unit_idx += 1;
    }
    if unit_idx == 0 {
        format!("{} {}", bytes, UNITS[0])
    } else {
        format!("{:.1} {}", size, UNITS[unit_idx])
    }
}