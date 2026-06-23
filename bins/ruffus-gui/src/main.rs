//! # Ruffus — Linux-native bootable USB creator
//!
//! Single-binary architecture: the GUI and the privileged operations
//! live in one process. When not running as root, the app offers to
//! relaunch itself via `pkexec` for privileged operations.
//!
//! ## Privilege Model
//!
//! ```text
//! ┌──────────────────────────────────────────────┐
//! │  ruffus (single binary)                      │
//! │                                               │
//! │  If root:                                     │
//! │    ├── Full GUI with direct device access     │
//! │    ├── Device probe (udev/UDisks2)            │
//! │    ├── Partition, format, write, bootloader   │
//! │    └── All operations in-process              │
//! │                                               │
//! │  If NOT root:                                 │
//! │    ├── GUI runs in read-only / demo mode      │
//! │    ├── Device listing via lsblk (no root)     │
//! │    ├── Image inspection (no root needed)      │
//! │    ├── Job planning (no root needed)          │
//! │    └── On START: relaunch via pkexec          │
//! └──────────────────────────────────────────────┘
//! ```

use clap::Parser;
use gtk4::prelude::*;
use std::process;

mod window;
mod widgets;
mod executor;

/// Command-line arguments for Ruffus.
#[derive(Parser, Debug, Clone)]
#[command(name = "ruffus", version, about = "Linux-native bootable USB creator")]
struct Args {
    /// Enable verbose logging.
    #[arg(short, long)]
    verbose: bool,

    /// Path to an image file to pre-select.
    #[arg(short, long)]
    image: Option<String>,

    /// Show advanced options (non-removable devices, expert features).
    #[arg(short = 'a', long)]
    advanced: bool,

    /// Run in privileged mode (internal flag used by pkexec relaunch).
    #[arg(long, hide = true)]
    privileged: bool,
}

fn main() {
    let args = Args::parse();

    // Initialize logging
    let log_level = if args.verbose { "debug" } else { "info" };
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(log_level)),
        )
        .init();

    let is_root = nix::unistd::geteuid().is_root();
    tracing::info!(
        "Starting Ruffus GUI (root={}, privileged={})",
        is_root,
        args.privileged
    );

    // Initialize GTK4 and libadwaita
    let app = libadwaita::Application::builder()
        .application_id("org.ruffus.Ruffus")
        .build();

    let args_clone = args.clone();
    app.connect_activate(move |app| {
        let _ = libadwaita::init();

        if let Err(e) = window::MainWindow::new(app, &args_clone) {
            tracing::error!("Failed to create main window: {}", e);
        }
    });

    // Run the GTK main loop
    let exit_code = app.run();
    process::exit(exit_code.value() as i32);
}