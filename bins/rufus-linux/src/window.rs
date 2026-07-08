//! Main application window for Rufus.
//!
//! Unprivileged GUI: lists devices via UDisks2 on the system bus (readable
//! by any active user), and elevates only the write by re-invoking the same
//! binary as `pkexec rufus-linux --helper` with a serialized `JobPlan` on stdin.

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::sync::Arc;
use tokio::sync::Mutex;

use crate::widgets::{
    device_selector::DeviceSelector, filesystem_selector::FilesystemSelector,
    image_picker::ImagePicker, partition_scheme_selector::PartitionSchemeSelector,
    write_progress::WriteProgress,
};
use rufus_core::traits::{DeviceProbe, JobPlanner, MediaInspector};
use rufus_core::types::*;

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
    /// Most recent device-probe results, in combo-row display order.
    /// Index 0 of the combo row is the "No device selected" placeholder,
    /// so real devices begin at index 1 here.
    discovered_devices: Arc<Mutex<Vec<DeviceInfo>>>,
    selected_device: Arc<Mutex<Option<DeviceInfo>>>,
    selected_image_path: Arc<Mutex<Option<String>>>,
    /// Tokio runtime handle for spawning async I/O (zbus/UDisks2, tokio::fs,
    /// tokio::process) from within `glib::spawn_future_local` on the GLib
    /// main thread. The `enter()` guard makes zbus find the runtime's reactor.
    runtime: tokio::runtime::Handle,
}

impl MainWindow {
    /// Create and show the main window.
    ///
    /// Named `present` rather than `new` because this method does not return
    /// `Self` — the window is constructed, wired up, shown, and then
    /// `std::mem::forget`-ed so its GTK signal handlers stay alive for the
    /// lifetime of the process. The caller never owns a `MainWindow` value.
    pub fn present(
        app: &adw::Application,
        args: &crate::Args,
        runtime: &tokio::runtime::Handle,
    ) -> Result<(), String> {
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Rufus")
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
        start_button.set_sensitive(false);

        // Device info card
        let info_row = adw::ActionRow::new();
        // Listing runs unprivileged (UDisks2 system bus is readable by any
        // active user), so the initial state is always "scanning" regardless
        // of whether we're root.
        info_row.set_title("Scanning for devices...");
        info_row.set_subtitle("Probing removable drives");

        // Build layout
        let content = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        content.set_margin_top(24);
        content.set_margin_bottom(24);
        content.set_margin_start(24);
        content.set_margin_end(24);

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

        // Pre-select image if provided via CLI
        if let Some(ref image_path) = args.image {
            image_picker.widget().set_subtitle(image_path);
        }

        let discovered_devices: Arc<Mutex<Vec<DeviceInfo>>> = Arc::new(Mutex::new(Vec::new()));
        let selected_device: Arc<Mutex<Option<DeviceInfo>>> = Arc::new(Mutex::new(None));
        let selected_image_path: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

        // Probe removable devices BEFORE presenting the window, and populate
        // the device `adw::ComboRow` with a fresh `StringList` at
        // construction-time-equivalent.
        //
        // Why not defer to an idle callback like the earlier design did:
        // populating an `adw::ComboRow`'s model *after* the widget has been
        // mapped (window.present()) leaves the row non-interactive in this
        // libadwaita version — it renders but ignores clicks. The
        // partition-scheme/filesystem combos, which are populated at
        // construction and never touched again, are clickable. So we probe
        // synchronously here, before `present()`, exactly matching the working
        // pattern. The window's appearance is delayed briefly; a 5s timeout
        // bounds worst-case latency so a hung system bus never freezes the app.
        let _enter = runtime.enter();
        let devices = runtime.block_on(async {
            tokio::time::timeout(std::time::Duration::from_secs(5), async {
                let probe = rufus_device_probe::Udisks2Probe::new().await?;
                probe.list_removable_devices().await
            })
            .await
        });
        drop(_enter);

        match devices {
            Ok(Ok(probe_devices)) => {
                let mut labels: Vec<String> = vec!["No device selected".to_string()];
                for d in &probe_devices {
                    labels.push(format!(
                        "{} — {} ({})",
                        d.vendor.as_deref().unwrap_or("Unknown"),
                        d.model.as_deref().unwrap_or(""),
                        format_size(d.size_bytes)
                    ));
                }
                let model =
                    gtk4::StringList::new(&labels.iter().map(|s| s.as_str()).collect::<Vec<_>>());
                device_selector.widget().set_model(Some(&model));
                device_selector.widget().set_selected(0);
                *discovered_devices.blocking_lock() = probe_devices;
                let count = labels.len() - 1;
                info_row.set_title(&format!("Found {} device(s)", count));
                info_row.set_subtitle("Select a device above");
            }
            Ok(Err(e)) => {
                info_row.set_title("Device probe failed");
                info_row.set_subtitle(&e.to_string());
            }
            Err(_) => info_row.set_subtitle("Device probe timed out (system bus unresponsive)"),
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
            discovered_devices,
            selected_device,
            selected_image_path,
            runtime: runtime.clone(),
        };

        main_window.connect_signals();
        main_window.show();
        std::mem::forget(main_window);

        Ok(())
    }

