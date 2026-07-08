//! # Rufus Device Probe
//!
//! Discovers and monitors removable block devices using libudev, UDisks2,
//! and sysfs as a fallback. This replaces Rufus's Windows SetupAPI/ConfigMgr
//! enumeration strategy with Linux-native device discovery.
//!
//! ## Design Decisions
//!
//! - **Primary source**: UDisks2 over the system D-Bus for rich device
//!   metadata. UDisks2 runs on the system bus, which is always accessible
//!   to root (and to any user via polkit for read operations), so this works
//!   both in the unprivileged and the pkexec-elevated instances.
//! - **Fallback**: Direct libudev enumeration for environments without UDisks2.
//! - **Diagnostic**: sysfs attributes for detailed USB topology.
//! - **Identification**: Stable IDs derived from serial/WWN/model rather than
//!   kernel-assigned `/dev/sdX` names that can change across reboots.

use std::collections::HashMap;

use futures::StreamExt;
use rufus_core::error::{RufusError, RufusResult};
use rufus_core::traits::{DeviceEvent, DeviceProbe};
use rufus_core::types::*;
use zbus::fdo::{ManagedObjects, ObjectManagerProxy};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

/// UDisks2 D-Bus service and object layout constants.
const UDISKS2_SERVICE: &str = "org.freedesktop.UDisks2";
const UDISKS2_OBJECT_MANAGER_PATH: &str = "/org/freedesktop/UDisks2";
const UDISKS2_DRIVE_INTERFACE: &str = "org.freedesktop.UDisks2.Drive";
const UDISKS2_BLOCK_INTERFACE: &str = "org.freedesktop.UDisks2.Block";
const UDISKS2_PARTITION_INTERFACE: &str = "org.freedesktop.UDisks2.Partition";
const UDISKS2_PARTITION_TABLE_INTERFACE: &str = "org.freedesktop.UDisks2.PartitionTable";
const UDISKS2_FILESYSTEM_INTERFACE: &str = "org.freedesktop.UDisks2.Filesystem";
const UDISKS2_DRIVES_PREFIX: &str = "/org/freedesktop/UDisks2/drives/";

/// UDisks2-based device probe implementation.
///
/// Uses the UDisks2 D-Bus interface on the **system** bus as the primary
/// source of device information. This is the recommended implementation for
/// desktop Linux environments where UDisks2 is typically available. Because
/// UDisks2 lives on the system bus, it works for both the unprivileged GUI
/// (read-only listing) and the pkexec-elevated root instance (write
/// operations) without needing the user's session bus.
pub struct Udisks2Probe {
    /// System-bus connection used for all UDisks2 calls.
    conn: zbus::Connection,
}

impl Udisks2Probe {
    /// Create a new UDisks2 device probe, connecting to the system bus.
    pub async fn new() -> RufusResult<Self> {
        let conn = zbus::Connection::system()
            .await
            .map_err(|e| RufusError::DBusError(format!("connect to system bus: {e}")))?;
        tracing::info!("Initializing UDisks2 device probe");
        Ok(Self { conn })
    }

