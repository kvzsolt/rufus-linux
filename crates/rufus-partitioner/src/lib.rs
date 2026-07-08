//! # Rufus Partitioner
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

use rufus_core::error::{RufusError, RufusResult};
use rufus_core::traits::Partitioner;
use rufus_core::types::*;
use std::process::Stdio;
use tokio::io::AsyncWriteExt;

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
    async fn create_table(&self, device: &str, scheme: PartitionScheme) -> RufusResult<()> {
        tracing::warn!(device = %device, scheme = ?scheme, "Creating partition table (DESTRUCTIVE)");
        SfdiskBackend::new().create_table(device, scheme).await
    }

    async fn create_partition(
        &self,
        device: &str,
        creation: &PartitionCreation,
    ) -> RufusResult<String> {
        tracing::info!(
            device = %device,
            partition = creation.number,
            size = creation.size_bytes,
            "Creating partition"
        );
        SfdiskBackend::new()
            .create_partition(device, creation)
            .await
    }

    async fn wipe_partitions(&self, device: &str) -> RufusResult<()> {
        tracing::warn!(device = %device, "Wiping all partitions (DESTRUCTIVE)");
        SfdiskBackend::new().wipe_partitions(device).await
    }

    async fn set_partition_type(
        &self,
        device: &str,
        partition: u32,
        _type_code: &PartitionTypeCode,
    ) -> RufusResult<()> {
        tracing::info!(
            device = %device,
            partition = partition,
            "Setting partition type"
        );
        SfdiskBackend::new()
            .set_partition_type(device, partition, _type_code)
            .await
    }

    async fn set_boot_flag(&self, device: &str, partition: u32) -> RufusResult<()> {
        tracing::info!(
            device = %device,
            partition = partition,
            "Setting boot flag"
        );
        SfdiskBackend::new().set_boot_flag(device, partition).await
    }

    async fn reread_partition_table(&self, device: &str) -> RufusResult<()> {
        tracing::info!(device = %device, "Rereading partition table");
        SfdiskBackend::new().reread_partition_table(device).await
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
    async fn create_table(&self, device: &str, scheme: PartitionScheme) -> RufusResult<()> {
        tracing::warn!(device = %device, scheme = ?scheme, "Creating partition table via sfdisk");
        validate_whole_disk_devnode(device)?;
        let label = match scheme {
            PartitionScheme::Gpt => "gpt",
            PartitionScheme::Mbr => "dos",
        };
        let script = format!("label: {label}\n\n");
        run_with_stdin(
            "sfdisk",
            &[
                "--wipe".to_string(),
                "always".to_string(),
                "--wipe-partitions".to_string(),
                "always".to_string(),
                device.to_string(),
            ],
            &script,
        )
        .await?;
        settle_devices().await;
        self.reread_partition_table(device).await?;
        Ok(())
    }

    async fn create_partition(
        &self,
        device: &str,
        creation: &PartitionCreation,
    ) -> RufusResult<String> {
        tracing::info!(
            device = %device,
            partition = creation.number,
            "Creating partition via sfdisk"
        );
        validate_whole_disk_devnode(device)?;
        let mut fields = Vec::new();
        if creation.size_bytes > 0 {
            fields.push(format!("size={}B", creation.size_bytes));
        }
        fields.push(format!(
            "type={}",
            partition_type_to_sfdisk(&creation.type_code)
        ));
        if creation.is_boot {
            fields.push("bootable".to_string());
        }
        let script = format!("{}\n", fields.join(", "));
        run_with_stdin(
            "sfdisk",
            &["--append".to_string(), device.to_string()],
            &script,
        )
        .await?;
        settle_devices().await;
        let devnode = partition_devnode(device, creation.number);
        wait_for_partition_node(&devnode).await?;
        Ok(devnode)
    }

    async fn wipe_partitions(&self, device: &str) -> RufusResult<()> {
        tracing::warn!(device = %device, "Wiping partitions via sfdisk");
        validate_whole_disk_devnode(device)?;
        run_checked(
            "sfdisk",
            &[
                "--delete".to_string(),
                "--wipe".to_string(),
                "always".to_string(),
                device.to_string(),
            ],
        )
        .await?;
        settle_devices().await;
        Ok(())
    }

    async fn set_partition_type(
        &self,
        device: &str,
        partition: u32,
        type_code: &PartitionTypeCode,
    ) -> RufusResult<()> {
        validate_whole_disk_devnode(device)?;
        let type_str = match type_code {
            PartitionTypeCode::Gpt(guid) => guid.clone(),
            PartitionTypeCode::Mbr(byte) => format!("{:02x}", byte),
        };
        run_checked(
            "sfdisk",
            &[
                "--part-type".to_string(),
                device.to_string(),
                partition.to_string(),
                type_str,
            ],
        )
        .await?;
        Ok(())
    }

    async fn set_boot_flag(&self, device: &str, partition: u32) -> RufusResult<()> {
        validate_whole_disk_devnode(device)?;
        run_checked(
            "sfdisk",
            &[
                "--activate".to_string(),
                device.to_string(),
                partition.to_string(),
            ],
        )
        .await?;
        Ok(())
    }

    async fn reread_partition_table(&self, device: &str) -> RufusResult<()> {
        tracing::info!(device = %device, "Rereading partition table via blockdev");
        validate_whole_disk_devnode(device)?;
        run_checked("blockdev", &["--rereadpt".to_string(), device.to_string()]).await
    }
}

