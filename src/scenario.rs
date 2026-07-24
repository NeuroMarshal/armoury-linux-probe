use std::path::Path;

use crate::Result;
use crate::output::{row, section};
use crate::sysfs::read_trim;

const ATTR_ROOT: &str = "/sys/class/firmware-attributes/asus-armoury/attributes";

pub fn show() -> Result<()> {
    section("Current Linux restoration snapshot");
    row(
        "platform_profile",
        read_trim("/sys/firmware/acpi/platform_profile").unwrap_or_else(|| "not exported".into()),
    );
    for attribute in [
        "panel_overdrive",
        "gpu_mux_mode",
        "dgpu_disable",
        "egpu_enable",
        "ppt_pl1_spl",
        "ppt_pl2_sppt",
        "nv_dynamic_boost",
        "nv_temp_target",
    ] {
        row(
            attribute,
            read_trim(Path::new(ATTR_ROOT).join(attribute).join("current_value"))
                .unwrap_or_else(|| "not exported".into()),
        );
    }
    row(
        "pending_reboot",
        read_trim(Path::new(ATTR_ROOT).join("pending_reboot"))
            .unwrap_or_else(|| "not exported".into()),
    );
    Ok(())
}

pub fn decode_atk_event(command: u16, status: u8) -> Vec<(&'static str, bool)> {
    let enabled = status == 1;
    [
        (0, "WinKey"),
        (1, "ROGKey"),
        (2, "ESS"),
        (4, "TouchPad"),
        (7, "OverDrive"),
        (9, "TouchScreen"),
    ]
    .into_iter()
    .filter(|(bit, _)| command & (1 << bit) != 0)
    .map(|(_, name)| (name, enabled))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_confirmed_atk_bits_only() {
        assert_eq!(
            decode_atk_event((1 << 0) | (1 << 7), 1),
            [("WinKey", true), ("OverDrive", true)]
        );
        assert!(decode_atk_event(1 << 3, 0).is_empty());
    }
}
