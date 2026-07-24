# Armoury Linux Probe

`armoury-linux-probe` — a Rust implementation of ASUS Armoury Crate hardware logic for Linux, written through reverse engineering of the original software.

Full hardware protocol map, DSTS/DEVS identifiers and HID commands are documented in [ARMOURY_CRATE_HARDWARE_MAP.md](ARMOURY_CRATE_HARDWARE_MAP.md).

## What was recovered

| Armoury Crate | Implementation |
|---|---|
| SMBIOS identity / Type 40 | Parsing `/sys/firmware/dmi/tables/DMI` |
| DSTS WMI | Optional read-only `/dev/asus-wmi-dsts` kernel module |
| WMI controls | firmware-attributes, LED/backlight, hwmon |
| Aura HID (0x05 / 0x9E / B3-B4-B5) | Feature reports: discovery, state readback, effect write |
| TDP / GPU limits | firmware-attributes with range validation |
| Fan curves | 8-point curves through `asus_custom_fan_curve`, rollback on failure |
| GPU mode / MUX | `dgpu_disable` + `gpu_mux_mode` composition, dry-run without flags |
| Unify / Omni HID | 65-byte packets: topology, serial numbers, status |
| Custom hotkeys (0x9F) | Layout readback, assignment read/write |
| External GPU dock (0x5E) | Handshake, GPU ID, EGC config, fans, LED |
| Matrix / Slash / TUF | Packet builders and parsers |
| Cross-device discovery | USB / HID / PCI / I2C / hwmon / LED / audio |

## Tested on

ROG Flow X16 GV601VV:

- Aura USB (0B05:19B6): discovery, Static / Color Cycle, 0x9E readback verification
- SMBIOS: platform type, P/E cores, thermal capability, MUX
- WMI: profile, PL1/PL2, Dynamic Boost, GPU temperature target, panel overdrive
- Keyboard / display brightness
- Custom hotkeys: positions (03/04/05/06), assignments (2/3/1/4)
- Fan curves: write, automatic mode, point verification, state restoration
- Boot sound

GPU topology was reconstructed and dry-run verified but not applied.

## Examples

```bash
# System info
./armoury-linux-probe snapshot
sudo ./armoury-linux-probe smbios

# Lighting
sudo ./armoury-linux-probe aura-probe
sudo ./armoury-linux-probe aura-set breathe --color FF0000 --color2 0000FF --speed medium --apply

# Fans
sudo ./armoury-linux-probe fan set cpu '40C:10%,50C:25%,60C:40%,70C:55%,75C:65%,80C:75%,85C:85%,90C:100%' --apply
sudo ./armoury-linux-probe fan automatic cpu --apply

# Performance
sudo ./armoury-linux-probe profile turbo --apply
sudo ./armoury-linux-probe power set pl1 100 --apply
sudo ./armoury-linux-probe panel overdrive on --apply

# GPU
./armoury-linux-probe gpu-mode show
sudo ./armoury-linux-probe gpu-mode set ultimate --apply --allow-disruptive

# Custom keys
sudo ./armoury-linux-probe hotkeys probe
sudo ./armoury-linux-probe hotkeys set 3 2 --apply --allow-no-readback
```

## Commands

### Diagnostic

`snapshot`, `device-inventory`, `firmware-map`, `smbios`, `full-probe`, `scenario`

### Aura

`aura-probe`, `aura-set MODE [--color RRGGBB] [--speed low|medium|high] [--apply]`, `protocol-table`

Modes: `static`, `breathe`, `color-cycle`, `rainbow`, `star`, `rain`, `reactive`, `laser`, `ripple`, `strobing`, `comet`, `flash-dash`

### Controls

dry-run without `--apply`:

`kbd-brightness`, `display-brightness`, `profile`, `fan show/set/automatic/defaults`, `power show/set/reset`, `gpu-mode`, `panel overdrive/mini-led/hd-mode`, `firmware-set`

### Protocols

`hotkeys probe/set/bulk`, `dock probe/fan-set/fan-disable/led`

## Optional DSTS kernel module

```bash
cd kernel && make && sudo insmod asus_wmi_dsts_bridge.ko
sudo ./armoury-linux-probe firmware-map
sudo rmmod asus_wmi_dsts_bridge
```

## Build & verify

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

## Structure

```
src/
  aura.rs          — Aura HID
  controls.rs      — firmware-attributes
  direct_wmi.rs    — DSTS ioctl interface
  dock.rs          — eGPU dock (0x5E)
  fans.rs          — fan curves
  firmware.rs      — DSTS/DEVS map + firmware-attributes
  gpu_mode.rs      — MUX / dGPU disable
  hid_feature.rs   — HID Feature Report wrapper
  hotkeys.rs       — Custom hotkey (0x9F)
  inventory.rs     — USB/PCI/HID/I2C/...
  lib.rs           — command routing
  main.rs          — entry point
  output.rs        — formatted output helpers
  panel.rs         — display controls
  power.rs         — TDP / power limits
  probe.rs         — system snapshot
  scenario.rs      — Scenario Profile
  smbios.rs        — DMI / Type 40 parsing
  special_lighting.rs — Matrix / Slash protocols
  sysfs.rs         — sysfs read/write helpers
  tuf.rs           — TUF WMI lighting
  unify.rs         — Unify/Omni HID
kernel/
  asus_wmi_dsts_bridge.c — read-only DSTS kernel module
```
