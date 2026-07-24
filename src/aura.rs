use std::ffi::c_void;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use crate::Result;
use crate::output::{item, row, section};
use crate::sysfs::{basename, read_bytes, read_trim, sorted_dirs};

pub(crate) const ASUS_VENDOR: u16 = 0x0b05;
const REPORT_ID: u8 = 0x5d;
const LOGICAL_EFFECT_LEN: usize = 16;

unsafe extern "C" {
    fn ioctl(fd: i32, request: usize, argp: *mut c_void) -> i32;
}

#[derive(Clone, Debug)]
pub struct Endpoint {
    pub devnode: PathBuf,
    pub sysfs: PathBuf,
    pub vendor: u16,
    pub product: u16,
    pub interface: Option<String>,
    pub physical_parent: String,
    pub input_len: Option<usize>,
    pub output_len: Option<usize>,
    pub feature_len: usize,
}

#[derive(Clone, Debug)]
struct Status {
    raw: Vec<u8>,
    payload_end: usize,
    keyboard_type: u8,
    generation: u8,
    layout_id: u8,
    physical_regions: u8,
    feature_bits: u8,
    product_family: Option<u8>,
}

impl Status {
    fn is_desktop(&self) -> bool {
        matches!(self.keyboard_type, 208..=210) || self.product_family == Some(0x20)
    }
}

#[derive(Clone, Debug)]
struct RunMode {
    selector: u8,
    raw: Vec<u8>,
}

