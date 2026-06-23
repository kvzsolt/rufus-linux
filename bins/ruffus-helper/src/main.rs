//! # Ruffus Privileged Helper
//!
//! D-Bus service that runs as root (activated by polkit) and performs
//! all privileged storage operations on behalf of the unprivileged GUI.
//!
//! ## Security Model
//!
//! ```text
//! ┌─────────────┐           ┌──────────────────┐
//! │  ruffus-gui │  D-Bus    │  ruffus-helper   │
//! │  (user)     │ ◄───────► │  (root/polkit)   │
//! └─────────────┘           └──────────────────┘
//!                                  │
//!                                  ├── Opens /dev/sdX (O_RDWR | O_EXCL)
//!                                  ├── Runs sfdisk / parted
//!                                  ├── Runs mkfs.fat / mkntfs / etc.
//!                                  ├── Runs grub-install
//!                                  └── Runs wimlib-imagex
//! ```
//!
//! The helper only accepts connections from the `ruffus-gui` process and
//! validates every request through safety checks before execution.
//!
//! ## D-Bus Interface
//!
//! - Bus name: `org.ruffus.Helper`
//! - Object path: `/org/ruffus/Helper`
//! - Interface: `org.ruffus.Helper`
//!
//! Methods:
//! - `ListRemovableDevices` → Vec<DeviceInfo>
//! - `ExecuteJob(JobPlan)` → JobId
//! - `CancelJob` → ()
//! - `GetJobStatus` → JobStatus
//!
//! Signals:
//! - `JobProgress(JobProgress)` — emitted during job execution
//! - `JobComplete(JobComplete)` — emitted when job finishes

use clap::Parser;
use ruffus_core::protocol::*;

mod dbus;
mod executor;

/// Command-line arguments for the Ruffus helper.
#[derive(Parser, Debug)]
#[command(name = "ruffus-helper", version, about = "Ruffus privileged helper")]
struct Args {
    /// Enable verbose logging.
    #[arg(short, long)]
    verbose: bool,

    /// Run in foreground (don't daemonize).
    #[arg(short, long)]
    foreground: bool,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();

    // Initialize logging
    let log_level = if args.verbose { "debug" } else { "info" };
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(log_level))
        )
        .init();

    tracing::info!("Starting Ruffus privileged helper");

    // Verify we're running as root
    if !nix::unistd::geteuid().is_root() {
        tracing::error!("ruffus-helper must run as root (or via polkit)");
        return Err("Not running as root".into());
    }

    // Initialize subsystems
    let device_probe = ruffus_device_probe::Udisks2Probe::new().await?;
    let partitioner = ruffus_partitioner::LibpartedBackend::new();
    let filesystem_ops = ruffus_filesystem::MkfsFilesystemOps::new();
    let raw_writer = ruffus_raw_writer::LinuxRawWriter::new();
    let bootloader_ops = ruffus_bootloader::LinuxBootloaderOps::new();
    let windows_media = ruffus_windows_media::WimlibWindowsHandler::new();
    let safety = ruffus_safety::SafetyChecker::new();

    // Create the job executor
    let executor = executor::JobExecutor::new(
        device_probe,
        partitioner,
        filesystem_ops,
        raw_writer,
        bootloader_ops,
        windows_media,
        safety,
    );

    // Start the D-Bus service
    let helper = dbus::HelperService::new(executor);

    tracing::info!("Connecting to system D-Bus");
    let connection = zbus::Connection::system().await?;

    // Request the bus name
    connection.request_name(HELPER_BUS_NAME).await?;

    // Register the object
    connection.object_server().at(HELPER_OBJECT_PATH, helper).await?;

    tracing::info!("Ruffus helper is ready on {}", HELPER_BUS_NAME);

    // Serve D-Bus requests
    loop {
        tokio::time::sleep(tokio::time::Duration::from_secs(1)).await;
    }
}
