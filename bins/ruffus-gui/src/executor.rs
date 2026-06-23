//! Job executor — runs in the same process as the GUI.
//!
//! When running as root, this directly performs device operations.
//! When NOT root, it relaunches the app via pkexec for the write phase.

use ruffus_core::traits::*;
use ruffus_core::types::*;
use ruffus_core::error::{RuffusError, RuffusResult};
use ruffus_core::protocol::JobPhase;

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
    pub async fn default_linux() -> RuffusResult<Self> {
        let device_probe = ruffus_device_probe::Udisks2Probe::new().await?;
        let partitioner = ruffus_partitioner::LibpartedBackend::new();
        let filesystem_ops = ruffus_filesystem::MkfsFilesystemOps::new();
        let raw_writer = ruffus_raw_writer::LinuxRawWriter::new();
        let bootloader_ops = ruffus_bootloader::LinuxBootloaderOps::new();
        let windows_media = ruffus_windows_media::WimlibWindowsHandler::new();
        let safety = ruffus_safety::SafetyChecker::new();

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

    /// List removable devices.
    pub async fn list_devices(&self) -> RuffusResult<Vec<DeviceInfo>> {
        self.device_probe.list_removable_devices().await
    }

    /// Execute a job plan step-by-step.
    pub async fn execute_job(&mut self, plan: JobPlan) -> RuffusResult<()> {
        if self.current_job.is_some() {
            return Err(RuffusError::InternalError("A job is already running".to_string()));
        }

        tracing::info!(plan_id = %plan.id, "Starting job execution");

        // Run safety checks
        let device_info = self.device_probe.get_device_info(&plan.target_device).await?;
        let safety_result = self.safety.pre_write_checks(&device_info, &plan.source_image, &plan).await?;

        if !safety_result.passed {
            return Err(RuffusError::SafetyBlock(
                safety_result.critical_warnings.into_iter().map(|w| w.title).collect::<Vec<_>>().join("; ")
            ));
        }

        // Set up the active job
        let plan_clone = plan.clone();
        self.current_job = Some(ActiveJob {
            plan,
            current_step: 0,
            cancel: tokio_util::sync::CancellationToken::new(),
            start_time: std::time::Instant::now(),
        });

        // Execute steps
        let steps = plan_clone.steps.clone();
        for (idx, step) in steps.iter().enumerate() {
            if let Some(job) = &self.current_job {
                if job.cancel.is_cancelled() {
                    tracing::info!("Job cancelled by user");
                    self.current_job = None;
                    return Err(RuffusError::Cancelled);
                }
            }

            tracing::info!(step = idx, total = steps.len(), desc = %step.description, "Executing step");

            if let Err(e) = self.execute_step(step, &plan_clone).await {
                tracing::error!(step = idx, error = %e, "Step failed");
                self.current_job = None;
                return Err(e);
            }

            if let Some(job) = &mut self.current_job {
                job.current_step = idx + 1;
            }
        }

        tracing::info!(plan_id = %plan_clone.id, "Job completed successfully");
        self.current_job = None;
        Ok(())
    }

    /// Cancel the currently running job.
    #[allow(dead_code)]
    pub async fn cancel_job(&mut self) -> RuffusResult<()> {
        if let Some(job) = &self.current_job {
            job.cancel.cancel();
            tracing::info!(plan_id = %job.plan.id, "Job cancellation requested");
            Ok(())
        } else {
            Err(RuffusError::InternalError("No job is currently running".to_string()))
        }
    }

    /// Get the status of the currently running job.
    #[allow(dead_code)]
    pub async fn get_job_status(&self) -> RuffusResult<ruffus_core::protocol::JobStatus> {
        let job = self.current_job.as_ref()
            .ok_or_else(|| RuffusError::InternalError("No job is currently running".to_string()))?;

        Ok(ruffus_core::protocol::JobStatus {
            job_id: job.plan.id,
            phase: JobPhase::Executing,
            current_step: job.current_step,
            total_steps: job.plan.steps.len(),
            step_progress: 0.0,
            overall_progress: if job.plan.steps.is_empty() { 0.0 } else {
                job.current_step as f64 / job.plan.steps.len() as f64
            },
            bytes_written: 0,
            estimated_bytes: job.plan.estimated_bytes,
            speed_bps: 0,
            elapsed_secs: job.start_time.elapsed().as_secs_f64(),
        })
    }

    async fn execute_step(&self, step: &JobStep, plan: &JobPlan) -> RuffusResult<()> {
        tracing::info!(step = %step.description, "Executing step");

        // Re-verify device identity before destructive steps
        if step.is_destructive {
            let verified = self.safety.reverify_before_destructive_step(&plan.target_device).await?;
            if !verified {
                return Err(RuffusError::DeviceIdMismatch {
                    expected: plan.target_device.stable_id.to_string(),
                    actual: "device identity changed".to_string(),
                });
            }
        }

        match &step.operation {
            StepOperation::UnmountDevice => {
                self.device_probe.unmount_device(&plan.target_device).await?;
            }
            StepOperation::CreatePartitionTable(scheme) => {
                self.partitioner.create_table(&plan.target_device.devnode, *scheme).await?;
            }
            StepOperation::CreatePartition(creation) => {
                self.partitioner.create_partition(&plan.target_device.devnode, creation).await?;
            }
            StepOperation::FormatPartition { partition, filesystem, label } => {
                let devnode = format!("{}{}", plan.target_device.devnode, partition);
                self.filesystem_ops.format_partition(&devnode, *filesystem, label.as_deref()).await?;
            }
            StepOperation::RawWriteImage => {
                self.raw_writer.write_image(
                    &plan.source_image.path,
                    &plan.target_device.devnode,
                    WriteOptions {
                        sector_size: 512,
                        fast_zero: true,
                        cancel: tokio_util::sync::CancellationToken::new(),
                        on_progress: tokio::sync::mpsc::channel(1).0,
                    },
                ).await?;
            }
            StepOperation::InstallBootloader(install) => {
                if install.is_uefi {
                    self.bootloader_ops.install_grub_uefi(
                        &install.device,
                        install.partition.unwrap_or(1),
                        &plan.target_device.devnode,
                    ).await?;
                } else {
                    self.bootloader_ops.install_grub_bios(
                        &install.device,
                        install.partition.unwrap_or(1),
                        &plan.target_device.devnode,
                    ).await?;
                }
            }
            StepOperation::CreateUefiNtfsHelper => {
                self.bootloader_ops.setup_uefi_ntfs(
                    &format!("{}2", plan.target_device.devnode),
                    "/EFI/BOOT/bootx64.efi",
                ).await?;
            }
            StepOperation::SplitWim { source_path, split_size } => {
                self.windows_media.split_wim(source_path, "/tmp/ruffus-wim-split", *split_size).await?;
            }
            StepOperation::RereadPartitionTable => {
                self.partitioner.reread_partition_table(&plan.target_device.devnode).await?;
            }
            StepOperation::VerifyAndRemount => {
                self.raw_writer.verify_write(&plan.source_image.path, &plan.target_device.devnode).await?;
            }
            StepOperation::WriteMbr => {
                tracing::info!("Writing MBR (not yet implemented)");
            }
            StepOperation::WritePbr { partition } => {
                tracing::info!(partition, "Writing PBR (not yet implemented)");
            }
            StepOperation::ExtractIso { partition } => {
                tracing::info!(partition, "Extracting ISO (not yet implemented)");
            }
            StepOperation::Finalize => {
                tracing::info!("Finalizing: syncing buffers");
            }
        }

        Ok(())
    }
}