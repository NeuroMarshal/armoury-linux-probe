use std::path::Path;

use crate::Result;
use crate::direct_wmi::{DEVICE as DIRECT_DSTS_DEVICE, DirectDsts};
use crate::output::{row, section};
use crate::sysfs::{basename, read_i64, read_trim, sorted_dirs};

const ATTR_ROOT: &str = "/sys/class/firmware-attributes/asus-armoury/attributes";
const LEGACY_ROOT: &str = "/sys/devices/platform/asus-nb-wmi";
pub const UNSUPPORTED: u32 = 0xffff_fffe;
pub const PRESENCE_BIT: u32 = 0x0001_0000;

#[derive(Clone, Copy)]
enum Decode {
    Raw,
    Bool,
    ChargeMode,
    GpuMux,
    ThermalPolicy,
    Celsius,
}

#[derive(Clone, Copy)]
struct Feature {
    domain: &'static str,
    id: u32,
    name: &'static str,
    attr: Option<&'static str>,
    legacy: Option<&'static str>,
    decode: Decode,
    contract: &'static str,
}

macro_rules! feature {
    ($domain:literal, $id:expr, $name:literal, $attr:expr, $legacy:expr, $decode:ident, $contract:literal) => {
        Feature {
            domain: $domain,
            id: $id,
            name: $name,
            attr: $attr,
            legacy: $legacy,
            decode: Decode::$decode,
            contract: $contract,
        }
    };
}

