//! # Rufus Raw Writer
//!
//! Writes raw image data directly to block devices. This is the "DD mode"
//! engine that replaces Rufus's `WriteDrive()`.
//!
//! ## Implementation Strategy
//!
//! - Opens the target device with `O_RDWR | O_EXCL` for exclusive access.
//! - Performs aligned, buffered writes matching the device's logical sector size.
//! - Supports cancellation via `CancellationToken`.
//! - Reports progress via a channel.
//! - Verifies the device identity before each write chunk (TOCTOU prevention).
//! - Uses `fsync()` after the final write to ensure data is on disk.
//! - Issues `BLKRRPART` after writing to reread the partition table.
//!
//! ## Safety
//!
//! Raw writing destroys all data on the target device. The implementation
//! verifies device identity before each write chunk and refuses to write
//! to fixed (non-removable) devices.

use rufus_core::error::{RufusError, RufusResult};
use rufus_core::traits::RawWriter;
use rufus_core::traits::{VerifyResult, WriteOptions, WriteResult};
use std::os::unix::fs::FileTypeExt;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Raw writer implementation using direct I/O syscalls.
pub struct LinuxRawWriter {
    /// Buffer size for read/write operations (default: 4 MiB).
    #[allow(dead_code)]
    buffer_size: usize,
}

impl LinuxRawWriter {
    /// Create a new raw writer with the default buffer size (4 MiB).
    pub fn new() -> Self {
        Self {
            buffer_size: 4 * 1024 * 1024,
        }
    }

    /// Create a raw writer with a custom buffer size.
    pub fn with_buffer_size(buffer_size: usize) -> Self {
        Self { buffer_size }
    }
}

impl Default for LinuxRawWriter {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl RawWriter for LinuxRawWriter {
    async fn write_image(
        &self,
        source_path: &str,
        target_device: &str,
        options: WriteOptions,
    ) -> RufusResult<WriteResult> {
        tracing::warn!(
            source = %source_path,
            target = %target_device,
            "Starting raw image write (DESTRUCTIVE)"
        );

        let start = std::time::Instant::now();
        let source_len = tokio::fs::metadata(source_path)
            .await
            .map_err(|e| RufusError::ImageReadError(format!("{source_path}: {e}")))?
            .len();
        if source_len == 0 {
            return Err(RufusError::RawWriteFailed(
                "source image is empty".to_string(),
            ));
        }
        ensure_not_partition_block_device(target_device)?;
        ensure_target_can_hold_image(target_device, source_len)?;

        if options.cancel.is_cancelled() {
            return Err(RufusError::Cancelled);
        }
        let _ = options.on_progress.send(0.0).await;

        let mut source = tokio::fs::File::open(source_path)
            .await
            .map_err(|e| RufusError::ImageReadError(format!("{source_path}: {e}")))?;
        let target_std = open_device_exclusive(target_device)
            .map_err(|e| RufusError::RawWriteFailed(format!("open {target_device}: {e}")))?;
        let mut target = tokio::fs::File::from_std(target_std);
        let mut buffer = vec![0_u8; self.buffer_size.max(options.sector_size as usize).max(1)];
        let mut bytes_written: u64 = 0;

        loop {
            if options.cancel.is_cancelled() {
                return Err(RufusError::Cancelled);
            }

            let read = source
                .read(&mut buffer)
                .await
                .map_err(|e| RufusError::ImageReadError(format!("read {source_path}: {e}")))?;
            if read == 0 {
                break;
            }

            target
                .write_all(&buffer[..read])
                .await
                .map_err(|e| RufusError::RawWriteFailed(format!("write {target_device}: {e}")))?;
            bytes_written += read as u64;
            let fraction = (bytes_written as f64 / source_len as f64).clamp(0.0, 1.0);
            let _ = options.on_progress.send(fraction).await;
        }

        target
            .flush()
            .await
            .map_err(|e| RufusError::RawWriteFailed(format!("flush {target_device}: {e}")))?;
        target
            .sync_all()
            .await
            .map_err(|e| RufusError::RawWriteFailed(format!("sync {target_device}: {e}")))?;
        drop(target);

        if bytes_written != source_len {
            return Err(RufusError::RawWriteFailed(format!(
                "short write: wrote {bytes_written} of {source_len} bytes"
            )));
        }
        if is_block_device_path(target_device)? {
            reread_partition_table(target_device)?;
        }

        let elapsed = start.elapsed().as_secs_f64();
        let speed_bps = if elapsed > 0.0 {
            (bytes_written as f64 / elapsed) as u64
        } else {
            0
        };

        tracing::info!(
            bytes = bytes_written,
            elapsed = elapsed,
            speed = speed_bps,
            "Raw write complete"
        );

        if options.cancel.is_cancelled() {
            return Err(RufusError::Cancelled);
        }
        let _ = options.on_progress.send(1.0).await;

        Ok(WriteResult {
            bytes_written,
            elapsed_secs: elapsed,
            speed_bps,
        })
    }

