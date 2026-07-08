//! Job executor.
//!
//! Lives in the single `rufus` binary. The unprivileged GUI never constructs
//! one — it only lists devices and plans jobs. The privileged `--helper` mode
//! (entered when the binary is re-invoked via `pkexec rufus-linux --helper`) builds
//! a `JobExecutor` and runs a serialized `JobPlan` to completion, emitting
//! [`StepEvent`]s that the helper prints as line-oriented progress on stdout
//! for the GUI to read. All device-mutating operations (partition, format,
//! raw write, bootloader) require root and only run here.
//!
//! Most step bodies are still TODO stubs (tracked crate-wide); this module
//! establishes the privilege boundary and the progress plumbing now.

use rufus_core::error::{RufusError, RufusResult};
use rufus_core::traits::*;
use rufus_core::types::*;

/// Progress events emitted by [`JobExecutor::execute_job`].
///
/// The executor is transport-agnostic; the `--helper` entry point passes a
/// closure that prints these as line-oriented messages on stdout, which the
/// GUI reads to update its progress UI.
#[derive(Debug, Clone)]
pub enum StepEvent {
    /// Job started; `total` steps will run.
    Starting { total: usize },
    /// About to execute step `idx` (0-based) of `total`; `desc` is the
    /// human-readable step label.
    StepStart {
        idx: usize,
        total: usize,
        desc: String,
    },
    /// Step `idx` finished successfully.
    StepDone { idx: usize },
    /// Whole job finished successfully.
    Completed,
    /// Overall progress fraction for the current long-running operation.
    Progress { fraction: f64 },
    /// Step `idx` failed with `error`; the job aborts.
    Failed { idx: usize, error: String },
    /// Job blocked by safety checks before any step ran.
    SafetyBlocked { reason: String },
}

/// The job executor, holding references to all subsystems.
pub struct JobExecutor {
    device_probe: Box<dyn DeviceProbe>,
    partitioner: Box<dyn Partitioner>,
    filesystem_ops: Box<dyn FilesystemOps>,
    raw_writer: Box<dyn RawWriter>,
    bootloader_ops: Box<dyn BootloaderOps>,
    windows_media: Box<dyn WindowsMediaHandler>,
    safety: Box<dyn SafetyGuardrails>,
    current_job: Option<ActiveJob>,
}

struct ActiveJob {
    #[allow(dead_code)]
    plan: JobPlan,
    current_step: usize,
    cancel: tokio_util::sync::CancellationToken,
    scratch_dir: Option<tempfile::TempDir>,
    #[allow(dead_code)]
    start_time: std::time::Instant,
}

