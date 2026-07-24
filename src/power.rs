use std::path::Path;

use crate::Result;
use crate::controls;
use crate::output::{item, row, section};
use crate::sysfs::read_trim;

const ATTR_ROOT: &str = "/sys/class/firmware-attributes/asus-armoury/attributes";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PowerField {
    name: &'static str,
    attribute: &'static str,
    label: &'static str,
}

const FIELDS: &[PowerField] = &[
    PowerField {
        name: "pl1",
        attribute: "ppt_pl1_spl",
        label: "CPU slow package limit / SPL",
    },
    PowerField {
        name: "pl2",
        attribute: "ppt_pl2_sppt",
        label: "CPU fast package limit / sPPT",
    },
    PowerField {
        name: "pl3",
        attribute: "ppt_pl3_fppt",
        label: "CPU fPPT / PL3",
    },
    PowerField {
        name: "fppt",
        attribute: "ppt_fppt",
        label: "CPU fPPT",
    },
    PowerField {
        name: "apu-sppt",
        attribute: "ppt_apu_sppt",
        label: "APU sPPT",
    },
    PowerField {
        name: "platform-sppt",
        attribute: "ppt_platform_sppt",
        label: "Platform sPPT",
    },
    PowerField {
        name: "dynamic-boost",
        attribute: "nv_dynamic_boost",
        label: "NVIDIA Dynamic Boost",
    },
    PowerField {
        name: "gpu-temp",
        attribute: "nv_temp_target",
        label: "NVIDIA thermal target",
    },
    PowerField {
        name: "gpu-tgp",
        attribute: "nv_tgp",
        label: "NVIDIA TGP / Mode 2",
    },
];

pub fn run(args: &[String]) -> Result<()> {
    match args.first().map(String::as_str) {
        None | Some("show") | Some("list") => show(args.get(1).map(String::as_str)),
        Some("set") => set(args),
        Some("reset") => reset(args),
        Some(other) => Err(format!(
            "unknown power command {other:?}; use: power show [FIELD], power set FIELD VALUE [--apply], or power reset FIELD [--apply]"
        )
        .into()),
    }
}

fn show(selected: Option<&str>) -> Result<()> {
    section("Power controls");
    let mut found = false;
    for field in FIELDS {
        if let Some(selected) = selected
            && field.name != selected
            && field.attribute != selected
        {
            continue;
        }
        let dir = Path::new(ATTR_ROOT).join(field.attribute);
        if !dir.is_dir() {
            continue;
        }
        found = true;
        let current = read_trim(dir.join("current_value")).unwrap_or_else(|| "?".into());
        let min = read_trim(dir.join("min_value"));
        let max = read_trim(dir.join("max_value"));
        let step = read_trim(dir.join("scalar_increment"));
        let default = read_trim(dir.join("default_value"));
        let range = match (min, max, step) {
            (Some(min), Some(max), Some(step)) => format!("{min}..{max}, step {step}"),
            _ => "not exported".into(),
        };
        row(
            field.name,
            format!(
                "{}: current={current}, range={range}, default={}",
                field.label,
                default.as_deref().unwrap_or("not exported")
            ),
        );
    }
    if !found {
        item("requested power control is not exported by this kernel/firmware");
    }
    Ok(())
}

fn set(args: &[String]) -> Result<()> {
    if args.len() < 3 {
        return Err("usage: power set FIELD VALUE [--apply]".into());
    }
    let field = resolve(&args[1])?;
    let mut forwarded = vec![field.attribute.to_owned(), args[2].clone()];
    if args.iter().any(|arg| arg == "--apply") {
        forwarded.push("--apply".into());
    }
    controls::firmware_attribute(&forwarded)
}

fn reset(args: &[String]) -> Result<()> {
    if args.len() < 2 {
        return Err("usage: power reset FIELD [--apply]".into());
    }
    let field = resolve(&args[1])?;
    let default_path = Path::new(ATTR_ROOT)
        .join(field.attribute)
        .join("default_value");
    let default = read_trim(&default_path)
        .ok_or_else(|| format!("{} has no kernel-provided default_value", field.attribute))?;
    let mut forwarded = vec![field.attribute.to_owned(), default];
    if args.iter().any(|arg| arg == "--apply") {
        forwarded.push("--apply".into());
    }
    controls::firmware_attribute(&forwarded)
}

fn resolve(name: &str) -> Result<PowerField> {
    FIELDS
        .iter()
        .copied()
        .find(|field| field.name == name || field.attribute == name)
        .ok_or_else(|| format!("unknown power field {name:?}").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_friendly_and_kernel_names() {
        assert_eq!(resolve("pl1").unwrap().attribute, "ppt_pl1_spl");
        assert_eq!(resolve("nv_dynamic_boost").unwrap().name, "dynamic-boost");
        assert!(resolve("vcore").is_err());
    }
}