// This is a protocol table, not a model allowlist. Presence is determined by
// the firmware/kernel response on the running machine.
const FEATURES: &[Feature] = &[
    feature!(
        "Platform",
        0x0013_0021,
        "ASUS product type",
        None,
        None,
        Raw,
        "DSTS low 16 bits"
    ),
    feature!(
        "Platform",
        0x0013_0022,
        "Boot POST sound",
        Some("boot_sound"),
        Some("boot_sound"),
        Bool,
        "DSTS/DEVS"
    ),
    feature!(
        "Input",
        0x0006_0091,
        "ESS switch",
        None,
        None,
        Bool,
        "DSTS/DEVS; caller requires response == 1"
    ),
    feature!(
        "Input",
        0x0005_0036,
        "Touchscreen switch",
        None,
        None,
        Bool,
        "DSTS/DEVS; caller requires response == 1"
    ),
    feature!(
        "Input",
        0x0013_0024,
        "Windows-key switch",
        None,
        None,
        Bool,
        "DSTS/DEVS; caller requires response == 1"
    ),
    feature!(
        "Input",
        0x0006_0077,
        "Pad mode",
        None,
        None,
        Raw,
        "DSTS/DEVS; exact mode enum is consumer-specific"
    ),
    feature!(
        "Platform",
        0x0012_006c,
        "Charging input mode",
        Some("charge_mode"),
        Some("charge_mode"),
        ChargeMode,
        "DSTS read-only"
    ),
    feature!(
        "Platform",
        0x0012_00e2,
        "MCU power save",
        Some("mcu_powersave"),
        None,
        Bool,
        "DSTS/DEVS"
    ),
    feature!(
        "Display",
        0x0005_0019,
        "Panel overdrive",
        Some("panel_overdrive"),
        Some("panel_od"),
        Bool,
        "DSTS/DEVS"
    ),
    feature!(
        "Display",
        0x0005_001c,
        "Panel HD mode",
        Some("panel_hd_mode"),
        None,
        Raw,
        "DSTS/DEVS"
    ),
    feature!(
        "Display",
        0x0005_001e,
        "Mini-LED mode (v1)",
        Some("mini_led_mode"),
        None,
        Raw,
        "DSTS/DEVS"
    ),
    feature!(
        "Display",
        0x0005_002e,
        "Mini-LED mode (v2)",
        Some("mini_led_mode"),
        None,
        Raw,
        "DSTS/DEVS"
    ),
    feature!(
        "Display",
        0x0005_002a,
        "Screen auto brightness",
        Some("screen_auto_brightness"),
        None,
        Bool,
        "DSTS/DEVS"
    ),
    feature!(
        "Display",
        0x0005_0011,
        "Panel backlight",
        None,
        None,
        Raw,
        "DSTS/DEVS; kernel backlight class"
    ),
    feature!(
        "Lighting",
        0x0005_0021,
        "Keyboard brightness",
        None,
        None,
        Raw,
        "DSTS/DEVS; kernel LED class"
    ),
    feature!(
        "Lighting",
        0x0010_0056,
        "TUF RGB effect (RGB branch)",
        None,
        None,
        Raw,
        "two-argument DEVS effect command; no readback"
    ),
    feature!(
        "Lighting",
        0x0010_005a,
        "TUF RGB effect (one-zone-red branch)",
        None,
        None,
        Raw,
        "two-argument DEVS effect command; no readback"
    ),
    feature!(
        "Lighting",
        0x0010_0057,
        "TUF RGB power/state",
        None,
        None,
        Raw,
        "DEVS selectors 0/1"
    ),
    feature!(
        "Lighting",
        0x0010_005c,
        "TUF wireless/WDL status",
        None,
        None,
        Bool,
        "DSTS presence bit plus low status bit"
    ),
    feature!(
        "GPU",
        0x0009_0016,
        "GPU display MUX",
        Some("gpu_mux_mode"),
        Some("gpu_mux_mode"),
        GpuMux,
        "DSTS/DEVS; reboot lifecycle"
    ),
    feature!(
        "GPU",
        0x0009_0017,
        "External GPU dock state",
        None,
        None,
        Raw,
        "DSTS: 0 disconnected, 1 connected"
    ),
    feature!(
        "GPU",
        0x0009_0018,
        "eGPU connected",
        Some("egpu_connected"),
        Some("egpu_connected"),
        Bool,
        "DSTS read-only"
    ),
    feature!(
        "GPU",
        0x0009_0019,
        "eGPU enable",
        Some("egpu_enable"),
        Some("egpu_enable"),
        Raw,
        "DSTS/DEVS; command-specific status"
    ),
    feature!(
        "GPU",
        0x0009_001b,
        "EDP mode",
        None,
        None,
        Bool,
        "DSTS/DEVS 0/1"
    ),
    feature!(
        "GPU",
        0x0009_001c,
        "GPU switch support bits",
        None,
        None,
        Raw,
        "DSTS low bits 0..2; vendor fallback uses bit0"
    ),
    feature!(
        "GPU",
        0x0009_0020,
        "Graphics status / dGPU disable",
        Some("dgpu_disable"),
        Some("dgpu_disable"),
        Bool,
        "DSTS/DEVS"
    ),
    feature!(
        "GPU",
        0x0006_005b,
        "External GPU PCIe generation",
        None,
        None,
        Raw,
        "DSTS/DEVS raw 1..5 = Gen1..Gen5; default write 3 enters reboot lifecycle"
    ),
    feature!(
        "GPU",
        0x0006_00c1,
        "APU reserved memory",
        Some("apu_mem"),
        None,
        Raw,
        "DSTS/DEVS; reboot lifecycle"
    ),
    feature!(
        "GPU",
        0x0012_0098,
        "NVIDIA Mode 2 / TGP",
        Some("nv_tgp"),
        None,
        Raw,
        "DSTS probe; DEVS raw u32"
    ),
    feature!(
        "GPU",
        0x0012_0099,
        "NVIDIA base cTGP",
        Some("nv_base_tgp"),
        None,
        Raw,
        "DSTS read-only"
    ),
    feature!(
        "GPU",
        0x0012_00c0,
        "NVIDIA Dynamic Boost",
        Some("nv_dynamic_boost"),
        Some("nv_dynamic_boost"),
        Raw,
        "DSTS probe; DEVS raw u32"
    ),
    feature!(
        "GPU",
        0x0012_00c2,
        "NVIDIA thermal target",
        Some("nv_temp_target"),
        Some("nv_temp_target"),
        Celsius,
        "DSTS probe; DEVS raw u32"
    ),
    feature!(
        "Performance",
        0x0012_0075,
        "Thermal policy",
        None,
        Some("throttle_thermal_policy"),
        ThermalPolicy,
        "DSTS capability; DEVS policy 0/1/2"
    ),
    feature!(
        "Performance",
        0x0012_00d2,
        "Configured P/E cores",
        None,
        None,
        Raw,
        "DSTS: P bits0..7, E bits8..15; DEVS; reboot"
    ),
    feature!(
        "Performance",
        0x0012_00d3,
        "Maximum P/E cores",
        None,
        None,
        Raw,
        "DSTS: P bits0..7, E bits8..15"
    ),
    feature!(
        "Performance",
        0x0012_007b,
        "BIOS per-core value",
        None,
        Some("cpufv"),
        Raw,
        "indexed DSTS; indexed DEVS"
    ),
    feature!(
        "Performance",
        0x0012_00d1,
        "BIOS per-core maximum",
        None,
        None,
        Raw,
        "indexed DSTS"
    ),
    feature!(
        "Performance",
        0x0012_007d,
        "OC Rule Controller",
        None,
        None,
        Bool,
        "DSTS/DEVS bool"
    ),
    feature!(
        "Performance",
        0x0012_00c3,
        "Firmware maximum-core percent",
        None,
        None,
        Raw,
        "DSTS low 16 bits; Windows policy consumer"
    ),
    feature!(
        "Performance",
        0x0012_0077,
        "VCore offset limits",
        None,
        None,
        Raw,
        "DSTS returns two limit bytes"
    ),
    feature!(
        "Performance",
        0x0012_0076,
        "VCore offset setter",
        None,
        None,
        Raw,
        "DEVS encoded magnitude; ack == 1"
    ),
    feature!(
        "Power limits",
        0x0012_00a0,
        "PPT / Intel PL2",
        Some("ppt_pl2_sppt"),
        Some("ppt_pl2_sppt"),
        Raw,
        "DSTS probe; DEVS raw u32"
    ),
    feature!(
        "Power limits",
        0x0012_00a1,
        "EDC limit",
        None,
        None,
        Raw,
        "DSTS probe; DEVS raw u32; unit unknown"
    ),
    feature!(
        "Power limits",
        0x0012_00a2,
        "TDC limit",
        None,
        None,
        Raw,
        "DSTS probe; DEVS raw u32; unit unknown"
    ),
    feature!(
        "Power limits",
        0x0012_00a3,
        "STAPM / Intel PL1",
        Some("ppt_pl1_spl"),
        Some("ppt_pl1_spl"),
        Raw,
        "DSTS probe; DEVS raw u32"
    ),
    feature!(
        "Power limits",
        0x0012_00b0,
        "APU sPPT",
        Some("ppt_apu_sppt"),
        None,
        Raw,
        "DSTS probe; DEVS raw u32"
    ),
    feature!(
        "Power limits",
        0x0012_00b1,
        "Platform sPPT",
        Some("ppt_platform_sppt"),
        None,
        Raw,
        "DSTS probe; DEVS raw u32"
    ),
    feature!(
        "Power limits",
        0x0012_00c1,
        "fPPT / PL3",
        Some("ppt_pl3_fppt"),
        None,
        Raw,
        "DSTS probe; DEVS raw u32"
    ),
    feature!(
        "Fans",
        0x0011_0013,
        "CPU fan telemetry",
        None,
        None,
        Raw,
        "DSTS low u16 * 100 RPM; caller does not require presence bit"
    ),
    feature!(
        "Fans",
        0x0011_0014,
        "GPU fan telemetry",
        None,
        None,
        Raw,
        "DSTS low u16 * 100 RPM; caller does not require presence bit"
    ),
    feature!(
        "Fans",
        0x0011_0031,
        "System fan telemetry",
        None,
        None,
        Raw,
        "DSTS presence bit; low u16 * 100 RPM"
    ),
    feature!(
        "Telemetry",
        0x0012_0094,
        "CPU temperature",
        None,
        None,
        Celsius,
        "DSTS presence bit; low signed16 used directly"
    ),
    feature!(
        "Telemetry",
        0x0012_0079,
        "CPU voltage raw",
        None,
        None,
        Raw,
        "DSTS presence bit; low u16, physical unit not proven"
    ),
    feature!(
        "Telemetry",
        0x0012_0093,
        "GPU TGP raw",
        None,
        None,
        Raw,
        "DSTS low u16 consumed directly; physical unit not proven by caller"
    ),
    feature!(
        "Fans",
        0x0011_0018,
        "Fan boost mode",
        None,
        Some("fan_boost_mode"),
        Raw,
        "DSTS/DEVS legacy policy"
    ),
    feature!(
        "Fans",
        0x0011_0022,
        "CPU fan range",
        None,
        None,
        Raw,
        "DSTS low byte; DEVS packed min/max"
    ),
    feature!(
        "Fans",
        0x0011_0023,
        "GPU fan range",
        None,
        None,
        Raw,
        "DSTS low byte; DEVS packed min/max"
    ),
    feature!(
        "Fans",
        0x0011_0024,
        "CPU fan curve",
        None,
        None,
        Raw,
        "16-byte curve: 8 temperatures + 8 duties"
    ),
    feature!(
        "Fans",
        0x0011_0025,
        "GPU fan curve",
        None,
        None,
        Raw,
        "16-byte curve: 8 temperatures + 8 duties"
    ),
    feature!(
        "Fans",
        0x0011_0032,
        "System fan curve",
        None,
        None,
        Raw,
        "16-byte curve: 8 temperatures + 8 duties"
    ),
    feature!(
        "Fans",
        0x0011_0026,
        "CPU curve lower limits",
        None,
        None,
        Raw,
        "DSTS multi-dword response"
    ),
    feature!(
        "Fans",
        0x0011_0027,
        "GPU curve lower limits",
        None,
        None,
        Raw,
        "DSTS multi-dword response"
    ),
    feature!(
        "Fans",
        0x0011_0033,
        "System curve lower limits",
        None,
        None,
        Raw,
        "DSTS multi-dword response"
    ),
    feature!(
        "Whisper",
        0x0012_007a,
        "BIOS Whisper enable",
        None,
        None,
        Bool,
        "DSTS/DEVS; ack == 1"
    ),
    feature!(
        "Whisper",
        0x0009_0022,
        "Dynamic Whisper enable",
        None,
        None,
        Bool,
        "DSTS/DEVS; ack == 1"
    ),
    feature!(
        "Whisper",
        0x0009_0023,
        "Dynamic Whisper status",
        None,
        None,
        Raw,
        "DSTS/DEVS; ack == 1"
    ),
];

