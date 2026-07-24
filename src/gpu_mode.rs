use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::Result;
use crate::output::{item, row, section};
use crate::sysfs::{read_trim, write_value_checked};

const ROOT: &str = "/sys/class/firmware-attributes/asus-armoury/attributes";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Integrated,
    Hybrid,
    Ultimate,
}

impl Mode {
    fn parse(value: &str) -> Result<Self> {
        match value.to_ascii_lowercase().as_str() {
            "integrated" | "eco" => Ok(Self::Integrated),
            "hybrid" | "standard" | "optimus" => Ok(Self::Hybrid),
            "ultimate" | "discrete" | "dgpu" => Ok(Self::Ultimate),
            _ => Err(format!(
                "unknown GPU mode {value:?}; expected integrated, hybrid, or ultimate"
            )
            .into()),
        }
    }

    fn values(self) -> (i64, i64) {
        match self {
            Self::Integrated => (1, 1),
            Self::Hybrid => (0, 1),
            Self::Ultimate => (0, 0),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Integrated => "Integrated / Eco",
            Self::Hybrid => "Hybrid / Standard / Optimus",
            Self::Ultimate => "Ultimate / discrete MUX",
        }
    }
}

pub fn run(args: &[String]) -> Result<()> {
    match args.first().map(String::as_str) {
        None | Some("show") => show(),
        Some("optimized") | Some("auto") => optimized(args),
        Some("set") => apply_command(args),
        Some(other) if Mode::parse(other).is_ok() => apply_shortcut(args),
        Some(other) => {
            Err(format!("unknown gpu-mode command {other:?}; use show or set MODE").into())
        }
    }
}

fn show() -> Result<()> {
    section("GPU topology controls");

    let dgpu = attribute("dgpu_disable");
    let mux = attribute("gpu_mux_mode");
    let egpu = attribute("egpu_enable");
    let connected = attribute("egpu_connected");
    row("dgpu_disable", describe(&dgpu));
    row("gpu_mux_mode", describe(&mux));
    row("egpu_enable", describe(&egpu));
    row("egpu_connected", describe(&connected));

    match (read(&dgpu), read(&mux)) {
        (Some(dgpu), Some(mux)) => row("Resolved mode", resolve(dgpu, mux)),
        _ => item("a complete Integrated/Hybrid/Ultimate composition is not exported"),
    }
    if let Some(pending) = read_trim(Path::new(ROOT).join("pending_reboot")) {
        row("pending_reboot", pending);
    }
    Ok(())
}

fn optimized(args: &[String]) -> Result<()> {
    section("Armoury Optimized/Auto decision inputs");
    let ac_online = ac_online();
    let external_displays = external_displays();
    let nvidia_clients = nvidia_clients();
    row(
        "AC adapter",
        ac_online.map_or(String::from("unknown"), |online| {
            if online {
                "online".into()
            } else {
                "battery".into()
            }
        }),
    );
    row(
        "External displays",
        if external_displays.is_empty() {
            "none reported by DRM".into()
        } else {
            external_displays.join(", ")
        },
    );
    row(
        "NVIDIA clients",
        nvidia_clients.unwrap_or_else(|| "not available from /proc/driver/nvidia/clients".into()),
    );
    let target = if ac_online == Some(true) || !external_displays.is_empty() {
        "Hybrid (a confirmed blocker is present)"
    } else {
        "Unresolved until active-GPU-process and VBIOS blockers are known"
    };
    row("Safe decision", target);
    if args.iter().any(|arg| arg == "--apply") {
        return Err(
            "automatic Optimized switching is blocked: the portable DDS/SAG, process-blocker and VBIOS lifecycle is incomplete"
                .into(),
        );
    }
    Ok(())
}

fn ac_online() -> Option<bool> {
    let mut found = false;
    let mut online = false;
    for supply in crate::sysfs::sorted_dirs("/sys/class/power_supply") {
        let Some(kind) = read_trim(supply.join("type")) else {
            continue;
        };
        if matches!(kind.as_str(), "Mains" | "USB" | "USB_C") {
            found = true;
            online |= read_trim(supply.join("online")).as_deref() == Some("1");
        }
    }
    found.then_some(online)
}

fn external_displays() -> Vec<String> {
    let mut displays = Vec::new();
    for connector in crate::sysfs::sorted_entries("/sys/class/drm") {
        let Some(name) = connector.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !name.contains('-')
            || name.contains("-eDP-")
            || name.contains("-LVDS-")
            || name.contains("-DSI-")
        {
            continue;
        }
        if read_trim(connector.join("status")).as_deref() == Some("connected") {
            displays.push(name.to_owned());
        }
    }
    displays
}

fn nvidia_clients() -> Option<String> {
    let text = std::fs::read_to_string("/proc/driver/nvidia/clients").ok()?;
    let clients = text
        .lines()
        .filter(|line| !line.trim().is_empty() && !line.trim_start().starts_with("Client"))
        .collect::<Vec<_>>();
    Some(if clients.is_empty() {
        "none".into()
    } else {
        format!("{} entries (raw kernel list)", clients.len())
    })
}

fn apply_shortcut(args: &[String]) -> Result<()> {
    let mut expanded = vec!["set".to_owned(), args[0].clone()];
    expanded.extend_from_slice(&args[1..]);
    apply_command(&expanded)
}

