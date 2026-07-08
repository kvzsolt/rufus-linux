//! # Rufus — Linux-native bootable USB creator
//!
//! Unprivileged GUI + one-shot privileged re-invocation. The GUI lists
//! devices (UDisks2 on the system bus, readable by any active user),
//! inspects the image, and plans the job — all without root. On START it
//! serializes the `JobPlan` and pipes it to `pkexec rufus-linux --helper` — the
//! SAME binary in helper mode, which performs the destructive operations
//! (partition, format, raw write, bootloader) as root and streams step
//! progress back on stdout. One binary, `cargo run --release` runs the GUI.
//!
//! ## Privilege Model
//!
//! ```text
//! ┌──────────────────────────────────────────────┐
//! │  rufus (unprivileged GUI)                   │
//! │    ├── Device listing (UDisks2, no root)     │
//! │    ├── Image inspection (no root needed)     │
//! │    ├── Job planning (no root needed)         │
//! │    └── On START: pkexec rufus-linux --helper      │
//! │                                               │
//! │  rufus --helper (root, via pkexec)           │
//! │    └── Reads JobPlan on stdin; executes it:  │
//! │        partition, format, raw write,          │
//! │        bootloader                             │
//! └──────────────────────────────────────────────┘
//! ```

use clap::Parser;
use gtk4::prelude::*;
use std::process;

mod executor;
mod widgets;
mod window;

use std::io::{Read, Write};

use rufus_core::types::JobPlan;

/// Command-line arguments for Rufus.
#[derive(Parser, Debug, Clone)]
#[command(name = "rufus", version, about = "Linux-native bootable USB creator")]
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

    /// Run as the privileged write helper (internal — the GUI re-invokes the
    /// binary via `pkexec rufus-linux --helper`). Reads a serialized `JobPlan` from
    /// stdin and streams step progress to stdout; never starts GTK.
    #[arg(long, hide = true)]
    helper: bool,
}