pub fn print_firmware_map() -> Result<()> {
    section("Armoury firmware map (direct Linux sources)");
    row(
        "WMI management GUID",
        "97845ED0-4E6D-11DE-8A39-0800200C9A66",
    );
    row("Read method", "DSTS / 0x53545344");
    row(
        "Write method",
        "DEVS / 0x53564544 (not used by this command)",
    );
    row("Unsupported marker", "0xFFFFFFFE");
    row("Capability bit", "0x00010000");
    let direct = match DirectDsts::open() {
        Ok(reader) => reader,
        Err(error) => {
            row("Direct DSTS bridge", format!("unavailable: {error}"));
            None
        }
    };
    row(
        "Direct DSTS bridge",
        if direct.is_some() {
            format!("active ({DIRECT_DSTS_DEVICE}); every listed ID is queried from firmware")
        } else {
            format!("not loaded ({DIRECT_DSTS_DEVICE}); using kernel feature-specific ABI")
        },
    );

    let mut current_domain = "";
    for feature in FEATURES {
        if current_domain != feature.domain {
            current_domain = feature.domain;
            println!("\n  [{current_domain}]");
        }
        println!(
            "  0x{:08X} {:<29} {}",
            feature.id,
            feature.name,
            live_feature_value(*feature, direct.as_ref())
        );
        println!("             contract: {}", feature.contract);
    }
    print_unmapped_attributes();
    print_kernel_wmi_endpoints();
    Ok(())
}

