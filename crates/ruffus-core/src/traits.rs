//! Core trait definitions for Ruffus subsystems.
//!
//! Each trait defines the **contract** a subsystem must fulfill. Concrete
//! implementations live in their respective crates. This separation ensures:
//!
//! - Testability: mock implementations can be swapped in during testing.
//! - Portability: the core logic does not depend on specific OS APIs.
//! - Safety: the trait boundaries make it explicit which operations are
//!   destructive and which are read-only.

use crate::{
    error::RuffusResult,
    types::*,
};

// ─── Device Probe Trait ─────────────────────────────────────────────────────

/// Discovers and monitors removable block devices.
///
/// The Linux implementation uses libudev/UDisks2 as primary sources and
/// sysfs as a fallback diagnostic path. This replaces Rufus's Windows
/// SetupAPI/ConfigMgr enumeration strategy.
#[async_trait::async_trait]
pub trait DeviceProbe: Send + Sync {
    /// List all currently connected removable block devices.
    async fn list_removable_devices(&self) -> RuffusResult<Vec<DeviceInfo>>;

    /// Get detailed information about a specific device.
    async fn get_device_info(&self, id: &DeviceId) -> RuffusResult<DeviceInfo>;

    /// Verify that a device still matches the expected identity.
    /// This prevents TOCTOU attacks where a device is swapped between
    /// selection and write.
    async fn verify_device_identity(&self, id: &DeviceId) -> RuffusResult<bool>;

    /// Check whether a device is currently mounted (any partition).
    async fn is_device_mounted(&self, id: &DeviceId) -> RuffusResult<bool>;

    /// Unmount all partitions on the given device.
    async fn unmount_device(&self, id: &DeviceId) -> RuffusResult<()>;

    /// Receive a stream of device hotplug events.
    async fn watch_devices(&self) -> RuffusResult<tokio::sync::mpsc::Receiver<DeviceEvent>>;
}

/// Events from the device monitor.
#[derive(Debug, Clone)]
pub enum DeviceEvent {
    /// A new removable device was connected.
    Added(DeviceInfo),
    /// A device was disconnected.
    Removed(DeviceId),
    /// A device's properties changed (e.g. mounted/unmounted).
    Changed(DeviceInfo),
}

// ─── Media Inspector Trait ──────────────────────────────────────────────────

/// Inspects and classifies source image files.
///
/// This is the portable core of Rufus's `iso.c` logic. It scans ISO/UDF
/// contents, determines BIOS/EFI bootability, detects Windows media, and
/// recommends a write mode. The classification logic is OS-independent;
/// only the file-reading layer varies.
#[async_trait::async_trait]
pub trait MediaInspector: Send + Sync {
    /// Fully analyze a source image file.
    async fn inspect_image(&self, path: &str) -> RuffusResult<ImageInfo>;

    /// Quick check: is this file a recognized image format at all?
    async fn is_recognized_format(&self, path: &str) -> RuffusResult<bool>;

    /// Determine which filesystems are allowed for a given image and target.
    /// This replaces Rufus's `SetAllowedFileSystems()`.
    async fn allowed_filesystems(
        &self,
        image: &ImageInfo,
        target: TargetSystem,
        scheme: PartitionScheme,
    ) -> RuffusResult<Vec<FilesystemType>>;

    /// Determine the best filesystem for a given image.
    /// This replaces Rufus's `SetFSFromISO()`.
    async fn recommended_filesystem(
        &self,
        image: &ImageInfo,
        target: TargetSystem,
        scheme: PartitionScheme,
    ) -> RuffusResult<FilesystemType>;
}

// ─── Job Planner Trait ──────────────────────────────────────────────────────

/// Plans the sequence of operations for a write job.
///
/// This is Rufus's `BootCheckThread` + `FormatThread` decision logic,
/// extracted into a pure function that produces a `JobPlan`. The planner
/// does not perform I/O — it only decides *what* to do.
#[async_trait::async_trait]
pub trait JobPlanner: Send + Sync {
    /// Produce a complete job plan from user selections.
    async fn plan_job(
        &self,
        target: &DeviceInfo,
        image: &ImageInfo,
        user_selections: UserSelections,
    ) -> RuffusResult<JobPlan>;

    /// Validate that a job plan is still safe to execute
    /// (e.g. device hasn't been swapped).
    async fn validate_plan(&self, plan: &JobPlan) -> RuffusResult<SafetyCheckResult>;

    /// Estimate the total bytes to write for a given plan.
    async fn estimate_write_size(&self, plan: &JobPlan) -> RuffusResult<u64>;
}

/// User selections from the GUI.
#[derive(Debug, Clone)]
pub struct UserSelections {
    /// Selected partition scheme.
    pub partition_scheme: PartitionScheme,
    /// Selected target system.
    pub target_system: TargetSystem,
    /// Selected filesystem.
    pub filesystem: FilesystemType,
    /// Selected write mode (user may override the recommended mode).
    pub write_mode: Option<WriteMode>,
    /// Whether persistence partition is requested.
    pub persistence: bool,
    /// Persistence size in bytes (if requested).
    pub persistence_size: Option<u64>,
}