    /// Show the window. Must be called after the device combo has been
    /// populated, so the row is mapped already-interactive as one unit.
    pub fn show(&self) {
        self.window.present();
    }

    fn connect_signals(&self) {
        // Device selector: update info when selection changes
        let info_row = self.info_row.clone();
        let start_button = self.start_button.clone();
        let discovered_devices = self.discovered_devices.clone();
        let selected_device = self.selected_device.clone();
        let selected_image_for_device = self.selected_image_path.clone();

        self.device_selector.widget().connect_notify_local(
            Some("selected-item"),
            move |widget, _pspec| {
                let idx = widget.selected() as usize;
                if idx == 0 {
                    info_row.set_title("No device selected");
                    info_row.set_subtitle("Select a USB drive above");
                    start_button.set_sensitive(false);
                    // Best-effort clear; spawn a micro-task to avoid blocking the
                    // signal handler on the async mutex.
                    let selected_device = selected_device.clone();
                    glib::spawn_future_local(async move {
                        *selected_device.lock().await = None;
                    });
                    return;
                }

                // Map the 1-based combo index back to a discovered DeviceInfo.
                // The combo row is laid out as [placeholder, dev0, dev1, …],
                // so combo index N corresponds to discovered_devices[N-1].
                let discovered = discovered_devices.clone();
                let selected = selected_device.clone();
                let selected_image = selected_image_for_device.clone();
                let info = info_row.clone();
                let button = start_button.clone();
                glib::spawn_future_local(async move {
                    let guard = discovered.lock().await;
                    let dev = guard.get(idx - 1).cloned();
                    drop(guard);
                    if let Some(dev) = dev {
                        info.set_title("Device selected");
                        *selected.lock().await = Some(dev);
                        let has_image = selected_image.lock().await.is_some();
                        button.set_sensitive(has_image);
                        if has_image {
                            info.set_subtitle("Ready to write");
                        } else {
                            info.set_subtitle("Select a boot image");
                        }
                    } else {
                        // Index out of range — probe list shrank or stale signal.
                        info.set_title("No device selected");
                        info.set_subtitle("Select a USB drive above");
                        button.set_sensitive(false);
                        *selected.lock().await = None;
                    }
                });
            },
        );

        // Image picker: file chooser dialog
        let image_picker_widget = self.image_picker.widget().clone();
        let start_button_clone = self.start_button.clone();
        let info_row_clone = self.info_row.clone();
        let selected_image_path = self.selected_image_path.clone();
        let selected_device_for_image = self.selected_device.clone();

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
                &[
                    ("Cancel", gtk4::ResponseType::Cancel),
                    ("Open", gtk4::ResponseType::Accept),
                ],
            );

            dialog.add_filter(&filter);

            let row = image_picker_widget.clone();
            let button = start_button_clone.clone();
            let info = info_row_clone.clone();
            let img_path = selected_image_path.clone();
            let selected_device = selected_device_for_image.clone();