    /// Build an `ObjectManagerProxy` rooted at the UDisks2 manager object.
    ///
    /// `get_managed_objects()` on this proxy returns every UDisks2 object
    /// (drives, block devices, partitions, filesystems) keyed by object path.
    async fn object_manager(&self) -> RufusResult<ObjectManagerProxy<'static>> {
        ObjectManagerProxy::builder(&self.conn)
            .destination(UDISKS2_SERVICE)?
            .path(UDISKS2_OBJECT_MANAGER_PATH)?
            .build()
            .await
            .map_err(RufusError::from)
    }

    /// Build a `DeviceInfo` from a single Drive object's properties plus its
    /// associated Block object (which carries the `/dev/sdX` node).
    fn build_device_info(
        _drive_path: &OwnedObjectPath,
        drive_props: &HashMap<String, OwnedValue>,
        block_props: &HashMap<String, OwnedValue>,
    ) -> Option<DeviceInfo> {
        // Filter: only removable USB drives. Mirrors Rufus's default of
        // listing USB-attached removable media only (non-removable / sd-card
        // on internal buses are hidden unless --advanced, which the GUI
        // doesn't toggle yet).
        let removable = prop_bool(drive_props, "MediaRemovable").unwrap_or(false);
        let connection_bus = prop_str(drive_props, "ConnectionBus").unwrap_or_default();
        if !removable || connection_bus != "usb" {
            return None;
        }

        let vendor = prop_str(drive_props, "Vendor").map(str::to_string);
        let model = prop_str(drive_props, "Model").map(str::to_string);
        let serial = prop_str(drive_props, "Serial").map(str::to_string);
        let wwn = prop_str(drive_props, "WWN").map(str::to_string);
        let size_bytes = prop_u64(drive_props, "Size").unwrap_or(0);
        let logical_sector_size = prop_u64(drive_props, "LogicalBlockSize").unwrap_or(512);
        let physical_sector_size = prop_u64(drive_props, "PhysicalBlockSize").unwrap_or(512);

        // The Block object's `PreferredDevice` is the stable kernel-assigned
        // node (e.g. `/dev/sdb`). `Device` is the raw major:minor form.
        // Both are signature `ay` (byte arrays) in UDisks2 — `prop_devnode`
        // decodes them; the older `prop_str` returned `None` for `ay` and
        // silently dropped the drive here.
        let devnode = prop_devnode(block_props, "PreferredDevice")
            .or_else(|| prop_devnode(block_props, "Device"));
        let Some(devnode) = devnode else {
            tracing::warn!(
                vendor = ?vendor, model = ?model,
                "removable USB drive matched filter but had no readable Block devnode; dropping"
            );
            return None;
        };

        let stable_id = derive_stable_id(
            vendor.as_deref(),
            model.as_deref(),
            serial.as_deref(),
            wwn.as_deref(),
        );

        Some(DeviceInfo {
            id: DeviceId { stable_id, devnode },
            vendor,
            model,
            serial,
            wwn,
            size_bytes,
            logical_sector_size,
            physical_sector_size,
            is_removable: true,
            // Filled in by get_device_info / is_device_mounted on demand;
            // listing stays cheap.
            is_mounted: false,
            usb_info: None,
            partition_table: None,
            partitions: Vec::new(),
        })
    }

    /// Re-walk managed objects and build a `DeviceInfo` for the Drive
    /// fronted by the Block whose devnode matches, or `None` if it has
    /// disappeared. Borrows from `objects` for the duration of the call —
    /// no OwnedValue cloning (OwnedValue is not Clone).
    fn lookup_by_devnode(&self, objects: &ManagedObjects, devnode: &str) -> Option<DeviceInfo> {
        // First locate the Block object whose PreferredDevice/Device == devnode,
        // then read its `Drive` property to find the matching Drive object.
        for interfaces in objects.values() {
            let Some(block_props) = interfaces.get(UDISKS2_BLOCK_INTERFACE) else {
                continue;
            };
            let this_devnode = prop_devnode(block_props, "PreferredDevice")
                .or_else(|| prop_devnode(block_props, "Device"));
            if this_devnode.as_deref() != Some(devnode) {
                continue;
            }
            if interfaces.contains_key(UDISKS2_PARTITION_INTERFACE) {
                tracing::warn!(
                    devnode,
                    "requested devnode is a partition Block, not a whole disk"
                );
                return None;
            }
            // Found the Block. Find its Drive via the `Drive` object-path prop.
            let dp_str = block_props.get("Drive").and_then(as_object_path)?;
            let drive_path = OwnedObjectPath::try_from(dp_str).ok()?;
            let drive_props = objects
                .get(&drive_path)
                .and_then(|ifs| ifs.get(UDISKS2_DRIVE_INTERFACE));
            let Some(drive_props) = drive_props else {
                continue;
            };
            return Self::build_device_info(&drive_path, drive_props, block_props);
        }
        None
    }
}

