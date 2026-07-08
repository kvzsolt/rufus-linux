# Rufus - Linux-Native Bootable USB Creator

A Rust/GTK4 clone of Rufus for Linux, designed from the ground up around Linux-native storage primitives and desktop privilege models.

## Workflow Architecture

Rufus for Linux uses a dual-mode single binary approach to adhere to strict Linux desktop security standards:

1. **Unprivileged GUI (`rufus`)**: The main interface runs as your normal user. It uses `UDisks2` via D-Bus to safely discover drives and inspect ISO images without requiring root permissions. When you are ready to create the bootable USB, it plans the operations and serializes them into a `JobPlan` JSON.
2. **Privileged Helper (`rufus --helper`)**: To perform the destructive write operations, the GUI prompts for your password using `pkexec` to re-launch the exact same binary in helper mode. This root process reads the `JobPlan` from standard input, executes the partition/format/write steps securely, and streams real-time progress back to the GUI over standard output.

## Project Structure

The repository is structured around a main executable and a series of specialized core crates:

### `bins/`
* **`rufus-linux`**: The single binary containing both the GTK4 GUI and the privileged CLI write helper.

### `crates/`
* **`rufus-core`**: Shared types, traits, error hierarchy.
* **`rufus-device-probe`**: Device discovery via UDisks2 (and libudev fallback).
* **`rufus-media-inspector`**: ISO scan, bootability detection, image classification.
* **`rufus-job-planner`**: Policy decisions and workflow planning.
* **`rufus-partitioner`**: GPT/MBR partition table operations.
* **`rufus-filesystem`**: Filesystem creation via mkfs tools.
* **`rufus-raw-writer`**: Raw image/DD write engine.
* **`rufus-bootloader`**: GRUB installation, UEFI:NTFS integration.
* **`rufus-windows-media`**: Windows ISO handling, WIM splitting.
* **`rufus-safety`**: Safety guardrails and data-loss prevention.

## Current Status

The project successfully compiles and the core workflow architecture is functional. The GTK4 application launches unprivileged, and the `pkexec` privilege escalation boundary (the helper protocol) is established and communicating successfully. The project is currently completing the MVP phase.

## Usage

### Prerequisites

You will need the required development dependencies to build and run the application:

```bash
# Ubuntu/Debian
sudo apt install libgtk-4-dev libadwaita-1-dev libudev-dev \
  libparted-dev libdbus-1-dev pkexec

# Optional runtime dependencies
sudo apt install dosfstools ntfs-3g exfatprogs wimtools \
  grub2-common grub-pc-bin grub-efi-amd64-bin
```

### Build

To compile the entire workspace including the main binary and all crates:

```bash
cargo build --workspace
```

### Run

To launch the Rufus GUI (unprivileged):

```bash
cargo run --release
```
*(Note: Listing devices is unprivileged; clicking START elevates the write via pkexec by re-invoking the same binary as `rufus-linux --helper`.)*

For manual helper round-trip testing (bypassing the GUI):

```bash
./run-helper.sh plan.json
# equivalent to: pkexec ./target/debug/rufus-linux --helper < plan.json
```

> A polkit **authentication agent** must be running in your session for the pkexec prompt to appear (default on GNOME/KDE; on minimal window managers start `polkit-gnome-authentication-agent-1` or `lxpolkit`).

## Implementation Roadmap

### Phase 1: MVP (Almost Complete)
- [x] Unprivileged GUI and `pkexec` IPC architecture
- [x] Device discovery and selection (`UDisks2` integration)
- [x] Raw image writing (DD mode)
- [x] Progress reporting and cancellation
- [ ] Safe automounter interaction (Identity verification before write)

### Phase 2: Intermediate (In Progress)
- [x] Partition table creation (GPT/MBR generation logic)
- [x] Filesystem formatting tools execution (mkfs)
- [ ] ISO inspection and extraction (Magic byte detection parsing)
- [ ] GRUB installation for BIOS/UEFI

### Phase 3: Advanced (Planned)
- [ ] Windows ISO detection and handling
- [ ] WIM splitting via wimlib
- [ ] UEFI:NTFS integration
- [ ] Secure Boot support via shim

### Phase 4: Expert (Planned)
- [ ] Windows To Go
- [ ] Persistence partition support
- [ ] Hybrid image handling
- [ ] Distribution-specific integrations