            dialog.connect_response(move |dlg, response| {
                if response == gtk4::ResponseType::Accept {
                    if let Some(file) = dlg.file() {
                        if let Some(path) = file.path() {
                            let path_str = path.to_string_lossy().to_string();
                            row.set_subtitle(&path_str);

                            // Store path and spawn inspection
                            let img_path = img_path.clone();
                            let selected_device = selected_device.clone();
                            let button = button.clone();
                            let info = info.clone();
                            glib::spawn_future_local(async move {
                                *img_path.lock().await = Some(path_str);
                                let has_device = selected_device.lock().await.is_some();
                                button.set_sensitive(has_device);
                                if has_device {
                                    info.set_subtitle("Image selected — ready to write");
                                } else {
                                    info.set_subtitle("Image selected — select a USB drive");
                                }
                            });
                        }
                    }
                }
                dlg.close();
            });

            dialog.present();
        });

        // START button: confirm and execute
        let progress_bar = self.progress.progress_bar().clone();
        let status_label = self.progress.status_label().clone();
        let info_row = self.info_row.clone();
        let selected_device = self.selected_device.clone();
        let selected_image_path = self.selected_image_path.clone();
        let partition_scheme = self.partition_scheme_selector.widget().clone();
        let filesystem = self.filesystem_selector.widget().clone();
        let runtime = self.runtime.clone();

        self.start_button.connect_clicked(move |_| {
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

            let progress_bar = progress_bar.clone();
            let status_label = status_label.clone();
            let info = info_row.clone();
            let selected_device = selected_device.clone();
            let selected_image_path = selected_image_path.clone();
            let partition_scheme = partition_scheme.clone();
            let filesystem = filesystem.clone();
            let runtime = runtime.clone();

            dialog.connect_response(move |dlg, response| {
                if response == gtk4::ResponseType::Accept {
                    tracing::info!("User confirmed write operation");
                    info.set_title("Preparing job...");
                    info.set_subtitle("Planning and validating");

                    let progress_bar = progress_bar.clone();
                    let status_label = status_label.clone();
                    let info = info.clone();
                    let selected_device = selected_device.clone();
                    let selected_image_path = selected_image_path.clone();
                    let partition_scheme = partition_scheme.clone();
                    let filesystem = filesystem.clone();
                    let runtime = runtime.clone();

                    glib::spawn_future_local(async move {
                        // Enter the tokio runtime context for the duration of
                        // this future so zbus / tokio::fs / tokio::process
                        // find the reactor. The guard must live as long as
                        // the future, so hold it here at the top of the async
                        // block.
                        let _enter = runtime.enter();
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
                        let inspector = rufus_media_inspector::IsoInspector::new();
                        let image_info = match inspector.inspect_image(&image_path).await {
                            Ok(info) => info,
                            Err(e) => {
                                info.set_title("Image inspection failed");
                                info.set_subtitle(&e.to_string());
                                return;
                            }
                        };

                        // Plan job
                        let planner = rufus_job_planner::Planner::new();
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

                        let selections = rufus_core::traits::UserSelections {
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

                        // Serialize the plan and hand it to the privileged
                        // helper over stdin. We re-invoke the SAME binary via
                        // `pkexec <self> --helper`: that mode reads the
                        // JobPlan from stdin, runs the destructive operations
                        // as root, and streams step progress back on stdout.
                        // The GUI stays unprivileged throughout — only the
                        // write is elevated. `current_exe()` resolves the
                        // actual path (works for `cargo run`, debug/release
                        // builds, and the installed binary alike).
                        let plan_json = match serde_json::to_string(&plan) {
                            Ok(s) => s,
                            Err(e) => {
                                info.set_title("Internal error");
                                info.set_subtitle(format!("Serialize plan: {e}").as_str());
                                return;
                            }
                        };
                        info.set_title("Authenticating...");
                        info.set_subtitle("Enter your password to write as root");

                        let current_exe = match std::env::current_exe() {
                            Ok(p) => p,
                            Err(e) => {
                                info.set_title("Internal error");
                                info.set_subtitle(format!("current_exe: {e}").as_str());
                                return;
                            }
                        };

                        let mut cmd = tokio::process::Command::new("pkexec");
                        cmd.arg(current_exe).arg("--helper");
                        cmd.stdin(std::process::Stdio::piped())
                            .stdout(std::process::Stdio::piped())
                            .stderr(std::process::Stdio::inherit());

                        let mut child = match cmd.spawn() {
                            Ok(c) => c,
                            Err(e) => {
                                info.set_title("Failed to start helper");
                                // A common cause: pkexec not on PATH, or no
                                // polkit agent. Surface the actionable hint.
                                info.set_subtitle(format!("pkexec spawn failed: {e}").as_str());
                                return;
                            }
                        };

                        // Write the plan JSON to the helper's stdin, then
                        // close it so the helper can EOF and start.
                        if let Some(stdin) = child.stdin.take() {
                            use tokio::io::AsyncWriteExt;
                            let mut stdin = stdin;
                            if let Err(e) = stdin.write_all(plan_json.as_bytes()).await {
                                info.set_title("Helper pipe error");
                                info.set_subtitle(format!("write stdin: {e}").as_str());
                                return;
                            }
                            let _ = stdin.shutdown().await;
                        }

                        // Read progress lines from the helper's stdout and
                        // marshal each to the GTK main thread (we can't
                        // touch widgets from this async task's polling
                        // context safely across awaits — use idle_add_local).
                        let stdout = match child.stdout.take() {
                            Some(s) => s,
                            None => return,
                        };
                        use tokio::io::{AsyncBufReadExt, BufReader};
                        let mut lines = BufReader::new(stdout).lines();
                        info.set_title("Writing...");
                        info.set_subtitle("Running privileged helper");

                        while let Ok(Some(line)) = lines.next_line().await {
                            tracing::info!(line = %line, "helper");
                            let info = info.clone();
                            let progress_bar = progress_bar.clone();
                            let status_label = status_label.clone();
                            glib::idle_add_local_once(move || {
                                handle_helper_line(&line, &info, &progress_bar, &status_label);
                            });
                        }

                        // Helper exited — read its status.
                        let status = match child.wait().await {
                            Ok(s) => s,
                            Err(e) => {
                                info.set_title("Helper wait failed");
                                info.set_subtitle(format!("{e}").as_str());
                                return;
                            }
                        };
                        if status.success() {
                            info.set_title("Complete");
                            info.set_subtitle("Image written successfully");
                        } else {
                            info.set_title("Failed");
                            info.set_subtitle(
                                format!("helper exit {}", status.code().unwrap_or(-1)).as_str(),
                            );
                        }
                    });
                }
                dlg.close();
            });

            dialog.present();
        });
    }
}