#[async_trait::async_trait]
impl DeviceProbe for Udisks2Probe {
    async fn list_removable_devices(&self) -> RufusResult<Vec<DeviceInfo>> {
        // Wrap the GetManagedObjects call in a timeout: without it, a hung
        // system bus (seen when the whole GUI was previously re-launched as
        // root inside `dbus-run-session`) looks identical to an empty result
        // and the UI hangs silently. The timeout makes "hang" distinguishable
        // from "no drives" / "error" for the GUI.
        let objects = match tokio::time::timeout(
            std::time::Duration::from_secs(15),
            self.object_manager().await?.get_managed_objects(),
        )
        .await
        {
            Ok(res) => res?,
            Err(_) => {
                return Err(RufusError::DBusError(
                    "GetManagedObjects timed out after 15s (system bus unresponsive)".into(),
                ));
            }
        };

        let total_objects = objects.len();
        let drive_count = objects
            .values()
            .filter(|i| i.contains_key(UDISKS2_DRIVE_INTERFACE))
            .count();
        let block_count = objects
            .values()
            .filter(|i| i.contains_key(UDISKS2_BLOCK_INTERFACE))
            .count();
        tracing::info!(
            total_objects,
            drive_count,
            block_count,
            "UDisks2 managed-object inventory"
        );

        let mut devices = Vec::new();
        for (path, interfaces) in &objects {
            let Some(drive_props) = interfaces.get(UDISKS2_DRIVE_INTERFACE) else {
                continue;
            };
            // Log per-Drive attributes BEFORE the filter so silent drops are
            // visible at the default `info` level (the prior debug-level line
            // never showed up, making it impossible to tell filtering from a
            // hang).
            tracing::info!(
                path = %path,
                vendor = ?prop_str(drive_props, "Vendor"),
                model = ?prop_str(drive_props, "Model"),
                connection_bus = ?prop_str(drive_props, "ConnectionBus"),
                media_removable = ?prop_bool(drive_props, "MediaRemovable"),
                size = ?prop_u64(drive_props, "Size"),
                "UDisks2 Drive"
            );
            // Find the whole-disk Block whose `Drive` property points at this
            // Drive path. UDisks2 also exposes one Block object per partition;
            // choosing one of those would make destructive operations target
            // `/dev/sdb1` instead of the parent disk `/dev/sdb`.
            let mut block_props: Option<&HashMap<String, OwnedValue>> = None;
            for bif in objects.values() {
                if let Some(bprops) = bif.get(UDISKS2_BLOCK_INTERFACE) {
                    if bprops.get("Drive").and_then(as_object_path) == Some(path.as_str())
                        && !bif.contains_key(UDISKS2_PARTITION_INTERFACE)
                    {
                        block_props = Some(bprops);
                        break;
                    }
                }
            }
            let Some(block_props) = block_props else {
                // Drive with no backing Block object — skip (e.g. empty card
                // reader slots). Not an error.
                continue;
            };
            if let Some(info) = Self::build_device_info(path, drive_props, block_props) {
                devices.push(info);
            }
        }
        tracing::info!(
            count = devices.len(),
            "Listed removable devices via UDisks2"
        );
        Ok(devices)
    }

    async fn get_device_info(&self, id: &DeviceId) -> RufusResult<DeviceInfo> {
        let objects = self.object_manager().await?.get_managed_objects().await?;
        let mut info = self
            .lookup_by_devnode(&objects, &id.devnode)
            .ok_or_else(|| RufusError::DeviceNotFound(id.devnode.clone()))?;

        // Verify the stable id matches — caller may pass a stale DeviceId.
        if info.id.stable_id != id.stable_id {
            tracing::warn!(
                expected = %id.stable_id,
                actual = %info.id.stable_id,
                devnode = %id.devnode,
                "Device stable_id mismatch in get_device_info"
            );
        }

        // Populate mount status + partitions from the Block/Partition/
        // PartitionTable/Filesystem interfaces of this device's partitions.
        populate_partitions_and_mount(&mut info, &objects, &id.devnode);

        Ok(info)
    }

    async fn verify_device_identity(&self, id: &DeviceId) -> RufusResult<bool> {
        let objects = self.object_manager().await?.get_managed_objects().await?;
        // Re-derive the stable id from the live Drive properties and compare.
        // lookup_by_devnode already filters to removable USB drives, so a
        // device that has been swapped for a fixed disk (TOCTOU) yields None
        // here and we return false.
        let info = match self.lookup_by_devnode(&objects, &id.devnode) {
            Some(i) => i,
            None => return Ok(false),
        };
        Ok(info.id.stable_id == id.stable_id)
    }

