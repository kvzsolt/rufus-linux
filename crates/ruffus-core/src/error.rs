//! Error hierarchy for Ruffus.
//!
//! All subsystems produce errors that converge into `RuffusError`. The design
//! follows a principle of **specific at the source, unified at the boundary**:
//! each crate defines its own inner error type, but converts to `RuffusError`
//! when crossing the crate boundary or the D-Bus protocol boundary.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The top-level error type for all Ruffus operations.
#[derive(Debug, Error, Clone, Serialize, Deserialize)]
pub enum RuffusError {
    // ─── Device & Discovery Errors ──────────────────────────────────────
    /// No removable devices found in the system.
    #[error("no removable devices found")]
    NoDevicesFound,

    /// The specified device was not found or disappeared.
    #[error("device not found: {0}")]
    DeviceNotFound(String),

    /// Device identification mismatch — the device at the given path
    /// does not match the expected stable ID.
    #[error("device identity mismatch: expected {expected}, found {actual}")]
    DeviceIdMismatch {
        expected: String,
        actual: String,
    },

    /// The target device is currently mounted and cannot be written to.
    #[error("device is mounted: {0}. Unmount all partitions first.")]
    DeviceMounted(String),

    /// The target device appears to be a fixed (non-removable) disk.
    #[error("refusing to write to fixed disk: {0}")]
    FixedDiskRefused(String),

    // ─── Image & Media Errors ───────────────────────────────────────────
    /// The source image file could not be read.
    #[error("cannot read image file: {0}")]
    ImageReadError(String),

    /// The image format could not be recognized.
    #[error("unrecognized image format: {0}")]
    UnrecognizedImageFormat(String),

    /// The image is too large for the target device.
    #[error("image size ({image_bytes} bytes) exceeds device capacity ({device_bytes} bytes)")]
    ImageTooLarge {
        image_bytes: u64,
        device_bytes: u64,
    },

    /// ISO extraction failed.
    #[error("ISO extraction failed: {0}")]
    ExtractionFailed(String),

    // ─── Partitioning Errors ────────────────────────────────────────────
    /// Failed to create or modify the partition table.
    #[error("partitioning failed: {0}")]
    PartitioningFailed(String),

    /// Failed to reread the partition table after modification.
    #[error("failed to reread partition table: {0}")]
    PartitionRereadFailed(String),

    /// Requested partition scheme is incompatible with the target system.
    #[error("partition scheme {scheme:?} is incompatible with target system {target:?}")]
    IncompatibleSchemeTarget {
        scheme: super::types::PartitionScheme,
        target: super::types::TargetSystem,
    },

    // ─── Filesystem Errors ──────────────────────────────────────────────
    /// Filesystem formatting failed.
    #[error("filesystem format failed: {0}")]
    FormatFailed(String),

    /// The requested filesystem is not allowed for this image/target combo.
    #[error("filesystem {fs:?} not allowed: {reason}")]
    FilesystemNotAllowed {
        fs: super::types::FilesystemType,
        reason: String,
    },

    // ─── Write Errors ───────────────────────────────────────────────────
    /// Raw write operation failed.
    #[error("raw write failed: {0}")]
    RawWriteFailed(String),

    /// Write was cancelled by the user.
    #[error("write operation cancelled")]
    Cancelled,

    /// Verification failed after write — checksum mismatch.
    #[error("verification failed: {message}")]
    VerificationFailed { message: String },

    // ─── Bootloader Errors ──────────────────────────────────────────────
    /// Bootloader installation failed.
    #[error("bootloader install failed: {0}")]
    BootloaderInstallFailed(String),

    /// Required bootloader files are missing.
    #[error("missing bootloader files: {0}")]
    MissingBootloaderFiles(String),

    // ─── Windows-Specific Errors ────────────────────────────────────────
    /// WIM splitting failed.
    #[error("WIM split failed: {0}")]
    WimSplitFailed(String),

    /// UEFI:NTFS payload is not available.
    #[error("UEFI:NTFS payload not found: {0}")]
    UefiNtfsMissing(String),

    // ─── D-Bus & IPC Errors ─────────────────────────────────────────────
    /// D-Bus communication error with the privileged helper.
    #[error("D-Bus error: {0}")]
    DbusError(String),

    /// The privileged helper is not running or not reachable.
    #[error("privileged helper not available")]
    HelperUnavailable,

    /// Polkit authorization was denied.
    #[error("authorization denied: {0}")]
    AuthorizationDenied(String),

    // ─── Safety Errors ──────────────────────────────────────────────────
    /// A safety check blocked the operation.
    #[error("safety check blocked operation: {0}")]
    SafetyBlock(String),

    /// User did not acknowledge a critical warning.
    #[error("critical warning not acknowledged: {0}")]
    WarningNotAcknowledged(String),

    // ─── General Errors ─────────────────────────────────────────────────
    /// I/O error from the operating system.
    #[error("I/O error: {0}")]
    IoError(String),

    /// An internal bug or unreachable state.
    #[error("internal error: {0}")]
    InternalError(String),

    /// Operation timed out.
    #[error("operation timed out: {0}")]
    Timeout(String),
}

impl From<std::io::Error> for RuffusError {
    fn from(err: std::io::Error) -> Self {
        RuffusError::IoError(err.to_string())
    }
}

/// Result type alias used throughout the codebase.
pub type RuffusResult<T> = Result<T, RuffusError>;
