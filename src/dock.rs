use std::ffi::c_void;
use std::fs::{self, File, OpenOptions};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

use crate::Result;
use crate::aura::{
    ASUS_VENDOR, hidraw_ioctl, parse_hid_id, report_lengths, usb_identity_from_path,
};
use crate::output::{item, row, section};
use crate::sysfs::{basename, read_bytes, read_trim, sorted_dirs};

const REPORT_ID: u8 = 0x5e;
const DOCK_PRODUCTS: [u16; 2] = [0x1970, 0x1a9a];
const HANDSHAKE: &[u8; 16] = b"\x5eASUS Tech.Inc.\0";
const EGC_MAGIC: u32 = 0xffee_0011;

unsafe extern "C" {
    fn ioctl(fd: i32, request: usize, argp: *mut c_void) -> i32;
}

#[derive(Clone, Debug)]
struct Endpoint {
    devnode: PathBuf,
    product: u16,
    interface: Option<String>,
    physical_parent: String,
    feature_len: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EgpuId {
    pub vendor: u16,
    pub device: u16,
    pub subsystem: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GpuParameter {
    pub saves: i32,
    pub balance: i32,
    pub turbo: i32,
    pub manual: i32,
    pub upper: i32,
    pub lower: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NvidiaSetting {
    pub id: u32,
    pub windows: u32,
    pub saves: u32,
    pub balance: u32,
    pub turbo: u32,
    pub manual: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WhisperMode {
    pub spl: u32,
    pub min_fps: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EgpuConfigRecord {
    pub device_id: u32,
    pub subsystem_id: u32,
    pub feature_version: u8,
    pub base_features: u8,
    pub gpu_features: u16,
    pub nvidia_features: u16,
    pub reserved: u8,
    pub whisper_features: u8,
    pub gpu_parameters: Vec<GpuParameter>,
    pub gpu_extensions: Vec<[u8; 16]>,
    pub nvidia_settings: Vec<NvidiaSetting>,
    pub nvidia_extensions: Vec<[u8; 8]>,
    pub whisper_modes: Vec<WhisperMode>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EgpuConfig {
    pub format_version: u32,
    pub declared_len: u16,
    pub checksum: u32,
    pub records: Vec<EgpuConfigRecord>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DockTelemetry {
    pub fan_speed_raw: u16,
    pub acoustic_raw: u16,
}

pub fn run(args: &[String]) -> Result<()> {
    let action = args.first().map(String::as_str).unwrap_or("show");
    match action {
        "show" | "probe" => probe(args),
        "fan-set" => set_fan_curve(args),
        "fan-disable" => set_only(args, &[REPORT_ID, 0xd1, 0x02], "disable custom curve"),
        "led" => set_led(args),
        "config-set" => set_config(args),
        other => Err(format!("unknown dock command {other:?}").into()),
    }
}

fn probe(args: &[String]) -> Result<()> {
    let requested = option_value(args, "--device").map(PathBuf::from);
    let endpoints = discover_endpoints()?
        .into_iter()
        .filter(|endpoint| {
            requested
                .as_ref()
                .is_none_or(|path| endpoint.devnode == *path)
        })
        .collect::<Vec<_>>();
    if endpoints.is_empty() {
        item("no matching dock endpoint; no HID command was sent");
        return Ok(());
    }

    for endpoint in endpoints {
        section(&format!("Dock {}", endpoint.devnode.display()));
        row("Endpoint", endpoint_summary(&endpoint));
        let mut device = DockDevice::open(endpoint)?;
        device.handshake()?;
        row("Handshake", "valid echoed response");

        let serial = device.query(&[REPORT_ID, 0xce, 0x01])?;
        require_prefix(&serial, &[REPORT_ID, 0xce, 0x01])?;
        row("Serial raw", hex(&serial[3..]));
        row("Serial text", printable(&serial[3..]));

        let gpu = device.query(&[REPORT_ID, 0xce, 0x03])?;
        let gpu = parse_egpu_id(&gpu)?;
        row(
            "eGPU ID",
            format!(
                "vendor={:04X} device={:04X} subsystem={:08X}",
                gpu.vendor, gpu.device, gpu.subsystem
            ),
        );

        let config = device.query(&[REPORT_ID, 0xce, 0x02])?;
        require_prefix(&config, &[REPORT_ID, 0xce, 0x02])?;
        let parsed = parse_config(config.get(3..).ok_or("short EGC configuration")?)?;
        print_config(&parsed);

        for selector in 1..=3 {
            let response = device.query(&[REPORT_ID, 0xd0, selector])?;
            let curve = parse_curve(selector, &response)?;
            row(&format!("Fan curve {selector}"), hex(&curve));
        }
        let limits = device.query(&[REPORT_ID, 0xd0, 0x04])?;
        row("Fan lower limits", hex(&parse_limits(&limits)?));

        let telemetry = device.query(&[REPORT_ID, 0xc0, 0x01, 0x01])?;
        let telemetry = parse_telemetry(&telemetry)?;
        row("Fan speed raw", telemetry.fan_speed_raw);
        row("Acoustic raw", telemetry.acoustic_raw);
        row("Telemetry units", "Unknown: helper applies no scaling");
    }
    Ok(())
}

fn set_fan_curve(args: &[String]) -> Result<()> {
    let encoded = args
        .get(1)
        .ok_or("usage: dock fan-set 32_HEX_DIGITS [--apply --allow-no-readback] [--device PATH]")?;
    let curve = parse_hex_exact::<16>(encoded)?;
    let mut command = vec![REPORT_ID, 0xd1, 0x01];
    command.extend_from_slice(&curve);
    set_only(args, &command, "write 16-byte custom curve")
}

fn set_led(args: &[String]) -> Result<()> {
    let state = args
        .get(1)
        .ok_or("usage: dock led on|off [--apply --allow-no-readback] [--device PATH]")?;
    let value = match state.as_str() {
        "on" => 0x50,
        "off" => 0x00,
        _ => return Err("dock LED state must be on or off".into()),
    };
    set_only(args, &[REPORT_ID, 0xc5, value], "set dock LED")
}

fn set_config(args: &[String]) -> Result<()> {
    let encoded = args.get(1).ok_or(
        "usage: dock config-set EGC_HEX [--apply --allow-no-readback --allow-disruptive] [--device PATH]",
    )?;
    if !args.iter().any(|arg| arg == "--allow-disruptive") {
        return Err(
            "raw eGPU configuration requires --allow-disruptive, including in dry-run".into(),
        );
    }
    let config = parse_hex(encoded)?;
    parse_config(&config)?;
    let mut command = vec![REPORT_ID, 0xcf, 0x02];
    command.extend_from_slice(&config);
    set_only(
        args,
        &command,
        "write validated variable-length eGPU configuration",
    )
}

fn set_only(args: &[String], command: &[u8], description: &str) -> Result<()> {
    section("External GPU dock write");
    row("Operation", description);
    row("Logical bytes", hex(command));
    let apply = args.iter().any(|arg| arg == "--apply");
    row("Mode", if apply { "APPLY" } else { "DRY RUN" });
    if !apply {
        row("Apply with", "append --apply --allow-no-readback");
        return Ok(());
    }
    if !args.iter().any(|arg| arg == "--allow-no-readback") {
        return Err(
            "Armoury has no acknowledgement/readback for this command; add --allow-no-readback"
                .into(),
        );
    }
    let endpoint = select_endpoint(args)?;
    let mut device = DockDevice::open(endpoint)?;
    device.handshake()?;
    device.set(command)?;
    row("Transport", "HID SetFeature succeeded");
    row(
        "Firmware acceptance",
        "Unknown: the recovered command has no acknowledgement",
    );
    Ok(())
}

fn select_endpoint(args: &[String]) -> Result<Endpoint> {
    let requested = option_value(args, "--device").map(PathBuf::from);
    let endpoints = discover_endpoints()?
        .into_iter()
        .filter(|endpoint| {
            requested
                .as_ref()
                .is_none_or(|path| endpoint.devnode == *path)
        })
        .collect::<Vec<_>>();
    match endpoints.as_slice() {
        [endpoint] => Ok(endpoint.clone()),
        [] => Err("no matching External GPU dock endpoint".into()),
        _ => Err("multiple dock endpoints; select one with --device /dev/hidrawN".into()),
    }
}

fn discover_endpoints() -> Result<Vec<Endpoint>> {
    let mut endpoints = Vec::new();
    for class in sorted_dirs("/sys/class/hidraw") {
        let device = class.join("device");
        let Some(uevent) = read_trim(device.join("uevent")) else {
            continue;
        };
        let Some((vendor, product)) = parse_hid_id(&uevent) else {
            continue;
        };
        if vendor != ASUS_VENDOR || !DOCK_PRODUCTS.contains(&product) {
            continue;
        }
        let Some(descriptor) = read_bytes(device.join("report_descriptor")) else {
            continue;
        };
        if !descriptor_has_application_usage(&descriptor, 0xff31, 0x80) {
            continue;
        }
        let Some(feature_len) = report_lengths(&descriptor, REPORT_ID).feature else {
            continue;
        };
        let sysfs = fs::canonicalize(&device)?;
        let (interface, physical_parent) = usb_identity_from_path(&sysfs);
        endpoints.push(Endpoint {
            devnode: Path::new("/dev").join(basename(&class)),
            product,
            interface,
            physical_parent,
            feature_len,
        });
    }
    endpoints.sort_by(|left, right| left.devnode.cmp(&right.devnode));
    Ok(endpoints)
}

struct DockDevice {
    endpoint: Endpoint,
    file: File,
}

impl DockDevice {
    fn open(endpoint: Endpoint) -> Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&endpoint.devnode)
            .map_err(|error| format!("open {}: {error}", endpoint.devnode.display()))?;
        Ok(Self { endpoint, file })
    }

    fn handshake(&mut self) -> Result<()> {
        let response = self.query(HANDSHAKE)?;
        require_prefix(&response, HANDSHAKE)
    }

    fn query(&mut self, command: &[u8]) -> Result<Vec<u8>> {
        self.set(command)?;
        let mut report = vec![0u8; self.endpoint.feature_len];
        report[0] = REPORT_ID;
        let transferred = self.feature_ioctl(0x07, &mut report)?;
        if transferred > 0 && transferred <= report.len() {
            report.truncate(transferred);
        }
        require_prefix(&report, command)?;
        Ok(report)
    }

    fn set(&mut self, command: &[u8]) -> Result<()> {
        if command.len() > self.endpoint.feature_len {
            return Err(format!(
                "{}-byte command exceeds {}-byte Feature report",
                command.len(),
                self.endpoint.feature_len
            )
            .into());
        }
        let mut report = vec![0u8; self.endpoint.feature_len];
        report[..command.len()].copy_from_slice(command);
        self.feature_ioctl(0x06, &mut report)?;
        Ok(())
    }

    fn feature_ioctl(&self, number: u32, report: &mut [u8]) -> Result<usize> {
        let request = hidraw_ioctl(3, number, report.len());
        let result = unsafe {
            ioctl(
                self.file.as_raw_fd(),
                request,
                report.as_mut_ptr().cast::<c_void>(),
            )
        };
        if result < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(result as usize)
    }
}

pub fn parse_egpu_id(raw: &[u8]) -> Result<EgpuId> {
    require_prefix(raw, &[REPORT_ID, 0xce, 0x03])?;
    let payload = raw.get(3..11).ok_or("short eGPU ID response")?;
    Ok(EgpuId {
        vendor: u16::from_be_bytes([payload[0], payload[1]]),
        device: u16::from_be_bytes([payload[2], payload[3]]),
        subsystem: u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]]),
    })
}

pub fn parse_config(raw: &[u8]) -> Result<EgpuConfig> {
    if raw.len() < 16 {
        return Err("EGC configuration is shorter than its 16-byte header".into());
    }
    if u32::from_le_bytes(copy_array(&raw[0..4])?) != EGC_MAGIC {
        return Err("EGC configuration magic is not FFEE0011".into());
    }
    let count = u16::from_le_bytes(copy_array(&raw[4..6])?) as usize;
    let declared_len = u16::from_le_bytes(copy_array(&raw[6..8])?);
    let format_version = u32::from_le_bytes(copy_array(&raw[8..12])?);
    let checksum = u32::from_le_bytes(copy_array(&raw[12..16])?);
    let declared = declared_len as usize;
    if declared < 16 || declared > raw.len() {
        return Err(format!("EGC declared length {declared} exceeds {} bytes", raw.len()).into());
    }
    let calculated = raw[..declared]
        .iter()
        .enumerate()
        .filter(|(index, _)| !(12..16).contains(index))
        .fold(0u32, |sum, (_, byte)| sum.wrapping_add(*byte as u32));
    if calculated != checksum {
        return Err(format!(
            "EGC checksum mismatch: header={checksum:08X}, calculated={calculated:08X}"
        )
        .into());
    }

    let raw = &raw[..declared];
    let mut offset = 16usize;
    let mut records = Vec::with_capacity(count);
    for _ in 0..count {
        records.push(parse_config_record(raw, &mut offset)?);
    }
    if offset != declared {
        return Err(
            format!("EGC parser consumed {offset} bytes but header declares {declared}").into(),
        );
    }
    Ok(EgpuConfig {
        format_version,
        declared_len,
        checksum,
        records,
    })
}

fn parse_config_record(raw: &[u8], offset: &mut usize) -> Result<EgpuConfigRecord> {
    let device_id = take_u32(raw, offset)?;
    let subsystem_id = take_u32(raw, offset)?;
    let feature_version = take_u8(raw, offset)?;
    if feature_version == 0 {
        return Err("EGC record feature version zero is invalid".into());
    }
    let feature_version = feature_version.min(3);
    let base_features = take_u8(raw, offset)?;
    let gpu_features = take_u16(raw, offset)?;
    let nvidia_features = take_u16(raw, offset)?;
    let reserved = take_u8(raw, offset)?;
    let whisper_features = take_u8(raw, offset)?;

    let mut gpu_parameters = Vec::new();
    for bit in [0x0001, 0x0002] {
        if gpu_features & bit != 0 {
            gpu_parameters.push(GpuParameter {
                saves: take_i32(raw, offset)?,
                balance: take_i32(raw, offset)?,
                turbo: take_i32(raw, offset)?,
                manual: take_i32(raw, offset)?,
                upper: take_i32(raw, offset)?,
                lower: take_i32(raw, offset)?,
            });
        }
    }

    let mut nvidia_settings = Vec::new();
    for bit in [0x0001, 0x0002] {
        if nvidia_features & bit != 0 {
            nvidia_settings.push(NvidiaSetting {
                id: take_u32(raw, offset)?,
                windows: take_u32(raw, offset)?,
                saves: take_u32(raw, offset)?,
                balance: take_u32(raw, offset)?,
                turbo: take_u32(raw, offset)?,
                manual: take_u32(raw, offset)?,
            });
        }
    }

    let mut whisper_modes = Vec::new();
    if feature_version >= 2 {
        for bit in [0x01, 0x02, 0x04] {
            if whisper_features & bit != 0 {
                whisper_modes.push(WhisperMode {
                    spl: take_u32(raw, offset)?,
                    min_fps: take_u32(raw, offset)?,
                });
            }
        }
    }

    let mut gpu_extensions = Vec::new();
    let mut nvidia_extensions = Vec::new();
    if feature_version >= 3 && base_features & 0x08 != 0 {
        for bit in [0x0100, 0x0200] {
            if gpu_features & bit != 0 {
                gpu_extensions.push(take_array(raw, offset)?);
            }
        }
        for bit in [0x0001, 0x0002] {
            if nvidia_features & bit != 0 {
                nvidia_extensions.push(take_array(raw, offset)?);
            }
        }
    }

    Ok(EgpuConfigRecord {
        device_id,
        subsystem_id,
        feature_version,
        base_features,
        gpu_features,
        nvidia_features,
        reserved,
        whisper_features,
        gpu_parameters,
        gpu_extensions,
        nvidia_settings,
        nvidia_extensions,
        whisper_modes,
    })
}

pub fn parse_curve(selector: u8, raw: &[u8]) -> Result<[u8; 16]> {
    require_prefix(raw, &[REPORT_ID, 0xd0, selector])?;
    copy_array(raw.get(3..19).ok_or("short dock fan-curve response")?)
}

pub fn parse_limits(raw: &[u8]) -> Result<[u8; 8]> {
    require_prefix(raw, &[REPORT_ID, 0xd0, 0x04])?;
    copy_array(raw.get(3..11).ok_or("short dock fan-limit response")?)
}

pub fn parse_telemetry(raw: &[u8]) -> Result<DockTelemetry> {
    require_prefix(raw, &[REPORT_ID, 0xc0, 0x01, 0x01])?;
    if raw.len() < 22 {
        return Err("short dock telemetry response".into());
    }
    Ok(DockTelemetry {
        fan_speed_raw: u16::from_le_bytes([raw[12], raw[13]]),
        acoustic_raw: u16::from_le_bytes([raw[20], raw[21]]),
    })
}

fn print_config(config: &EgpuConfig) {
    row(
        "Config header",
        format!(
            "format={} records={} length={} checksum={:08X}",
            config.format_version,
            config.records.len(),
            config.declared_len,
            config.checksum
        ),
    );
    for (record_index, record) in config.records.iter().enumerate() {
        row(
            &format!("Record {record_index}"),
            format!(
                "DeviceID={:08X} SubSystemID={:08X} feature-version={}",
                record.device_id, record.subsystem_id, record.feature_version
            ),
        );
        row(
            "Feature masks",
            format!(
                "base={:02X} gpu={:04X} nvidia={:04X} whisper={:02X} reserved={:02X}",
                record.base_features,
                record.gpu_features,
                record.nvidia_features,
                record.whisper_features,
                record.reserved
            ),
        );
        for (index, parameter) in record.gpu_parameters.iter().enumerate() {
            row(&format!("GPU parameter {index}"), format!("{parameter:?}"));
        }
        for (index, setting) in record.nvidia_settings.iter().enumerate() {
            row(&format!("NVIDIA setting {index}"), format!("{setting:?}"));
        }
        for (index, whisper) in record.whisper_modes.iter().enumerate() {
            row(
                &format!("Whisper {index}"),
                format!("SPL={} MinFPS={}", whisper.spl, whisper.min_fps),
            );
        }
        for (index, extension) in record.gpu_extensions.iter().enumerate() {
            row(&format!("GPU extension {index}"), hex(extension));
        }
        for (index, extension) in record.nvidia_extensions.iter().enumerate() {
            row(&format!("NVIDIA extension {index}"), hex(extension));
        }
    }
}

fn endpoint_summary(endpoint: &Endpoint) -> String {
    format!(
        "{:04X}:{:04X} if={} Feature={} parent={}",
        ASUS_VENDOR,
        endpoint.product,
        endpoint.interface.as_deref().unwrap_or("?"),
        endpoint.feature_len,
        endpoint.physical_parent
    )
}

fn option_value<'a>(args: &'a [String], option: &str) -> Option<&'a str> {
    args.windows(2)
        .find(|pair| pair[0] == option)
        .map(|pair| pair[1].as_str())
}