impl RunMode {
    fn effect_mask(&self) -> Option<[u8; 2]> {
        (self.raw.len() >= 22).then(|| [self.raw[20], self.raw[21]])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Effect {
    name: &'static str,
    armoury_id: u8,
    firmware_mode: u8,
    mask_byte: usize,
    mask_bit: u8,
}

const EFFECTS: [Effect; 12] = [
    Effect {
        name: "static",
        armoury_id: 0,
        firmware_mode: 0,
        mask_byte: 0,
        mask_bit: 0x01,
    },
    Effect {
        name: "breathe",
        armoury_id: 1,
        firmware_mode: 1,
        mask_byte: 0,
        mask_bit: 0x02,
    },
    Effect {
        name: "color-cycle",
        armoury_id: 3,
        firmware_mode: 2,
        mask_byte: 0,
        mask_bit: 0x04,
    },
    Effect {
        name: "rainbow",
        armoury_id: 4,
        firmware_mode: 3,
        mask_byte: 0,
        mask_bit: 0x08,
    },
    Effect {
        name: "star",
        armoury_id: 9,
        firmware_mode: 4,
        mask_byte: 0,
        mask_bit: 0x10,
    },
    Effect {
        name: "rain",
        armoury_id: 10,
        firmware_mode: 5,
        mask_byte: 0,
        mask_bit: 0x20,
    },
    Effect {
        name: "reactive",
        armoury_id: 11,
        firmware_mode: 6,
        mask_byte: 0,
        mask_bit: 0x40,
    },
    Effect {
        name: "laser",
        armoury_id: 12,
        firmware_mode: 7,
        mask_byte: 0,
        mask_bit: 0x80,
    },
    Effect {
        name: "ripple",
        armoury_id: 13,
        firmware_mode: 8,
        mask_byte: 1,
        mask_bit: 0x01,
    },
    Effect {
        name: "strobing",
        armoury_id: 2,
        firmware_mode: 10,
        mask_byte: 1,
        mask_bit: 0x02,
    },
    Effect {
        name: "comet",
        armoury_id: 5,
        firmware_mode: 11,
        mask_byte: 1,
        mask_bit: 0x08,
    },
    Effect {
        name: "flash-dash",
        armoury_id: 6,
        firmware_mode: 12,
        mask_byte: 1,
        mask_bit: 0x10,
    },
];

pub fn discover_endpoints() -> Result<Vec<Endpoint>> {
    let mut endpoints = Vec::new();
    for class_entry in sorted_dirs("/sys/class/hidraw") {
        let name = basename(&class_entry);
        let device_link = class_entry.join("device");
        let sysfs = match fs::canonicalize(&device_link) {
            Ok(path) => path,
            Err(_) => continue,
        };
        let uevent = read_trim(device_link.join("uevent")).unwrap_or_default();
        let Some((vendor, product)) = parse_hid_id(&uevent) else {
            continue;
        };
        if vendor != ASUS_VENDOR {
            continue;
        }
        let Some(descriptor) = read_bytes(device_link.join("report_descriptor")) else {
            continue;
        };
        let lengths = report_lengths(&descriptor, REPORT_ID);
        let Some(feature_len) = lengths.feature else {
            continue;
        };
        let (interface, physical_parent) = usb_identity_from_path(&sysfs);
        endpoints.push(Endpoint {
            devnode: PathBuf::from("/dev").join(name),
            sysfs,
            vendor,
            product,
            interface,
            physical_parent,
            input_len: lengths.input,
            output_len: lengths.output,
            feature_len,
        });
    }
    endpoints.sort_by(|a, b| a.devnode.cmp(&b.devnode));
    Ok(endpoints)
}

pub fn print_live_probe() -> Result<()> {
    section("Aura firmware probe");
    let endpoints = discover_endpoints()?;
    if endpoints.is_empty() {
        return Err("no ASUS endpoint advertises Feature Report ID 0x5D".into());
    }
    let mut success = 0usize;
    for endpoint in endpoints {
        row("Endpoint", endpoint_summary(&endpoint));
        match AuraDevice::open(endpoint.clone()).and_then(|mut device| device.probe()) {
            Ok((status, primary, alternate)) => {
                success += 1;
                print_status(&status);
                print_run_modes(&status, primary.as_ref(), alternate.as_ref());
            }
            Err(error) => row("Probe error", error),
        }
    }
    if success == 0 {
        Err("no endpoint could be queried (hidraw normally requires root or an udev rule)".into())
    } else {
        Ok(())
    }
}

pub fn run_set_command(args: &[String]) -> Result<()> {
    let options = SetOptions::parse(args)?;
    let endpoints = discover_endpoints()?;
    let candidates: Vec<_> = match &options.device {
        Some(path) => endpoints
            .into_iter()
            .filter(|ep| &ep.devnode == path)
            .collect(),
        None => endpoints,
    };
    if candidates.is_empty() {
        return Err("no matching Aura 0x5D endpoint found".into());
    }
    if candidates.len() != 1 {
        return Err(format!(
            "{} Aura endpoints remain; refuse an arbitrary write (select an established endpoint with --device /dev/hidrawN)",
            candidates.len()
        ).into());
    }

    let endpoint = candidates[0].clone();
    let mut device = AuraDevice::open(endpoint.clone())?;
    let (status, primary, alternate) = device.probe()?;
    if status.is_desktop() {
        return Err(
            "desktop Aura controller detected: capability readback is implemented, but effect write is blocked until the desktop mode-selection builder is recovered"
                .into(),
        );
    }
    let mask = best_effect_mask(primary.as_ref(), alternate.as_ref());
    if let Some(mask) = mask {
        if !effect_supported(options.effect, mask) && !options.force {
            return Err(format!(
                "firmware mask {:02X} {:02X} does not advertise {}; use --force only for protocol experiments",
                mask[0], mask[1], options.effect.name
            ).into());
        }
    } else if options.apply && !options.force {
        return Err(
            "firmware did not return an effect mask; refusing an unverified write without --force"
                .into(),
        );
    }

    let b3 = build_b3(&options, &status);
    let b4 = command_report(0xb4);
    let b5 = command_report(0xb5);
    section("Aura effect write");
    row("Endpoint", endpoint_summary(&endpoint));
    row("Requested", options.effect.name);
    row("Firmware mode", options.effect.firmware_mode);
    row("B3 logical", hex(&b3));
    row("B4 logical", hex(&b4));
    row("B5 logical", hex(&b5));
    row("Transport", device.write_transport_name());
    row("Mode", if options.apply { "APPLY" } else { "DRY RUN" });

    if !options.apply {
        row("Apply with", "append --apply");
        return Ok(());
    }

    // B3 -> B4 -> B5 order from Armoury.
    device.send_effect_report(&b3)?;
    device.send_effect_report(&b4)?;
    device.send_effect_report(&b5)?;
    row("Write", "B3 -> B4 -> B5 completed");

    let selector = alternate
        .as_ref()
        .filter(|run| run.effect_mask().is_some())
        .or(primary.as_ref())
        .map_or(0x20, |run| run.selector);
    confirm_effect_state(&mut device, selector, &options, &status)
}

fn confirm_effect_state(
    device: &mut AuraDevice,
    selector: u8,
    options: &SetOptions,
    status: &Status,
) -> Result<()> {
    // 0x9E is a state readback, not a protocol acknowledgement. Retry briefly
    // because the controller can publish the previous state immediately after
    // the final report.
    let mut last = String::from("0x9E response unavailable");
    for _ in 0..10 {
        match device.query_run_mode(selector) {
            Ok(Some(readback)) if readback.raw.len() >= 16 => {
                last = describe_current_effect(&readback.raw);
                let mismatches = effect_readback_mismatches(&readback.raw, options, status);
                if mismatches.is_empty() {
                    row("Post-write readback", &last);
                    row("Applied state", "confirmed by 0x9E");
                    return Ok(());
                }
                last = format!("{last}; mismatch: {}", mismatches.join(", "));
            }
            Ok(_) => last = String::from("valid current-effect fields were not returned"),
            Err(error) => last = format!("query failed: {error}"),
        }
        thread::sleep(Duration::from_millis(50));
    }

    if options.force {
        row("Post-write readback", &last);
        row(
            "Applied state",
            "not confirmed; --force permits protocol experiments",
        );
        Ok(())
    } else {
        Err(format!("Aura write completed but applied state was not confirmed: {last}").into())
    }
}

fn effect_readback_mismatches(raw: &[u8], options: &SetOptions, status: &Status) -> Vec<String> {
    let mut mismatches = Vec::new();
    let mode = options.effect.firmware_mode;
    if raw[6] != mode {
        mismatches.push(format!("mode expected {mode}, got {}", raw[6]));
    }

    // Only compare fields whose use is established for the selected effect.
    if matches!(mode, 0 | 1) && raw[7..10] != options.color {
        mismatches.push(format!(
            "RGB1 expected {:02X}{:02X}{:02X}, got {:02X}{:02X}{:02X}",
            options.color[0], options.color[1], options.color[2], raw[7], raw[8], raw[9]
        ));
    }
    if matches!(mode, 1..=3) && raw[10] != options.speed {
        mismatches.push(format!(
            "speed expected {:02X}, got {:02X}",
            options.speed, raw[10]
        ));
    }
    if mode == 3 && raw[11] != options.direction {
        mismatches.push(format!(
            "direction expected {}, got {}",
            options.direction, raw[11]
        ));
    }
    let one_zone_red = status.keyboard_type == 0 && status.feature_bits & 0x10 != 0;
    if mode == 1 && !one_zone_red {
        let expected = options.color2.unwrap_or(options.color);
        if raw[13..16] != expected {
            mismatches.push(format!(
                "RGB2 expected {:02X}{:02X}{:02X}, got {:02X}{:02X}{:02X}",
                expected[0], expected[1], expected[2], raw[13], raw[14], raw[15]
            ));
        }
    }
    mismatches
}

struct AuraDevice {
    endpoint: Endpoint,
    file: File,
}

impl AuraDevice {
    fn open(endpoint: Endpoint) -> Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&endpoint.devnode)
            .map_err(|error| format!("open {}: {error}", endpoint.devnode.display()))?;
        Ok(Self { endpoint, file })
    }

