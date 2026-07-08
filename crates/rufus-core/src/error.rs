//! Error hierarchy for Rufus.
//!
//! All subsystems produce errors that converge into `RufusError`. The design
//! follows a principle of **specific at the source, unified at the boundary**:
//! each crate defines its own inner error type, but converts to `RufusError`
//! when crossing the crate boundary or the D-Bus protocol boundary.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The top-level error type for all Rufus operations.
#[derive(Debug, Error, Clone, Serialize, Deserialize)]
pub enum RufusError {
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
    DeviceIdMismatch { expected: String, actual: String },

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
    ImageTooLarge { image_bytes: u64, device_bytes: u64 },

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
    /// Polkit authorization was denied (e.g. the user dismissed the pkexec
    /// prompt, or `rufus --helper` exited non-zero before doing any work).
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

    /// D-Bus communication error (e.g. talking to UDisks2 on the system bus).
    #[error("D-Bus error: {0}")]
    DBusError(String),

    /// An internal bug or unreachable state.
    #[error("internal error: {0}")]
    InternalError(String),

    /// Operation timed out.
    #[error("operation timed out: {0}")]
    Timeout(String),

    /// A requested operation is known but not implemented safely yet.
    #[error("unsupported operation: {0}")]
    UnsupportedOperation(String),
}

impl From<std::io::Error> for RufusError {
    fn from(err: std::io::Error) -> Self {
        RufusError::IoError(err.to_string())
    }
}

impl From<zbus::Error> for RufusError {
    fn from(err: zbus::Error) -> Self {
        RufusError::DBusError(err.to_string())
    }
}

impl From<zbus::fdo::Error> for RufusError {
    fn from(err: zbus::fdo::Error) -> Self {
        RufusError::DBusError(err.to_string())
    }
}

/// Result type alias used throughout the codebase.
pub type RufusResult<T> = Result<T, RufusError>;
