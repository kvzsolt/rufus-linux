//! # Ruffus Job Planner
//!
//! Plans the sequence of operations for a write job. This is Rufus's
//! `BootCheckThread` + `FormatThread` decision logic, extracted into
//! a pure function that produces a `JobPlan`.
//!
//! ## Key Principle
//!
//! The planner does NOT perform I/O. It only decides *what* to do.
//! The privileged helper executes the plan. This separation makes the
//! planner testable without real devices and keeps destructive operations
//! isolated behind the privilege boundary.
//!
//! ## Decision Logic (mirroring Rufus)
//!
//! 1. **Write mode**: DD-only images → RawImage. Windows ISOs → IsoExtraction
//!    (with optional WIM split). Hybrid ISOs → IsoExtraction recommended,
//!    RawImage as fallback. Linux ISOs → IsoExtraction.
//! 2. **Partition scheme**: UEFI target → GPT. BIOS target → MBR.
//!    Dual → GPT with hybrid MBR.
//! 3. **Filesystem**: See `MediaInspector::recommended_filesystem()`.
//! 4. **Helper partitions**: UEFI:NTFS if NTFS on UEFI. ESP if UEFI.
//!    Persistence if requested.
//! 5. **Bootloader**: GRUB for BIOS. GRUB/shim for UEFI. No bootloader
//!    for DD mode (image supplies its own).

use ruffus_core::traits::{JobPlanner, UserSelections};
use ruffus_core::types::*;
use ruffus_core::error::{RuffusError, RuffusResult};
use uuid::Uuid;

/// Job planner implementation.
pub struct Planner {
    // TODO: Inject dependencies if needed
}

impl Planner {
    /// Create a new job planner.
    pub fn new() -> Self {
        tracing::info!("Initializing job planner");
        Self {}
    }
}

impl Default for Planner {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl JobPlanner for Planner {
    async fn plan_job(
        &self,
        target: &DeviceInfo,
        image: &ImageInfo,
        user_selections: UserSelections,
    ) -> RuffusResult<JobPlan> {
        tracing::info!(
            device = %target.id.devnode,
            image = %image.path,
            "Planning job"
        );

        // 1. Validate compatibility
        self.validate_compatibility(image, &user_selections)?;

        // 2. Determine write mode
        let write_mode = self.determine_write_mode(image, &user_selections);

        // 3. Build step list
        let steps = self.build_steps(
            target,
            image,
            &user_selections,
            write_mode,
        )?;

        // 4. Calculate estimated bytes
        let estimated_bytes = self.estimate_bytes(image, &steps);

        // 5. Determine helper partition needs
        let requires_uefi_ntfs = self.needs_uefi_ntfs(image, &user_selections);
        let requires_wim_split = self.needs_wim_split(image, &user_selections);

        let plan = JobPlan {
            id: Uuid::new_v4(),
            target_device: target.id.clone(),
            source_image: image.clone(),
            write_mode,
            partition_scheme: user_selections.partition_scheme,
            target_system: user_selections.target_system,
            filesystem: user_selections.filesystem,
            steps,
            estimated_bytes,
            requires_uefi_ntfs,
            requires_wim_split,
            accepted_warnings: vec![],
        };

        tracing::info!(
            plan_id = %plan.id,
            mode = ?write_mode,
            steps = plan.steps.len(),
            "Job plan created"
        );

        Ok(plan)
    }

    async fn validate_plan(&self, plan: &JobPlan) -> RuffusResult<SafetyCheckResult> {
        // TODO: Full safety validation
        tracing::info!(plan_id = %plan.id, "Validating job plan");
        Ok(SafetyCheckResult {
            passed: true,
            checks: vec![],
            critical_warnings: vec![],
        })
    }

    async fn estimate_write_size(&self, plan: &JobPlan) -> RuffusResult<u64> {
        Ok(plan.estimated_bytes)
    }
}

impl Planner {
    /// Validate that the image, target, and selections are compatible.
    fn validate_compatibility(
        &self,
        image: &ImageInfo,
        selections: &UserSelections,
    ) -> RuffusResult<()> {
        // Partition scheme vs target system compatibility
        match (selections.partition_scheme, selections.target_system) {
            (PartitionScheme::Mbr, TargetSystem::Uefi) => {
                return Err(RuffusError::IncompatibleSchemeTarget {
                    scheme: PartitionScheme::Mbr,
                    target: TargetSystem::Uefi,
                });
            }
            _ => {}
        }

        // FAT32 with >4GB files
        if selections.filesystem == FilesystemType::Fat32 && image.has_4gb_file {
            return Err(RuffusError::FilesystemNotAllowed {
                fs: FilesystemType::Fat32,
                reason: "Image contains files larger than 4 GiB which cannot be stored on FAT32".to_string(),
            });
        }

        Ok(())
    }

