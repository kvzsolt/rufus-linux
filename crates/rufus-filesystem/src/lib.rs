//! # Rufus Filesystem Operations
//!
//! Creates filesystems on partitions by invoking external `mkfs` tools.
//!
//! ## Why External Tools (Not In-Process)?
//!
//! Rufus uses fmifs.dll and VDS to format partitions on Windows. On Linux,
//! the mkfs tools (dosfstools, ntfs-3g, exfatprogs, e2fsprogs) are
//! maintained by the filesystem authors themselves, handle edge cases
//! correctly, and receive security updates. Reimplementing FAT32 or NTFS
//! formatting logic in Rust would be a massive, error-prone undertaking
//! with no benefit — and would introduce risks of data corruption.
//!
//! Instead, this module invokes mkfs tools as subprocesses with carefully
//! validated arguments, and parses their exit codes and stderr for errors.

use rufus_core::error::{RufusError, RufusResult};
use rufus_core::traits::FilesystemOps;
use rufus_core::types::*;
use std::process::Stdio;

/// Filesystem operations via external mkfs tools.
pub struct MkfsFilesystemOps;

impl MkfsFilesystemOps {
    /// Create a new filesystem operations instance.
    pub fn new() -> Self {
        tracing::info!("Initializing mkfs filesystem operations");
        Self {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fat32_args_include_label_and_partition() {
        let args =
            MkfsFilesystemOps.build_mkfs_args(&FilesystemType::Fat32, "/dev/sdb1", Some("rufus"));

        assert_eq!(
            args,
            vec![
                "-F".to_string(),
                "32".to_string(),
                "-n".to_string(),
                "RUFUS".to_string(),
                "/dev/sdb1".to_string(),
            ]
        );
    }

    #[test]
    fn ntfs_args_request_fast_format() {
        let args =
            MkfsFilesystemOps.build_mkfs_args(&FilesystemType::Ntfs, "/dev/sdb1", Some("WIN"));

        assert_eq!(
            args,
            vec![
                "-f".to_string(),
                "-L".to_string(),
                "WIN".to_string(),
                "/dev/sdb1".to_string(),
            ]
        );
    }
}

impl Default for MkfsFilesystemOps {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl FilesystemOps for MkfsFilesystemOps {
    async fn format_partition(
        &self,
        partition_devnode: &str,
        filesystem: FilesystemType,
        label: Option<&str>,
    ) -> RufusResult<()> {
        tracing::info!(
            partition = %partition_devnode,
            fs = ?filesystem,
            label = ?label,
            "Formatting partition"
        );

        let cmd = filesystem.mkfs_command();
        let args = self.build_mkfs_args(&filesystem, partition_devnode, label);

        validate_partition_devnode(partition_devnode)?;
        run_checked(cmd, &args, "format filesystem").await?;

        Ok(())
    }

    async fn detect_filesystem(
        &self,
        partition_devnode: &str,
    ) -> RufusResult<Option<FilesystemType>> {
        tracing::debug!(partition = %partition_devnode, "Detecting filesystem");
        // TODO: Use blkid or lsblk to detect filesystem type
        Ok(None)
    }

    async fn set_label(
        &self,
        partition_devnode: &str,
        filesystem: FilesystemType,
        label: &str,
    ) -> RufusResult<()> {
        tracing::info!(
            partition = %partition_devnode,
            fs = ?filesystem,
            label = %label,
            "Setting filesystem label"
        );
        // TODO: Use filesystem-specific label tool:
        // - FAT32: fatlabel / mlabel
        // - NTFS: ntfslabel
        // - exFAT: exfatlabel
        // - ext4: e2label / tune2fs -L
        Ok(())
    }
}

fn validate_partition_devnode(partition_devnode: &str) -> RufusResult<()> {
    if !partition_devnode.starts_with("/dev/") {
        return Err(RufusError::FormatFailed(format!(
            "refusing to format non-device path {partition_devnode}"
        )));
    }
    if !std::path::Path::new(partition_devnode).exists() {
        return Err(RufusError::FormatFailed(format!(
            "partition device {partition_devnode} does not exist"
        )));
    }
    Ok(())
}

async fn run_checked(cmd: &str, args: &[String], action: &str) -> RufusResult<()> {
    tracing::info!(cmd, args = ?args, action, "Executing filesystem command");
    let output = tokio::process::Command::new(cmd)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|e| RufusError::FormatFailed(format!("{cmd}: {e}")))?;

    if output.status.success() {
        return Ok(());
    }

    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    Err(RufusError::FormatFailed(format!(
        "{cmd} exited with {}: {}{}{}",
        output.status,
        stderr.trim(),
        if stdout.trim().is_empty() { "" } else { " | " },
        stdout.trim()
    )))
}

impl MkfsFilesystemOps {
    /// Build the argument list for a mkfs command.
    fn build_mkfs_args(
        &self,
        filesystem: &FilesystemType,
        partition_devnode: &str,
        label: Option<&str>,
    ) -> Vec<String> {
        match filesystem {
            FilesystemType::Fat32 => {
                let mut args = vec!["-F".to_string(), "32".to_string()];
                if let Some(l) = label {
                    args.push("-n".to_string());
                    args.push(l.to_uppercase()); // FAT32 labels are uppercase
                }
                args.push(partition_devnode.to_string());
                args
            }
            FilesystemType::Ntfs => {
                let mut args = vec!["-f".to_string()]; // fast format
                if let Some(l) = label {
                    args.push("-L".to_string());
                    args.push(l.to_string());
                }
                args.push(partition_devnode.to_string());
                args
            }
            FilesystemType::Exfat => {
                let mut args = Vec::new();
                if let Some(l) = label {
                    args.push("-n".to_string());
                    args.push(l.to_string());
                }
                args.push(partition_devnode.to_string());
                args
            }
            FilesystemType::Ext4 => {
                let mut args = vec!["-F".to_string()]; // force
                if let Some(l) = label {
                    args.push("-L".to_string());
                    args.push(l.to_string());
                }
                args.push(partition_devnode.to_string());
                args
            }
            FilesystemType::Udf => {
                let mut args = vec!["--utf8".to_string()];
                if let Some(l) = label {
                    args.push("--lvid".to_string());
                    args.push(l.to_string());
                }
                args.push(partition_devnode.to_string());
                args
            }
        }
    }
}
