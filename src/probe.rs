use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use crate::Result;
use crate::aura;
use crate::output::{item, row, section};
use crate::sysfs::{basename, read_i64, read_trim, sorted_dirs, sorted_entries};

pub fn snapshot() -> Result<()> {
    println!("ASUS Linux hardware snapshot");
    identity();
    cpu();
    platform_profile();
    firmware_attributes();
    fans();
    lighting_and_displays();
    gpus();
    inputs();
    aura_descriptors()?;
    Ok(())
}

fn identity() {
    section("Identity / SMBIOS");
    for (label, name) in [
        ("System vendor", "sys_vendor"),
        ("Product", "product_name"),
        ("Product version", "product_version"),
        ("Product SKU", "product_sku"),
        ("Board", "board_name"),
        ("BIOS", "bios_version"),
        ("BIOS date", "bios_date"),
    ] {
        row(
            label,
            read_trim(format!("/sys/class/dmi/id/{name}")).unwrap_or("-".into()),
        );
    }
    row(
        "Kernel",
        read_trim("/proc/sys/kernel/osrelease").unwrap_or("-".into()),
    );
}

fn cpu() {
    section("CPU / active topology");
    let model = fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|text| {
            text.lines()
                .find_map(|line| line.strip_prefix("model name\t: ").map(str::to_owned))
        })
        .unwrap_or_else(|| "-".into());
    row("Model", model);

    let mut logical = 0usize;
    let mut online = 0usize;
    let mut packages = BTreeSet::new();
    let mut physical_cores = BTreeSet::new();
    let mut core_types: BTreeMap<i64, usize> = BTreeMap::new();

    for cpu in sorted_dirs("/sys/devices/system/cpu") {
        let name = basename(&cpu);
        if !name.starts_with("cpu") || !name[3..].chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        logical += 1;
        if read_i64(cpu.join("online")).unwrap_or(1) == 1 {
            online += 1;
        }
        let package = read_i64(cpu.join("topology/physical_package_id")).unwrap_or(-1);
        let core = read_i64(cpu.join("topology/core_id")).unwrap_or(-1);
        packages.insert(package);
        physical_cores.insert((package, core));
        if let Some(kind) = read_i64(cpu.join("topology/core_type")) {
            *core_types.entry(kind).or_default() += 1;
        }
    }

    row(
        "Logical CPUs",
        format!("{online} online / {logical} present"),
    );
    row("Physical core IDs", physical_cores.len());
    row("CPU packages", packages.len());
    if core_types.is_empty() {
        row("Hybrid core types", "not exported by this kernel/CPU");
    } else {
        // Linux x86 core_type: 1=Atom/E-core, 2=Core/P-core.
        let text = core_types
            .iter()
            .map(|(kind, count)| match kind {
                1 => format!("E/Atom logical={count}"),
                2 => format!("P/Core logical={count}"),
                _ => format!("type {kind} logical={count}"),
            })
            .collect::<Vec<_>>()
            .join(", ");
        row("Hybrid core types", text);
    }
}

fn platform_profile() {
    section("Platform performance profile");
    row(
        "Current",
        read_trim("/sys/firmware/acpi/platform_profile").unwrap_or("not exported".into()),
    );
    row(
        "Choices",
        read_trim("/sys/firmware/acpi/platform_profile_choices").unwrap_or("not exported".into()),
    );
}

fn firmware_attributes() {
    section("ASUS firmware attributes");
    let root = Path::new("/sys/class/firmware-attributes/asus-armoury/attributes");
    let pending = read_trim(root.join("pending_reboot"));
    row("pending_reboot", pending.unwrap_or("not exported".into()));

    let dirs = sorted_dirs(root);
    if dirs.is_empty() {
        item("asus-armoury firmware-attributes class is not available");
        return;
    }
    for dir in dirs {
        let name = basename(&dir);
        let current = read_trim(dir.join("current_value")).unwrap_or("?".into());
        let kind = read_trim(dir.join("type")).unwrap_or("?".into());
        let range = match (
            read_trim(dir.join("min_value")),
            read_trim(dir.join("max_value")),
            read_trim(dir.join("scalar_increment")),
            read_trim(dir.join("possible_values")),
        ) {
            (_, _, _, Some(values)) => format!("values={}", values.replace('\n', " ")),
            (Some(min), Some(max), step, _) => {
                format!("range={min}..{max} step={}", step.unwrap_or("?".into()))
            }
            _ => "range=?".into(),
        };
        row(&name, format!("current={current} type={kind} {range}"));
    }
}

