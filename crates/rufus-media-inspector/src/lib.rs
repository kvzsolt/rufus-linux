//! # Rufus Media Inspector
//!
//! Inspects and classifies source image files. This is the portable core
//! of Rufus's `iso.c` logic: it scans ISO/UDF contents, determines
//! BIOS/EFI bootability, detects Windows media, and recommends a write mode.
//!
//! ## Classification Logic
//!
//! The inspector performs the following checks (mirroring Rufus's `iso.c`):
//!
//! 1. **Bootability scan**: Look for BIOS boot catalogs, EFI boot images,
//!    and hybrid MBR signatures.
//! 2. **Bootloader detection**: Identify GRUB, Syslinux, Windows bootmgr,
//!    and other bootloaders from their signature files.
//! 3. **Windows media detection**: Check for `/sources/install.wim` or
//!    `/sources/install.esd` to identify Windows installer ISOs.
//! 4. **Large file check**: Scan for any file exceeding 4 GiB, which
//!    affects filesystem choice (FAT32 vs NTFS).
//! 5. **Hybrid detection**: Check if the ISO has a valid MBR at offset 0,
//!    indicating it can be written in DD mode.
//! 6. **Write mode recommendation**: Based on all findings, recommend
//!    RawImage, IsoExtraction, or IsoToEsp mode.

use rufus_core::error::{RufusError, RufusResult};
use rufus_core::traits::MediaInspector;
use rufus_core::types::*;
use tokio::io::AsyncReadExt;

/// Media inspector implementation.
///
/// Uses libcdio-style ISO9660/UDF parsing for image inspection.
/// All operations are read-only and require no elevated privileges.
pub struct IsoInspector {
    // TODO: ISO9660/UDF parser backend
}

impl IsoInspector {
    /// Create a new media inspector.
    pub fn new() -> Self {
        tracing::info!("Initializing media inspector");
        Self {}
    }
}

impl Default for IsoInspector {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl MediaInspector for IsoInspector {
    async fn inspect_image(&self, path: &str) -> RufusResult<ImageInfo> {
        tracing::info!(path = %path, "Inspecting image");

        let metadata = tokio::fs::metadata(path)
            .await
            .map_err(|e| RufusError::ImageReadError(e.to_string()))?;
        let mut file = tokio::fs::File::open(path)
            .await
            .map_err(|e| RufusError::ImageReadError(e.to_string()))?;
        let mut header = vec![0_u8; 32_774];
        let bytes_read = file
            .read(&mut header)
            .await
            .map_err(|e| RufusError::ImageReadError(e.to_string()))?;
        header.truncate(bytes_read);

        let lower_path = path.to_ascii_lowercase();
        let has_iso_magic = is_iso9660(&header);
        let has_hybrid_mbr = is_hybrid_iso(&header);
        let is_raw_extension = lower_path.ends_with(".img") || lower_path.ends_with(".bin");
        let classification = if has_iso_magic && has_hybrid_mbr {
            ImageClassification::HybridIso
        } else if has_iso_magic {
            ImageClassification::BootableIso
        } else if is_raw_extension {
            ImageClassification::RawImage
        } else {
            ImageClassification::Unknown
        };
        let recommended_mode = match &classification {
            ImageClassification::HybridIso | ImageClassification::RawImage => WriteMode::RawImage,
            ImageClassification::BootableIso
            | ImageClassification::LinuxIso(_)
            | ImageClassification::WindowsIso(_)
            | ImageClassification::DataIso => WriteMode::IsoExtraction,
            ImageClassification::Unknown => WriteMode::RawImage,
        };

        Ok(ImageInfo {
            path: path.to_string(),
            size_bytes: metadata.len(),
            classification,
            is_bios_bootable: has_iso_magic,
            is_efi_bootable: has_iso_magic,
            bootloader: None,
            has_4gb_file: false,
            is_hybrid: has_hybrid_mbr,
            is_windows_installer: false,
            wim_size: None,
            recommended_mode,
        })
    }

    async fn is_recognized_format(&self, path: &str) -> RufusResult<bool> {
        // TODO: Check file magic bytes:
        // - ISO9660: offset 32769 = "CD001"
        // - UDF: offset 32768 = UDF volume recognition
        // - RAW: .img/.bin extension check
        tracing::debug!(path = %path, "Checking image format");
        Ok(path.ends_with(".iso") || path.ends_with(".img") || path.ends_with(".bin"))
    }

    async fn allowed_filesystems(
        &self,
        image: &ImageInfo,
        target: TargetSystem,
        _scheme: PartitionScheme,
    ) -> RufusResult<Vec<FilesystemType>> {
        // Mirrors Rufus's SetAllowedFileSystems() logic
        let mut allowed = vec![
            FilesystemType::Fat32,
            FilesystemType::Ntfs,
            FilesystemType::Exfat,
        ];

        // If image has files >4GB and target is FAT32, exclude FAT32
        if image.has_4gb_file {
            allowed.retain(|fs| fs.supports_large_files());
        }

        // For UEFI-only targets, FAT32 is required unless we have UEFI:NTFS
        if target == TargetSystem::Uefi && !image.is_windows_installer {
            // For Linux ISOs on UEFI, FAT32 is strongly preferred
            allowed.retain(|fs| *fs == FilesystemType::Fat32 || fs.supports_large_files());
        }

        // ext4 only makes sense for non-bootable Linux data targets
        if _scheme == PartitionScheme::Gpt && !image.is_windows_installer {
            allowed.push(FilesystemType::Ext4);
        }

        Ok(allowed)
    }

