# Ruffus - Linux-Native Bootable USB Creator

A Rust/GTK4 clone of Rufus for Linux, designed from the ground up around
Linux-native storage primitives and desktop privilege models.

## Architecture

Ruffus is split into two processes communicating over D-Bus:

- **ruffus-gui** — Unprivileged GTK4/libadwaita frontend
- **ruffus-helper** — Privileged D-Bus backend (activated by polkit)

This matches Linux desktop norms: UDisks2 already exposes a D-Bus model for
drives and block devices, while raw destructive operations require elevated
rights through a privileged helper.

## Core Modules

| Module | Responsibility |
|--------|---------------|
| `ruffus-core` | Shared types, traits, error hierarchy, D-Bus protocol |
| `ruffus-device-probe` | Device discovery via libudev/UDisks2 |
| `ruffus-media-inspector` | ISO scan, bootability detection, image classification |
| `ruffus-job-planner` | Policy decisions and workflow planning |
| `ruffus-partitioner` | GPT/MBR partition table operations |
| `ruffus-filesystem` | Filesystem creation via mkfs tools |
| `ruffus-raw-writer` | Raw image/DD write engine |
| `ruffus-bootloader` | GRUB installation, UEFI:NTFS integration |
| `ruffus-windows-media` | Windows ISO handling, WIM splitting |
| `ruffus-safety` | Safety guardrails and data-loss prevention |

## Building

### Prerequisites

```bash
# Ubuntu/Debian
sudo apt install libgtk-4-dev libadwaita-1-dev libudev-dev \
  libparted-dev libdbus-1-dev

# Optional runtime dependencies
sudo apt install dosfstools ntfs-3g exfatprogs wimtools \
  grub2-common grub-pc-bin grub-efi-amd64-bin
```

### Build

```bash
cargo build --workspace
```

### Run

```bash
# GUI (user session)
./target/debug/ruffus

# Helper (requires root, auto-activated by polkit)
sudo ./target/debug/ruffus-helper --foreground
```

## Design Principles

1. **Identity over name**: Never identify devices by `/dev/sdX` alone.
   Always verify by serial/WWN/model/capacity.
2. **Confirm before destroy**: Every destructive operation requires explicit
   user acknowledgment with a typed confirmation string.
3. **Re-verify at each step**: Before each write, re-check device identity.
4. **Keep planning portable**: Job planning logic is pure computation,
   testable without real devices.
5. **Keep destructive work isolated**: All block I/O happens in the
   privileged helper behind the D-Bus boundary.

## Implementation Roadmap

### Phase 1: MVP (4-6 weeks)
- Device discovery and selection
- Raw image writing (DD mode)
- Progress reporting and cancellation
- Safe automounter interaction

### Phase 2: Intermediate (8-12 weeks)
- Partition table creation (GPT/MBR)
- Filesystem formatting (FAT32, NTFS)
- ISO inspection and extraction
- GRUB installation for BIOS/UEFI

### Phase 3: Advanced (10-14 weeks)
- Windows ISO detection and handling
- WIM splitting via wimlib
- UEFI:NTFS integration
- Secure Boot support via shim

### Phase 4: Expert (12-20 weeks)
- Windows To Go
- Persistence partition support
- Hybrid image handling
- Distribution-specific integrations

## License

GPL-2.0-or-later
