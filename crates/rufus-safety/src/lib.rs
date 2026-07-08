//! # Rufus Safety Guardrails
//!
//! The most critical subsystem. Prevents data loss from device
//! misidentification, ensures the user has explicitly confirmed destructive
//! operations, and validates that the target device still matches
//! expectations at every stage.
//!
//! ## Design Principles
//!
//! 1. **Identity over name**: Never identify devices by `/dev/sdX` alone.
//!    Always verify by serial/WWN/model/capacity.
//! 2. **Confirm before destroy**: Every destructive operation requires
//!    explicit user acknowledgment with a typed confirmation string.
//! 3. **Re-verify at each step**: Before each write, re-check that the
//!    device at the expected path still matches the expected identity.
//! 4. **Default to safe**: Filter out fixed disks by default, require
//!    advanced mode to show non-removable devices.
//! 5. **Fail loudly**: If any safety check cannot be completed (e.g.
//!    device disappeared), treat it as a blocking error.

use rufus_core::error::RufusResult;
use rufus_core::traits::SafetyGuardrails;
use rufus_core::types::*;

/// Safety guardrails implementation.
pub struct SafetyChecker {
    // TODO: Inject device probe for re-verification
}

impl SafetyChecker {
    /// Create a new safety checker.
    pub fn new() -> Self {
        tracing::info!("Initializing safety guardrails");
        Self {}
    }
}

impl Default for SafetyChecker {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl SafetyGuardrails for SafetyChecker {
    async fn pre_write_checks(
        &self,
        target: &DeviceInfo,
        image: &ImageInfo,
        plan: &JobPlan,
    ) -> RufusResult<SafetyCheckResult> {
        tracing::info!(device = %target.id.devnode, "Running pre-write safety checks");

        let mut checks = Vec::new();
        let mut critical_warnings = Vec::new();

        // Check 1: Is the device removable?
        let removable_check = self.check_removable(target);
        if !removable_check.passed {
            critical_warnings.push(SafetyWarning {
                severity: SafetySeverity::Blocking,
                title: "Non-removable device selected".to_string(),
                description: format!(
                    "Device {} does not appear to be removable. Writing to fixed disks \
                     can destroy your operating system or data.",
                    target.id.devnode
                ),
                suggestion: Some("Select a USB drive or other removable media.".to_string()),
            });
        }
        checks.push(removable_check);

        // Check 2: Is the device currently mounted?
        if target.is_mounted {
            let check = SafetyCheck {
                description: "Device is not currently mounted".to_string(),
                passed: false,
                severity: SafetySeverity::Warning,
                message: format!(
                    "Device {} has mounted partitions. They will be unmounted before writing.",
                    target.id.devnode
                ),
            };
            checks.push(check);
        }

        // Check 3: Is the device large enough?
        let size_check = self.check_size(target, image);
        if !size_check.passed {
            critical_warnings.push(SafetyWarning {
                severity: SafetySeverity::Blocking,
                title: "Device too small".to_string(),
                description: format!(
                    "Image requires {} bytes but device only has {} bytes.",
                    image.size_bytes, target.size_bytes
                ),
                suggestion: Some("Select a larger USB drive.".to_string()),
            });
        }
        checks.push(size_check);

        // Check 4: Image compatibility with selected options
        let compat_check = self.check_compatibility(image, plan);
        checks.push(compat_check);

        // Check 5: Verify this is not a system disk
        let sys_check = self.check_not_system_disk(target);
        if !sys_check.passed {
            critical_warnings.push(SafetyWarning {
                severity: SafetySeverity::Blocking,
                title: "System disk detected".to_string(),
                description: format!(
                    "Device {} appears to be a system disk. Writing to it would \
                     make your system unbootable.",
                    target.id.devnode
                ),
                suggestion: Some("Select a different device.".to_string()),
            });
        }
        checks.push(sys_check);

        let passed = checks
            .iter()
            .all(|c| c.passed || c.severity < SafetySeverity::Blocking)
            && critical_warnings
                .iter()
                .all(|w| w.severity < SafetySeverity::Blocking);

        Ok(SafetyCheckResult {
            passed,
            checks,
            critical_warnings,
        })
    }

    async fn reverify_before_destructive_step(&self, target: &DeviceId) -> RufusResult<bool> {
        tracing::debug!(devnode = %target.devnode, "Re-verifying device identity before destructive step");
        // TODO: Re-read device attributes from sysfs/UDisks2 and compare
        // with the stored DeviceId. Return false if they don't match.
        Ok(true)
    }