// ─── Partitioner Trait ──────────────────────────────────────────────────────

/// Creates and modifies partition tables on block devices.
///
/// The Linux implementation wraps libparted (in-process API) or sfdisk
/// (scriptable external tool). This replaces Rufus's IOCTL_DISK_* flows.
///
/// # Safety
///
/// All methods in this trait are **destructive**. They must only be called
/// by the privileged helper after user confirmation and safety checks.
#[async_trait::async_trait]
pub trait Partitioner: Send + Sync {
    /// Create a new partition table (destroys existing table).
    async fn create_table(
        &self,
        device: &str,
        scheme: PartitionScheme,
    ) -> RuffusResult<()>;

    /// Create a partition on the device.
    async fn create_partition(
        &self,
        device: &str,
        creation: &PartitionCreation,
    ) -> RuffusResult<String>; // Returns partition devnode

    /// Delete all partitions from the device.
    async fn wipe_partitions(&self, device: &str) -> RuffusResult<()>;

    /// Set the partition type GUID or byte.
    async fn set_partition_type(
        &self,
        device: &str,
        partition: u32,
        type_code: &PartitionTypeCode,
    ) -> RuffusResult<()>;

    /// Mark a partition as bootable (for MBR active flag).
    async fn set_boot_flag(
        &self,
        device: &str,
        partition: u32,
    ) -> RuffusResult<()>;

    /// Tell the kernel to reread the partition table.
    /// Replaces Rufus's IOCTL_DISK_UPDATE_PROPERTIES.
    async fn reread_partition_table(&self, device: &str) -> RuffusResult<()>;
}

// ─── Filesystem Operations Trait ────────────────────────────────────────────

/// Creates filesystems on partitions.
///
/// The Linux implementation invokes `mkfs.fat`, `mkntfs`, `mkfs.exfat`,
/// etc. as external processes. This replaces Rufus's fmifs.dll/VDS paths.
///
/// # Rationale
///
/// Rufus reimplements formatting logic through Windows DLLs. On Linux,
/// the mkfs tools are battle-tested, maintained by filesystem authors,
/// and handle edge cases correctly. Reimplementing them in Rust would
/// be a massive, error-prone undertaking with no benefit.
#[async_trait::async_trait]
pub trait FilesystemOps: Send + Sync {
    /// Format a partition with the specified filesystem.
    async fn format_partition(
        &self,
        partition_devnode: &str,
        filesystem: FilesystemType,
        label: Option<&str>,
    ) -> RuffusResult<()>;

    /// Check if a filesystem exists on the given partition.
    async fn detect_filesystem(&self, partition_devnode: &str) -> RuffusResult<Option<FilesystemType>>;

    /// Set the volume label on an existing filesystem.
    async fn set_label(
        &self,
        partition_devnode: &str,
        filesystem: FilesystemType,
        label: &str,
    ) -> RuffusResult<()>;
}

// ─── Raw Writer Trait ───────────────────────────────────────────────────────

/// Writes raw image data directly to block devices.
///
/// This is the "DD mode" engine. It opens the whole device node, performs
/// aligned buffered writes, flushes, and rereads the partition table.
/// Replaces Rufus's `WriteDrive()`.
///
/// # Safety
///
/// Raw writing destroys all data on the target device. The implementation
/// must verify the device identity before each write chunk to detect
/// device swaps mid-operation.
#[async_trait::async_trait]
pub trait RawWriter: Send + Sync {
    /// Write a source image file to a target device byte-for-byte.
    async fn write_image(
        &self,
        source_path: &str,
        target_device: &str,
        options: WriteOptions,
    ) -> RuffusResult<WriteResult>;

    /// Zero out (wipe) the first N bytes of a device.
    async fn zero_device(
        &self,
        target_device: &str,
        size_bytes: u64,
    ) -> RuffusResult<()>;

    /// Verify a previously written image by checksumming.
    async fn verify_write(
        &self,
        source_path: &str,
        target_device: &str,
    ) -> RuffusResult<VerifyResult>;
}

/// Options for a raw write operation.
#[derive(Debug, Clone)]
pub struct WriteOptions {
    /// Logical sector size for alignment.
    pub sector_size: u64,
    /// Whether to use "fast zeroing" for the initial wipe.
    pub fast_zero: bool,
    /// Cancellation token.
    pub cancel: tokio_util::sync::CancellationToken,
    /// Progress callback.
    pub on_progress: tokio::sync::mpsc::Sender<f64>,
}

/// Result of a raw write operation.
#[derive(Debug, Clone)]
pub struct WriteResult {
    /// Total bytes written.
    pub bytes_written: u64,
    /// Time taken in seconds.
    pub elapsed_secs: f64,
    /// Average write speed in bytes/sec.
    pub speed_bps: u64,
}