    fn probe(&mut self) -> Result<(Status, Option<RunMode>, Option<RunMode>)> {
        let status = self.query_status()?;
        if status.is_desktop() {
            let primary = if status.generation >= 0x22 {
                self.query_run_mode(0x15).ok().flatten()
            } else {
                None
            };
            return Ok((status, primary, None));
        }

        let primary = self.query_run_mode(0x20).ok().flatten();
        // Capability-first extension: Armoury tries 0x15 only after a failed
        // 0x20. For generation 0x22 we also try it when 0x20 is valid but too
        // short to carry bytes 20..21, keeping both responses source-tagged.
        let need_alternate =
            status.generation == 0x22 && primary.as_ref().and_then(RunMode::effect_mask).is_none();
        let alternate = if need_alternate {
            self.query_run_mode(0x15).ok().flatten()
        } else {
            None
        };
        Ok((status, primary, alternate))
    }

    fn query_status(&mut self) -> Result<Status> {
        self.feature_transaction(b"\x5dASUS Tech.Inc.")?;
        let raw = self.feature_transaction(&[0x5d, 0x05, 0x20, 0x31, 0x00, 0x20])?;
        if raw.len() < 15 || raw[..5] != [0x5d, 0x05, 0x20, 0x31, 0x00] {
            return Err(format!("invalid 0x05 response: {}", hex(&raw)).into());
        }
        let payload_end = raw[5] as usize;
        if !(15..=raw.len()).contains(&payload_end) {
            return Err(format!(
                "invalid 0x05 payload end {payload_end} for {} bytes",
                raw.len()
            )
            .into());
        }
        let product_family = if raw[10] >= 0x23 {
            if payload_end < 18 || raw.len() < 18 {
                return Err("generation >= 0x23 status lacks product-family byte 17".into());
            }
            Some(raw[17])
        } else {
            None
        };
        Ok(Status {
            keyboard_type: raw[9],
            generation: raw[10],
            layout_id: raw[12],
            physical_regions: raw[13],
            feature_bits: raw[14],
            raw,
            payload_end,
            product_family,
        })
    }

    fn query_run_mode(&mut self, selector: u8) -> Result<Option<RunMode>> {
        let raw = self.feature_transaction(&[0x5d, 0x9e, 0x01, selector])?;
        if raw.len() >= 5 && raw[..4] == [0x5d, 0x9e, 0x01, selector] && raw[4] == 1 {
            Ok(Some(RunMode { selector, raw }))
        } else {
            Ok(None)
        }
    }

