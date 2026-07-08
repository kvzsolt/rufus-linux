//! Core type definitions for Rufus.
//!
//! These types represent the domain model of the application. They are
//! serialized across the D-Bus boundary and used throughout all subsystems.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

// ─── Device Types ───────────────────────────────────────────────────────────

/// Uniquely identifies a block device in the system.
/// Uses stable attributes (serial, WWN) rather than kernel-assigned names
/// like `/dev/sdX` which can change across reboots or re-plugs.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct DeviceId {
    /// A UUID derived from device-unique attributes for stable identification.
    pub stable_id: Uuid,
    /// The current `/dev/sdX` or `/dev/nvmeXnY` node (may change).
    pub devnode: String,
}

/// Complete information about a removable block device.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceInfo {
    /// Stable device identifier.
    pub id: DeviceId,
    /// Human-readable vendor string (e.g. "SanDisk").
    pub vendor: Option<String>,
    /// Human-readable model string (e.g. "Ultra Fit").
    pub model: Option<String>,
    /// Device serial number.
    pub serial: Option<String>,
    /// World Wide Name for NVMe/SAS devices.
    pub wwn: Option<String>,
    /// Total capacity in bytes.
    pub size_bytes: u64,
    /// Logical sector size in bytes (typically 512 or 4096).
    pub logical_sector_size: u64,
    /// Physical sector size in bytes.
    pub physical_sector_size: u64,
    /// Whether the device is removable.
    pub is_removable: bool,
    /// Whether the device is currently mounted (any partition).
    pub is_mounted: bool,
    /// USB topology information if connected via USB.
    pub usb_info: Option<UsbInfo>,
    /// Current partition table type, if any.
    pub partition_table: Option<PartitionTableType>,
    /// List of current partitions on the device.
    pub partitions: Vec<PartitionInfo>,
}

/// USB topology and speed information.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsbInfo {
    /// USB vendor ID (hex).
    pub vid: u16,
    /// USB product ID (hex).
    pub pid: u16,
    /// USB port number on the parent hub.
    pub port: u32,
    /// Negotiated USB speed.
    pub speed: UsbSpeed,
    /// Parent hub device path.
    pub hub_path: String,
}

/// USB negotiation speed.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum UsbSpeed {
    /// USB 1.x — 1.5 or 12 Mbps.
    Usb1,
    /// USB 2.0 — 480 Mbps.
    Usb2,
    /// USB 3.x — 5 Gbps+.
    Usb3,
    /// Unknown speed.
    Unknown,
}

/// Information about a single partition on a device.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PartitionInfo {
    /// Partition number (1-based).
    pub number: u32,
    /// Device node for this partition (e.g. `/dev/sdb1`).
    pub devnode: String,
    /// Starting byte offset on the parent disk.
    pub offset_bytes: u64,
    /// Size in bytes.
    pub size_bytes: u64,
    /// Partition type GUID (for GPT) or byte (for MBR).
    pub type_code: PartitionTypeCode,
    /// Filesystem type detected on this partition, if any.
    pub filesystem: Option<FilesystemType>,
    /// Whether this partition is currently mounted.
    pub is_mounted: bool,
    /// Mount point(s) if mounted.
    pub mount_points: Vec<String>,
    /// Partition label, if set.
    pub label: Option<String>,
}

/// Represents a partition type across both GPT and MBR schemes.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum PartitionTypeCode {
    /// GPT partition type GUID.
    Gpt(String),
    /// MBR partition type byte.
    Mbr(u8),
}

/// Partition table type detected on a device.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum PartitionTableType {
    /// Master Boot Record (DOS) partition table.
    Mbr,
    /// GUID Partition Table.
    Gpt,
    /// No partition table found (uninitialized).
    None,
}

// ─── Image Types ────────────────────────────────────────────────────────────