fn main() {
    let args = Args::parse();

    // Initialize logging
    let log_level = if args.verbose { "debug" } else { "info" };

    // Helper mode: runs as root via pkexec. Tracing goes to stderr so it never
    // interleaves with the line-oriented stdout protocol the GUI parses. This
    // path never builds GTK, so we return before any of the GUI setup below.
    if args.helper {
        tracing_subscriber::fmt()
            .with_writer(std::io::stderr)
            .with_env_filter(
                tracing_subscriber::EnvFilter::try_from_default_env()
                    .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(log_level)),
            )
            .init();
        let is_root = nix::unistd::geteuid().is_root();
        tracing::info!(is_root, "rufus --helper starting");
        if !is_root {
            helper_report("ERROR helper must be run as root via pkexec");
            std::process::exit(1);
        }
        std::process::exit(run_helper());
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(log_level)),
        )
        .init();

    tracing::info!(
        "Starting Rufus GUI (unprivileged; writes elevate via pkexec rufus-linux --helper)"
    );

    // Start a multi-threaded tokio runtime for async device-probe / zbus /
    // UDisks2 work. The GUI's GLib main loop is single-threaded and is NOT a
    // tokio runtime, so futures that do real async I/O (zbus Connection,
    // tokio::fs, etc.) cannot be polled via glib::spawn_future_local. We keep
    // the runtime alive for the process lifetime (leak the Runtime so it
    // isn't dropped when main() returns into app.run()) and hand a Handle to
    // the window so it can spawn async work and marshal results back to the
    // GLib main thread via glib::idle_add_once.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build();
    let runtime = match runtime {
        Ok(rt) => rt,
        Err(e) => {
            tracing::error!("Failed to start tokio runtime: {e}");
            process::exit(1);
        }
    };
    let runtime_handle = runtime.handle().clone();
    // Keep the runtime alive for the whole process. Dropping it would shut
    // down the worker threads and cancel any spawned tasks; leaking it is
    // intentional because the GTK main loop outlives this function.
    std::mem::forget(runtime);

    // Enter the tokio runtime context on the main thread for the entire
    // GTK main loop. `glib::spawn_future_local` polls its futures on this
    // same (main) thread, so they inherit the tokio context — zbus
    // (`Connection::system().await` → `JobExecutor` →
    // `tokio::task::spawn` / `spawn_blocking`) and `tokio::fs` can find
    // `Handle::current()` and dispatch I/O onto the multi-threaded
    // runtime's worker pool. Without this guard, futures polled by the
    // GLib main loop run with no tokio context and zbus panics:
    //   "there is no reactor running, must be called from the context of
    //    a Tokio 1.x runtime"
    // (observed at zbus-4.4.0/src/abstractions/executor.rs:189 during
    // the device-probe path). We clone the Handle (cheap — it's an Arc)
    // so the EnterGuard owns its own handle and doesn't borrow the one
    // moved into the activate closure. The guard is held across
    // `app.run_with_args` and dropped immediately after; the process then
    // exits, so the runtime-while-entered state never observes a drop.
    let runtime_enter_handle = runtime_handle.clone();
    let _runtime_enter = runtime_enter_handle.enter();

    // Initialize GTK4 and libadwaita
    let app = libadwaita::Application::builder()
        .application_id("org.rufus_linux.RufusLinux")
        .build();

    let args_clone = args.clone();
    app.connect_activate(move |app| {
        let _ = libadwaita::init();

        if let Err(e) = window::MainWindow::present(app, &args_clone, &runtime_handle) {
            tracing::error!("Failed to create main window: {}", e);
        }
    });

    // Run the GTK main loop.
    //
    // `app.run()` forwards `std::env::args()` verbatim into GLib's
    // `g_application_run()`, which runs its OWN option parser on top of clap.
    // GLib does not know about clap-only flags like `--privileged`, `--verbose`,
    // `--advanced`, or `--image` and will reject them with
    // "Unknown option <flag>" and exit the process BEFORE `connect_activate`
    // fires — so no window ever appears. This is exactly why the root instance
    // launched via `pkexec ... rufus --privileged` closed instantly.
    //
    // Hand GLib only the program name plus any bare positionals. We drop *every*
    // dash-prefixed token (not a hardcoded flag list), so adding a new `Args`
    // flag can never silently re-break the root instance. The app does not use
    // G_APPLICATION_HANDLES_OPEN / HANDLES_COMMAND_LINE, so GLib never needs to
    // see real positionals — in practice `filtered == [argv0]` today.
    let filtered: Vec<String> = build_glib_argv();
    let exit_code = app.run_with_args(&filtered);
    // Drop the runtime-enter guard explicitly before process exit. It is
    // conceptually never released (the process is about to die), but stating
    // it makes the lifetime boundary obvious to future readers and avoids a
    // "value not read" style lint on `_runtime_enter`.
    drop(_runtime_enter);
    process::exit(exit_code.value());
}

/// Build the argv that gets forwarded to GLib's `g_application_run()`.
///
/// GLib re-parses `argv` with its own option parser, which rejects any flag it
/// doesn't recognize (and exits before `connect_activate` fires). clap has
/// already consumed and validated our flags, so we strip them all here and
/// keep only the program name plus any bare positionals.
///
/// Implementation note: we drop **every** dash-prefixed token (`-x`, `--foo`,
/// `--foo=bar`), regardless of whether `Args` knows about it. This is drift-proof
/// by construction — adding a new `#[arg]` flag to `Args` cannot silently leak
/// through into GLib and re-introduce the "Unknown option" startup crash.
/// `--image <PATH>` (the only flag that takes a value as a separate argv
/// element) is handled by also dropping the following token when it looks like
/// a bare path; clap has already validated the pairing, so the value token is
/// safe to discard here.
fn build_glib_argv() -> Vec<String> {
    let mut filtered: Vec<String> = Vec::with_capacity(2);
    // argv[0] — program name GLib uses for process identification.
    if let Some(prog) = std::env::args().next() {
        filtered.push(prog);
    }
    // Walk the remaining args. Drop every dash-prefixed token; if it's one of
    // the flags that takes a value as the next argv element, drop that next
    // element too so it doesn't leak as a stray positional. Anything that
    // doesn't start with '-' (and isn't the consumed value of such a flag) is
    // a genuine bare positional and is forwarded.
    let mut skip_next_non_dash = false;
    for arg in std::env::args().skip(1) {
        if skip_next_non_dash {
            skip_next_non_dash = false;
            continue;
        }
        if let Some(rest) = arg.strip_prefix("--image=") {
            let _ = rest;
            continue;
        }
        if arg.starts_with('-') && arg != "-" {
            // Value-taking flags whose VALUE is a separate argv element.
            if arg == "--image" || arg == "-i" {
                skip_next_non_dash = true;
            }
            // Any other dash-prefixed token — including unknown flags clap
            // would have rejected — is dropped. We never forward flags to GLib.
            continue;
        }
        // Bare positional (or a literal "-" stdin sentinel, which GLib ignores).
        filtered.push(arg);
    }
    filtered
}

