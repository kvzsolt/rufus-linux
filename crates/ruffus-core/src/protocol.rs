//! D-Bus protocol types for communication between the GUI and the privileged helper.
//!
//! ## Architecture
//!
//! The GUI and the privileged helper communicate over D-Bus using a well-defined
//! protocol. The GUI never performs privileged operations directly; it sends
//! requests to the helper, which executes them and returns responses.
//!
//! ```text
//! ┌─────────────┐   D-Bus    ┌──────────────────┐
//! │  ruffus-gui │ ◄────────► │  ruffus-helper   │
//! │  (unpriv)   │            │  (root/polkit)   │
//! └─────────────┘            └──────────────────┘
//!         │                          │
//!         │                          ├── device_probe
//!         │                          ├── partitioner
//!         │                          ├── filesystem_ops
//!         │                          ├── raw_writer
//!         │                          ├── bootloader_ops
//!         │                          └── windows_media
//!         │
//!         ├── media_inspector (no privilege needed)
//!         └── safety_guardrails (read-only checks)
//! ```
//!
//! ## Message Flow
//!
//! 1. GUI calls `ListRemovableDevices` → Helper probes udev/UDisks2 → Returns device list
//! 2. GUI calls `InspectImage` locally (no privilege needed)
//! 3. GUI calls `PlanJob` locally (no privilege needed)
//! 4. GUI calls `ExecuteJob` → Helper validates safety → Executes plan step-by-step
//! 5. Helper emits `JobProgress` signals → GUI updates progress bar
//! 6. Helper emits `JobComplete` signal → GUI shows result

use serde::{Deserialize, Serialize};
use zbus::zvariant::Type;
use crate::error::RuffusError;
use crate::types::*;

/// The D-Bus interface name for the Ruffus helper.
pub const HELPER_BUS_NAME: &str = "org.ruffus.Helper";

/// The D-Bus object path for the Ruffus helper.
pub const HELPER_OBJECT_PATH: &str = "/org/ruffus/Helper";

/// The D-Bus interface name for job progress signals.
pub const HELPER_INTERFACE: &str = "org.ruffus.Helper";

// ─── Requests (GUI → Helper) ────────────────────────────────────────────────

/// A request from the GUI to the privileged helper.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum HelperRequest {
    // ─── Device Operations ──────────────────────────────────────────────
    /// List all removable block devices.
    ListRemovableDevices,

    /// Get detailed info about a specific device.
    GetDeviceInfo(DeviceId),

    /// Verify a device's identity matches expectations.
    VerifyDeviceIdentity(DeviceId),

    /// Unmount all partitions on a device.
    UnmountDevice(DeviceId),

    // ─── Job Execution ──────────────────────────────────────────────────
    /// Execute a pre-planned job.
    ExecuteJob(JobPlan),

    /// Cancel the currently running job.
    CancelJob,

    /// Get the status of the currently running job.
    GetJobStatus,

    // ─── Partitioning ───────────────────────────────────────────────────
    /// Create a partition table on a device.
    CreatePartitionTable {
        device: String,
        scheme: PartitionScheme,
    },

    /// Create a single partition.
    CreatePartition {
        device: String,
        creation: PartitionCreation,
    },

    /// Reread the partition table.
    RereadPartitionTable {
        device: String,
    },

    // ─── Filesystem ─────────────────────────────────────────────────────
    /// Format a partition.
    FormatPartition {
        partition_devnode: String,
        filesystem: FilesystemType,
        label: Option<String>,
    },

    // ─── Raw Write ──────────────────────────────────────────────────────
    /// Write an image file directly to a device.
    WriteImage {
        source_path: String,
        target_device: String,
        sector_size: u64,
    },

    /// Verify a previously written image.
    VerifyWrite {
        source_path: String,
        target_device: String,
    },

    // ─── Bootloader ─────────────────────────────────────────────────────
    /// Install GRUB for BIOS.
    InstallGrubBios {
        device: String,
        partition: u32,
        partition_devnode: String,
    },

    /// Install GRUB for UEFI.
    InstallGrubUefi {
        device: String,
        esp_partition: u32,
        esp_devnode: String,
    },

    /// Set up UEFI:NTFS helper partition.
    SetupUefiNtfs {
        helper_partition_devnode: String,
        ntfs_efi_path: String,
    },

    // ─── Windows Media ──────────────────────────────────────────────────
    /// Split a WIM file.
    SplitWim {
        source_wim: String,
        output_dir: String,
        split_size_bytes: u64,
    },
}