fn live_feature_value(feature: Feature, direct: Option<&DirectDsts>) -> String {
    let mut views = Vec::new();
    if let Some(reader) = direct {
        if matches!(
            feature.id,
            0x0011_0024 | 0x0011_0025 | 0x0011_0026 | 0x0011_0027 | 0x0011_0032 | 0x0011_0033
        ) {
            views.push("direct-scalar=DSTS buffer response; read through hwmon backend".into());
        } else if matches!(feature.id, 0x0012_007b | 0x0012_00d1) {
            let values = (0..8)
                .map(|index| match reader.query_indexed(feature.id, index) {
                    Ok(raw) => format!("{index}:{}", decode_direct(feature, raw)),
                    Err(error) => format!("{index}:{}", direct_error(&error.to_string())),
                })
                .collect::<Vec<_>>();
            views.push(format!("direct-indexed=[{}]", values.join(", ")));
        } else {
            match reader.query(feature.id) {
                Ok(raw) => views.push(format!("direct={}", decode_direct(feature, raw))),
                Err(error) => views.push(format!("direct={}", direct_error(&error.to_string()))),
            }
        }
    }
    if let Some(attr) = feature.attr {
        let dir = Path::new(ATTR_ROOT).join(attr);
        if let Some(current) = read_trim(dir.join("current_value")) {
            let mut text = format!(
                "current={} [{}]",
                decode_normalized(&current, feature.decode),
                dir.join("current_value").display()
            );
            let default = read_trim(dir.join("default_value"));
            let possible = read_trim(dir.join("possible_values"));
            let min = read_trim(dir.join("min_value"));
            let max = read_trim(dir.join("max_value"));
            let step = read_trim(dir.join("scalar_increment"));
            if let Some(value) = default {
                text.push_str(&format!(" default={value}"));
            }
            if let Some(value) = possible {
                text.push_str(&format!(" values={value}"));
            } else if let (Some(min), Some(max)) = (min, max) {
                text.push_str(&format!(" range={min}..{max}"));
                if let Some(step) = step {
                    text.push_str(&format!(" step={step}"));
                }
            }
            if let Some(help) = read_trim(dir.join("display_name")) {
                text.push_str(&format!("; {help}"));
            }
            views.push(text);
        }
    }
    if let Some(legacy) = feature.legacy {
        let path = Path::new(LEGACY_ROOT).join(legacy);
        if let Some(value) = read_trim(&path) {
            views.push(format!(
                "legacy={} [{}]",
                decode_normalized(&value, feature.decode),
                path.display()
            ));
        } else if path.exists() {
            views.push(format!("legacy=write-only [{}]", path.display()));
        }
    }
    match feature.id {
        0x0005_0021 => {
            let path = Path::new("/sys/class/leds/asus::kbd_backlight/brightness");
            if let Some(value) = read_trim(path) {
                let max = read_trim("/sys/class/leds/asus::kbd_backlight/max_brightness")
                    .unwrap_or_else(|| "?".into());
                views.push(format!("current={value}/{max} [{}]", path.display()));
            }
        }
        0x0005_0011 => {
            for dir in sorted_dirs("/sys/class/backlight") {
                if let Some(value) = read_trim(dir.join("brightness")) {
                    let max = read_trim(dir.join("max_brightness")).unwrap_or_else(|| "?".into());
                    views.push(format!("{}={value}/{max}", basename(&dir)));
                }
            }
        }
        0x0012_0075 => {
            if let Some(profile) = read_trim("/sys/firmware/acpi/platform_profile") {
                views.push(format!("platform-profile={profile}"));
            }
        }
        0x0011_0024 => append_fan_curve(&mut views, 1),
        0x0011_0025 => append_fan_curve(&mut views, 2),
        0x0011_0032 => append_fan_curve(&mut views, 3),
        _ => {}
    }
    if views.is_empty() {
        "not exposed by the running kernel/firmware".into()
    } else {
        views.join("; ")
    }
}

