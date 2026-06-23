//! Job executor for the Ruffus helper.
//!
//! Executes a `JobPlan` step-by-step, reporting progress and
//! re-verifying device identity before each destructive step.

use ruffus_core::traits::*;
use ruffus_core::types::*;
use ruffus_core::error::{RuffusError, RuffusResult};
use ruffus_core::protocol::{JobPhase, JobStatus};

/// The job executor, holding references to all subsystems.
pub struct JobExecutor {
    device_probe: Box<dyn DeviceProbe>,
    #[allow(dead_code)]
    partitioner: Box<dyn Partitioner>,
    #[allow(dead_code)]
    filesystem_ops: Box<dyn FilesystemOps>,
    #[allow(dead_code)]
    raw_writer: Box<dyn RawWriter>,
    #[allow(dead_code)]
    bootloader_ops: Box<dyn BootloaderOps>,
    #[allow(dead_code)]
    windows_media: Box<dyn WindowsMediaHandler>,
    safety: Box<dyn SafetyGuardrails>,
    // Current job state
    current_job: Option<ActiveJob>,
}

/// State for an active job execution.
struct ActiveJob {
    plan: JobPlan,
    current_step: usize,
    cancel: tokio_util::sync::CancellationToken,
    start_time: std::time::Instant,
}

impl JobExecutor {
    /// Create a new job executor with the given subsystem implementations.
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

    /// List removable devices.
    pub async fn list_devices(&self) -> RuffusResult<Vec<DeviceInfo>> {
        self.device_probe.list_removable_devices().await
    }

    /// Execute a job plan.
    pub async fn execute_job(&mut self, plan: JobPlan) -> RuffusResult<()> {
        if self.current_job.is_some() {
            return Err(RuffusError::InternalError("A job is already running".to_string()));
        }

        tracing::info!(plan_id = %plan.id, "Starting job execution");

        // Run safety checks
        let device_info = self.device_probe.get_device_info(&plan.target_device).await?;
        let safety_result = self.safety.pre_write_checks(
            &device_info,
            &plan.source_image,
            &plan,
        ).await?;

        if !safety_result.passed {
            return Err(RuffusError::SafetyBlock(
                safety_result.critical_warnings
                    .into_iter()
                    .map(|w| w.title)
                    .collect::<Vec<_>>()
                    .join("; ")
            ));
        }

        // Set up the active job
        self.current_job = Some(ActiveJob {
            plan,
            current_step: 0,
            cancel: tokio_util::sync::CancellationToken::new(),
            start_time: std::time::Instant::now(),
        });

        // TODO: Execute steps in sequence
        // For each step:
        //   1. Check cancellation
        //   2. Re-verify device identity if destructive
        //   3. Execute the step
        //   4. Report progress
        //   5. Handle errors

        Ok(())
    }

    /// Cancel the currently running job.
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
    pub async fn get_job_status(&self) -> RuffusResult<JobStatus> {
        let job = self.current_job.as_ref()
            .ok_or_else(|| RuffusError::InternalError("No job is currently running".to_string()))?;

        Ok(JobStatus {
            job_id: job.plan.id,
            phase: JobPhase::Executing,
            current_step: job.current_step,
            total_steps: job.plan.steps.len(),
            step_progress: 0.0,
            overall_progress: 0.0,
            bytes_written: 0,
            estimated_bytes: job.plan.estimated_bytes,
            speed_bps: 0,
            elapsed_secs: job.start_time.elapsed().as_secs_f64(),
        })
    }

    /// Execute a single step of the job plan.
    #[allow(dead_code)]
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
                    ruffus_core::traits::WriteOptions {
                        sector_size: 512, // TODO: read from device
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
                self.windows_media.split_wim(
                    source_path,
                    "/tmp/ruffus-wim-split",
                    *split_size,
                ).await?;
            }
            StepOperation::RereadPartitionTable => {
                self.partitioner.reread_partition_table(&plan.target_device.devnode).await?;
            }
            StepOperation::VerifyAndRemount => {
                self.raw_writer.verify_write(
                    &plan.source_image.path,
                    &plan.target_device.devnode,
                ).await?;
            }
            StepOperation::WriteMbr => {
                // TODO: MBR writing
            }
            StepOperation::WritePbr { partition } => {
                let _ = partition;
                // TODO: PBR writing
            }
            StepOperation::ExtractIso { partition } => {
                let _ = partition;
                // TODO: ISO extraction
            }
            StepOperation::Finalize => {
                // Sync and flush
                tracing::info!("Finalizing: syncing buffers");
            }
        }

        Ok(())
    }
}
