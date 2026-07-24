use std::path::Path;

use crate::Result;
use crate::controls;
use crate::output::{item, row, section};
use crate::sysfs::read_trim;

const ROOT: &str = "/sys/class/firmware-attributes/asus-armoury/attributes";

const DISPLAY_ATTRIBUTES: &[(&str, &str)] = &[
    ("panel_overdrive", "Panel overdrive"),
    ("mini_led_mode", "Mini-LED mode"),
    ("panel_hd_mode", "Panel high-definition mode"),
    ("screen_auto_brightness", "Screen auto brightness"),
    ("screenpad_brightness", "ScreenPad brightness"),
];

pub fn run(args: &[String]) -> Result<()> {
    match args.first().map(String::as_str) {
        None | Some("show") => show(),
        Some("overdrive") => set_binary("panel_overdrive", args),
        Some("mini-led") => set_value("mini_led_mode", args),
        Some("hd-mode") => set_value("panel_hd_mode", args),
        Some("auto-brightness") => set_binary("screen_auto_brightness", args),
        Some("set") => set_explicit(args),
        Some(other) => Err(format!(
            "unknown panel command {other:?}; use show, overdrive, mini-led, hd-mode, auto-brightness, or set"
        )
        .into()),
    }
}

fn show() -> Result<()> {
    section("Display firmware controls");
    let mut found = false;
    for (name, label) in DISPLAY_ATTRIBUTES {
        let dir = Path::new(ROOT).join(name);
        if !dir.is_dir() {
            continue;
        }
        found = true;
        let current = read_trim(dir.join("current_value")).unwrap_or_else(|| "?".into());
        let possible = read_trim(dir.join("possible_values"));
        let range = match (
            read_trim(dir.join("min_value")),
            read_trim(dir.join("max_value")),
        ) {
            (Some(min), Some(max)) => format!("{min}..{max}"),
            _ => possible.unwrap_or_else(|| "not exported".into()),
        };
        row(name, format!("{label}: current={current}, choices={range}"));
    }
    if !found {
        item("no ASUS display firmware attribute is exported");
    }
    Ok(())
}

fn set_binary(attribute: &str, args: &[String]) -> Result<()> {
    if args.len() < 2 {
        return Err("usage: panel overdrive on|off [--apply]".into());
    }
    let value = match args[1].to_ascii_lowercase().as_str() {
        "on" | "enable" | "enabled" | "1" => "1",
        "off" | "disable" | "disabled" | "0" => "0",
        other => return Err(format!("invalid binary state {other:?}").into()),
    };
    forward(attribute, value, args)
}

fn set_value(attribute: &str, args: &[String]) -> Result<()> {
    let value = args.get(1).ok_or("display setting requires a value")?;
    forward(attribute, value, args)
}

fn set_explicit(args: &[String]) -> Result<()> {
    let attribute = args
        .get(1)
        .ok_or("usage: panel set ATTRIBUTE VALUE [--apply]")?;
    if !DISPLAY_ATTRIBUTES
        .iter()
        .any(|(candidate, _)| candidate == attribute)
    {
        return Err(format!("{attribute:?} is not a known display attribute").into());
    }
    let value = args
        .get(2)
        .ok_or("usage: panel set ATTRIBUTE VALUE [--apply]")?;
    forward(attribute, value, args)
}

fn forward(attribute: &str, value: &str, args: &[String]) -> Result<()> {
    let mut forwarded = vec![attribute.to_owned(), value.to_owned()];
    if args.iter().any(|arg| arg == "--apply") {
        forwarded.push("--apply".into());
    }
    controls::firmware_attribute(&forwarded)
}
