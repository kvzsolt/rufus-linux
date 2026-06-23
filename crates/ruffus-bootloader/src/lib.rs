//! # Ruffus Bootloader Operations
//!
//! Installs and configures bootloaders on target devices. The initial
//! implementation supports GRUB for BIOS/UEFI and UEFI:NTFS integration.
//!
//! ## Phase Strategy
//!
//! - **MVP/Intermediate**: GRUB for BIOS + UEFI, UEFI:NTFS integration
//! - **Advanced**: Syslinux support for specific Linux ISOs
//! - **Expert**: Legacy bootsector patching (GRUB4DOS, KolibriOS, etc.)
//!
//! ## GRUB Installation
//!
//! GRUB is the primary bootloader because:
//! - It supports both BIOS and UEFI boot paths
//! - `grub-install` handles MBR/PBR writing automatically
//! - `grub-mkimage` can generate custom core images
//! - shim integration provides Secure Boot support
//!
//! ## UEFI:NTFS
//!
//! The UEFI:NTFS helper is an external payload from the upstream project.
//! It should NOT be reimplemented — the signed binaries from the upstream
//! project must be reused for Secure Boot compatibility. Microsoft-signed
//! binaries use GPLv2-licensed ntfs-3g–derived drivers, not GPLv3.

use ruffus_core::traits::BootloaderOps;
use ruffus_core::types::*;
use ruffus_core::error::{RuffusError, RuffusResult};

/// Bootloader operations implementation.
pub struct LinuxBootloaderOps {
    /// Path to grub-install binary.
    grub_install: String,
    /// Path to grub-mkimage binary.
    #[allow(dead_code)]
    grub_mkimage: String,
    /// Path to UEFI:NTFS payload files.
    uefi_ntfs_path: Option<String>,
}

impl LinuxBootloaderOps {
    /// Create a new bootloader operations instance.
    pub fn new() -> Self {
        Self {
            grub_install: "grub-install".to_string(),
            grub_mkimage: "grub-mkimage".to_string(),
            uefi_ntfs_path: None,
        }
    }

    /// Set a custom path for grub-install.
    pub fn with_grub_install(mut self, path: &str) -> Self {
        self.grub_install = path.to_string();
        self
    }

    /// Set the path to UEFI:NTFS payload files.
    pub fn with_uefi_ntfs_path(mut self, path: &str) -> Self {
        self.uefi_ntfs_path = Some(path.to_string());
        self
    }
}

impl Default for LinuxBootloaderOps {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl BootloaderOps for LinuxBootloaderOps {
    async fn install_grub_bios(
        &self,
        device: &str,
        partition: u32,
        partition_devnode: &str,
    ) -> RuffusResult<()> {
        tracing::info!(
            device = %device,
            partition = partition,
            partition_devnode = %partition_devnode,
            "Installing GRUB for BIOS boot"
        );

        // TODO: Execute grub-install:
        // grub-install --target=i386-pc --boot-directory=/mnt/EFI/boot {device}
        //
        // Steps:
        // 1. Mount the target partition
        // 2. Run grub-install with --target=i386-pc
        // 3. Write GRUB config
        // 4. Unmount

        Ok(())
    }

    async fn install_grub_uefi(
        &self,
        device: &str,
        esp_partition: u32,
        esp_devnode: &str,
    ) -> RuffusResult<()> {
        tracing::info!(
            device = %device,
            esp_partition = esp_partition,
            esp_devnode = %esp_devnode,
            "Installing GRUB for UEFI boot"
        );

        // TODO: Execute grub-install:
        // grub-install --target=x86_64-efi --efi-directory=/mnt/EFI --removable {device}
        //
        // For Secure Boot: use shim-install instead, which installs
        // shimx64.efi as the bootloader and GRUB as the second stage.
        //
        // Steps:
        // 1. Mount the ESP partition
        // 2. Create /EFI/BOOT directory
        // 3. Run grub-install with --target=x86_64-efi --removable
        // 4. (Optional) Run shim-install for Secure Boot
        // 5. Unmount

        Ok(())
    }

    async fn setup_uefi_ntfs(
        &self,
        helper_partition_devnode: &str,
        ntfs_efi_path: &str,
    ) -> RuffusResult<()> {
        tracing::info!(
            helper = %helper_partition_devnode,
            ntfs_efi = %ntfs_efi_path,
            "Setting up UEFI:NTFS helper partition"
        );

        let uefi_ntfs_path = self.uefi_ntfs_path.as_ref()
            .ok_or_else(|| RuffusError::UefiNtfsMissing(
                "UEFI:NTFS payload path not configured".to_string()
            ))?;

        // TODO: Steps:
        // 1. Mount the helper FAT partition
        // 2. Copy UEFI:NTFS loader files from {uefi_ntfs_path} to /EFI/BOOT/
        //    - Copy uefi-ntfs/bootx64.efi → /EFI/BOOT/BOOTX64.EFI
        //    - Copy uefi-ntfs/ntfs.efi (NTFS driver)
        // 3. Create a configuration that chain-loads the NTFS partition's {ntfs_efi_path}
        // 4. Unmount

        let _ = uefi_ntfs_path;
        Ok(())
    }

    async fn write_mbr(&self, device: &str, mbr_data: &[u8]) -> RuffusResult<()> {
        tracing::warn!(device = %device, size = mbr_data.len(), "Writing MBR");
        // TODO: Write the first 440 bytes of mbr_data to the device
        // (only the boot code portion, not the partition table)
        // Use pwrite to write at offset 0
        Ok(())
    }

    async fn write_pbr(
        &self,
        partition_devnode: &str,
        pbr_data: &[u8],
    ) -> RuffusResult<()> {
        tracing::warn!(
            partition = %partition_devnode,
            size = pbr_data.len(),
            "Writing PBR"
        );
        // TODO: Write boot sector to the partition
        Ok(())
    }

    async fn check_bootloader_available(
        &self,
        bootloader: BootloaderType,
    ) -> RuffusResult<bool> {
        match bootloader {
            BootloaderType::Grub2 => {
                // Check if grub-install is available
                Ok(tokio::process::Command::new(&self.grub_install)
                    .arg("--version")
                    .output()
                    .await
                    .map(|o| o.status.success())
                    .unwrap_or(false))
            }
            _ => {
                tracing::warn!(bootloader = ?bootloader, "Bootloader not yet supported");
                Ok(false)
            }
        }
    }
}