/// Privileged write helper entry point (`rufus-linux --helper`, run via pkexec).
///
/// Reads a serialized [`JobPlan`] as JSON from stdin, executes it as root,
/// and streams line-oriented progress to **stdout** (tracing already on
/// stderr). Every failure path emits an `ERROR` line so the unprivileged GUI
/// can surface it. Returns the process exit code.
///
/// # Line protocol (stdout)
///
/// ```text
/// STARTING <total_steps>
/// STEP <idx>/<total>: <description>
/// STEPDONE <idx>
/// DONE
/// SAFETY <reason>      # pre-write safety check blocked the job
/// ERROR <message>      # a step failed (or init/parse failed)
/// ```
///
/// `idx` is 0-based. The GUI maps these to its progress widget.
fn run_helper() -> i32 {
    use executor::{JobExecutor, StepEvent};

    const MAX_JOB_PLAN_BYTES: u64 = 1024 * 1024;

    // Read the serialized JobPlan from stdin. Blocking read is fine: this is a
    // dedicated, short-lived process whose only stdin input is the plan. Keep a
    // hard cap because this is a root process reading from an unprivileged peer.
    let mut input = String::new();
    let mut stdin = std::io::stdin().take(MAX_JOB_PLAN_BYTES + 1);
    if let Err(e) = stdin.read_to_string(&mut input) {
        helper_report(&format!("ERROR read stdin: {e}"));
        return 1;
    }
    if input.is_empty() {
        helper_report("ERROR no JobPlan on stdin");
        return 2;
    }
    if input.len() as u64 > MAX_JOB_PLAN_BYTES {
        helper_report("ERROR JobPlan too large");
        return 1;
    }
    let plan: JobPlan = match serde_json::from_str(&input) {
        Ok(p) => p,
        Err(e) => {
            helper_report(&format!("ERROR parse JobPlan: {e}"));
            return 1;
        }
    };

    // Multi-thread runtime: UDisks2 (zbus) + tokio::fs land on worker
    // threads; the helper has no GLib main loop, so we just block_on.
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            helper_report(&format!("ERROR build runtime: {e}"));
            return 1;
        }
    };
    let exit_code = runtime.block_on(async {
        let mut exec = match JobExecutor::default_linux().await {
            Ok(e) => e,
            Err(e) => {
                helper_report(&format!("ERROR init failed: {e}"));
                return 1;
            }
        };
        let result = exec
            .execute_job(plan, |ev| match ev {
                StepEvent::Starting { total } => helper_report(&format!("STARTING {total}")),
                StepEvent::StepStart { idx, total, desc } => {
                    helper_report(&format!("STEP {idx}/{total}: {desc}"));
                }
                StepEvent::StepDone { idx } => helper_report(&format!("STEPDONE {idx}")),
                StepEvent::Completed => helper_report("DONE"),
                StepEvent::Progress { fraction } => helper_report(&format!("PROGRESS {fraction}")),
                StepEvent::Failed { idx, error } => {
                    helper_report(&format!("ERROR step {idx}: {error}"));
                }
                StepEvent::SafetyBlocked { reason } => helper_report(&format!("SAFETY {reason}")),
            })
            .await;
        match result {
            Ok(()) => 0,
            Err(e) => {
                // Non-step errors (e.g. Cancelled, DeviceNotFound) that didn't
                // already surface as a StepEvent.
                helper_report(&format!("ERROR {e}"));
                1
            }
        }
    });
    runtime.shutdown_timeout(std::time::Duration::from_secs(5));
    exit_code
}

/// Write one progress line to stdout, flushed immediately so the GUI sees it
/// without delay (stdout is block-buffered when not a TTY, hence the flush).
fn helper_report(line: &str) {
    let stdout = std::io::stdout();
    let mut lock = stdout.lock();
    let sanitized = line.replace(['\r', '\n'], " ");
    if let Err(e) = writeln!(lock, "{sanitized}").and_then(|()| lock.flush()) {
        eprintln!("helper stdout protocol failed: {e}");
        std::process::exit(1);
    }
}