fn decode_direct(feature: Feature, raw: u32) -> String {
    if raw == UNSUPPORTED {
        return "0xFFFFFFFE (unsupported)".into();
    }
    if matches!(feature.id, 0x0011_0013 | 0x0011_0014) {
        return format!(
            "0x{raw:08X} (low={} -> {} RPM; presence bit is not required by Armoury)",
            raw as u16,
            raw as u16 as u32 * 100
        );
    }
    if feature.id == 0x0012_0093 {
        return format!(
            "0x{raw:08X} (raw TGP low={}; physical unit is not proven by this caller)",
            raw as u16
        );
    }
    match parse_dsts(raw) {
        DstsState::Unsupported => unreachable!("unsupported was handled before decoding"),
        DstsState::NotPresent(value) => format!("0x{value:08X} (presence bit clear)"),
        DstsState::Present { value, .. } if feature.id == 0x0011_0031 => format!(
            "0x{raw:08X} (present; low={value} -> {} RPM)",
            value as u32 * 100
        ),
        DstsState::Present { value, .. } if feature.id == 0x0012_0094 => {
            format!("0x{raw:08X} (present; CPU temperature={} C)", value as i16)
        }
        DstsState::Present { value, .. } if feature.id == 0x0012_0079 => {
            format!("0x{raw:08X} (present; CPU voltage raw={value}; physical unit unknown)")
        }
        DstsState::Present { value, .. } if matches!(feature.id, 0x0012_00d2 | 0x0012_00d3) => {
            let performance = value as u8;
            let efficiency = (value >> 8) as u8;
            format!("0x{raw:08X} (present; P={performance}, E={efficiency})")
        }
        DstsState::Present { value, .. } if feature.id == 0x0012_0077 => format!(
            "0x{raw:08X} (present; limit0={}, limit1={})",
            value as u8,
            (value >> 8) as u8
        ),
        DstsState::Present { value, .. } if feature.id == 0x0012_0075 => format!(
            "0x{raw:08X} (present; capability-mask=0x{:X}; {} user modes)",
            value & 0x0f,
            if value & 0x02 != 0 { 3 } else { 2 }
        ),
        DstsState::Present { value, .. } if matches!(feature.id, 0x0011_0022 | 0x0011_0023) => {
            let raw_pwm = value as u8;
            format!(
                "0x{raw:08X} (present; MaxSpeed raw PWM={raw_pwm}/255, {}%)",
                fan_raw_to_percent(raw_pwm)
            )
        }
        DstsState::Present { value, .. }
            if matches!(
                feature.id,
                0x0012_0098
                    | 0x0012_00c0
                    | 0x0012_00c2
                    | 0x0012_00a0
                    | 0x0012_00a1
                    | 0x0012_00a2
                    | 0x0012_00a3
                    | 0x0012_00b0
                    | 0x0012_00b1
                    | 0x0012_00c1
            ) =>
        {
            format!(
                "0x{raw:08X} (present/capability; low=0x{value:04X} is not a confirmed current value)"
            )
        }
        DstsState::Present { value, .. } => format!(
            "0x{raw:08X} (present; value={})",
            decode_normalized(&value.to_string(), feature.decode)
        ),
    }
}

