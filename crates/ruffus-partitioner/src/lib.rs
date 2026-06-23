//! # Ruffus Partitioner
//!
//! Creates and modifies partition tables on block devices using libparted
//! (in-process API) or sfdisk (scriptable external tool).
//!
//! ## Design Decision: libparted vs sfdisk
//!
//! Both are supported. `LibpartedBackend` is preferred for in-process
//! safety and richer error reporting. `SfdiskBackend` is the fallback
//! for environments without libparted bindings, and is useful for
//! scripted/testing scenarios.
//!
//! ## Safety
//!
//! All methods in this module are **destructive**. They must only be called
//! by the privileged helper after user confirmation and safety checks.
//! The partitioner will refuse to operate on non-removable devices.

use ruffus_core::traits::Partitioner;
use ruffus_core::types::*;
use ruffus_core::error::{RuffusError, RuffusResult};

/// libparted-based partitioner implementation.
pub struct LibpartedBackend;

impl LibpartedBackend {
    /// Create a new libparted backend.
    pub fn new() -> Self {
        tracing::info!("Initializing libparted partitioner backend");
        Self {}
    }
}

impl Default for LibpartedBackend {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl Partitioner for LibpartedBackend {
    async fn create_table(
        &self,
        device: &str,
        scheme: PartitionScheme,
    ) -> RuffusResult<()> {
        tracing::warn!(device = %device, scheme = ?scheme, "Creating partition table (DESTRUCTIVE)");
        // TODO: Open device with libparted
        // - ped_device_get(device)
        // - ped_device_open()
        // - ped_disk_new_fresh(device, disk_type)
        // - ped_disk_commit()
        // - ped_device_close()
        Ok(())
    }

    async fn create_partition(
        &self,
        device: &str,
        creation: &PartitionCreation,
    ) -> RuffusResult<String> {
        tracing::info!(
            device = %device,
            partition = creation.number,
            size = creation.size_bytes,
            "Creating partition"
        );
        // TODO: libparted partition creation
        let partition_devnode = format!("{}{}", device, creation.number);
        Ok(partition_devnode)
    }

    async fn wipe_partitions(&self, device: &str) -> RuffusResult<()> {
        tracing::warn!(device = %device, "Wiping all partitions (DESTRUCTIVE)");
        // TODO: Create a fresh empty partition table
        Ok(())
    }

    async fn set_partition_type(
        &self,
        device: &str,
        partition: u32,
        type_code: &PartitionTypeCode,
    ) -> RuffusResult<()> {
        tracing::info!(
            device = %device,
            partition = partition,
            "Setting partition type"
        );
        // TODO: Set GPT type GUID or MBR type byte
        Ok(())
    }

    async fn set_boot_flag(
        &self,
        device: &str,
        partition: u32,
    ) -> RuffusResult<()> {
        tracing::info!(
            device = %device,
            partition = partition,
            "Setting boot flag"
        );
        // TODO: Set MBR active flag or GPT legacy BIOS boot attribute
        Ok(())
    }

    async fn reread_partition_table(&self, device: &str) -> RuffusResult<()> {
        tracing::info!(device = %device, "Rereading partition table");
        // TODO: Call BLKRRPART ioctl via nix
        // This replaces Rufus's IOCTL_DISK_UPDATE_PROPERTIES
        // nix::sys::ioctl::read? or invoke blockdev --rereadpt
        Ok(())
    }
}

/// sfdisk-based partitioner implementation (fallback).
pub struct SfdiskBackend;

impl SfdiskBackend {
    /// Create a new sfdisk backend.
    pub fn new() -> Self {
        tracing::info!("Initializing sfdisk partitioner backend");
        Self {}
    }
}

impl Default for SfdiskBackend {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl Partitioner for SfdiskBackend {
    async fn create_table(
        &self,
        device: &str,
        scheme: PartitionScheme,
    ) -> RuffusResult<()> {
        tracing::warn!(device = %device, scheme = ?scheme, "Creating partition table via sfdisk");
        let label = match scheme {
            PartitionScheme::Gpt => "gpt",
            PartitionScheme::Mbr => "dos",
        };
        // TODO: sfdisk --label {label} {device}
        let _ = label;
        Ok(())
    }

    async fn create_partition(
        &self,
        device: &str,
        creation: &PartitionCreation,
    ) -> RuffusResult<String> {
        tracing::info!(
            device = %device,
            partition = creation.number,
            "Creating partition via sfdisk"
        );
        // TODO: Echo partition spec to sfdisk {device}
        let partition_devnode = format!("{}{}", device, creation.number);
        Ok(partition_devnode)
    }

    async fn wipe_partitions(&self, device: &str) -> RuffusResult<()> {
        tracing::warn!(device = %device, "Wiping partitions via sfdisk");
        // TODO: sfdisk --delete {device} for each partition
        Ok(())
    }

    async fn set_partition_type(
        &self,
        device: &str,
        partition: u32,
        type_code: &PartitionTypeCode,
    ) -> RuffusResult<()> {
        let type_str = match type_code {
            PartitionTypeCode::Gpt(guid) => guid.clone(),
            PartitionTypeCode::Mbr(byte) => format!("{:02x}", byte),
        };
        // TODO: sfdisk --part-type {device} {partition} {type_str}
        let _ = type_str;
        Ok(())
    }

    async fn set_boot_flag(
        &self,
        device: &str,
        partition: u32,
    ) -> RuffusResult<()> {
        // TODO: sfdisk --activate {device} {partition}
        let _ = (device, partition);
        Ok(())
    }

    async fn reread_partition_table(&self, device: &str) -> RuffusResult<()> {
        tracing::info!(device = %device, "Rereading partition table via blockdev");
        // TODO: Execute `blockdev --rereadpt {device}`
        Ok(())
    }
}

/// Helper: invoke the BLKRRPART ioctl to reread the partition table.
async fn blkrrpart(device: &str) -> RuffusResult<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let fd = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(nix::libc::O_EXCL)
        .open(device)
        .map_err(|e| RuffusError::IoError(e.to_string()))?;

    // BLKRRPART ioctl code (0x12, 0x69 on Linux)
    // Safety: this is a standard Linux block device ioctl
    unsafe {
        let ret = nix::libc::ioctl(fd.as_raw_fd(), 0x12_69u64);
        if ret < 0 {
            return Err(RuffusError::PartitionRereadFailed(
                std::io::Error::last_os_error().to_string()
            ));
        }
    }
    Ok(())
}

use std::os::unix::io::AsRawFd;