/// Complete analysis of a source ISO/image file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageInfo {
    /// Path to the source image file.
    pub path: String,
    /// Total size of the image in bytes.
    pub size_bytes: u64,
    /// Classification of the image contents.
    pub classification: ImageClassification,
    /// Whether the image is BIOS-bootable.
    pub is_bios_bootable: bool,
    /// Whether the image is EFI-bootable.
    pub is_efi_bootable: bool,
    /// Detected bootloader type, if recognized.
    pub bootloader: Option<BootloaderType>,
    /// Whether the image contains any file larger than 4 GiB.
    pub has_4gb_file: bool,
    /// Whether the image is a hybrid ISO (can be written in DD or ISO mode).
    pub is_hybrid: bool,
    /// For Windows ISOs: whether install.wim/install.esd was detected.
    pub is_windows_installer: bool,
    /// Size of install.wim/install.esd if present.
    pub wim_size: Option<u64>,
    /// Recommended write mode for this image.
    pub recommended_mode: WriteMode,
}

/// Classification of image contents.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum ImageClassification {
    /// Linux distribution ISO.
    LinuxIso(LinuxDistroHint),
    /// Windows installer ISO.
    WindowsIso(WindowsVersionHint),
    /// Generic bootable ISO.
    BootableIso,
    /// Raw disk image (.img, .bin).
    RawImage,
    /// Hybrid ISO that supports both DD and extraction modes.
    HybridIso,
    /// Non-bootable data ISO.
    DataIso,
    /// Could not be classified.
    Unknown,
}

/// Hint about which Linux distribution the ISO contains.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LinuxDistroHint {
    /// Distro name if detected (e.g. "Ubuntu", "Fedora").
    pub name: Option<String>,
    /// Bootloader found in the ISO.
    pub bootloader: Option<BootloaderType>,
}

/// Hint about which Windows version the ISO contains.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WindowsVersionHint {
    /// Windows version string if detected.
    pub version: Option<String>,
    /// Whether this appears to be Windows To Go compatible.
    pub is_wtg_capable: bool,
    /// Architecture (x86_64, aarch64).
    pub architecture: Option<String>,
}

/// Bootloader type detected in the image.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum BootloaderType {
    /// GRUB 2.
    Grub2,
    /// Syslinux / ISOLINUX.
    Syslinux,
    /// Windows bootmgr / BOOTMGR.
    WindowsBootmgr,
    /// UEFI boot stub.
    UefiStub,
    /// ReactOS loader.
    ReactOS,
    /// Unknown bootloader.
    Other,
}

/// Write mode for the source image.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum WriteMode {
    /// Raw/DD mode — write the image byte-for-byte to the device.
    RawImage,
    /// ISO extraction mode — format the target, then extract files.
    IsoExtraction,
    /// ISO → ESP conversion mode.
    IsoToEsp,
}

// ─── Partition & Filesystem Types ───────────────────────────────────────────

/// User-selected partition scheme for the target device.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum PartitionScheme {
    /// MBR (DOS) partition table — for BIOS boot or compatibility.
    Mbr,
    /// GPT partition table — for UEFI boot.
    Gpt,
}

/// User-selected target system type.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum TargetSystem {
    /// BIOS (CSM) boot mode.
    Bios,
    /// UEFI boot mode.
    Uefi,
    /// Dual BIOS + UEFI boot.
    BiosAndUefi,
}

/// Filesystem type for formatting a partition.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum FilesystemType {
    /// FAT32 — most compatible, required for UEFI on most firmware.
    Fat32,
    /// NTFS — supports large files, needed for some Windows ISOs.
    Ntfs,
    /// exFAT — supports large files, limited UEFI support.
    Exfat,
    /// ext4 — Linux native, not UEFI-bootable.
    Ext4,
    /// UDF — some video/multi-session discs.
    Udf,
}

impl FilesystemType {
    /// Returns true if this filesystem supports files larger than 4 GiB.
    pub fn supports_large_files(&self) -> bool {
        matches!(self, Self::Ntfs | Self::Exfat | Self::Ext4 | Self::Udf)
    }

    /// Returns true if UEFI firmware can natively boot from this filesystem.
    pub fn is_uefi_bootable(&self) -> bool {
        matches!(self, Self::Fat32)
    }

    /// Returns the mkfs command name for this filesystem type.
    pub fn mkfs_command(&self) -> &'static str {
        match self {
            Self::Fat32 => "mkfs.fat",
            Self::Ntfs => "mkntfs",
            Self::Exfat => "mkfs.exfat",
            Self::Ext4 => "mke2fs",
            Self::Udf => "mkudffs",
        }
    }
}

// ─── Job Plan Types ─────────────────────────────────────────────────────────