fn require_prefix(raw: &[u8], prefix: &[u8]) -> Result<()> {
    if raw.starts_with(prefix) {
        Ok(())
    } else {
        Err(format!("dock response prefix mismatch: expected {}", hex(prefix)).into())
    }
}

fn parse_hex_exact<const N: usize>(value: &str) -> Result<[u8; N]> {
    let output = parse_hex(value)?;
    output.try_into().map_err(|output: Vec<u8>| {
        format!("expected exactly {N} bytes, got {}", output.len()).into()
    })
}

fn parse_hex(value: &str) -> Result<Vec<u8>> {
    let compact = value
        .chars()
        .filter(|character| {
            !character.is_ascii_whitespace() && *character != ':' && *character != '-'
        })
        .collect::<String>();
    if compact.len() % 2 != 0 || !compact.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("hexadecimal input must contain complete bytes".into());
    }
    let mut output = vec![0u8; compact.len() / 2];
    for (index, byte) in output.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&compact[index * 2..index * 2 + 2], 16)?;
    }
    Ok(output)
}

fn printable(bytes: &[u8]) -> String {
    bytes
        .iter()
        .take_while(|byte| **byte != 0)
        .map(|byte| {
            if byte.is_ascii_graphic() || *byte == b' ' {
                *byte as char
            } else {
                '.'
            }
        })
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn copy_array<const N: usize>(raw: &[u8]) -> Result<[u8; N]> {
    raw.try_into()
        .map_err(|_| format!("expected {N} bytes, got {}", raw.len()).into())
}

fn take_u8(raw: &[u8], offset: &mut usize) -> Result<u8> {
    let value = *raw.get(*offset).ok_or("short EGC configuration")?;
    *offset += 1;
    Ok(value)
}

fn take_u16(raw: &[u8], offset: &mut usize) -> Result<u16> {
    let bytes = raw
        .get(*offset..*offset + 2)
        .ok_or("short EGC configuration")?;
    *offset += 2;
    Ok(u16::from_le_bytes(copy_array(bytes)?))
}

fn take_u32(raw: &[u8], offset: &mut usize) -> Result<u32> {
    let bytes = raw
        .get(*offset..*offset + 4)
        .ok_or("short EGC configuration")?;
    *offset += 4;
    Ok(u32::from_le_bytes(copy_array(bytes)?))
}

fn take_i32(raw: &[u8], offset: &mut usize) -> Result<i32> {
    let bytes = raw
        .get(*offset..*offset + 4)
        .ok_or("short EGC configuration")?;
    *offset += 4;
    Ok(i32::from_le_bytes(copy_array(bytes)?))
}

fn take_array<const N: usize>(raw: &[u8], offset: &mut usize) -> Result<[u8; N]> {
    let bytes = raw
        .get(*offset..*offset + N)
        .ok_or("short EGC configuration")?;
    *offset += N;
    copy_array(bytes)
}

fn descriptor_has_application_usage(descriptor: &[u8], page: u32, usage: u32) -> bool {
    let mut index = 0usize;
    let mut usage_page = 0u32;
    let mut local_usage = None;
    while index < descriptor.len() {
        let prefix = descriptor[index];
        index += 1;
        if prefix == 0xfe {
            let Some(size) = descriptor.get(index).copied() else {
                return false;
            };
            index = match index.checked_add(size as usize + 2) {
                Some(next) if next <= descriptor.len() => next,
                _ => return false,
            };
            continue;
        }
        let size = match prefix & 3 {
            0 => 0,
            1 => 1,
            2 => 2,
            _ => 4,
        };
        let Some(end) = index.checked_add(size) else {
            return false;
        };
        if end > descriptor.len() {
            return false;
        }
        let value = descriptor[index..end]
            .iter()
            .enumerate()
            .fold(0u32, |out, (shift, byte)| {
                out | (*byte as u32) << (shift * 8)
            });
        match prefix & 0xfc {
            0x04 => usage_page = value,
            0x08 => local_usage = Some(value),
            0xa0 => {
                if value == 1 && usage_page == page && local_usage == Some(usage) {
                    return true;
                }
                local_usage = None;
            }
            0x80 | 0x90 | 0xb0 | 0xc0 => local_usage = None,
            _ => {}
        }
        index = end;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_big_endian_gpu_identity() {
        let raw = [
            0x5e, 0xce, 3, 0x10, 0xde, 0x28, 0xe0, 0x12, 0x34, 0x56, 0x78,
        ];
        assert_eq!(
            parse_egpu_id(&raw).unwrap(),
            EgpuId {
                vendor: 0x10de,
                device: 0x28e0,
                subsystem: 0x12345678
            }
        );
    }

    #[test]
    fn parses_telemetry_offsets_as_little_endian() {
        let mut raw = [0u8; 22];
        raw[..4].copy_from_slice(&[0x5e, 0xc0, 1, 1]);
        raw[12..14].copy_from_slice(&0x1234u16.to_le_bytes());
        raw[20..22].copy_from_slice(&0x5678u16.to_le_bytes());
        assert_eq!(
            parse_telemetry(&raw).unwrap(),
            DockTelemetry {
                fan_speed_raw: 0x1234,
                acoustic_raw: 0x5678
            }
        );
    }

    #[test]
    fn validates_curve_response_prefix_and_length() {
        let mut raw = [0u8; 19];
        raw[..3].copy_from_slice(&[0x5e, 0xd0, 2]);
        raw[3..].copy_from_slice(&[7; 16]);
        assert_eq!(parse_curve(2, &raw).unwrap(), [7; 16]);
        assert!(parse_curve(1, &raw).is_err());
    }

    #[test]
    fn parses_exact_config_layout() {
        let mut raw = [0u8; 32];
        raw[0..4].copy_from_slice(&EGC_MAGIC.to_le_bytes());
        raw[4..6].copy_from_slice(&1u16.to_le_bytes());
        raw[6..8].copy_from_slice(&32u16.to_le_bytes());
        raw[8..12].copy_from_slice(&3u32.to_le_bytes());
        raw[16..20].copy_from_slice(&0x12345678u32.to_le_bytes());
        raw[20..24].copy_from_slice(&0xabcdef01u32.to_le_bytes());
        raw[24] = 2;
        let checksum = raw
            .iter()
            .enumerate()
            .filter(|(index, _)| !(12..16).contains(index))
            .map(|(_, byte)| *byte as u32)
            .sum::<u32>();
        raw[12..16].copy_from_slice(&checksum.to_le_bytes());
        let parsed = parse_config(&raw).unwrap();
        assert_eq!(parsed.records.len(), 1);
        assert_eq!(parsed.records[0].device_id, 0x12345678);
        assert_eq!(parsed.records[0].subsystem_id, 0xabcdef01);
        assert_eq!(parsed.records[0].feature_version, 2);
    }

    #[test]
    fn finds_vendor_application_collection() {
        let descriptor = [0x06, 0x31, 0xff, 0x09, 0x80, 0xa1, 0x01, 0xc0];
        assert!(descriptor_has_application_usage(&descriptor, 0xff31, 0x80));
        assert!(!descriptor_has_application_usage(&descriptor, 0xff31, 0x81));
    }
}