    fn feature_transaction(&mut self, request: &[u8]) -> Result<Vec<u8>> {
        if request.len() > self.endpoint.feature_len {
            return Err(format!(
                "request is longer than {}-byte Feature report",
                self.endpoint.feature_len
            )
            .into());
        }
        let mut report = vec![0u8; self.endpoint.feature_len];
        report[..request.len()].copy_from_slice(request);
        self.feature_ioctl(0x06, &mut report)?;
        report.fill(0);
        report[0] = request[0];
        let transferred = self.feature_ioctl(0x07, &mut report)?;
        if transferred > 0 && transferred <= report.len() {
            report.truncate(transferred);
        }
        Ok(report)
    }

    fn feature_ioctl(&mut self, number: u32, report: &mut [u8]) -> Result<usize> {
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

    fn write_transport_name(&self) -> String {
        match self.endpoint.output_len {
            Some(length) => format!("hidraw Output report ({length} bytes)"),
            None => format!(
                "Feature report fallback ({} bytes)",
                self.endpoint.feature_len
            ),
        }
    }

    fn send_effect_report(&mut self, logical: &[u8; LOGICAL_EFFECT_LEN]) -> Result<()> {
        if let Some(report_len) = self.endpoint.output_len {
            if report_len < logical.len() {
                return Err(format!("Output report is only {report_len} bytes").into());
            }
            let mut report = vec![0u8; report_len];
            report[..logical.len()].copy_from_slice(logical);
            self.file.write_all(&report)?;
        } else {
            if self.endpoint.feature_len < logical.len() {
                return Err("Feature report is shorter than logical command".into());
            }
            let mut report = vec![0u8; self.endpoint.feature_len];
            report[..logical.len()].copy_from_slice(logical);
            self.feature_ioctl(0x06, &mut report)?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
struct SetOptions {
    effect: Effect,
    color: [u8; 3],
    color2: Option<[u8; 3]>,
    speed: u8,
    direction: u8,
    apply: bool,
    force: bool,
    device: Option<PathBuf>,
}

impl SetOptions {
    fn parse(args: &[String]) -> Result<Self> {
        let mode = args
            .first()
            .ok_or("usage: aura-set MODE [OPTIONS] [--apply]")?;
        let effect = effect_by_name(mode).ok_or_else(|| format!("unknown Aura mode {mode:?}"))?;
        let mut options = Self {
            effect,
            color: [0xff, 0, 0],
            color2: None,
            speed: 0xeb,
            direction: 0,
            apply: false,
            force: false,
            device: None,
        };
        let mut index = 1;
        while index < args.len() {
            match args[index].as_str() {
                "--apply" => options.apply = true,
                "--force" => options.force = true,
                "--color" => {
                    index += 1;
                    options.color = parse_rgb(value(args, index, "--color")?)?;
                }
                "--color2" => {
                    index += 1;
                    options.color2 = Some(parse_rgb(value(args, index, "--color2")?)?);
                }
                "--speed" => {
                    index += 1;
                    options.speed = match value(args, index, "--speed")? {
                        "low" => 0xe1,
                        "medium" | "med" => 0xeb,
                        "high" => 0xf5,
                        other => return Err(format!("invalid speed {other:?}").into()),
                    };
                }
                "--direction" => {
                    index += 1;
                    options.direction = match value(args, index, "--direction")? {
                        "right" => 0,
                        "left" => 1,
                        "up" => 2,
                        "down" => 3,
                        other => return Err(format!("invalid direction {other:?}").into()),
                    };
                }
                "--device" => {
                    index += 1;
                    options.device = Some(PathBuf::from(value(args, index, "--device")?));
                }
                other => return Err(format!("unknown Aura option {other:?}").into()),
            }
            index += 1;
        }
        Ok(options)
    }
}

fn build_b3(options: &SetOptions, status: &Status) -> [u8; LOGICAL_EFFECT_LEN] {
    let mut report = command_report(0xb3);
    // Keep the domains typed: normal effects map once to FirmwareMode and the
    // serializer never repeats Armoury's custom FourIndex 4 -> mode 10 remap.
    report[3] = options.effect.firmware_mode;
    if !matches!(options.effect.firmware_mode, 2 | 3) {
        report[4..7].copy_from_slice(&options.color);
    }
    if matches!(options.effect.firmware_mode, 1..=3) {
        report[7] = options.speed;
    }
    report[8] = options.direction;
    if options.effect.firmware_mode == 1 {
        let one_zone_red = status.keyboard_type == 0 && status.feature_bits & 0x10 != 0;
        if !one_zone_red {
            report[9] = 1;
            report[10..13].copy_from_slice(&options.color2.unwrap_or(options.color));
        }
    }
    report
}

fn command_report(command: u8) -> [u8; LOGICAL_EFFECT_LEN] {
    let mut report = [0u8; LOGICAL_EFFECT_LEN];
    report[0] = REPORT_ID;
    report[1] = command;
    report
}

fn print_status(status: &Status) {
    row("0x05 raw", hex(&status.raw[..status.payload_end]));
    row(
        "Keyboard type",
        format!(
            "{} ({})",
            status.keyboard_type,
            keyboard_type_name(status.keyboard_type)
        ),
    );
    row("Generation", format!("0x{:02X}", status.generation));
    row(
        "Layout",
        format!("{} ({})", status.layout_id, layout_name(status.layout_id)),
    );
    row(
        "Physical regions",
        describe_regions(status.physical_regions),
    );
    row("Feature bits", describe_feature_bits(status.feature_bits));
    if let Some(family) = status.product_family {
        row(
            "Product family",
            format!("0x{family:02X} ({})", family_name(family)),
        );
    }
}

fn print_run_modes(status: &Status, primary: Option<&RunMode>, alternate: Option<&RunMode>) {
    for run in [primary, alternate].into_iter().flatten() {
        row(
            &format!("0x9E selector {:02X}", run.selector),
            hex(&run.raw[..run.raw.len().min(30)]),
        );
        if run.raw.len() >= 16 {
            row("Current effect", describe_current_effect(&run.raw));
        }
        if let Some(mask) = run.effect_mask() {
            row(
                "Firmware effect mask",
                format!("{:02X} {:02X}", mask[0], mask[1]),
            );
            let effects = if status.is_desktop() {
                decode_desktop_effect_mask(mask)
            } else {
                decode_effect_mask(mask)
            };
            row("Supported effects", effects.join(", "));
        }
        if run.raw.len() >= 20 {
            row("Intensity", intensity_name(run.raw[19]));
        }
        if run.raw.len() >= 26 {
            row("Classic power masks", hex(&run.raw[22..26]));
            row(
                "Classic power state",
                decode_classic_power([run.raw[22], run.raw[23], run.raw[24], run.raw[25]]),
            );
        }
        if run.raw.len() >= 30 {
            row("Extended AC/DC masks", hex(&run.raw[26..30]));
            row(
                "Extended AC/DC state",
                decode_extended_power([run.raw[26], run.raw[27], run.raw[28], run.raw[29]]),
            );
        }
    }
    if primary.is_none() && alternate.is_none() {
        item("0x9E is unavailable; retain this controller and use a model/static effect fallback");
    }
}

fn describe_current_effect(raw: &[u8]) -> String {
    let mode = raw[6];
    let name = EFFECTS
        .iter()
        .find(|effect| effect.firmware_mode == mode)
        .map_or("unknown", |effect| effect.name);
    format!(
        "{} (mode {}) RGB1={:02X}{:02X}{:02X} speed={} direction={} RGB2={:02X}{:02X}{:02X}",
        name,
        mode,
        raw[7],
        raw[8],
        raw[9],
        speed_name(raw[10]),
        direction_name(raw[11]),
        raw[13],
        raw[14],
        raw[15]
    )
}

fn best_effect_mask(primary: Option<&RunMode>, alternate: Option<&RunMode>) -> Option<[u8; 2]> {
    alternate
        .and_then(RunMode::effect_mask)
        .or_else(|| primary.and_then(RunMode::effect_mask))
}

fn decode_effect_mask(mask: [u8; 2]) -> Vec<&'static str> {
    EFFECTS
        .iter()
        .filter(|effect| effect_supported(**effect, mask))
        .map(|effect| effect.name)
        .collect()
}

fn decode_desktop_effect_mask(mask: [u8; 2]) -> Vec<&'static str> {
    let table = [
        (0, 0x01, "static"),
        (0, 0x02, "breathe"),
        (0, 0x04, "color-cycle"),
        (0, 0x08, "rainbow"),
        (0, 0x10, "star"),
        (0, 0x20, "rain"),
        (0, 0x40, "reactive"),
        (0, 0x80, "laser"),
        (1, 0x01, "ripple"),
        (1, 0x02, "strobing"),
        (1, 0x04, "comet"),
        (1, 0x08, "flash-dash"),
        (1, 0x20, "blade"),
        (1, 0x40, "irradiation"),
    ];
    table
        .iter()
        .filter(|(byte, bit, _)| mask[*byte] & bit != 0)
        .map(|(_, _, name)| *name)
        .collect()
}

fn effect_supported(effect: Effect, mask: [u8; 2]) -> bool {
    mask[effect.mask_byte] & effect.mask_bit != 0
}

fn effect_by_name(name: &str) -> Option<Effect> {
    EFFECTS.iter().copied().find(|effect| effect.name == name)
}

fn keyboard_type_name(value: u8) -> &'static str {
    match value {
        0 => "legacy/conditional one-zone",
        1 => "notebook topology not classified by zone dispatcher",
        2 => "four-zone",
        3 => "per-key",
        4 => "single-zone",
        208..=210 => "desktop controller",
        _ => "unknown",
    }
}

fn layout_name(value: u8) -> &'static str {
    match value {
        1 => "US",
        2 => "UK",
        3 => "JP",
        _ => "unknown",
    }
}

