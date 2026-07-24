pub mod aura;
mod controls;
mod direct_wmi;
mod dock;
mod fans;
mod firmware;
mod gpu_mode;
mod hid_feature;
mod hotkeys;
mod inventory;
mod output;
mod panel;
mod power;
mod probe;
pub mod scenario;
mod smbios;
pub mod special_lighting;
mod sysfs;
pub mod tuf;

use std::error::Error;

pub type Result<T> = std::result::Result<T, Box<dyn Error>>;

pub fn run(args: Vec<String>) -> Result<()> {
    let Some(command) = args.first().map(String::as_str) else {
        return probe::snapshot();
    };

    match command {
        "snapshot" | "probe" => probe::snapshot(),
        "aura-probe" => aura::print_live_probe(),
        "firmware-map" => firmware::print_firmware_map(),
        "device-inventory" | "inventory" => inventory::print_inventory(),
        "dock" | "egpu-dock" => dock::run(&args[1..]),
        "hotkeys" | "custom-hotkeys" => hotkeys::run(&args[1..]),
        "scenario" => scenario::show(),
        "smbios" => smbios::print_smbios(),
        "full-probe" => full_probe(),
        "aura-set" => aura::run_set_command(&args[1..]),
        "kbd-brightness" => controls::keyboard_brightness(&args[1..]),
        "display-brightness" => controls::display_brightness(&args[1..]),
        "profile" => controls::platform_profile(&args[1..]),
        "fan" | "fans" => fans::run(&args[1..]),
        "gpu-mode" | "mux" => gpu_mode::run(&args[1..]),
        "panel" | "display" => panel::run(&args[1..]),
        "power" | "tdp" => power::run(&args[1..]),
        "firmware-set" => controls::firmware_attribute(&args[1..]),
        "help" | "--help" | "-h" => {
            print_help();
            Ok(())
        }
        other => Err(format!("unknown command {other:?}; run with --help").into()),
    }
}

fn print_help() {
    println!(
        "\
armoury-linux-probe

USAGE
  armoury-linux-probe snapshot
  armoury-linux-probe firmware-map
  armoury-linux-probe device-inventory
  sudo armoury-linux-probe dock probe
  sudo armoury-linux-probe dock fan-set 32_HEX_DIGITS [--apply --allow-no-readback]
  sudo armoury-linux-probe dock fan-disable [--apply --allow-no-readback]
  sudo armoury-linux-probe dock led on|off [--apply --allow-no-readback]
  sudo armoury-linux-probe hotkeys probe
  armoury-linux-probe hotkeys set KEY FUNCTION [--apply --allow-no-readback]
  armoury-linux-probe hotkeys bulk FUNCTION:KEY,... [--apply --allow-no-readback]
  armoury-linux-probe scenario
  armoury-linux-probe smbios
  sudo armoury-linux-probe full-probe
  sudo armoury-linux-probe aura-probe
  sudo armoury-linux-probe aura-set MODE [OPTIONS] [--apply]
  armoury-linux-probe kbd-brightness [VALUE] [--apply]
  armoury-linux-probe display-brightness [VALUE] [--apply]
  armoury-linux-probe profile [quiet|balanced|performance] [--apply]
      aliases: silent=quiet, standard=balanced, turbo=performance
  armoury-linux-probe fan show [cpu|gpu|mid]
  armoury-linux-probe fan set FAN T1:P1%,...,T8:P8% [--keep-mode] [--apply]
  armoury-linux-probe fan set FAN RAW_POINTS --keep-mode --raw-snapshot --apply
  armoury-linux-probe fan automatic FAN|all [--apply]
  armoury-linux-probe fan defaults FAN|all [--apply]
  armoury-linux-probe gpu-mode show
  armoury-linux-probe gpu-mode optimized
  armoury-linux-probe gpu-mode set integrated|hybrid|ultimate [--apply --allow-disruptive]
  armoury-linux-probe panel show
  armoury-linux-probe panel overdrive on|off [--apply]
  armoury-linux-probe panel mini-led VALUE [--apply]
  armoury-linux-probe panel hd-mode VALUE [--apply]
  armoury-linux-probe panel auto-brightness on|off [--apply]
  armoury-linux-probe power show [FIELD]
  armoury-linux-probe power set FIELD VALUE [--apply]
  armoury-linux-probe power reset FIELD [--apply]
  armoury-linux-probe firmware-set ATTRIBUTE VALUE [--apply] [--allow-disruptive]

AURA OPTIONS
  --color RRGGBB       Primary colour (default FF0000)
  --color2 RRGGBB      Secondary Breathe colour
  --speed low|medium|high
  --direction right|left|up|down
  --apply              Perform writes; without it only print the reports

MODES
  static, breathe, color-cycle, rainbow, star, rain, reactive,
  laser, ripple, strobing, comet, flash-dash

SAFETY
  snapshot and aura-probe do not send setting commands. aura-probe performs
  only the ASUS feature-report handshake and 0x05/0x9E queries. Setters are
  dry-run unless --apply is present. Reboot/GPU-topology attributes require
  --allow-disruptive in addition to --apply."
    );
}

fn full_probe() -> Result<()> {
    probe::snapshot()?;
    inventory::print_inventory()?;
    dock::run(&["probe".into()])?;
    hotkeys::run(&["probe".into()])?;
    scenario::show()?;
    smbios::print_smbios()?;
    firmware::print_firmware_map()?;
    aura::print_live_probe()?;
    Ok(())
}