fn fans() {
    section("Fans / temperatures / curves");
    let mut found = false;
    for hwmon in sorted_dirs("/sys/class/hwmon") {
        let name = read_trim(hwmon.join("name")).unwrap_or_default();
        if !matches!(name.as_str(), "asus" | "asus_custom_fan_curve" | "coretemp") {
            continue;
        }
        found = true;
        row("hwmon", format!("{} ({name})", hwmon.display()));
        for entry in sorted_entries(&hwmon) {
            let file = basename(&entry);
            let interesting = (file.starts_with("fan") && file.ends_with("_input"))
                || (file.starts_with("temp") && file.ends_with("_input"))
                || (file.starts_with("pwm") && file.ends_with("_enable"));
            if interesting && let Some(value) = read_trim(&entry) {
                row(&file, value);
            }
        }

        if name == "asus_custom_fan_curve" {
            for channel in 1..=3 {
                let mut points = Vec::new();
                for point in 1..=8 {
                    let temp = read_i64(hwmon.join(format!("pwm{channel}_auto_point{point}_temp")));
                    let pwm = read_i64(hwmon.join(format!("pwm{channel}_auto_point{point}_pwm")));
                    if let (Some(temp), Some(pwm)) = (temp, pwm) {
                        // ASUS custom curves expose whole degrees on current
                        // kernels; tolerate millidegrees from other hwmon ABIs.
                        let degrees = if temp.abs() >= 1000 {
                            temp / 1000
                        } else {
                            temp
                        };
                        points.push(format!("{degrees}C:{}%({pwm})", pwm * 100 / 255));
                    }
                }
                if !points.is_empty() {
                    row(&format!("curve pwm{channel}"), points.join(" "));
                }
            }
        }
    }
    if !found {
        item("no ASUS/coretemp hwmon providers found");
    }
}

fn lighting_and_displays() {
    section("Lighting / display");
    let kbd = Path::new("/sys/class/leds/asus::kbd_backlight");
    if kbd.exists() {
        row(
            "Keyboard brightness",
            format!(
                "{} / {}",
                read_trim(kbd.join("brightness")).unwrap_or("?".into()),
                read_trim(kbd.join("max_brightness")).unwrap_or("?".into())
            ),
        );
    } else {
        row("Keyboard brightness", "not exported");
    }

    for backlight in sorted_dirs("/sys/class/backlight") {
        row(
            &format!("Backlight {}", basename(&backlight)),
            format!(
                "{} / {} (actual {})",
                read_trim(backlight.join("brightness")).unwrap_or("?".into()),
                read_trim(backlight.join("max_brightness")).unwrap_or("?".into()),
                read_trim(backlight.join("actual_brightness")).unwrap_or("?".into())
            ),
        );
    }

    for connector in sorted_entries("/sys/class/drm") {
        let name = basename(&connector);
        if !name.contains('-') {
            continue;
        }
        if read_trim(connector.join("status")).as_deref() == Some("connected") {
            let modes = read_trim(connector.join("modes"))
                .unwrap_or_default()
                .replace('\n', ", ");
            row(&name, format!("connected; modes={modes}"));
        }
    }
}

fn gpus() {
    section("GPU / DRM");
    let mut found = false;
    for card in sorted_entries("/sys/class/drm") {
        let name = basename(&card);
        let suffix = name.strip_prefix("card").unwrap_or("");
        if suffix.is_empty() || !suffix.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        found = true;
        let device = card.join("device");
        let vendor = read_trim(device.join("vendor")).unwrap_or("?".into());
        let product = read_trim(device.join("device")).unwrap_or("?".into());
        let driver = fs::read_link(device.join("driver"))
            .ok()
            .and_then(|path| path.file_name().map(|v| v.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "?".into());
        row(
            &name,
            format!("vendor={vendor} device={product} driver={driver}"),
        );
    }
    if !found {
        item("no DRM cards found");
    }
}

fn inputs() {
    section("ASUS-related input devices");
    let mut names = BTreeSet::new();
    for input in sorted_dirs("/sys/class/input") {
        if let Some(name) = read_trim(input.join("device/name")) {
            let lower = name.to_ascii_lowercase();
            if ["asus", "rog", "keyboard", "hotkey", "touchpad"]
                .iter()
                .any(|needle| lower.contains(needle))
            {
                names.insert(name);
            }
        }
    }
    if names.is_empty() {
        item("none found");
    } else {
        names.into_iter().for_each(item);
    }
}

fn aura_descriptors() -> Result<()> {
    section("Aura HID candidates (descriptor-only)");
    let endpoints = aura::discover_endpoints()?;
    if endpoints.is_empty() {
        item("no ASUS HID endpoint advertises Feature Report ID 0x5D");
        return Ok(());
    }
    for endpoint in endpoints {
        row(
            &endpoint.devnode.display().to_string(),
            format!(
                "VID:PID={:04X}:{:04X} interface={} feature={} output={} input={} parent={}",
                endpoint.vendor,
                endpoint.product,
                endpoint.interface.as_deref().unwrap_or("?"),
                endpoint.feature_len,
                endpoint.output_len.map_or("-".into(), |v| v.to_string()),
                endpoint.input_len.map_or("-".into(), |v| v.to_string()),
                endpoint.physical_parent
            ),
        );
    }
    row(
        "Live firmware query",
        "run `sudo armoury-linux-probe aura-probe`",
    );
    Ok(())
}