/// Parse one line of the helper's stdout protocol and update the GUI.
///
/// Protocol (see `run_helper` in `main.rs`):
/// ```text
/// STARTING <total>
/// STEP <idx>/<total>: <desc>
/// STEPDONE <idx>
/// DONE
/// PROGRESS <fraction>
/// SAFETY <reason>
/// ERROR <message>
/// ```
fn handle_helper_line(
    line: &str,
    info: &adw::ActionRow,
    progress_bar: &gtk4::ProgressBar,
    status_label: &gtk4::Label,
) {
    if let Some(rest) = line.strip_prefix("STARTING ") {
        status_label.set_text(&format!("Starting write ({} steps)", rest));
        if let Ok(total) = rest.parse::<usize>() {
            progress_bar.set_fraction(0.0);
            let _ = total;
        }
    } else if let Some(rest) = line.strip_prefix("STEP ") {
        // "STEP <idx>/<total>: <desc>"
        if let Some((nums, desc)) = rest.split_once(": ") {
            status_label.set_text(desc);
            if let Some((idx, total)) = nums.split_once('/') {
                if let (Ok(idx), Ok(total)) = (idx.parse::<usize>(), total.parse::<usize>()) {
                    let frac = if total == 0 {
                        0.0
                    } else {
                        (idx as f64 / total as f64).clamp(0.0, 1.0)
                    };
                    progress_bar.set_fraction(frac);
                }
            }
        }
    } else if line.starts_with("STEPDONE") {
        // no per-line UI change; overall progress advances with the next STEP
    } else if line == "DONE" {
        progress_bar.set_fraction(1.0);
        status_label.set_text("Finalizing...");
    } else if let Some(rest) = line.strip_prefix("PROGRESS ") {
        if let Ok(fraction) = rest.parse::<f64>() {
            progress_bar.set_fraction(fraction.clamp(0.0, 1.0));
        }
    } else if let Some(reason) = line.strip_prefix("SAFETY ") {
        info.set_title("Blocked by safety check");
        info.set_subtitle(reason);
    } else if let Some(msg) = line.strip_prefix("ERROR ") {
        info.set_title("Write failed");
        info.set_subtitle(msg);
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
