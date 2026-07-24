
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TufEffectCommand {
    pub device_id: u32,
    pub command1: u32,
    pub command2: u32,
}

// TUF Aura WMI protocol (reconstructed, not tested)

pub fn effect_command(
    one_zone_red: bool,
    internal_mode: u8,
    low_argument: u8,
    speed: u8,
    rgb: [u8; 3],
) -> TufEffectCommand {
    let firmware_mode = match internal_mode {
        2 => 10,
        3 => 2,
        other => other,
    };
    let command1 = (rgb[1] as u32) << 24
        | (rgb[0] as u32) << 16
        | (firmware_mode as u32) << 8
        | low_argument as u32;
    let speed_byte = if matches!(firmware_mode, 1 | 2) {
        match speed {
            1 => 0xf5,
            2 => 0xeb,
            3 => 0xe1,
            _ => 0,
        }
    } else {
        0
    };
    TufEffectCommand {
        device_id: if one_zone_red {
            0x0010_005a
        } else {
            0x0010_0056
        },
        command1,
        command2: (speed_byte as u32) << 8 | rgb[2] as u32,
    }
}

pub fn general_setting(arg1: u8, arg2: u8) -> (u32, u32) {
    (0x0010_0057, (arg1 as u32) << 16 | (arg2 as u32) << 8 | 0xbd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effect_encoder_keeps_channel_and_argument_order() {
        let command = effect_command(false, 3, 0x44, 2, [0x11, 0x22, 0x33]);
        assert_eq!(command.device_id, 0x0010_0056);
        assert_eq!(command.command1, 0x2211_0244);
        assert_eq!(command.command2, 0xeb33);
    }

    #[test]
    fn strobing_remap_has_no_speed_byte() {
        let command = effect_command(true, 2, 0, 1, [1, 2, 3]);
        assert_eq!(command.device_id, 0x0010_005a);
        assert_eq!(command.command1, 0x0201_0a00);
        assert_eq!(command.command2, 3);
    }

    #[test]
    fn general_setting_has_bd_selector() {
        assert_eq!(general_setting(0x12, 0x34), (0x0010_0057, 0x0012_34bd));
    }
}