/// A fully resolved plan for a write operation, produced by the job planner.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobPlan {
    /// Unique job ID for tracking.
    pub id: Uuid,
    /// Target device.
    pub target_device: DeviceId,
    /// Source image.
    pub source_image: ImageInfo,
    /// Write mode selected.
    pub write_mode: WriteMode,
    /// Partition scheme to apply.
    pub partition_scheme: PartitionScheme,
    /// Target system type.
    pub target_system: TargetSystem,
    /// Filesystem to format the data partition with.
    pub filesystem: FilesystemType,
    /// Ordered list of steps to execute.
    pub steps: Vec<JobStep>,
    /// Estimated total bytes to write (for progress tracking).
    pub estimated_bytes: u64,
    /// Whether this job requires the UEFI:NTFS helper partition.
    pub requires_uefi_ntfs: bool,
    /// Whether WIM splitting will be performed.
    pub requires_wim_split: bool,
    /// Warnings that were accepted by the user before starting.
    pub accepted_warnings: Vec<String>,
}

/// A single step in a job plan.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobStep {
    /// Step identifier.
    pub id: Uuid,
    /// Human-readable description.
    pub description: String,
    /// Type of operation this step performs.
    pub operation: StepOperation,
    /// Whether this step is destructive (modifies partition table or writes data).
    pub is_destructive: bool,
    /// Estimated bytes for this step (0 if not applicable).
    pub estimated_bytes: u64,
}

/// Types of operations a job step can perform.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum StepOperation {
    /// Unmount all partitions on the target device.
    UnmountDevice,
    /// Create a new partition table (MBR or GPT).
    CreatePartitionTable(PartitionScheme),
    /// Create a partition with given parameters.
    CreatePartition(PartitionCreation),
    /// Format a partition with a filesystem.
    FormatPartition {
        /// Partition number to format.
        partition: u32,
        /// Filesystem type to apply.
        filesystem: FilesystemType,
        /// Volume label.
        label: Option<String>,
    },
    /// Write raw image data directly to the device.
    RawWriteImage,
    /// Extract ISO contents to a formatted partition.
    ExtractIso {
        /// Partition number to extract to.
        partition: u32,
    },
    /// Install bootloader (GRUB, Syslinux, etc.).
    InstallBootloader(BootloaderInstall),
    /// Write master boot record.
    WriteMbr,
    /// Write partition boot record.
    WritePbr {
        /// Partition number.
        partition: u32,
    },
    /// Split a WIM file into SWM parts.
    SplitWim {
        /// Source WIM path inside the ISO.
        source_path: String,
        /// Maximum size per split piece in bytes.
        split_size: u64,
    },
    /// Create UEFI:NTFS helper partition contents.
    CreateUefiNtfsHelper,
    /// Reread the partition table from the kernel.
    RereadPartitionTable,
    /// Remount the device and verify contents.
    VerifyAndRemount,
    /// Finalize — sync, flush buffers, update progress.
    Finalize,
}

/// Parameters for creating a new partition.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PartitionCreation {
    /// Partition number (1-based).
    pub number: u32,
    /// Size in bytes (0 means "fill remaining space").
    pub size_bytes: u64,
    /// Partition type.
    pub type_code: PartitionTypeCode,
    /// Whether this is the boot partition.
    pub is_boot: bool,
}

/// Parameters for bootloader installation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BootloaderInstall {
    /// Bootloader to install.
    pub bootloader: BootloaderType,
    /// Target device node.
    pub device: String,
    /// Partition to install to (if applicable).
    pub partition: Option<u32>,
    /// Whether this is a UEFI installation.
    pub is_uefi: bool,
}

// ─── Safety Types ───────────────────────────────────────────────────────────

/// Result of safety checks before a write operation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SafetyCheckResult {
    /// Whether all safety checks passed.
    pub passed: bool,
    /// Individual check results.
    pub checks: Vec<SafetyCheck>,
    /// Critical warnings that require user acknowledgment.
    pub critical_warnings: Vec<SafetyWarning>,
}

/// A single safety check.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SafetyCheck {
    /// Description of what was checked.
    pub description: String,
    /// Whether the check passed.
    pub passed: bool,
    /// Severity if failed.
    pub severity: SafetySeverity,
    /// Human-readable message about the result.
    pub message: String,
}