// ─── Responses (Helper → GUI) ───────────────────────────────────────────────

/// A response from the privileged helper to the GUI.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum HelperResponse {
    /// Operation succeeded with the given payload.
    Success(HelperResponseData),

    /// Operation failed with the given error.
    Error(RuffusError),

    /// Job execution started successfully.
    JobStarted,

    /// Job was cancelled.
    JobCancelled,

    /// Pong response for keepalive.
    Pong,
}

/// Data payload for successful responses.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum HelperResponseData {
    /// List of removable devices.
    DeviceList(Vec<DeviceInfo>),

    /// Single device info.
    DeviceInfo(Box<DeviceInfo>),

    /// Device identity verification result.
    IdentityVerification(bool),

    /// Job status.
    JobStatus(JobStatus),

    /// Partition devnode after creation.
    PartitionDevnode(String),

    /// List of SWM files after splitting.
    SwmFiles(Vec<String>),

    /// Write result.
    WriteResult(WriteResultData),

    /// Verify result.
    VerifyResult(VerifyResultData),

    /// Empty acknowledgment.
    Ack,
}

/// Current status of a running or completed job.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobStatus {
    /// Job ID.
    pub job_id: uuid::Uuid,
    /// Current phase.
    pub phase: JobPhase,
    /// Current step index in the plan.
    pub current_step: usize,
    /// Total steps in the plan.
    pub total_steps: usize,
    /// Progress within the current step (0.0 - 1.0).
    pub step_progress: f64,
    /// Overall progress (0.0 - 1.0).
    pub overall_progress: f64,
    /// Bytes written so far.
    pub bytes_written: u64,
    /// Estimated total bytes.
    pub estimated_bytes: u64,
    /// Current write speed in bytes/sec.
    pub speed_bps: u64,
    /// Elapsed time in seconds.
    pub elapsed_secs: f64,
}

/// Phase of job execution.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum JobPhase {
    /// Job is being validated before execution.
    Validating,
    /// Job is currently executing steps.
    Executing,
    /// Job completed successfully.
    Completed,
    /// Job failed.
    Failed,
    /// Job was cancelled by the user.
    Cancelled,
}

/// Write result data.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WriteResultData {
    pub bytes_written: u64,
    pub elapsed_secs: f64,
    pub speed_bps: u64,
}

/// Verify result data.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifyResultData {
    pub passed: bool,
    pub bytes_verified: u64,
    pub mismatches: u64,
}

// ─── Signals (Helper → GUI, emitted asynchronously) ─────────────────────────

/// Progress signal emitted during job execution.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct JobProgress {
    /// Job ID.
    pub job_id: uuid::Uuid,
    /// Current step description.
    pub step_description: String,
    /// Current step index.
    pub current_step: u64,
    /// Total steps.
    pub total_steps: u64,
    /// Progress within the current step (0.0 - 1.0).
    pub step_progress: f64,
    /// Overall progress (0.0 - 1.0).
    pub overall_progress: f64,
    /// Bytes written so far.
    pub bytes_written: u64,
    /// Current write speed in bytes/sec.
    pub speed_bps: u64,
}

/// Signal emitted when a job completes.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct JobComplete {
    /// Job ID.
    pub job_id: uuid::Uuid,
    /// Whether the job succeeded.
    pub success: bool,
    /// Error message if failed.
    pub error: Option<String>,
    /// Total bytes written.
    pub bytes_written: u64,
    /// Total elapsed time in seconds.
    pub elapsed_secs: f64,
}