fn family_name(value: u8) -> &'static str {
    match value {
        0x01 => "Strix",
        0x02 => "Flow",
        0x04 => "Zephyrus",
        0x08 => "TUF",
        0x10 => "NR2301",
        0x20 => "Desktop",
        _ => "unknown",
    }
}

fn describe_regions(bits: u8) -> String {
    let table = [
        (0x01, "logo"),
        (0x02, "lightbar"),
        (0x10, "V-cut"),
        (0x20, "aero"),
        (0x40, "bump"),
        (0x80, "rear-glow"),
    ];
    describe_bits(bits, &table)
}

fn describe_feature_bits(bits: u8) -> String {
    let table = [
        (0x04, "default-color"),
        (0x08, "RGB-wheel"),
        (0x10, "one-zone-red-effect"),
        (0x40, "key-position-packet-format"),
    ];
    describe_bits(bits, &table)
}

fn describe_bits(bits: u8, table: &[(u8, &str)]) -> String {
    let mut names = table
        .iter()
        .filter(|(bit, _)| bits & bit != 0)
        .map(|(_, name)| (*name).to_owned())
        .collect::<Vec<_>>();
    let known = table.iter().fold(0u8, |mask, (bit, _)| mask | bit);
    let unknown = bits & !known;
    if unknown != 0 {
        names.push(format!("unknown=0x{unknown:02X}"));
    }
    format!("0x{bits:02X} [{}]", names.join(", "))
}