/// Safety check severity.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum SafetySeverity {
    /// Informational — no action needed.
    Info,
    /// Warning — user should review but can proceed.
    Warning,
    /// Critical — user must explicitly acknowledge before proceeding.
    Critical,
    /// Blocking — operation cannot proceed.
    Blocking,
}

/// A safety warning that requires user acknowledgment.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SafetyWarning {
    /// Warning severity.
    pub severity: SafetySeverity,
    /// Short title.
    pub title: String,
    /// Detailed description.
    pub description: String,
    /// Suggested action the user can take.
    pub suggestion: Option<String>,
}

/// A confirmation message presented to the user before a destructive operation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfirmationMessage {
    /// Primary warning title.
    pub title: String,
    /// Detailed description of what will happen.
    pub description: String,
    /// Device identifiers to display (vendor, model, serial, size).
    pub device_identifiers: Vec<String>,
    /// List of operations that will destroy data.
    pub destructive_operations: Vec<String>,
    /// The exact string the user must type to confirm (e.g. device name).
    pub confirmation_string: String,
}

/// Build the Linux device node for a partition on a whole-disk block device.
///
/// Linux uses plain numeric suffixes for disk names that end in a non-digit
/// (`/dev/sdb` -> `/dev/sdb1`) and a `p` separator when the parent device name
/// already ends in a digit (`/dev/nvme0n1` -> `/dev/nvme0n1p1`).
pub fn partition_devnode(device: &str, partition: u32) -> String {
    if device.chars().last().is_some_and(|c| c.is_ascii_digit()) {
        format!("{device}p{partition}")
    } else {
        format!("{device}{partition}")
    }
}

/// Return whether `candidate` is the whole device or one of its partition nodes.
pub fn is_device_or_partition_devnode(device: &str, candidate: &str) -> bool {
    if candidate == device {
        return true;
    }

    let Some(rest) = candidate.strip_prefix(device) else {
        return false;
    };

    if rest.is_empty() {
        return false;
    }

    if device.chars().last().is_some_and(|c| c.is_ascii_digit()) {
        let Some(number) = rest.strip_prefix('p') else {
            return false;
        };
        !number.is_empty() && number.chars().all(|c| c.is_ascii_digit())
    } else {
        rest.chars().all(|c| c.is_ascii_digit())
    }
}

#[cfg(test)]
mod tests {
    use super::{is_device_or_partition_devnode, partition_devnode};

    #[test]
    fn partition_devnode_appends_plain_number_for_sd_devices() {
        assert_eq!(partition_devnode("/dev/sdb", 1), "/dev/sdb1");
        assert_eq!(partition_devnode("/dev/sdaa", 12), "/dev/sdaa12");
    }

    #[test]
    fn partition_devnode_uses_p_separator_when_parent_ends_with_digit() {
        assert_eq!(partition_devnode("/dev/nvme0n1", 1), "/dev/nvme0n1p1");
        assert_eq!(partition_devnode("/dev/mmcblk0", 2), "/dev/mmcblk0p2");
        assert_eq!(partition_devnode("/dev/loop0", 3), "/dev/loop0p3");
    }

    #[test]
    fn device_or_partition_match_rejects_similar_device_names() {
        assert!(is_device_or_partition_devnode("/dev/sdb", "/dev/sdb"));
        assert!(is_device_or_partition_devnode("/dev/sdb", "/dev/sdb1"));
        assert!(!is_device_or_partition_devnode("/dev/sdb", "/dev/sdba"));
        assert!(!is_device_or_partition_devnode("/dev/sdb", "/dev/sdbfoo"));
    }

    #[test]
    fn device_or_partition_match_handles_p_separated_devices() {
        assert!(is_device_or_partition_devnode(
            "/dev/nvme0n1",
            "/dev/nvme0n1"
        ));
        assert!(is_device_or_partition_devnode(
            "/dev/nvme0n1",
            "/dev/nvme0n1p1"
        ));
        assert!(!is_device_or_partition_devnode(
            "/dev/nvme0n1",
            "/dev/nvme0n11"
        ));
        assert!(!is_device_or_partition_devnode(
            "/dev/nvme0n1",
            "/dev/nvme0n1foo"
        ));
    }
}