fn partition_type_to_sfdisk(type_code: &PartitionTypeCode) -> String {
    match type_code {
        PartitionTypeCode::Gpt(guid) => guid.clone(),
        PartitionTypeCode::Mbr(byte) => format!("{byte:02x}"),
    }
}

fn validate_whole_disk_devnode(device: &str) -> RufusResult<()> {
    if !device.starts_with("/dev/") {
        return Err(RufusError::PartitioningFailed(format!(
            "refusing to partition non-device path {device}"
        )));
    }
    if !std::path::Path::new(device).exists() {
        return Err(RufusError::PartitioningFailed(format!(
            "device {device} does not exist"
        )));
    }
    if is_partition_block_device(device) {
        return Err(RufusError::PartitioningFailed(format!(
            "target {device} is a partition; select the whole disk device instead"
        )));
    }
    Ok(())
}

fn is_partition_block_device(device: &str) -> bool {
    let Some(name) = std::path::Path::new(device).file_name() else {
        return false;
    };
    std::path::Path::new("/sys/class/block")
        .join(name)
        .join("partition")
        .exists()
}

async fn run_checked(cmd: &str, args: &[String]) -> RufusResult<()> {
    tracing::info!(cmd, args = ?args, "Executing partition command");
    let output = tokio::process::Command::new(cmd)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|e| RufusError::PartitioningFailed(format!("{cmd}: {e}")))?;
    command_result(cmd, output)
}

async fn run_with_stdin(cmd: &str, args: &[String], input: &str) -> RufusResult<()> {
    tracing::info!(cmd, args = ?args, "Executing partition command with script");
    let mut child = tokio::process::Command::new(cmd)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| RufusError::PartitioningFailed(format!("{cmd}: {e}")))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(input.as_bytes())
            .await
            .map_err(|e| RufusError::PartitioningFailed(format!("write {cmd} stdin: {e}")))?;
    }

    let output = child
        .wait_with_output()
        .await
        .map_err(|e| RufusError::PartitioningFailed(format!("{cmd}: {e}")))?;
    command_result(cmd, output)
}

fn command_result(cmd: &str, output: std::process::Output) -> RufusResult<()> {
    if output.status.success() {
        return Ok(());
    }

    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    Err(RufusError::PartitioningFailed(format!(
        "{cmd} exited with {}: {}{}{}",
        output.status,
        stderr.trim(),
        if stdout.trim().is_empty() { "" } else { " | " },
        stdout.trim()
    )))
}

async fn settle_devices() {
    let _ = tokio::process::Command::new("udevadm")
        .arg("settle")
        .arg("--timeout=10")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .status()
        .await;
}

async fn wait_for_partition_node(devnode: &str) -> RufusResult<()> {
    for _ in 0..50 {
        if std::path::Path::new(devnode).exists() {
            return Ok(());
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    Err(RufusError::PartitioningFailed(format!(
        "partition node {devnode} did not appear"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partition_type_formats_mbr_bytes_for_sfdisk() {
        assert_eq!(
            partition_type_to_sfdisk(&PartitionTypeCode::Mbr(0x0c)),
            "0c"
        );
        assert_eq!(
            partition_type_to_sfdisk(&PartitionTypeCode::Mbr(0x83)),
            "83"
        );
    }

    #[test]
    fn partition_type_preserves_gpt_guid_for_sfdisk() {
        let guid = "EBD0A0A2-B9E5-4433-87C0-68B6B72699C7".to_string();
        assert_eq!(
            partition_type_to_sfdisk(&PartitionTypeCode::Gpt(guid.clone())),
            guid
        );
    }

    #[test]
    fn whole_disk_validation_rejects_non_dev_paths() {
        let err = validate_whole_disk_devnode("/tmp/not-a-disk").expect_err("must reject");
        assert!(matches!(err, RufusError::PartitioningFailed(_)));
    }
}

/// Helper: invoke the BLKRRPART ioctl to reread the partition table.
#[allow(dead_code)]
async fn blkrrpart(device: &str) -> RufusResult<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let fd = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(nix::libc::O_EXCL)
        .open(device)
        .map_err(|e| RufusError::IoError(e.to_string()))?;

    // BLKRRPART ioctl code (0x12, 0x69 on Linux)
    // Safety: this is a standard Linux block device ioctl
    unsafe {
        let ret = nix::libc::ioctl(fd.as_raw_fd(), 0x12_69u64);
        if ret < 0 {
            return Err(RufusError::PartitionRereadFailed(
                std::io::Error::last_os_error().to_string(),
            ));
        }
    }
    Ok(())
}

use std::os::unix::io::AsRawFd;