fn speed_name(value: u8) -> &'static str {
    match value {
        0xe1 => "low",
        0xeb => "medium",
        0xf5 => "high",
        _ => "unknown",
    }
}

fn direction_name(value: u8) -> &'static str {
    match value {
        0 => "right",
        1 => "left",
        2 => "up",
        3 => "down",
        _ => "unknown",
    }
}

fn intensity_name(value: u8) -> &'static str {
    match value {
        0x00 => "0",
        0x55 => "1",
        0xaa => "2",
        0xff => "3",
        _ => "unknown",
    }
}

fn decode_classic_power(bytes: [u8; 4]) -> String {
    let fields = [
        (0, 0x01, "boot.logo"),
        (0, 0x02, "boot.keyboard"),
        (0, 0x04, "awake.logo"),
        (0, 0x08, "awake.keyboard"),
        (0, 0x10, "sleep.logo"),
        (0, 0x20, "sleep.keyboard"),
        (0, 0x40, "shutdown.logo"),
        (0, 0x80, "shutdown.keyboard"),
        (1, 0x01, "awake.aero"),
        (1, 0x02, "boot.lightbar"),
        (1, 0x04, "awake.lightbar"),
        (1, 0x08, "sleep.lightbar"),
        (1, 0x10, "shutdown.lightbar"),
        (2, 0x01, "boot.v-cut"),
        (2, 0x02, "awake.v-cut"),
        (2, 0x04, "sleep.v-cut"),
        (2, 0x08, "shutdown.v-cut"),
        (2, 0x10, "boot.bump"),
        (2, 0x20, "awake.bump"),
        (2, 0x40, "sleep.bump"),
        (2, 0x80, "shutdown.bump"),
        (3, 0x01, "boot.rear-glow"),
        (3, 0x02, "awake.rear-glow"),
        (3, 0x04, "sleep.rear-glow"),
        (3, 0x08, "shutdown.rear-glow"),
    ];
    let enabled = fields
        .iter()
        .filter(|(byte, bit, _)| bytes[*byte] & bit != 0)
        .map(|(_, _, name)| *name)
        .collect::<Vec<_>>();
    let known = [0xff, 0x1f, 0xff, 0x0f];
    let unknown = bytes
        .iter()
        .zip(known)
        .enumerate()
        .filter_map(|(index, (value, known))| {
            let extra = *value & !known;
            (extra != 0).then(|| format!("byte{index}.unknown=0x{extra:02X}"))
        })
        .collect::<Vec<_>>();
    let mut output = enabled.join(", ");
    if !unknown.is_empty() {
        if !output.is_empty() {
            output.push_str(", ");
        }
        output.push_str(&unknown.join(", "));
    }
    if output.is_empty() {
        "none of the known bits enabled".into()
    } else {
        output
    }
}