/// Result of a verification pass.
#[derive(Debug, Clone)]
pub struct VerifyResult {
    /// Whether the verification passed.
    pub passed: bool,
    /// Number of bytes verified.
    pub bytes_verified: u64,
    /// Mismatches found (offset, expected, actual).
    pub mismatches: Vec<(u64, u8, u8)>,
}

// ─── Bootloader Operations Trait ────────────────────────────────────────────

/// Installs and configures bootloaders.
///
/// The initial implementation supports GRUB for BIOS/UEFI and UEFI:NTFS
/// integration. Legacy bootsector patching (Syslinux, GRUB4DOS, etc.)
/// is deferred to later phases per the architecture decision.
#[async_trait::async_trait]
pub trait BootloaderOps: Send + Sync {
    /// Install GRUB for BIOS boot on the target device.
    async fn install_grub_bios(
        &self,
        device: &str,
        partition: u32,
        partition_devnode: &str,
    ) -> RuffusResult<()>;

    /// Install GRUB for UEFI boot on the target device.
    async fn install_grub_uefi(
        &self,
        device: &str,
        esp_partition: u32,
        esp_devnode: &str,
    ) -> RuffusResult<()>;

    /// Set up the UEFI:NTFS helper partition.
    /// This creates the tiny FAT partition with the UEFI:NTFS loader
    /// that chain-loads the NTFS partition's EFI boot file.
    async fn setup_uefi_ntfs(
        &self,
        helper_partition_devnode: &str,
        ntfs_efi_path: &str,
    ) -> RuffusResult<()>;

    /// Write the Master Boot Record to the device.
    async fn write_mbr(&self, device: &str, mbr_data: &[u8]) -> RuffusResult<()>;

    /// Write the Partition Boot Record to a specific partition.
    async fn write_pbr(
        &self,
        partition_devnode: &str,
        pbr_data: &[u8],
    ) -> RuffusResult<()>;

    /// Check whether the required bootloader binaries are available.
    async fn check_bootloader_available(
        &self,
        bootloader: BootloaderType,
    ) -> RuffusResult<bool>;
}

// ─── Windows Media Handler Trait ────────────────────────────────────────────

/// Handles Windows-specific ISO operations.
///
/// This covers WIM splitting, Windows To Go preparation, and
/// Windows bootloader file manipulation. These are the features
/// that make a Rufus clone competitive for Windows media.
#[async_trait::async_trait]
pub trait WindowsMediaHandler: Send + Sync {
    /// Split a WIM file into SWM parts for FAT32 compatibility.
    /// Uses wimlib as the backend.
    async fn split_wim(
        &self,
        source_wim: &str,
        output_dir: &str,
        split_size_bytes: u64,
    ) -> RuffusResult<Vec<String>>;

    /// Check if an image requires WIM splitting for FAT32 targets.
    fn requires_wim_split(&self, image: &ImageInfo, target_fs: FilesystemType) -> bool {
        image.is_windows_installer
            && image.has_4gb_file
            && !target_fs.supports_large_files()
    }

    /// Prepare a Windows To Go workspace.
    /// This is an expert-phase feature.
    async fn prepare_windows_to_go(
        &self,
        target_device: &str,
        image: &ImageInfo,
        esp_partition: u32,
    ) -> RuffusResult<()>;

    /// Patch Windows bootloader files for the target configuration.
    async fn patch_bootloader_files(
        &self,
        mount_point: &str,
        target_system: TargetSystem,
    ) -> RuffusResult<()>;
}

// ─── Safety Guardrails Trait ────────────────────────────────────────────────

/// Performs safety checks before destructive operations.
///
/// This is the most critical subsystem. It prevents data loss from
/// device misidentification, ensures the user has explicitly confirmed
/// destructive operations, and validates that the target device still
/// matches expectations at every stage.
#[async_trait::async_trait]
pub trait SafetyGuardrails: Send + Sync {
    /// Run all pre-write safety checks.
    async fn pre_write_checks(
        &self,
        target: &DeviceInfo,
        image: &ImageInfo,
        plan: &JobPlan,
    ) -> RuffusResult<SafetyCheckResult>;

    /// Re-verify device identity before a destructive step.
    /// This MUST be called immediately before each write operation.
    async fn reverify_before_destructive_step(
        &self,
        target: &DeviceId,
    ) -> RuffusResult<bool>;

    /// Check whether the target device is safe to write to.
    /// Rejects fixed disks, system disks, and RAID members.
    async fn is_safe_target(&self, device: &DeviceInfo) -> RuffusResult<SafetyCheck>;

    /// Generate the user-facing confirmation message for a destructive operation.
    async fn generate_confirmation(
        &self,
        target: &DeviceInfo,
        plan: &JobPlan,
    ) -> RuffusResult<ConfirmationMessage>;
}