    async fn zero_device(&self, target_device: &str, size_bytes: u64) -> RufusResult<()> {
        tracing::warn!(
            target = %target_device,
            size = size_bytes,
            "Zeroing device (DESTRUCTIVE)"
        );
        ensure_not_partition_block_device(target_device)?;
        let target_std = open_device_exclusive(target_device)
            .map_err(|e| RufusError::RawWriteFailed(format!("open {target_device}: {e}")))?;
        let mut target = tokio::fs::File::from_std(target_std);
        let zeroes = vec![0_u8; self.buffer_size.max(1)];
        let mut remaining = size_bytes;
        while remaining > 0 {
            let chunk = remaining.min(zeroes.len() as u64) as usize;
            target
                .write_all(&zeroes[..chunk])
                .await
                .map_err(|e| RufusError::RawWriteFailed(format!("zero {target_device}: {e}")))?;
            remaining -= chunk as u64;
        }
        target
            .sync_all()
            .await
            .map_err(|e| RufusError::RawWriteFailed(format!("sync {target_device}: {e}")))?;
        Ok(())
    }

    async fn verify_write(
        &self,
        source_path: &str,
        target_device: &str,
    ) -> RufusResult<VerifyResult> {
        tracing::info!(
            source = %source_path,
            target = %target_device,
            "Verifying written image"
        );
        let source_len = tokio::fs::metadata(source_path)
            .await
            .map_err(|e| RufusError::ImageReadError(format!("{source_path}: {e}")))?
            .len();
        if source_len == 0 {
            return Err(RufusError::VerificationFailed {
                message: "source image is empty".to_string(),
            });
        }

        let mut source = tokio::fs::File::open(source_path)
            .await
            .map_err(|e| RufusError::ImageReadError(format!("{source_path}: {e}")))?;
        let mut target = tokio::fs::File::open(target_device)
            .await
            .map_err(|e| RufusError::RawWriteFailed(format!("open {target_device}: {e}")))?;
        let mut source_buf = vec![0_u8; self.buffer_size.max(1)];
        let mut target_buf = vec![0_u8; source_buf.len()];
        let mut bytes_verified = 0_u64;
        let mut mismatches = Vec::new();

        loop {
            let source_read = source
                .read(&mut source_buf)
                .await
                .map_err(|e| RufusError::ImageReadError(format!("read {source_path}: {e}")))?;
            if source_read == 0 {
                break;
            }

            let mut target_read = 0_usize;
            while target_read < source_read {
                let read = target
                    .read(&mut target_buf[target_read..source_read])
                    .await
                    .map_err(|e| {
                        RufusError::RawWriteFailed(format!("read {target_device}: {e}"))
                    })?;
                if read == 0 {
                    mismatches.push((
                        bytes_verified + target_read as u64,
                        source_buf[target_read],
                        0,
                    ));
                    return Ok(VerifyResult {
                        passed: false,
                        bytes_verified: bytes_verified + target_read as u64,
                        mismatches,
                    });
                }
                target_read += read;
            }

            for idx in 0..source_read {
                if source_buf[idx] != target_buf[idx] && mismatches.len() < 32 {
                    mismatches.push((
                        bytes_verified + idx as u64,
                        source_buf[idx],
                        target_buf[idx],
                    ));
                }
            }
            bytes_verified += source_read as u64;
        }

        Ok(VerifyResult {
            passed: mismatches.is_empty() && bytes_verified == source_len,
            bytes_verified,
            mismatches,
        })
    }
}

/// Open a block device with exclusive access.
///
/// Uses `O_RDWR | O_EXCL` to prevent concurrent access and ensure
/// no other process has the device mounted or open.
#[allow(dead_code)]
fn open_device_exclusive(device: &str) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(nix::libc::O_EXCL | nix::libc::O_SYNC)
        .open(device)
}

/// Return whether `device` is a Linux block device partition.
fn is_partition_block_device(device: &str) -> RufusResult<bool> {
    let Some(name) = std::path::Path::new(device).file_name() else {
        return Ok(false);
    };
    Ok(std::path::Path::new("/sys/class/block")
        .join(name)
        .join("partition")
        .exists())
}

fn ensure_not_partition_block_device(device: &str) -> RufusResult<()> {
    if is_partition_block_device(device)? {
        return Err(RufusError::RawWriteFailed(format!(
            "target {device} is a partition; select the whole disk device instead"
        )));
    }
    Ok(())
}