fn decode_extended_power(bytes: [u8; 4]) -> String {
    if bytes[0] & 0x01 == 0 {
        return "extended format not present".into();
    }
    let fields = [
        (0, 0x02, "AC.keyboard"),
        (0, 0x04, "AC.logo"),
        (0, 0x08, "AC.lightbar"),
        (0, 0x10, "AC.aero"),
        (0, 0x40, "AC.v-cut"),
        (0, 0x80, "AC.rear-glow"),
        (1, 0x01, "AC.wheel"),
        (1, 0x02, "AC.bump"),
        (2, 0x02, "DC.keyboard"),
        (2, 0x04, "DC.logo"),
        (2, 0x08, "DC.lightbar"),
        (2, 0x10, "DC.aero"),
        (2, 0x40, "DC.v-cut"),
        (2, 0x80, "DC.rear-glow"),
        (3, 0x01, "DC.wheel"),
        (3, 0x02, "DC.bump"),
    ];
    let mut output = fields
        .iter()
        .filter(|(byte, bit, _)| bytes[*byte] & bit != 0)
        .map(|(_, _, name)| *name)
        .collect::<Vec<_>>()
        .join(", ");
    let known = [0xdf, 0x03, 0xde, 0x03];
    let unknown = bytes
        .iter()
        .zip(known)
        .enumerate()
        .filter_map(|(index, (value, known))| {
            let extra = *value & !known;
            (extra != 0).then(|| format!("byte{index}.unknown=0x{extra:02X}"))
        })
        .collect::<Vec<_>>();
    if !unknown.is_empty() {
        if !output.is_empty() {
            output.push_str(", ");
        }
        output.push_str(&unknown.join(", "));
    }
    output
}

fn parse_rgb(value: &str) -> Result<[u8; 3]> {
    let value = value.strip_prefix('#').unwrap_or(value);
    if value.len() != 6 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!("RGB colour must be exactly RRGGBB, got {value:?}").into());
    }
    Ok([
        u8::from_str_radix(&value[0..2], 16)?,
        u8::from_str_radix(&value[2..4], 16)?,
        u8::from_str_radix(&value[4..6], 16)?,
    ])
}

fn value<'a>(args: &'a [String], index: usize, option: &str) -> Result<&'a str> {
    args.get(index)
        .map(String::as_str)
        .ok_or_else(|| format!("{option} requires a value").into())
}