impl JobExecutor {
    /// Create a new job executor with the given subsystem implementations.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        device_probe: impl DeviceProbe + 'static,
        partitioner: impl Partitioner + 'static,
        filesystem_ops: impl FilesystemOps + 'static,
        raw_writer: impl RawWriter + 'static,
        bootloader_ops: impl BootloaderOps + 'static,
        windows_media: impl WindowsMediaHandler + 'static,
        safety: impl SafetyGuardrails + 'static,
    ) -> Self {
        Self {
            device_probe: Box::new(device_probe),
            partitioner: Box::new(partitioner),
            filesystem_ops: Box::new(filesystem_ops),
            raw_writer: Box::new(raw_writer),
            bootloader_ops: Box::new(bootloader_ops),
            windows_media: Box::new(windows_media),
            safety: Box::new(safety),
            current_job: None,
        }
    }

    /// Build a default executor with all Linux-native implementations.
    pub async fn default_linux() -> RufusResult<Self> {
        let device_probe = rufus_device_probe::Udisks2Probe::new().await?;
        let partitioner = rufus_partitioner::SfdiskBackend::new();
        let filesystem_ops = rufus_filesystem::MkfsFilesystemOps::new();
        let raw_writer = rufus_raw_writer::LinuxRawWriter::new();
        let bootloader_ops = rufus_bootloader::LinuxBootloaderOps::new();
        let windows_media = rufus_windows_media::WimlibWindowsHandler::new();
        let safety = rufus_safety::SafetyChecker::new();

        Ok(Self::new(
            device_probe,
            partitioner,
            filesystem_ops,
            raw_writer,
            bootloader_ops,
            windows_media,
            safety,
        ))
    }

    /// Execute a job plan step-by-step, reporting progress via `on_event`.
    pub async fn execute_job(
        &mut self,
        plan: JobPlan,
        mut on_event: impl FnMut(&StepEvent),
    ) -> RufusResult<()> {
        if self.current_job.is_some() {
            return Err(RufusError::InternalError(
                "A job is already running".to_string(),
            ));
        }

        tracing::info!(plan_id = %plan.id, "Starting job execution");
        on_event(&StepEvent::Starting {
            total: plan.steps.len(),
        });

        // Run safety checks before touching the device.
        let device_info = self
            .device_probe
            .get_device_info(&plan.target_device)
            .await?;
        let safety_result = self
            .safety
            .pre_write_checks(&device_info, &plan.source_image, &plan)
            .await?;

        if !safety_result.passed {
            let reason = safety_result
                .critical_warnings
                .into_iter()
                .map(|w| w.title)
                .collect::<Vec<_>>()
                .join("; ");
            on_event(&StepEvent::SafetyBlocked {
                reason: reason.clone(),
            });
            return Err(RufusError::SafetyBlock(reason));
        }

        // Set up the active job
        let plan_clone = plan.clone();
        let scratch_dir = if plan_clone
            .steps
            .iter()
            .any(|step| matches!(step.operation, StepOperation::SplitWim { .. }))
        {
            Some(tempfile::Builder::new().prefix("rufus-wim-").tempdir()?)
        } else {
            None
        };
        self.current_job = Some(ActiveJob {
            plan,
            current_step: 0,
            cancel: tokio_util::sync::CancellationToken::new(),
            scratch_dir,
            start_time: std::time::Instant::now(),
        });

        // Execute steps
        let steps = plan_clone.steps.clone();
        for (idx, step) in steps.iter().enumerate() {
            if let Some(job) = &self.current_job {
                if job.cancel.is_cancelled() {
                    tracing::info!("Job cancelled by user");
                    self.current_job = None;
                    return Err(RufusError::Cancelled);
                }
            }

            tracing::info!(step = idx, total = steps.len(), desc = %step.description, "Executing step");
            on_event(&StepEvent::StepStart {
                idx,
                total: steps.len(),
                desc: step.description.clone(),
            });

            let scratch_dir = self
                .current_job
                .as_ref()
                .and_then(|job| job.scratch_dir.as_ref().map(|dir| dir.path().to_path_buf()));

            if let Err(e) = self
                .execute_step(step, &plan_clone, scratch_dir.as_deref(), &mut on_event)
                .await
            {
                tracing::error!(step = idx, error = %e, "Step failed");
                on_event(&StepEvent::Failed {
                    idx,
                    error: e.to_string(),
                });
                self.current_job = None;
                return Err(e);
            }

            on_event(&StepEvent::StepDone { idx });

            if let Some(job) = &mut self.current_job {
                job.current_step = idx + 1;
            }
        }

        tracing::info!(plan_id = %plan_clone.id, "Job completed successfully");
        on_event(&StepEvent::Completed);
        self.current_job = None;
        Ok(())
    }

    /// Cancel the currently running job.
    #[allow(dead_code)]
    pub async fn cancel_job(&mut self) -> RufusResult<()> {
        if let Some(job) = &self.current_job {
            job.cancel.cancel();
            tracing::info!(plan_id = %job.plan.id, "Job cancellation requested");
            Ok(())
        } else {
            Err(RufusError::InternalError(
                "No job is currently running".to_string(),
            ))
        }
    }

    async fn execute_step(
        &self,
        step: &JobStep,
        plan: &JobPlan,
        scratch_dir: Option<&std::path::Path>,
        on_event: &mut impl FnMut(&StepEvent),
    ) -> RufusResult<()> {
        tracing::info!(step = %step.description, "Executing step");

        // Re-verify device identity before destructive steps
        if step.is_destructive {
            let verified = self
                .device_probe
                .verify_device_identity(&plan.target_device)
                .await?
                && self
                    .safety
                    .reverify_before_destructive_step(&plan.target_device)
                    .await?;
            if !verified {
                return Err(RufusError::DeviceIdMismatch {
                    expected: plan.target_device.stable_id.to_string(),
                    actual: "device identity changed".to_string(),
                });
            }
        }

        match &step.operation {
            StepOperation::UnmountDevice => {
                self.device_probe
                    .unmount_device(&plan.target_device)
                    .await?;
            }
            StepOperation::CreatePartitionTable(scheme) => {
                self.partitioner
                    .create_table(&plan.target_device.devnode, *scheme)
                    .await?;
            }
            StepOperation::CreatePartition(creation) => {
                self.partitioner
                    .create_partition(&plan.target_device.devnode, creation)
                    .await?;
            }
            StepOperation::FormatPartition {
                partition,
                filesystem,
                label,
            } => {
                let devnode = partition_devnode(&plan.target_device.devnode, *partition);
                self.filesystem_ops
                    .format_partition(&devnode, *filesystem, label.as_deref())
                    .await?;
            }
            StepOperation::RawWriteImage => {
                let cancel = self
                    .current_job
                    .as_ref()
                    .map(|job| job.cancel.clone())
                    .ok_or_else(|| RufusError::InternalError("no active job".to_string()))?;
                let (progress_tx, mut progress_rx) = tokio::sync::mpsc::channel(16);
                let write = self.raw_writer.write_image(
                    &plan.source_image.path,
                    &plan.target_device.devnode,
                    WriteOptions {
                        sector_size: 512,
                        fast_zero: true,
                        cancel,
                        on_progress: progress_tx,
                    },
                );
                tokio::pin!(write);
                loop {
                    tokio::select! {
                        result = &mut write => {
                            let result = result?;
                            if result.bytes_written == 0
                                || result.bytes_written != plan.source_image.size_bytes
                            {
                                return Err(RufusError::RawWriteFailed(format!(
                                    "wrote {} of {} bytes",
                                    result.bytes_written, plan.source_image.size_bytes
                                )));
                            }
                            break;
                        }
                        progress = progress_rx.recv() => {
                            if let Some(fraction) = progress {
                                on_event(&StepEvent::Progress { fraction });
                            }
                        }
                    }
                }
            }
            StepOperation::InstallBootloader(install) => {
                if install.is_uefi {
                    self.bootloader_ops
                        .install_grub_uefi(
                            &install.device,
                            install.partition.unwrap_or(1),
                            &plan.target_device.devnode,
                        )
                        .await?;
                } else {
                    self.bootloader_ops
                        .install_grub_bios(
                            &install.device,
                            install.partition.unwrap_or(1),
                            &plan.target_device.devnode,
                        )
                        .await?;
                }
            }
            StepOperation::CreateUefiNtfsHelper => {
                let helper_partition = partition_devnode(&plan.target_device.devnode, 2);
                self.bootloader_ops
                    .setup_uefi_ntfs(&helper_partition, "/EFI/BOOT/bootx64.efi")
                    .await?;
            }
            StepOperation::SplitWim {
                source_path,
                split_size,
            } => {
                let Some(scratch_dir) = scratch_dir else {
                    return Err(RufusError::InternalError(
                        "missing secure WIM scratch directory".to_string(),
                    ));
                };
                let scratch_dir = scratch_dir.to_string_lossy();
                self.windows_media
                    .split_wim(source_path, &scratch_dir, *split_size)
                    .await?;
            }
            StepOperation::RereadPartitionTable => {
                self.partitioner
                    .reread_partition_table(&plan.target_device.devnode)
                    .await?;
            }
            StepOperation::VerifyAndRemount => {
                let verify = self
                    .raw_writer
                    .verify_write(&plan.source_image.path, &plan.target_device.devnode)
                    .await?;
                if !verify.passed || verify.bytes_verified != plan.source_image.size_bytes {
                    return Err(RufusError::VerificationFailed {
                        message: format!(
                            "verified {} of {} bytes with {} mismatches",
                            verify.bytes_verified,
                            plan.source_image.size_bytes,
                            verify.mismatches.len()
                        ),
                    });
                }
            }
            StepOperation::WriteMbr => {
                return Err(RufusError::UnsupportedOperation(
                    "direct MBR writing is not implemented safely yet".to_string(),
                ));
            }
            StepOperation::WritePbr { partition } => {
                return Err(RufusError::UnsupportedOperation(format!(
                    "direct PBR writing for partition {partition} is not implemented safely yet"
                )));
            }
            StepOperation::ExtractIso { partition } => {
                return Err(RufusError::UnsupportedOperation(format!(
                    "ISO extraction to partition {partition} is not implemented safely yet"
                )));
            }
            StepOperation::Finalize => {
                tracing::info!("Finalizing: syncing buffers");
            }
        }

        Ok(())
    }
}