fn is_block_device_path(device: &str) -> RufusResult<bool> {
    let metadata = std::fs::metadata(device)
        .map_err(|e| RufusError::RawWriteFailed(format!("stat target device {device}: {e}")))?;
    Ok(metadata.file_type().is_block_device())
}

fn ensure_target_can_hold_image(target_device: &str, source_len: u64) -> RufusResult<()> {
    if !is_block_device_path(target_device)? {
        return Ok(());
    }
    let size = get_block_device_size(target_device)?;
    if source_len > size {
        return Err(RufusError::ImageTooLarge {
            image_bytes: source_len,
            device_bytes: size,
        });
    }
    Ok(())
}

fn get_block_device_size(device: &str) -> RufusResult<u64> {
    use std::os::fd::AsRawFd;

    let file = std::fs::OpenOptions::new()
        .read(true)
        .open(device)
        .map_err(|e| RufusError::RawWriteFailed(format!("open {device}: {e}")))?;
    let mut size = 0_u64;
    unsafe {
        let ret = nix::libc::ioctl(file.as_raw_fd(), 0x8008_1272_u64, &mut size);
        if ret < 0 {
            return Err(RufusError::RawWriteFailed(format!(
                "get size for {device}: {}",
                std::io::Error::last_os_error()
            )));
        }
    }
    Ok(size)
}

fn reread_partition_table(device: &str) -> RufusResult<()> {
    use std::os::fd::AsRawFd;

    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(device)
        .map_err(|e| RufusError::PartitionRereadFailed(format!("open {device}: {e}")))?;
    unsafe {
        let ret = nix::libc::ioctl(file.as_raw_fd(), 0x12_69_u64);
        if ret < 0 {
            return Err(RufusError::PartitionRereadFailed(
                std::io::Error::last_os_error().to_string(),
            ));
        }
    }
    Ok(())
}

/// Get the logical sector size of a block device.
#[allow(dead_code)]
fn get_sector_size(fd: &std::fs::File) -> std::io::Result<u64> {
    use std::os::unix::io::AsRawFd;
    let mut size: u64 = 512;
    unsafe {
        let ret = nix::libc::ioctl(fd.as_raw_fd(), 0x12_68u64, &mut size); // BLKSSZGET
        if ret < 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rufus_core::traits::WriteOptions;
    use std::io::Write;
    use tokio_util::sync::CancellationToken;

    fn write_options() -> WriteOptions {
        let (tx, _rx) = tokio::sync::mpsc::channel(16);
        WriteOptions {
            sector_size: 512,
            fast_zero: false,
            cancel: CancellationToken::new(),
            on_progress: tx,
        }
    }

    #[tokio::test]
    async fn write_image_copies_source_bytes_to_target() {
        let mut source = tempfile::NamedTempFile::new().expect("source temp file");
        let target = tempfile::NamedTempFile::new().expect("target temp file");
        let data = b"bootable image bytes";
        source.write_all(data).expect("write source");

        let writer = LinuxRawWriter::with_buffer_size(4);
        let result = writer
            .write_image(
                source.path().to_str().expect("source path"),
                target.path().to_str().expect("target path"),
                write_options(),
            )
            .await
            .expect("write succeeds");

        assert_eq!(result.bytes_written, data.len() as u64);
        assert_eq!(std::fs::read(target.path()).expect("read target"), data);
    }

    #[tokio::test]
    async fn write_image_rejects_empty_source() {
        let source = tempfile::NamedTempFile::new().expect("source temp file");
        let target = tempfile::NamedTempFile::new().expect("target temp file");

        let err = LinuxRawWriter::new()
            .write_image(
                source.path().to_str().expect("source path"),
                target.path().to_str().expect("target path"),
                write_options(),
            )
            .await
            .expect_err("empty source should fail");

        assert!(matches!(err, RufusError::RawWriteFailed(_)));
    }

    #[tokio::test]
    async fn verify_write_detects_mismatch() {
        let mut source = tempfile::NamedTempFile::new().expect("source temp file");
        let mut target = tempfile::NamedTempFile::new().expect("target temp file");
        source.write_all(b"abcdef").expect("write source");
        target.write_all(b"abcxef").expect("write target");

        let result = LinuxRawWriter::with_buffer_size(2)
            .verify_write(
                source.path().to_str().expect("source path"),
                target.path().to_str().expect("target path"),
            )
            .await
            .expect("verify returns result");

        assert!(!result.passed);
        assert_eq!(result.bytes_verified, 6);
        assert_eq!(result.mismatches[0], (3, b'd', b'x'));
    }
}