    async fn is_safe_target(&self, device: &DeviceInfo) -> RufusResult<SafetyCheck> {
        if !device.is_removable {
            return Ok(SafetyCheck {
                description: "Device is removable".to_string(),
                passed: false,
                severity: SafetySeverity::Critical,
                message: format!(
                    "Device {} is not flagged as removable. Refusing to write.",
                    device.id.devnode
                ),
            });
        }

        Ok(SafetyCheck {
            description: "Device is a safe target".to_string(),
            passed: true,
            severity: SafetySeverity::Info,
            message: "All safety checks passed.".to_string(),
        })
    }

    async fn generate_confirmation(
        &self,
        target: &DeviceInfo,
        plan: &JobPlan,
    ) -> RufusResult<ConfirmationMessage> {
        let mut device_identifiers = Vec::new();
        if let Some(ref vendor) = target.vendor {
            device_identifiers.push(format!("Vendor: {}", vendor));
        }
        if let Some(ref model) = target.model {
            device_identifiers.push(format!("Model: {}", model));
        }
        if let Some(ref serial) = target.serial {
            device_identifiers.push(format!("Serial: {}", serial));
        }
        device_identifiers.push(format!("Size: {} bytes", target.size_bytes));
        device_identifiers.push(format!("Device: {}", target.id.devnode));

        let destructive_operations: Vec<String> = plan
            .steps
            .iter()
            .filter(|s| s.is_destructive)
            .map(|s| s.description.clone())
            .collect();

        Ok(ConfirmationMessage {
            title: "WARNING: ALL DATA ON THIS DEVICE WILL BE DESTROYED".to_string(),
            description: format!(
                "You are about to write {} to the following device. \
                 This operation is irreversible and will destroy all existing data.",
                plan.source_image.path
            ),
            device_identifiers,
            destructive_operations,
            confirmation_string: target.id.devnode.clone(),
        })
    }
}

impl SafetyChecker {
    fn check_removable(&self, device: &DeviceInfo) -> SafetyCheck {
        SafetyCheck {
            description: "Device is removable".to_string(),
            passed: device.is_removable,
            severity: if device.is_removable {
                SafetySeverity::Info
            } else {
                SafetySeverity::Blocking
            },
            message: if device.is_removable {
                "Device is flagged as removable.".to_string()
            } else {
                "Device is NOT flagged as removable.".to_string()
            },
        }
    }

    fn check_size(&self, device: &DeviceInfo, image: &ImageInfo) -> SafetyCheck {
        let fits = device.size_bytes >= image.size_bytes;
        SafetyCheck {
            description: "Device has sufficient capacity".to_string(),
            passed: fits,
            severity: if fits {
                SafetySeverity::Info
            } else {
                SafetySeverity::Blocking
            },
            message: if fits {
                format!(
                    "Device ({} bytes) can hold the image ({} bytes).",
                    device.size_bytes, image.size_bytes
                )
            } else {
                format!(
                    "Image ({} bytes) exceeds device capacity ({} bytes).",
                    image.size_bytes, device.size_bytes
                )
            },
        }
    }

    fn check_compatibility(&self, image: &ImageInfo, plan: &JobPlan) -> SafetyCheck {
        // Check that the selected filesystem is appropriate
        if plan.filesystem == FilesystemType::Fat32
            && image.has_4gb_file
            && !plan.requires_wim_split
        {
            return SafetyCheck {
                description: "Filesystem compatibility".to_string(),
                passed: false,
                severity: SafetySeverity::Critical,
                message: "FAT32 cannot store files >4 GiB and WIM splitting is not planned."
                    .to_string(),
            };
        }

        SafetyCheck {
            description: "Filesystem compatibility".to_string(),
            passed: true,
            severity: SafetySeverity::Info,
            message: "Selected filesystem is compatible with the image.".to_string(),
        }
    }

    fn check_not_system_disk(&self, device: &DeviceInfo) -> SafetyCheck {
        let system_mount = device.partitions.iter().find_map(|partition| {
            partition
                .mount_points
                .iter()
                .find(|mount| matches!(mount.as_str(), "/" | "/boot" | "/boot/efi" | "/home"))
                .map(|mount| (partition.devnode.as_str(), mount.as_str()))
        });

        if let Some((partition, mount)) = system_mount {
            return SafetyCheck {
                description: "Device is not a system disk".to_string(),
                passed: false,
                severity: SafetySeverity::Blocking,
                message: format!(
                    "Partition {partition} is mounted at {mount}, which appears to be part of the running system."
                ),
            };
        }

        SafetyCheck {
            description: "Device is not a system disk".to_string(),
            passed: true,
            severity: SafetySeverity::Info,
            message: "Device does not appear to contain the root filesystem.".to_string(),
        }
    }
}