fn apply_command(args: &[String]) -> Result<()> {
    if args.len() < 2 {
        return Err(
            "usage: gpu-mode set integrated|hybrid|ultimate [--apply --allow-disruptive]".into(),
        );
    }
    let requested = Mode::parse(&args[1])?;
    let apply = args.iter().any(|arg| arg == "--apply");
    let allow = args.iter().any(|arg| arg == "--allow-disruptive");
    let (dgpu_value, mux_value) = requested.values();
    let dgpu = attribute("dgpu_disable");
    let mux = attribute("gpu_mux_mode");

    section("GPU mode transaction");
    row("Requested", requested.name());
    row(
        "Plan",
        format!("dgpu_disable={dgpu_value}, then gpu_mux_mode={mux_value}"),
    );
    row("Mode", if apply { "APPLY" } else { "DRY RUN" });
    row("Lifecycle", "GPU topology change; reboot may be required");

    let old_dgpu = read(&dgpu);
    let old_mux = read(&mux);
    if old_dgpu.is_none() && requested == Mode::Integrated {
        return Err("Integrated mode is unavailable: dgpu_disable is not exported".into());
    }
    if old_mux.is_none() && requested == Mode::Ultimate {
        return Err("Ultimate mode is unavailable: gpu_mux_mode is not exported".into());
    }
    if !apply {
        row(
            "Apply with",
            "append --apply --allow-disruptive after saving work; this probe will not test it automatically",
        );
        return Ok(());
    }
    if !allow {
        return Err("GPU mode changes require --allow-disruptive in addition to --apply".into());
    }

    let timeout = Duration::from_secs(3);
    let result = (|| -> Result<()> {
        if old_dgpu.is_some() {
            validate_choice(&dgpu, dgpu_value)?;
            write_value_checked(&dgpu, &dgpu_value.to_string(), timeout)?;
        }
        if old_mux.is_some() {
            validate_choice(&mux, mux_value)?;
            write_value_checked(&mux, &mux_value.to_string(), timeout)?;
        }
        Ok(())
    })();

    if let Err(error) = result {
        let rollback = rollback(&dgpu, old_dgpu, &mux, old_mux, timeout);
        return match rollback {
            Ok(()) => {
                Err(format!("GPU mode write failed; original values restored: {error}").into())
            }
            Err(rollback_error) => Err(format!(
                "GPU mode write failed: {error}; rollback also failed: {rollback_error}"
            )
            .into()),
        };
    }

    row("dgpu_disable readback", read(&dgpu).unwrap_or(-1));
    row("gpu_mux_mode readback", read(&mux).unwrap_or(-1));
    if let Some(pending) = read_trim(Path::new(ROOT).join("pending_reboot")) {
        row("pending_reboot", pending);
    }
    Ok(())
}

fn rollback(
    dgpu: &Path,
    old_dgpu: Option<i64>,
    mux: &Path,
    old_mux: Option<i64>,
    timeout: Duration,
) -> Result<()> {
    if let Some(value) = old_dgpu {
        write_value_checked(dgpu, &value.to_string(), timeout)?;
    }
    if let Some(value) = old_mux {
        write_value_checked(mux, &value.to_string(), timeout)?;
    }
    Ok(())
}

fn resolve(dgpu: i64, mux: i64) -> &'static str {
    if mux == 0 {
        Mode::Ultimate.name()
    } else if dgpu == 1 {
        Mode::Integrated.name()
    } else {
        Mode::Hybrid.name()
    }
}

fn attribute(name: &str) -> PathBuf {
    Path::new(ROOT).join(name).join("current_value")
}

fn read(path: &Path) -> Option<i64> {
    read_trim(path)?.parse().ok()
}

fn describe(path: &Path) -> String {
    let Some(value) = read(path) else {
        return "not exported".into();
    };
    let possible = path
        .parent()
        .and_then(|dir| read_trim(dir.join("possible_values")))
        .unwrap_or_else(|| "?".into());
    format!("current={value}, possible={possible}")
}

fn validate_choice(path: &Path, value: i64) -> Result<()> {
    let possible = path
        .parent()
        .and_then(|dir| read_trim(dir.join("possible_values")))
        .ok_or_else(|| format!("{} has no kernel-provided possible_values", path.display()))?;
    if possible
        .split(|character: char| character == ';' || character.is_whitespace())
        .filter(|item| !item.is_empty())
        .any(|item| item.parse::<i64>().ok() == Some(value))
    {
        Ok(())
    } else {
        Err(format!(
            "value {value} is not allowed by {}: {possible}",
            path.display()
        )
        .into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_armoury_gpu_modes_to_two_firmware_attributes() {
        assert_eq!(Mode::Integrated.values(), (1, 1));
        assert_eq!(Mode::Hybrid.values(), (0, 1));
        assert_eq!(Mode::Ultimate.values(), (0, 0));
    }

    #[test]
    fn resolves_mux_before_dgpu_disable() {
        assert_eq!(resolve(1, 0), "Ultimate / discrete MUX");
        assert_eq!(resolve(1, 1), "Integrated / Eco");
        assert_eq!(resolve(0, 1), "Hybrid / Standard / Optimus");
    }
}