    async fn is_device_mounted(&self, id: &DeviceId) -> RufusResult<bool> {
        // /proc/mounts is cheaper than a per-partition Filesystem proxy and
        // works without any D-Bus round-trip. A device is "mounted" if any
        // of its partitions is mounted. Use the shared Linux devnode helper
        // so both `/dev/sdb1` and p-separated parents like
        // `/dev/nvme0n1p1` are handled without matching `/dev/sdba`.
        let mounts = tokio::fs::read_to_string("/proc/mounts")
            .await
            .map_err(|e| RufusError::IoError(format!("read /proc/mounts: {e}")))?;
        let base = id.devnode.as_str();
        let mounted = mounts.lines().any(|line| {
            let Some(src) = line.split_whitespace().next() else {
                return false;
            };
            is_device_or_partition_devnode(base, src)
        });
        Ok(mounted)
    }

    async fn unmount_device(&self, id: &DeviceId) -> RufusResult<()> {
        tracing::info!(devnode = %id.devnode, "Unmounting all partitions via UDisks2");
        let objects = self.object_manager().await?.get_managed_objects().await?;
        // Find the Drive object path fronted by the Block matching devnode.
        let drive_path_str: Option<String> = {
            let mut found = None;
            for bif in objects.values() {
                if let Some(bprops) = bif.get(UDISKS2_BLOCK_INTERFACE) {
                    if prop_devnode(bprops, "PreferredDevice")
                        .or_else(|| prop_devnode(bprops, "Device"))
                        .as_deref()
                        == Some(id.devnode.as_str())
                    {
                        if let Some(p) = bprops.get("Drive").and_then(as_object_path) {
                            found = Some(p.to_string());
                        }
                        break;
                    }
                }
            }
            found
        };
        let Some(drive_path_str) = drive_path_str else {
            return Err(RufusError::DeviceNotFound(id.devnode.clone()));
        };

        for (block_path, bif) in &objects {
            let Some(bprops) = bif.get(UDISKS2_BLOCK_INTERFACE) else {
                continue;
            };
            if bprops.get("Drive").and_then(as_object_path) != Some(drive_path_str.as_str()) {
                continue;
            }
            if !bif.contains_key(UDISKS2_FILESYSTEM_INTERFACE) {
                continue;
            }
            // Build a proxy on this Block's Filesystem interface and call Unmount.
            let proxy = zbus::Proxy::new(
                &self.conn,
                UDISKS2_SERVICE,
                block_path.as_str(),
                UDISKS2_FILESYSTEM_INTERFACE,
            )
            .await
            .map_err(RufusError::from)?;
            // Unmount takes an a{sv} arg_options; empty dict is fine.
            let options: HashMap<&str, Value<'_>> = HashMap::new();
            proxy
                .call_method("Unmount", &(options))
                .await
                .map_err(|e| RufusError::DBusError(format!("Unmount {}: {e}", block_path)))?;
            tracing::info!(path = %block_path, "Unmounted partition");
        }
        Ok(())
    }

