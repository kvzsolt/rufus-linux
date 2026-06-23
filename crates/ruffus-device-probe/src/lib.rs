//! # Ruffus Device Probe
//!
//! Discovers and monitors removable block devices using libudev, UDisks2,
//! and sysfs as a fallback. This replaces Rufus's Windows SetupAPI/ConfigMgr
//! enumeration strategy with Linux-native device discovery.
//!
//! ## Design Decisions
//!
//! - **Primary source**: UDisks2 over D-Bus for rich device metadata.
//! - **Fallback**: Direct libudev enumeration for environments without UDisks2.
//! - **Diagnostic**: sysfs attributes for detailed USB topology.
//! - **Identification**: Stable IDs derived from serial/WWN/model rather than
//!   kernel-assigned `/dev/sdX` names that can change across reboots.

use ruffus_core::traits::{DeviceProbe, DeviceEvent};
use ruffus_core::types::*;
use ruffus_core::error::{RuffusError, RuffusResult};

/// UDisks2-based device probe implementation.
///
/// Uses the UDisks2 D-Bus interface as the primary source of device
/// information. This is the recommended implementation for desktop
/// Linux environments where UDisks2 is typically available.
pub struct Udisks2Probe {
    // TODO: D-Bus connection to UDisks2
}

impl Udisks2Probe {
    /// Create a new UDisks2 device probe.
    pub async fn new() -> RuffusResult<Self> {
        // TODO: Connect to system bus, introspect UDisks2
        tracing::info!("Initializing UDisks2 device probe");
        Ok(Self {})
    }
}

#[async_trait::async_trait]
impl DeviceProbe for Udisks2Probe {
    async fn list_removable_devices(&self) -> RuffusResult<Vec<DeviceInfo>> {
        // TODO: Query UDisks2 org.freedesktop.UDisks2.Manager
        // - Enumerate all Drive objects
        // - Filter for Removable=true
        // - Collect DeviceInfo from Drive + Block properties
        tracing::debug!("Listing removable devices via UDisks2");
        Ok(vec![])
    }

    async fn get_device_info(&self, id: &DeviceId) -> RuffusResult<DeviceInfo> {
        // TODO: Look up specific device by stable_id
        tracing::debug!(devnode = %id.devnode, "Getting device info");
        Err(RuffusError::DeviceNotFound(id.devnode.clone()))
    }

    async fn verify_device_identity(&self, id: &DeviceId) -> RuffusResult<bool> {
        // TODO: Re-read device attributes and compare with stored DeviceId
        // This is critical for TOCTOU prevention
        tracing::debug!(devnode = %id.devnode, "Verifying device identity");
        Ok(true)
    }

    async fn is_device_mounted(&self, id: &DeviceId) -> RuffusResult<bool> {
        // TODO: Check mount status via UDisks2 or /proc/mounts
        tracing::debug!(devnode = %id.devnode, "Checking mount status");
        Ok(false)
    }

    async fn unmount_device(&self, id: &DeviceId) -> RuffusResult<()> {
        // TODO: Call UDisks2 Filesystem.Unmount for each partition
        tracing::info!(devnode = %id.devnode, "Unmounting all partitions");
        Ok(())
    }

    async fn watch_devices(&self) -> RuffusResult<tokio::sync::mpsc::Receiver<DeviceEvent>> {
        // TODO: Subscribe to UDisks2 InterfacesAdded/InterfacesRemoved signals
        let (tx, rx) = tokio::sync::mpsc::channel(32);
        // Spawn a listener task
        let _ = tx; // Suppress unused warning until implementation
        tracing::info!("Starting device watch");
        Ok(rx)
    }
}

/// libudev-based device probe implementation (fallback).
///
/// Uses direct libudev enumeration for environments where UDisks2
/// is not available. Less metadata than UDisks2 but always available.
#[cfg(feature = "udev")]
pub struct UdevProbe {
    // TODO: udev context
}

#[cfg(feature = "udev")]
impl UdevProbe {
    /// Create a new libudev device probe.
    pub fn new() -> RuffusResult<Self> {
        tracing::info!("Initializing udev device probe");
        Ok(Self {})
    }
}

#[cfg(feature = "udev")]
#[async_trait::async_trait]
impl DeviceProbe for UdevProbe {
    async fn list_removable_devices(&self) -> RuffusResult<Vec<DeviceInfo>> {
        // TODO: Enumerate udev subsystem="block", match removable
        // - Walk sysfs attributes for USB topology
        // - Read size, sector size, model, serial from sysfs
        tracing::debug!("Listing removable devices via udev");
        Ok(vec![])
    }

    async fn get_device_info(&self, id: &DeviceId) -> RuffusResult<DeviceInfo> {
        tracing::debug!(devnode = %id.devnode, "Getting device info via udev");
        Err(RuffusError::DeviceNotFound(id.devnode.clone()))
    }

    async fn verify_device_identity(&self, id: &DeviceId) -> RuffusResult<bool> {
        tracing::debug!(devnode = %id.devnode, "Verifying device identity via udev");
        Ok(true)
    }

    async fn is_device_mounted(&self, id: &DeviceId) -> RuffusResult<bool> {
        // TODO: Check /proc/mounts for any partition of this device
        Ok(false)
    }

    async fn unmount_device(&self, id: &DeviceId) -> RuffusResult<()> {
        // TODO: Call umount for each mounted partition
        tracing::info!(devnode = %id.devnode, "Unmounting via umount");
        Ok(())
    }

    async fn watch_devices(&self) -> RuffusResult<tokio::sync::mpsc::Receiver<DeviceEvent>> {
        // TODO: Use udev_monitor to receive device events
        let (_, rx) = tokio::sync::mpsc::channel(32);
        Ok(rx)
    }
}

/// Helper: derive a stable device ID from sysfs attributes.
///
/// Uses a combination of vendor, model, serial, and WWN to create
/// a device identifier that survives replugs and reboots, unlike
/// `/dev/sdX` names which the kernel assigns dynamically.
pub fn derive_stable_id(
    vendor: Option<&str>,
    model: Option<&str>,
    serial: Option<&str>,
    wwn: Option<&str>,
) -> uuid::Uuid {
    use sha2::{Sha256, Digest};
    let mut hasher = Sha256::new();
    if let Some(v) = vendor { hasher.update(v.as_bytes()); }
    if let Some(m) = model { hasher.update(m.as_bytes()); }
    if let Some(s) = serial { hasher.update(s.as_bytes()); }
    if let Some(w) = wwn { hasher.update(w.as_bytes()); }
    let hash = hasher.finalize();
    uuid::Uuid::from_slice(&hash[..16]).unwrap_or_else(|_| uuid::Uuid::new_v4())
}