fn direct_error(error: &str) -> String {
    if error.contains("os error 19") {
        "unavailable/unsupported (kernel ENODEV)".into()
    } else {
        format!("transport-error({error})")
    }
}

fn append_fan_curve(views: &mut Vec<String>, channel: usize) {
    for hwmon in sorted_dirs("/sys/class/hwmon") {
        if read_trim(hwmon.join("name")).as_deref() != Some("asus_custom_fan_curve") {
            continue;
        }
        let mut points = Vec::new();
        let mut temperatures = [0u8; 8];
        let mut duties = [0u8; 8];
        for point in 1..=8 {
            let temp = read_i64(hwmon.join(format!("pwm{channel}_auto_point{point}_temp")));
            let pwm = read_i64(hwmon.join(format!("pwm{channel}_auto_point{point}_pwm")));
            if let (Some(temp), Some(pwm)) = (temp, pwm) {
                let temp = if temp.abs() >= 1000 {
                    temp / 1000
                } else {
                    temp
                };
                let percent = (pwm * 100 + 127) / 255;
                temperatures[point - 1] = temp.clamp(0, 255) as u8;
                duties[point - 1] = percent.clamp(0, 100) as u8;
                points.push(format!("{temp}C/{percent}%"));
            }
        }
        if !points.is_empty() {
            let curve = FanCurve {
                temperatures_c: temperatures,
                duties_percent: duties,
            };
            let decoded = FanCurve::from_wire(curve.to_wire());
            views.push(format!(
                "curve=[{}] wire=[{}] [{}]",
                points.join(","),
                hex(&decoded.to_wire()),
                hwmon.display()
            ));
        }
    }
}