    async fn watch_devices(&self) -> RufusResult<tokio::sync::mpsc::Receiver<DeviceEvent>> {
        let (tx, rx) = tokio::sync::mpsc::channel(32);
        let om = self.object_manager().await?;
        let conn = self.conn.clone();

        // Spawn a task that listens for interfaces_added / interfaces_removed
        // on the UDisks2 ObjectManager and emits DeviceEvent::Added / Removed
        // for Drive objects. The task ends when the receiver is dropped (tx
        // send fails) or the connection closes.
        tokio::spawn(async move {
            let added_stream = om.receive_interfaces_added().await;
            let removed_stream = om.receive_interfaces_removed().await;
            let (mut added, mut removed) = match (added_stream, removed_stream) {
                (Ok(a), Ok(r)) => (a, r),
                _ => {
                    tracing::warn!("Failed to subscribe to UDisks2 ObjectManager signals");
                    return;
                }
            };
            tracing::info!("Watching UDisks2 device signals");
            loop {
                tokio::select! {
                    ev = added.next() => {
                        let Some(ev) = ev else { return; };
                        let args = match ev.args() {
                            Ok(a) => a,
                            Err(e) => {
                                tracing::warn!(error = %e, "Bad interfaces_added args");
                                continue;
                            }
                        };
                        let path = args.object_path;
                        let ifs = args.interfaces_and_properties;
                        if !path.as_str().starts_with(UDISKS2_DRIVES_PREFIX) { continue; }
                        if !ifs.contains_key(UDISKS2_DRIVE_INTERFACE) { continue; }
                        // Re-query the full object set to build a complete
                        // DeviceInfo (Drive + its Block). The signal only
                        // tells us a Drive appeared; we need the paired Block
                        // to get the /dev/sdX node.
                        let probe = match (Udisks2Probe { conn: conn.clone() })
                            .device_for_drive_path(path.as_str())
                            .await
                        {
                            Ok(Some(d)) => d,
                            _ => continue,
                        };
                        if tx.send(DeviceEvent::Added(probe)).await.is_err() { return; }
                    }
                    ev = removed.next() => {
                        let Some(ev) = ev else { return; };
                        let args = match ev.args() {
                            Ok(a) => a,
                            Err(e) => {
                                tracing::warn!(error = %e, "Bad interfaces_removed args");
                                continue;
                            }
                        };
                        let path = args.object_path;
                        let removed_ifs = args.interfaces;
                        if !path.as_str().starts_with(UDISKS2_DRIVES_PREFIX) { continue; }
                        if !removed_ifs.contains(&UDISKS2_DRIVE_INTERFACE) { continue; }
                        // The Drive object is gone, so we can't re-derive its
                        // stable_id. Emit a Removed with a nil id and the D-Bus
                        // object path as devnode. Callers that care about
                        // identity should reconcile against their last known
                        // list (which is what the GUI does — it re-probes).
                        if tx.send(DeviceEvent::Removed(DeviceId {
                            stable_id: uuid::Uuid::nil(),
                            devnode: path.to_string(),
                        })).await.is_err() {
                            return;
                        }
                    }
                }
            }
        });

        Ok(rx)
    }
}

impl Udisks2Probe {
    /// Build a single `DeviceInfo` for the Drive at the given object path by
    /// re-querying the ObjectManager. Used by `watch_devices` on an
    /// `interfaces_added` signal. Borrows from the freshly-queried `objects`
    /// map — no `OwnedValue` cloning.
    async fn device_for_drive_path(&self, drive_path: &str) -> RufusResult<Option<DeviceInfo>> {
        let objects = self.object_manager().await?.get_managed_objects().await?;
        let owned_path = match OwnedObjectPath::try_from(drive_path) {
            Ok(p) => p,
            Err(_) => return Ok(None),
        };
        let Some(ifs) = objects.get(&owned_path) else {
            return Ok(None);
        };
        let Some(drive_props) = ifs.get(UDISKS2_DRIVE_INTERFACE) else {
            return Ok(None);
        };
        // Find the matching Block whose `Drive` property points here.
        let mut block_props: Option<&HashMap<String, OwnedValue>> = None;
        for bif in objects.values() {
            if let Some(bprops) = bif.get(UDISKS2_BLOCK_INTERFACE) {
                if bprops.get("Drive").and_then(as_object_path) == Some(drive_path) {
                    block_props = Some(bprops);
                    break;
                }
            }
        }
        let Some(block_props) = block_props else {
            return Ok(None);
        };
        Ok(Self::build_device_info(
            &owned_path,
            drive_props,
            block_props,
        ))
    }
}