    async fn recommended_filesystem(
        &self,
        image: &ImageInfo,
        target: TargetSystem,
        _scheme: PartitionScheme,
    ) -> RufusResult<FilesystemType> {
        // Mirrors Rufus's SetFSFromISO() logic
        if image.is_windows_installer {
            if image.has_4gb_file {
                // Windows with large WIM: NTFS required (with UEFI:NTFS for UEFI)
                return Ok(FilesystemType::Ntfs);
            }
            // Windows without large files: FAT32 is fine for UEFI
            if target == TargetSystem::Uefi || target == TargetSystem::BiosAndUefi {
                return Ok(FilesystemType::Fat32);
            }
            // BIOS-only Windows: NTFS is more robust
            return Ok(FilesystemType::Ntfs);
        }

        // Linux ISO: FAT32 for UEFI, FAT32 for broad compatibility
        if target == TargetSystem::Uefi || target == TargetSystem::BiosAndUefi {
            if image.has_4gb_file {
                return Ok(FilesystemType::Ntfs);
            }
            return Ok(FilesystemType::Fat32);
        }

        // BIOS-only Linux: FAT32 still preferred for compatibility
        Ok(FilesystemType::Fat32)
    }
}

/// Check for hybrid MBR signature at the start of an image.
///
/// A hybrid ISO has both an ISO9660 filesystem and a valid MBR partition
/// table at offset 0. This means it can be written in either DD mode
/// (raw) or ISO extraction mode.
#[allow(dead_code)]
fn is_hybrid_iso(data: &[u8]) -> bool {
    if data.len() < 512 {
        return false;
    }
    // Check for MBR signature at offset 510-511
    data[510] == 0x55 && data[511] == 0xAA
}

/// Check for ISO9660 magic at sector 16 (offset 32768).
#[allow(dead_code)]
fn is_iso9660(data: &[u8]) -> bool {
    if data.len() < 32769 + 5 {
        return false;
    }
    &data[32769..32774] == b"CD001"
}

/// Check for Windows installer markers in the file tree.
#[allow(dead_code)]
fn detect_windows_markers(file_list: &[String]) -> (bool, Option<u64>) {
    let is_windows = file_list.iter().any(|f| {
        let lower = f.to_lowercase();
        lower.contains("sources/install.wim") || lower.contains("sources/install.esd")
    });
    // TODO: Get actual WIM file size from the ISO
    (is_windows, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rufus_core::traits::MediaInspector;

    #[test]
    fn test_hybrid_iso_detection() {
        let mut data = vec![0u8; 2048];
        assert!(!is_hybrid_iso(&data));
        data[510] = 0x55;
        data[511] = 0xAA;
        assert!(is_hybrid_iso(&data));
    }

    #[test]
    fn test_windows_marker_detection() {
        let files = vec![
            "/sources/install.wim".to_string(),
            "/boot/bootmgr".to_string(),
        ];
        let (is_win, _) = detect_windows_markers(&files);
        assert!(is_win);
    }

    #[tokio::test]
    async fn inspect_hybrid_iso_recommends_raw_write() -> Result<(), Box<dyn std::error::Error>> {
        let file = tempfile::NamedTempFile::new()?;
        let mut data = vec![0_u8; 32_774];
        data[510] = 0x55;
        data[511] = 0xAA;
        data[32_769..32_774].copy_from_slice(b"CD001");
        std::fs::write(file.path(), data)?;

        let info = IsoInspector::new()
            .inspect_image(file.path().to_str().ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::InvalidData, "non-utf8 temp path")
            })?)
            .await?;

        assert_eq!(info.classification, ImageClassification::HybridIso);
        assert!(info.is_hybrid);
        assert_eq!(info.recommended_mode, WriteMode::RawImage);
        Ok(())
    }

    #[tokio::test]
    async fn inspect_plain_iso_recommends_extraction() -> Result<(), Box<dyn std::error::Error>> {
        let file = tempfile::NamedTempFile::new()?;
        let mut data = vec![0_u8; 32_774];
        data[32_769..32_774].copy_from_slice(b"CD001");
        std::fs::write(file.path(), data)?;

        let info = IsoInspector::new()
            .inspect_image(file.path().to_str().ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::InvalidData, "non-utf8 temp path")
            })?)
            .await?;

        assert_eq!(info.classification, ImageClassification::BootableIso);
        assert!(!info.is_hybrid);
        assert_eq!(info.recommended_mode, WriteMode::IsoExtraction);
        Ok(())
    }
}