fn decode_normalized(value: &str, decode: Decode) -> String {
    let parsed = value.parse::<i64>().ok();
    match (decode, parsed) {
        (Decode::Bool, Some(0)) => "0 (disabled)".into(),
        (Decode::Bool, Some(1)) => "1 (enabled)".into(),
        (Decode::ChargeMode, Some(1)) => "1 (barrel adapter)".into(),
        (Decode::ChargeMode, Some(2)) => "2 (USB power)".into(),
        (Decode::GpuMux, Some(0)) => "0 (dGPU/Ultimate)".into(),
        (Decode::GpuMux, Some(1)) => "1 (hybrid/Optimus)".into(),
        (Decode::ThermalPolicy, Some(0)) => "0 (balanced)".into(),
        (Decode::ThermalPolicy, Some(1)) => "1 (performance/turbo)".into(),
        (Decode::ThermalPolicy, Some(2)) => "2 (quiet/silent)".into(),
        (Decode::Celsius, Some(value)) => format!("{value} C"),
        _ => value.into(),
    }
}

fn print_unmapped_attributes() {
    let known = FEATURES
        .iter()
        .filter_map(|feature| feature.attr)
        .collect::<Vec<_>>();
    for dir in sorted_dirs(ATTR_ROOT) {
        let name = basename(&dir);
        if name == "pending_reboot" || known.contains(&name.as_str()) {
            continue;
        }
        let current = read_trim(dir.join("current_value")).unwrap_or_else(|| "?".into());
        println!(
            "  kernel-only {:<31} current={current} [{}]",
            name,
            dir.display()
        );
    }
    if let Some(pending) = read_trim(Path::new(ATTR_ROOT).join("pending_reboot")) {
        println!("  lifecycle   {:<31} current={pending}", "pending_reboot");
    }
}

fn print_kernel_wmi_endpoints() {
    section("WMI firmware endpoints");
    for dir in sorted_dirs("/sys/bus/wmi/devices") {
        let guid = read_trim(dir.join("guid")).unwrap_or_else(|| basename(&dir));
        let object = read_trim(dir.join("object_id")).unwrap_or_else(|| "-".into());
        let instances = read_trim(dir.join("instance_count")).unwrap_or_else(|| "?".into());
        let driver = std::fs::read_link(dir.join("driver"))
            .ok()
            .and_then(|path| {
                path.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            })
            .unwrap_or_else(|| "unbound".into());
        println!("  {guid} object={object} instances={instances} driver={driver}");
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DstsState {
    Unsupported,
    NotPresent(u32),
    Present { raw: u32, value: u16 },
}

pub fn parse_dsts(raw: u32) -> DstsState {
    if raw == UNSUPPORTED {
        DstsState::Unsupported
    } else if raw & PRESENCE_BIT == 0 {
        DstsState::NotPresent(raw)
    } else {
        DstsState::Present {
            raw,
            value: raw as u16,
        }
    }
}

/// Human-readable lower-bound percentage for a firmware raw PWM byte.
pub const fn fan_raw_to_percent(raw: u8) -> u8 {
    ((raw as u16 * 100) / 255) as u8
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FanCurve {
    pub temperatures_c: [u8; 8],
    pub duties_percent: [u8; 8],
}

impl FanCurve {
    pub fn from_wire(bytes: [u8; 16]) -> Self {
        let mut temperatures_c = [0; 8];
        let mut duties_percent = [0; 8];
        temperatures_c.copy_from_slice(&bytes[..8]);
        duties_percent.copy_from_slice(&bytes[8..]);
        Self {
            temperatures_c,
            duties_percent,
        }
    }

    pub fn to_wire(self) -> [u8; 16] {
        let mut bytes = [0; 16];
        bytes[..8].copy_from_slice(&self.temperatures_c);
        bytes[8..].copy_from_slice(&self.duties_percent);
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_presence_state() {
        assert_eq!(parse_dsts(UNSUPPORTED), DstsState::Unsupported);
        assert_eq!(
            parse_dsts(0x0001_0806),
            DstsState::Present {
                raw: 0x0001_0806,
                value: 0x0806,
            }
        );
        assert_eq!(parse_dsts(0x0000_0806), DstsState::NotPresent(0x0000_0806));
    }

    #[test]
    fn fan_curve_wire_roundtrip() {
        let raw = [
            40, 45, 50, 55, 60, 65, 70, 75, 10, 20, 30, 40, 50, 60, 80, 100,
        ];
        assert_eq!(FanCurve::from_wire(raw).to_wire(), raw);
    }
}