/// Populate `info.is_mounted`, `info.partition_table`, and `info.partitions`
/// by scanning the Block/Partition/PartitionTable/Filesystem objects under
/// the given devnode's Drive.
fn populate_partitions_and_mount(info: &mut DeviceInfo, objects: &ManagedObjects, devnode: &str) {
    // Find the Drive path for this devnode, then iterate its Blocks.
    let mut drive_path: Option<OwnedObjectPath> = None;
    for bif in objects.values() {
        if let Some(bprops) = bif.get(UDISKS2_BLOCK_INTERFACE) {
            if prop_devnode(bprops, "PreferredDevice")
                .or_else(|| prop_devnode(bprops, "Device"))
                .as_deref()
                == Some(devnode)
            {
                if let Some(dp_str) = bprops.get("Drive").and_then(as_object_path) {
                    if let Ok(p) = OwnedObjectPath::try_from(dp_str) {
                        drive_path = Some(p);
                    }
                }
                break;
            }
        }
    }
    let Some(drive_path) = drive_path else { return };

    let mounts = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
    let mut any_mounted = false;

    for bif in objects.values() {
        let Some(bprops) = bif.get(UDISKS2_BLOCK_INTERFACE) else {
            continue;
        };
        if bprops.get("Drive").and_then(as_object_path) != Some(drive_path.as_str()) {
            continue;
        }
        // Partition table type lives on the Block's PartitionTable interface.
        if let Some(pt) = bif.get(UDISKS2_PARTITION_TABLE_INTERFACE) {
            let t = prop_str(pt, "Type").unwrap_or("");
            info.partition_table = match t {
                "gpt" => Some(PartitionTableType::Gpt),
                "dos" => Some(PartitionTableType::Mbr),
                _ => Some(PartitionTableType::None),
            };
        }
        // Partition metadata lives on the Block's Partition interface.
        if let Some(part) = bif.get(UDISKS2_PARTITION_INTERFACE) {
            let number = prop_u64(part, "Number").unwrap_or(0) as u32;
            let offset_bytes = prop_u64(part, "Offset").unwrap_or(0);
            let size_bytes = prop_u64(part, "Size").unwrap_or(0);
            let type_str = prop_str(part, "Type").unwrap_or("");
            let label = prop_str(part, "Name").map(str::to_string);
            let part_devnode = prop_devnode(bprops, "PreferredDevice")
                .or_else(|| prop_devnode(bprops, "Device"))
                .unwrap_or_default();
            let is_mounted = mounts.lines().any(|line| {
                line.split_whitespace()
                    .next()
                    .is_some_and(|src| src == part_devnode)
            });
            let mount_points: Vec<String> = mounts
                .lines()
                .filter_map(|line| {
                    let mut it = line.split_whitespace();
                    if it.next() == Some(part_devnode.as_str()) {
                        it.next().map(str::to_string)
                    } else {
                        None
                    }
                })
                .collect();
            any_mounted = any_mounted || is_mounted;
            let type_code = if type_str.len() == 36 || type_str.contains('-') {
                PartitionTypeCode::Gpt(type_str.to_string())
            } else if let Ok(b) = u8::from_str_radix(type_str, 16) {
                PartitionTypeCode::Mbr(b)
            } else {
                PartitionTypeCode::Mbr(0)
            };
            info.partitions.push(PartitionInfo {
                number,
                devnode: part_devnode,
                offset_bytes,
                size_bytes,
                type_code,
                filesystem: None,
                is_mounted,
                mount_points,
                label,
            });
        }
    }
    info.is_mounted = any_mounted;
}

// ─── zvariant property accessors ─────────────────────────────────────────────
// Small helpers that extract typed values from the HashMap<String, OwnedValue>
// returned by ObjectManager.get_managed_objects. They return Option so callers
// can fall back to sane defaults when UDisks2 omits a property.
//
// OwnedValue derefs to Value<'static> (see zvariant::owned_value), so we match
// on `&**props.get(key)?` to get a `&Value<'static>`.

fn prop_str<'a>(props: &'a HashMap<String, OwnedValue>, key: &str) -> Option<&'a str> {
    match &**props.get(key)? {
        Value::Str(s) => Some(s.as_str()),
        _ => None,
    }
}