fn endpoint_summary(endpoint: &Endpoint) -> String {
    format!(
        "{} {:04X}:{:04X} if={} Feature={} Output={} Input={} parent={}",
        endpoint.devnode.display(),
        endpoint.vendor,
        endpoint.product,
        endpoint.interface.as_deref().unwrap_or("?"),
        endpoint.feature_len,
        endpoint.output_len.map_or("-".into(), |v| v.to_string()),
        endpoint.input_len.map_or("-".into(), |v| v.to_string()),
        endpoint.physical_parent
    )
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn parse_hid_id(uevent: &str) -> Option<(u16, u16)> {
    let value = uevent
        .lines()
        .find_map(|line| line.strip_prefix("HID_ID="))?;
    let mut fields = value.split(':');
    fields.next()?;
    let vendor = u32::from_str_radix(fields.next()?, 16).ok()? as u16;
    let product = u32::from_str_radix(fields.next()?, 16).ok()? as u16;
    Some((vendor, product))
}

pub(crate) fn usb_identity_from_path(path: &Path) -> (Option<String>, String) {
    for component in path.components().rev() {
        let text = component.as_os_str().to_string_lossy();
        if let Some((parent, interface)) = text.split_once(":1.") {
            return (Some(interface.to_owned()), parent.to_owned());
        }
    }
    (None, "unknown".into())
}

#[derive(Default)]
pub(crate) struct ReportLengths {
    pub input: Option<usize>,
    pub output: Option<usize>,
    pub feature: Option<usize>,
}

pub(crate) fn report_lengths(descriptor: &[u8], selected_id: u8) -> ReportLengths {
    #[derive(Clone, Copy, Default)]
    struct Globals {
        size: usize,
        count: usize,
        id: u8,
    }
    let mut index = 0usize;
    let mut global = Globals::default();
    let mut stack = Vec::new();
    let mut bits = [0usize; 3];
    while index < descriptor.len() {
        let prefix = descriptor[index];
        index += 1;
        if prefix == 0xfe {
            let Some(size) = descriptor.get(index).copied() else {
                break;
            };
            let Some(next) = index.checked_add(2 + size as usize) else {
                break;
            };
            if next > descriptor.len() {
                break;
            }
            index = next;
            continue;
        }
        let size = match prefix & 3 {
            0 => 0,
            1 => 1,
            2 => 2,
            _ => 4,
        };
        let Some(end) = index.checked_add(size) else {
            break;
        };
        if end > descriptor.len() {
            break;
        }
        let value = descriptor[index..end]
            .iter()
            .enumerate()
            .fold(0usize, |out, (shift, byte)| {
                out | (*byte as usize) << (shift * 8)
            });
        match prefix & 0xfc {
            0x74 => global.size = value,
            0x84 => global.id = value as u8,
            0x94 => global.count = value,
            0xa4 => stack.push(global),
            0xb4 => {
                if let Some(saved) = stack.pop() {
                    global = saved
                }
            }
            0x80 if global.id == selected_id => {
                bits[0] = bits[0].saturating_add(global.size.saturating_mul(global.count))
            }
            0x90 if global.id == selected_id => {
                bits[1] = bits[1].saturating_add(global.size.saturating_mul(global.count))
            }
            0xb0 if global.id == selected_id => {
                bits[2] = bits[2].saturating_add(global.size.saturating_mul(global.count))
            }
            _ => {}
        }
        index = end;
    }
    let length =
        |value: usize| (value > 0).then(|| value.div_ceil(8) + usize::from(selected_id != 0));
    ReportLengths {
        input: length(bits[0]),
        output: length(bits[1]),
        feature: length(bits[2]),
    }
}

pub(crate) fn hidraw_ioctl(direction: u32, number: u32, length: usize) -> usize {
    const TYPE_SHIFT: u32 = 8;
    const SIZE_SHIFT: u32 = 16;
    const DIR_SHIFT: u32 = 30;
    ((direction << DIR_SHIFT)
        | ((b'H' as u32) << TYPE_SHIFT)
        | number
        | ((length as u32) << SIZE_SHIFT)) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(keyboard_type: u8, feature_bits: u8) -> Status {
        Status {
            raw: vec![],
            payload_end: 18,
            keyboard_type,
            generation: 0x23,
            layout_id: 1,
            physical_regions: 0,
            feature_bits,
            product_family: Some(2),
        }
    }

    fn options(effect: &str) -> SetOptions {
        SetOptions {
            effect: effect_by_name(effect).unwrap(),
            color: [0x12, 0x34, 0x56],
            color2: None,
            speed: 0xf5,
            direction: 1,
            apply: false,
            force: false,
            device: None,
        }
    }

    #[test]
    fn parses_all_report_lengths_for_5d() {
        let descriptor = [
            0x85, 0x5d, 0x75, 0x08, 0x95, 0x1f, 0x81, 0x00, 0x95, 0x3f, 0x91, 0x00, 0xb1, 0x00,
        ];
        let lengths = report_lengths(&descriptor, 0x5d);
        assert_eq!(lengths.input, Some(32));
        assert_eq!(lengths.output, Some(64));
        assert_eq!(lengths.feature, Some(64));
    }

    #[test]
    fn decodes_firmware_effect_mask() {
        assert_eq!(
            decode_effect_mask([0x07, 0x02]),
            ["static", "breathe", "color-cycle", "strobing"]
        );
    }

    #[test]
    fn color_cycle_zeroes_rgb_and_encodes_speed() {
        let report = build_b3(&options("color-cycle"), &status(4, 0));
        assert_eq!(report[3], 2);
        assert_eq!(&report[4..7], &[0, 0, 0]);
        assert_eq!(report[7], 0xf5);
    }

    #[test]
    fn normal_star_stays_firmware_mode_four() {
        assert_eq!(build_b3(&options("star"), &status(4, 0))[3], 4);
    }

    #[test]
    fn static_encodes_primary_rgb() {
        assert_eq!(
            &build_b3(&options("static"), &status(4, 0))[4..7],
            &[0x12, 0x34, 0x56]
        );
    }

    #[test]
    fn validates_only_effect_fields_with_confirmed_semantics() {
        let mut raw = [0u8; 16];
        let options = options("color-cycle");
        raw[6] = options.effect.firmware_mode;
        raw[10] = options.speed;
        raw[11] = 3;
        assert!(effect_readback_mismatches(&raw, &options, &status(4, 0)).is_empty());

        raw[10] = 0xe1;
        assert_eq!(
            effect_readback_mismatches(&raw, &options, &status(4, 0)).len(),
            1
        );
    }

    #[test]
    fn ioctl_numbers_match_linux_x86_64() {
        assert_eq!(hidraw_ioctl(3, 0x06, 64), 0xc0404806);
        assert_eq!(hidraw_ioctl(3, 0x07, 64), 0xc0404807);
    }

    #[test]
    fn decodes_all_known_power_mask_fields() {
        assert_eq!(
            decode_classic_power([0xaa, 0, 0, 0]),
            "boot.keyboard, awake.keyboard, sleep.keyboard, shutdown.keyboard"
        );
        assert_eq!(
            decode_extended_power([0xff, 0x03, 0x01, 0]),
            "AC.keyboard, AC.logo, AC.lightbar, AC.aero, AC.v-cut, AC.rear-glow, AC.wheel, AC.bump, byte0.unknown=0x20, byte2.unknown=0x01"
        );
    }
}