    /// Determine the write mode for this image.
    fn determine_write_mode(
        &self,
        image: &ImageInfo,
        selections: &UserSelections,
    ) -> WriteMode {
        // User override takes precedence
        if let Some(mode) = selections.write_mode {
            return mode;
        }

        // Follow the recommendation from inspection
        image.recommended_mode
    }

    /// Build the ordered list of steps for the job.
    fn build_steps(
        &self,
        target: &DeviceInfo,
        image: &ImageInfo,
        selections: &UserSelections,
        write_mode: WriteMode,
    ) -> RuffusResult<Vec<JobStep>> {
        let mut steps = Vec::new();

        // Step 1: Unmount the target device
        steps.push(JobStep {
            id: Uuid::new_v4(),
            description: "Unmount all partitions on target device".to_string(),
            operation: StepOperation::UnmountDevice,
            is_destructive: false,
            estimated_bytes: 0,
        });

        match write_mode {
            WriteMode::RawImage => {
                // DD mode: wipe → write → reread → verify
                steps.push(JobStep {
                    id: Uuid::new_v4(),
                    description: "Write raw image directly to device (DD mode)".to_string(),
                    operation: StepOperation::RawWriteImage,
                    is_destructive: true,
                    estimated_bytes: image.size_bytes,
                });
            }
            WriteMode::IsoExtraction | WriteMode::IsoToEsp => {
                // Structured mode: partition table → partitions → format → extract → bootloader

                // Step 2: Create partition table
                steps.push(JobStep {
                    id: Uuid::new_v4(),
                    description: format!("Create {:?} partition table", selections.partition_scheme),
                    operation: StepOperation::CreatePartitionTable(selections.partition_scheme),
                    is_destructive: true,
                    estimated_bytes: 0,
                });

                // Step 3: Create data partition
                steps.push(JobStep {
                    id: Uuid::new_v4(),
                    description: "Create data partition".to_string(),
                    operation: StepOperation::CreatePartition(PartitionCreation {
                        number: 1,
                        size_bytes: 0, // fill remaining
                        type_code: self.data_partition_type(selections, image),
                        is_boot: true,
                    }),
                    is_destructive: true,
                    estimated_bytes: 0,
                });

                // Step 3b: UEFI:NTFS helper partition if needed
                if self.needs_uefi_ntfs(image, selections) {
                    steps.push(JobStep {
                        id: Uuid::new_v4(),
                        description: "Create UEFI:NTFS helper partition".to_string(),
                        operation: StepOperation::CreatePartition(PartitionCreation {
                            number: 2,
                            size_bytes: 1_048_576, // 1 MiB
                            type_code: PartitionTypeCode::Gpt(
                                "C12A7328-F81F-11D2-BA4B-00A0C93EC93B".to_string(), // ESP GUID
                            ),
                            is_boot: false,
                        }),
                        is_destructive: true,
                        estimated_bytes: 0,
                    });
                }

                // Step 4: Format data partition
                steps.push(JobStep {
                    id: Uuid::new_v4(),
                    description: format!("Format partition 1 as {:?}", selections.filesystem),
                    operation: StepOperation::FormatPartition {
                        partition: 1,
                        filesystem: selections.filesystem,
                        label: Some("RUFFUS".to_string()),
                    },
                    is_destructive: true,
                    estimated_bytes: 0,
                });

                // Step 4b: Format UEFI:NTFS helper partition
                if self.needs_uefi_ntfs(image, selections) {
                    steps.push(JobStep {
                        id: Uuid::new_v4(),
                        description: "Format UEFI:NTFS helper as FAT32".to_string(),
                        operation: StepOperation::FormatPartition {
                            partition: 2,
                            filesystem: FilesystemType::Fat32,
                            label: Some("UEFI_NTFS".to_string()),
                        },
                        is_destructive: true,
                        estimated_bytes: 0,
                    });
                }

                // Step 4c: WIM splitting if needed
                if self.needs_wim_split(image, selections) {
                    steps.push(JobStep {
                        id: Uuid::new_v4(),
                        description: "Split install.wim for FAT32 compatibility".to_string(),
                        operation: StepOperation::SplitWim {
                            source_path: "/sources/install.wim".to_string(),
                            split_size: 4_000_000_000, // ~4 GiB per piece
                        },
                        is_destructive: false,
                        estimated_bytes: 0,
                    });
                }

                // Step 5: Reread partition table
                steps.push(JobStep {
                    id: Uuid::new_v4(),
                    description: "Reread partition table".to_string(),
                    operation: StepOperation::RereadPartitionTable,
                    is_destructive: false,
                    estimated_bytes: 0,
                });

                // Step 6: Extract ISO contents
                steps.push(JobStep {
                    id: Uuid::new_v4(),
                    description: "Extract ISO contents to target partition".to_string(),
                    operation: StepOperation::ExtractIso { partition: 1 },
                    is_destructive: true,
                    estimated_bytes: image.size_bytes,
                });

                // Step 7: Install bootloader
                if selections.target_system == TargetSystem::Bios
                    || selections.target_system == TargetSystem::BiosAndUefi
                {
                    steps.push(JobStep {
                        id: Uuid::new_v4(),
                        description: "Install GRUB for BIOS boot".to_string(),
                        operation: StepOperation::InstallBootloader(BootloaderInstall {
                            bootloader: BootloaderType::Grub2,
                            device: target.id.devnode.clone(),
                            partition: Some(1),
                            is_uefi: false,
                        }),
                        is_destructive: true,
                        estimated_bytes: 0,
                    });
                }

                // Step 7b: UEFI:NTFS setup
                if self.needs_uefi_ntfs(image, selections) {
                    steps.push(JobStep {
                        id: Uuid::new_v4(),
                        description: "Set up UEFI:NTFS helper partition".to_string(),
                        operation: StepOperation::CreateUefiNtfsHelper,
                        is_destructive: false,
                        estimated_bytes: 0,
                    });
                }
            }
        }

        // Final steps: verify and finalize
        steps.push(JobStep {
            id: Uuid::new_v4(),
            description: "Reread partition table and verify".to_string(),
            operation: StepOperation::VerifyAndRemount,
            is_destructive: false,
            estimated_bytes: 0,
        });

        steps.push(JobStep {
            id: Uuid::new_v4(),
            description: "Finalize — sync and flush".to_string(),
            operation: StepOperation::Finalize,
            is_destructive: false,
            estimated_bytes: 0,
        });

        Ok(steps)
    }