/// Read a Block devnode property.
///
/// UDisks2's `Block.PreferredDevice` and `Block.Device` have D-Bus
/// signature **`ay`** (byte arrays, NUL-terminated, e.g. `b'/dev/sdb\x00'`).
/// zvariant 4.2's `Value` has no `ByteArray` variant — `ay` arrives as
/// [`Value::Array`] of [`Value::U8`]. `prop_str` only matches `Value::Str`
/// and returns `None` for these, which silently dropped every matching drive
/// in `build_device_info` (the drive passed the `usb`+removable filter but
/// its `/dev/sdX` could not be read, so `build_device_info` bailed). This
/// helper decodes `ay` to a UTF-8 `String`, trimming the trailing NUL.
/// `Value::Str`/`Value::ObjectPath` are handled defensively for robustness.
fn prop_devnode(props: &HashMap<String, OwnedValue>, key: &str) -> Option<String> {
    match &**props.get(key)? {
        Value::Array(arr) => {
            let bytes: Vec<u8> = arr
                .inner()
                .iter()
                .filter_map(|v| match v {
                    Value::U8(b) => Some(*b),
                    _ => None,
                })
                .collect();
            std::str::from_utf8(&bytes)
                .ok()
                .map(|s| s.trim_end_matches('\0').to_string())
        }
        Value::Str(s) => Some(s.as_str().trim_end_matches('\0').to_string()),
        Value::ObjectPath(p) => Some(p.as_str().trim_end_matches('\0').to_string()),
        _ => None,
    }
}

fn prop_bool(props: &HashMap<String, OwnedValue>, key: &str) -> Option<bool> {
    match &**props.get(key)? {
        Value::Bool(b) => Some(*b),
        _ => None,
    }
}

fn prop_u64(props: &HashMap<String, OwnedValue>, key: &str) -> Option<u64> {
    match &**props.get(key)? {
        Value::U64(n) => Some(*n),
        Value::I64(n) => Some(*n as u64),
        Value::U32(n) => Some(*n as u64),
        Value::I32(n) => Some(*n as u64),
        Value::U16(n) => Some(*n as u64),
        Value::I16(n) => Some(*n as u64),
        Value::U8(n) => Some(*n as u64),
        _ => None,
    }
}

/// Coerce an `OwnedValue` (D-Bus object-path `o` variant) into an `&str`.
/// UDisks2's `Drive` property on a Block is an object path. OwnedValue
/// derefs to `Value<'static>`, so we match through the deref.
fn as_object_path(v: &OwnedValue) -> Option<&str> {
    match &**v {
        Value::ObjectPath(p) => Some(p.as_str()),
        _ => None,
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
    pub fn new() -> RufusResult<Self> {
        tracing::info!("Initializing udev device probe");
        Ok(Self {})
    }
}

#[cfg(feature = "udev")]
#[async_trait::async_trait]
impl DeviceProbe for UdevProbe {
    async fn list_removable_devices(&self) -> RufusResult<Vec<DeviceInfo>> {
        // TODO: Enumerate udev subsystem="block", match removable
        // - Walk sysfs attributes for USB topology
        // - Read size, sector size, model, serial from sysfs
        tracing::debug!("Listing removable devices via udev");
        Ok(vec![])
    }

    async fn get_device_info(&self, id: &DeviceId) -> RufusResult<DeviceInfo> {
        tracing::debug!(devnode = %id.devnode, "Getting device info via udev");
        Err(RufusError::DeviceNotFound(id.devnode.clone()))
    }

    async fn verify_device_identity(&self, id: &DeviceId) -> RufusResult<bool> {
        tracing::debug!(devnode = %id.devnode, "Verifying device identity via udev");
        Ok(true)
    }

    async fn is_device_mounted(&self, id: &DeviceId) -> RufusResult<bool> {
        // TODO: Check /proc/mounts for any partition of this device
        Ok(false)
    }

    async fn unmount_device(&self, id: &DeviceId) -> RufusResult<()> {
        // TODO: Call umount for each mounted partition
        tracing::info!(devnode = %id.devnode, "Unmounting via umount");
        Ok(())
    }

    async fn watch_devices(&self) -> RufusResult<tokio::sync::mpsc::Receiver<DeviceEvent>> {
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
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    if let Some(v) = vendor {
        hasher.update(v.as_bytes());
    }
    if let Some(m) = model {
        hasher.update(m.as_bytes());
    }
    if let Some(s) = serial {
        hasher.update(s.as_bytes());
    }
    if let Some(w) = wwn {
        hasher.update(w.as_bytes());
    }
    let hash = hasher.finalize();
    uuid::Uuid::from_slice(&hash[..16]).unwrap_or_else(|_| uuid::Uuid::new_v4())
}
