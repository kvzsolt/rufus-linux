//! # Ruffus Windows Media Handler
//!
//! Handles Windows-specific ISO operations including WIM splitting,
//! Windows To Go preparation, and bootloader file patching.
//!
//! ## WIM Splitting
//!
//! When a Windows ISO contains an `install.wim` file larger than 4 GiB and
//! the target filesystem is FAT32, Rufus splits the WIM into `.swm` pieces
//! using `WimSplitFile()`. On Linux, the equivalent tool is **wimlib**
//! (`wimlib-imagex split`), which is the standard open-source WIM handler.
//!
//! ## Windows To Go
//!
//! Windows To Go support is an **expert-phase** feature. It involves:
//! - Creating ESP + MSR + data partitions (GPT)
//! - Applying the WIM image to the data partition
//! - Patching BCD and bootloader configuration
//! - Installing UEFI boot files on the ESP
//!
//! This should NOT be implemented until the core storage and boot pipeline
//! is proven reliable.

use ruffus_core::traits::WindowsMediaHandler;
use ruffus_core::types::*;
use ruffus_core::error::{RuffusError, RuffusResult};

/// Windows media handler implementation using wimlib.
pub struct WimlibWindowsHandler {
    /// Path to wimlib-imagex binary.
    wimlib_path: String,
}

impl WimlibWindowsHandler {
    /// Create a new Windows media handler.
    pub fn new() -> Self {
        Self {
            wimlib_path: "wimlib-imagex".to_string(),
        }
    }

    /// Create with a custom wimlib-imagex path.
    pub fn with_wimlib_path(mut self, path: &str) -> Self {
        self.wimlib_path = path.to_string();
        self
    }
}

impl Default for WimlibWindowsHandler {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl WindowsMediaHandler for WimlibWindowsHandler {
    async fn split_wim(
        &self,
        source_wim: &str,
        output_dir: &str,
        split_size_bytes: u64,
    ) -> RuffusResult<Vec<String>> {
        tracing::info!(
            source = %source_wim,
            output = %output_dir,
            split_size = split_size_bytes,
            "Splitting WIM file"
        );

        // TODO: Execute wimlib-imagex split:
        // wimlib-imagex split {source_wim} {output_dir}/install.swm {split_size_bytes}
        //
        // This produces install.swm, install2.swm, install3.swm, etc.
        // The split files are automatically sized to not exceed split_size_bytes.

        let output_swm = format!("{}/install.swm", output_dir);
        Ok(vec![output_swm])
    }

    async fn prepare_windows_to_go(
        &self,
        target_device: &str,
        _image: &ImageInfo,
        esp_partition: u32,
    ) -> RuffusResult<()> {
        tracing::warn!(
            device = %target_device,
            esp = esp_partition,
            "Preparing Windows To Go (EXPERT FEATURE)"
        );

        // TODO: Expert-phase implementation:
        // 1. Apply WIM image to data partition using wimlib-imagex apply
        // 2. Create EFI partition structure
        // 3. Patch BCD store for WTG
        // 4. Install UEFI boot files
        // 5. Set up unattend.xml for WTG

        Err(RuffusError::InternalError(
            "Windows To Go is not yet implemented (expert-phase feature)".to_string()
        ))
    }

    async fn patch_bootloader_files(
        &self,
        mount_point: &str,
        target_system: TargetSystem,
    ) -> RuffusResult<()> {
        tracing::info!(
            mount = %mount_point,
            target = ?target_system,
            "Patching Windows bootloader files"
        );

        // TODO: Patch boot configuration:
        // - For BIOS: ensure bootmgr and BCD are in the right place
        // - For UEFI: ensure EFI/boot/bootx64.efi exists
        // - Handle dual-boot configurations

        Ok(())
    }
}

impl WimlibWindowsHandler {
    /// Check if wimlib-imagex is available on the system.
    pub async fn is_wimlib_available(&self) -> bool {
        tokio::process::Command::new(&self.wimlib_path)
            .arg("--version")
            .output()
            .await
            .map(|o| o.status.success())
            .unwrap_or(false)
    }
}
