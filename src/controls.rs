use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::Result;
use crate::output::{row, section};
use crate::sysfs::{basename, read_i64, read_trim, sorted_dirs, write_value_checked};

fn flags_and_values(args: &[String]) -> (bool, bool, Vec<&str>) {
    let apply = args.iter().any(|arg| arg == "--apply");
    let allow_disruptive = args.iter().any(|arg| arg == "--allow-disruptive");
    let values = args
        .iter()
        .map(String::as_str)
        .filter(|arg| !arg.starts_with("--"))
        .collect();
    (apply, allow_disruptive, values)
}

pub fn keyboard_brightness(args: &[String]) -> Result<()> {
    let path = Path::new("/sys/class/leds/asus::kbd_backlight");
    set_bounded_sysfs(
        "Keyboard backlight",
        path.join("brightness"),
        path.join("max_brightness"),
        args,
    )
}

pub fn display_brightness(args: &[String]) -> Result<()> {
    let backlights = sorted_dirs("/sys/class/backlight");
    let path = backlights
        .first()
        .ok_or("no backlight provider found in /sys/class/backlight")?;
    set_bounded_sysfs(
        &format!("Display backlight ({})", basename(path)),
        path.join("brightness"),
        path.join("max_brightness"),
        args,
    )
}

fn set_bounded_sysfs(
    title: &str,
    value_path: PathBuf,
    max_path: PathBuf,
    args: &[String],
) -> Result<()> {
    section(title);
    let current = read_i64(&value_path).ok_or("current brightness is unavailable")?;
    let max = read_i64(&max_path).ok_or("maximum brightness is unavailable")?;
    row("Current", format!("{current} / {max}"));

    let (apply, _, values) = flags_and_values(args);
    let Some(requested) = values.first().copied() else {
        return Ok(());
    };
    let requested: i64 = requested.parse()?;
    if !(0..=max).contains(&requested) {
        return Err(format!("brightness must be in 0..={max}").into());
    }
    row("Requested", requested);
    row("Mode", if apply { "APPLY" } else { "DRY RUN" });

    if apply {
        // LED/backlight class is the preferred Linux setter. It lets the
        // kernel serialize the matching ASUS WMI/HCONTROL operation.
        let after =
            write_value_checked(&value_path, &requested.to_string(), Duration::from_secs(2))?;
        row("Readback", after);
    } else {
        row(
            "Apply with",
            "append --apply (normally requires root/udev permission)",
        );
    }
    Ok(())
}

pub fn platform_profile(args: &[String]) -> Result<()> {
    section("Platform profile");
    let current_path = Path::new("/sys/firmware/acpi/platform_profile");
    let choices_path = Path::new("/sys/firmware/acpi/platform_profile_choices");
    let current = read_trim(current_path).ok_or("platform_profile is unavailable")?;
    let choices = read_trim(choices_path).ok_or("platform_profile_choices is unavailable")?;
    row("Current", &current);
    row("Choices", &choices);

    let (apply, _, values) = flags_and_values(args);
    let Some(requested) = values.first().copied() else {
        return Ok(());
    };
    let requested = match requested.to_ascii_lowercase().as_str() {
        "silent" => "quiet",
        "standard" => "balanced",
        "turbo" => "performance",
        _ => requested,
    };
    if !choices.split_whitespace().any(|choice| choice == requested) {
        return Err(format!("profile {requested:?} is not in: {choices}").into());
    }
    row("Requested", requested);
    row("Mode", if apply { "APPLY" } else { "DRY RUN" });
    if apply {
        // platform_profile write path was verified on hardware.
        let after = write_value_checked(current_path, requested, Duration::from_secs(2))?;
        row("Readback", &after);
    }
    Ok(())
}

pub fn firmware_attribute(args: &[String]) -> Result<()> {
    section("ASUS firmware attribute setter");
    let (apply, allow_disruptive, values) = flags_and_values(args);
    if values.len() < 2 {
        return Err("usage: firmware-set ATTRIBUTE VALUE [--apply] [--allow-disruptive]".into());
    }
    let name = values[0];
    let requested = values[1];
    let root = Path::new("/sys/class/firmware-attributes/asus-armoury/attributes");
    let dir = root.join(name);
    if !dir.is_dir() {
        return Err(format!("firmware attribute {name:?} is not exported").into());
    }
    let current_path = dir.join("current_value");
    if !current_path.exists() {
        return Err(format!("firmware attribute {name:?} is read-only").into());
    }
    let writable_bits = std::fs::metadata(&current_path)?.permissions().mode() & 0o222;
    if writable_bits == 0 || matches!(name, "egpu_connected") {
        return Err(format!("firmware attribute {name:?} is status-only").into());
    }
    validate_firmware_value(&dir, requested)?;

    let disruptive = is_disruptive(name);
    row("Attribute", name);
    row("Current", read_trim(&current_path).unwrap_or("?".into()));
    row("Requested", requested);
    row(
        "Risk",
        if disruptive {
            "DISRUPTIVE / MAY REQUIRE REBOOT"
        } else {
            "runtime"
        },
    );
    row("Mode", if apply { "APPLY" } else { "DRY RUN" });

    if apply && disruptive && !allow_disruptive {
        return Err(format!(
            "{name} is blocked; add --allow-disruptive only after reviewing its lifecycle"
        )
        .into());
    }

    if apply {
        // firmware-attributes is the safe integration boundary for Linux.
        // Do not issue raw DSTS/DEVS here: the kernel validates ranges,
        // serializes access and exposes pending_reboot when applicable.
        let after = write_value_checked(&current_path, requested, Duration::from_secs(2))?;
        row("Readback", &after);
        if let Some(pending) = read_trim(root.join("pending_reboot")) {
            row("pending_reboot", pending);
        }
    }
    Ok(())
}

fn validate_firmware_value(dir: &Path, requested: &str) -> Result<()> {
    if let Some(values) = read_trim(dir.join("possible_values")) {
        let valid = values
            .split(|c: char| c == ';' || c.is_whitespace())
            .filter(|value| !value.is_empty())
            .any(|value| value == requested);
        if !valid {
            return Err(format!("value {requested:?} is not in {values:?}").into());
        }
        return Ok(());
    }

    if let (Some(min), Some(max)) = (
        read_i64(dir.join("min_value")),
        read_i64(dir.join("max_value")),
    ) {
        let value: i64 = requested.parse()?;
        if !(min..=max).contains(&value) {
            return Err(format!("value must be in {min}..={max}").into());
        }
        if let Some(step) = read_i64(dir.join("scalar_increment"))
            && step > 0
            && (value - min) % step != 0
        {
            return Err(format!("value must follow step {step} from minimum {min}").into());
        }
    }
    Ok(())
}

fn is_disruptive(name: &str) -> bool {
    matches!(
        name,
        "gpu_mux_mode"
            | "dgpu_disable"
            | "egpu_enable"
            | "apu_mem"
            | "cores_performance"
            | "cores_efficiency"
    )
}

#[cfg(test)]
mod tests {
    use super::is_disruptive;

    #[test]
    fn blocks_topology_and_reboot_controls() {
        assert!(is_disruptive("gpu_mux_mode"));
        assert!(is_disruptive("cores_performance"));
        assert!(!is_disruptive("panel_overdrive"));
    }
}