    /// Determine the partition type code for the data partition.
    fn data_partition_type(
        &self,
        selections: &UserSelections,
        image: &ImageInfo,
    ) -> PartitionTypeCode {
        match selections.partition_scheme {
            PartitionScheme::Gpt => {
                if selections.target_system == TargetSystem::Uefi
                    || selections.target_system == TargetSystem::BiosAndUefi
                {
                    // ESP type for UEFI boot partitions
                    PartitionTypeCode::Gpt(
                        "C12A7328-F81F-11D2-BA4B-00A0C93EC93B".to_string(),
                    )
                } else {
                    // Basic data partition
                    PartitionTypeCode::Gpt(
                        "EBD0A0A2-B9E5-4433-87C0-68B6B72699C7".to_string(),
                    )
                }
            }
            PartitionScheme::Mbr => {
                if image.is_windows_installer {
                    PartitionTypeCode::Mbr(0x07) // NTFS/EXFAT
                } else {
                    PartitionTypeCode::Mbr(0x0C) // FAT32 LBA
                }
            }
        }
    }

    fn needs_uefi_ntfs(&self, image: &ImageInfo, selections: &UserSelections) -> bool {
        // UEFI:NTFS is needed when:
        // - Target is UEFI
        // - Filesystem is NTFS (or exFAT)
        // - Image is a Windows installer
        matches!(selections.target_system, TargetSystem::Uefi | TargetSystem::BiosAndUefi)
            && !matches!(selections.filesystem, FilesystemType::Fat32)
            && image.is_windows_installer
    }

    fn needs_wim_split(&self, image: &ImageInfo, selections: &UserSelections) -> bool {
        image.is_windows_installer
            && image.has_4gb_file
            && selections.filesystem == FilesystemType::Fat32
    }

    fn estimate_bytes(&self, image: &ImageInfo, steps: &[JobStep]) -> u64 {
        steps.iter().map(|s| s.estimated_bytes).sum::<u64>().max(image.size_bytes)
    }
}
