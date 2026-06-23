//! # Ruffus GUI
//!
//! GTK4/libadwaita frontend for the Ruffus Linux-native bootable USB creator.
//!
//! ## Architecture
//!
//! The GUI is an **unprivileged** application that communicates with the
//! privileged `ruffus-helper` backend over D-Bus. It handles:
//!
//! - Device selection and display
//! - Image file picking and inspection
//! - Partition scheme / filesystem / target system selection
//! - Job planning and safety confirmation
//! - Progress reporting and cancellation
//!
//! The GUI never performs privileged operations directly.

use clap::Parser;
use gtk4::prelude::*;

mod window;
mod widgets;

/// Command-line arguments for the Ruffus GUI.
#[derive(Parser, Debug)]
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
}

fn main() {
    // Parse command-line arguments
    let args = Args::parse();

    // Initialize logging
    let log_level = if args.verbose { "debug" } else { "info" };
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(log_level))
        )
        .init();

    tracing::info!("Starting Ruffus GUI");

    // Initialize GTK4 and libadwaita
    let app = libadwaita::Application::builder()
        .application_id("org.ruffus.Ruffus")
        .build();

    // Connect activate signal
    app.connect_activate(move |app| {
        // Initialize libadwaita
        let _ = libadwaita::init();

        // Create the main window
        if let Err(e) = window::MainWindow::new(app, args.advanced) {
            tracing::error!("Failed to create main window: {}", e);
            return;
        }
    });

    // Run the GTK main loop
    app.run();
}
