use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::Result;
use crate::aura;
use crate::output::{item, row, section};
use crate::sysfs::{basename, read_bytes, read_trim, sorted_dirs, sorted_entries};

const ASUS_USB_VENDOR: u16 = 0x0b05;
const ASUS_PCI_SUBSYSTEM_VENDOR: u16 = 0x1043;

#[derive(Clone, Debug)]
struct UsbDevice {
    product: u16,
}

pub fn print_inventory() -> Result<()> {
    let usb = usb_inventory();
    hid_inventory();
    pci_inventory();
    block_inventory();
    i2c_inventory();
    kernel_inventory();
    capability_summary(&usb)?;
    Ok(())
}

fn usb_inventory() -> Vec<UsbDevice> {
    section("ASUS USB devices (passive)");
    let root = Path::new("/sys/bus/usb/devices");
    let entries = sorted_dirs(root);
    let mut devices = Vec::new();
    for path in &entries {
        if read_hex_u16(path.join("idVendor")) != Some(ASUS_USB_VENDOR) {
            continue;
        }
        let Some(product) = read_hex_u16(path.join("idProduct")) else {
            continue;
        };
        let sysname = basename(path);
        let name = read_trim(path.join("product")).unwrap_or_else(|| "unnamed".into());
        let serial = read_trim(path.join("serial")).unwrap_or_else(|| "-".into());
        let class = read_trim(path.join("bDeviceClass")).unwrap_or_else(|| "??".into());
        let speed = read_trim(path.join("speed")).unwrap_or_else(|| "?".into());
        row(
            &sysname,
            format!("0B05:{product:04X} {name}; class={class}, speed={speed}M, serial={serial}"),
        );

        let prefix = format!("{sysname}:");
        for interface in &entries {
            let interface_name = basename(interface);
            if !interface_name.starts_with(&prefix) {
                continue;
            }
            let class = read_trim(interface.join("bInterfaceClass")).unwrap_or_else(|| "??".into());
            let subclass =
                read_trim(interface.join("bInterfaceSubClass")).unwrap_or_else(|| "??".into());
            let protocol =
                read_trim(interface.join("bInterfaceProtocol")).unwrap_or_else(|| "??".into());
            let driver =
                link_basename(interface.join("driver")).unwrap_or_else(|| "unbound".into());
            item(format!(
                "{interface_name}: class/subclass/protocol={class}/{subclass}/{protocol}, driver={driver}"
            ));
        }
        devices.push(UsbDevice { product });
    }
    if devices.is_empty() {
        item("none");
    }
    devices
}

fn hid_inventory() {
    section("ASUS HID collections (passive)");
    let mut groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for class in sorted_dirs("/sys/class/hidraw") {
        let device = class.join("device");
        let uevent = read_trim(device.join("uevent")).unwrap_or_default();
        let Some((vendor, product)) = parse_hid_id(&uevent) else {
            continue;
        };
        if vendor != ASUS_USB_VENDOR {
            continue;
        }
        let descriptor = read_bytes(device.join("report_descriptor")).unwrap_or_default();
        let ids = report_ids(&descriptor)
            .into_iter()
            .map(|id| format!("{id:02X}"))
            .collect::<Vec<_>>()
            .join(",");
        let name = uevent_value(&uevent, "HID_NAME").unwrap_or("unknown");
        let phys = uevent_value(&uevent, "HID_PHYS").unwrap_or("-");
        let parent = physical_parent(&device);
        groups.entry(parent).or_default().push(format!(
            "/dev/{} {vendor:04X}:{product:04X} name={name}, phys={phys}, descriptor={} bytes, report_ids=[{ids}]",
            basename(&class),
            descriptor.len()
        ));
    }
    if groups.is_empty() {
        item("none");
        return;
    }
    for (parent, mut interfaces) in groups {
        interfaces.sort();
        row("Physical parent", parent);
        for interface in interfaces {
            item(interface);
        }
    }
}

fn pci_inventory() {
    section("GPU/eGPU and ASUS PCI functions (passive)");
    let mut found = false;
    for path in sorted_dirs("/sys/bus/pci/devices") {
        let class = read_trim(path.join("class")).unwrap_or_default();
        let subsystem_vendor = read_hex_u16(path.join("subsystem_vendor"));
        if !class.starts_with("0x03") && subsystem_vendor != Some(ASUS_PCI_SUBSYSTEM_VENDOR) {
            continue;
        }
        found = true;
        let vendor = read_trim(path.join("vendor")).unwrap_or_else(|| "?".into());
        let device = read_trim(path.join("device")).unwrap_or_else(|| "?".into());
        let subsystem_device =
            read_trim(path.join("subsystem_device")).unwrap_or_else(|| "?".into());
        let driver = link_basename(path.join("driver")).unwrap_or_else(|| "unbound".into());
        let runtime = read_trim(path.join("power/runtime_status")).unwrap_or_else(|| "?".into());
        row(
            &basename(&path),
            format!(
                "vendor={vendor} device={device} class={class} subsystem={subsystem_device} driver={driver} runtime={runtime}"
            ),
        );
    }
    if !found {
        item("none");
    }

    for connector in sorted_entries("/sys/class/drm") {
        if read_trim(connector.join("status")).as_deref() == Some("connected") {
            row(
                "Connected display",
                format!(
                    "{} modes={}",
                    basename(&connector),
                    read_trim(connector.join("modes"))
                        .unwrap_or_default()
                        .replace('\n', ",")
                ),
            );
        }
    }
}

fn block_inventory() {
    section("ASUS external storage / SCSI candidates (passive)");
    let mut found = false;
    for block in sorted_entries("/sys/class/block") {
        let device = block.join("device");
        let vendor = read_trim(device.join("vendor")).unwrap_or_default();
        let model = read_trim(device.join("model")).unwrap_or_default();
        let canonical = fs::canonicalize(&device).unwrap_or_else(|_| device.clone());
        let asus_usb =
            ancestor_usb_id(&canonical).is_some_and(|(vendor, _)| vendor == ASUS_USB_VENDOR);
        if !asus_usb && !vendor.to_ascii_lowercase().contains("asus") {
            continue;
        }
        found = true;
        let revision = read_trim(device.join("rev")).unwrap_or_else(|| "?".into());
        let usb = ancestor_usb_id(&canonical)
            .map(|(vendor, product)| format!("{vendor:04X}:{product:04X}"))
            .unwrap_or_else(|| "-".into());
        row(
            &basename(&block),
            format!("vendor={vendor}, model={model}, rev={revision}, usb={usb}"),
        );
    }
    if !found {
        item("none");
    }
    row(
        "Probe rule",
        "no vendor SCSI CDB is sent unless an exact product backend is selected",
    );
}

fn i2c_inventory() {
    section("I2C/SMBus candidates (passive; no bus scan)");
    let mut found = false;
    for device in sorted_dirs("/sys/bus/i2c/devices") {
        let Some(name) = read_trim(device.join("name")) else {
            continue;
        };
        found = true;
        let driver = link_basename(device.join("driver")).unwrap_or_else(|| "unbound".into());
        row(&basename(&device), format!("{name}; driver={driver}"));
    }
    if !found {
        item("none");
    }
    row(
        "Safety",
        "DeviceHalDetect register/signature contracts are not recovered; blind SMBus probing is disabled",
    );
}

fn kernel_inventory() {
    section("Linux kernel capability providers");
    let attr_root = Path::new("/sys/class/firmware-attributes/asus-armoury/attributes");
    for dir in sorted_dirs(attr_root) {
        let current = dir.join("current_value");
        let value = read_trim(&current).unwrap_or_else(|| "?".into());
        let writable = fs::metadata(&current)
            .map(|metadata| metadata.permissions().mode() & 0o222 != 0)
            .unwrap_or(false);
        let choices = read_trim(dir.join("possible_values")).or_else(|| {
            let min = read_trim(dir.join("min_value"))?;
            let max = read_trim(dir.join("max_value"))?;
            let step = read_trim(dir.join("scalar_increment")).unwrap_or_else(|| "?".into());
            Some(format!("{min}..{max} step {step}"))
        });
        row(
            &format!("firmware.{}", basename(&dir)),
            format!(
                "current={value}, writable={writable}, range={}",
                choices.as_deref().unwrap_or("not exported")
            ),
        );
    }

    list_named_class("hwmon", "/sys/class/hwmon", "name");
    list_named_class("led", "/sys/class/leds", "max_brightness");
    list_named_class("backlight", "/sys/class/backlight", "max_brightness");
    list_named_class("power_supply", "/sys/class/power_supply", "type");
    list_sound_cards();
}

fn capability_summary(usb: &[UsbDevice]) -> Result<()> {
    section("Armoury hardware classes");
    let aura = aura::discover_endpoints()?;
    row(
        "Notebook/desktop Aura",
        if aura.is_empty() {
            "not present: no ASUS HID Feature Report ID 0x5D".into()
        } else {
            format!(
                "{} descriptor candidate(s); run sudo ... aura-probe for firmware-confirmed type/family",
                aura.len()
            )
        },
    );

    let has_pid = |pid| usb.iter().any(|device| device.product == pid);
    row(
        "AniMe Matrix / Slash",
        if has_pid(0x193b) || has_pid(0x19b6) {
            "passive candidate present; PID 19B6 is ambiguous, initialization is never sent during discovery"
        } else {
            "not present"
        },
    );
    row(
        "XG/eGPU dock HID",
        if has_pid(0x1970) || has_pid(0x1a9a) {
            "static RID 0x5E backend candidate present; an explicit validated query is required"
        } else {
            "not present"
        },
    );
    row(
        "External Aura storage",
        if has_pid(0x1932) {
            "ROG Strix Arion static SCSI backend candidate present; no live readback protocol"
        } else {
            "not present"
        },
    );
    row(
        "Motherboard/DRAM/M.2/AIO",
        "passive USB/PCI/I2C/hwmon candidates above; low-level DeviceHalDetect register contracts remain unresolved",
    );
    row(
        "Unify/Omni peripherals",
        "ASUS HID candidates are listed, but children are not published without a validated topology reply",
    );
    row(
        "Display/audio peripherals",
        "DRM/backlight/ALSA capabilities are kernel-confirmed; GameVisual/OLED/vendor DSP are separate unresolved backends",
    );
    Ok(())
}

fn list_named_class(label: &str, root: &str, property: &str) {
    for path in sorted_entries(root) {
        let value = read_trim(path.join(property)).unwrap_or_else(|| "?".into());
        row(&format!("{label}.{}", basename(&path)), value);
    }
}

fn list_sound_cards() {
    for path in sorted_entries("/sys/class/sound") {
        let name = basename(&path);
        if !name.starts_with("card")
            || !name[4..]
                .chars()
                .all(|character| character.is_ascii_digit())
        {
            continue;
        }
        let id = read_trim(path.join("id")).unwrap_or_else(|| "?".into());
        row(&format!("sound.{name}"), id);
    }
}

fn parse_hid_id(uevent: &str) -> Option<(u16, u16)> {
    let value = uevent_value(uevent, "HID_ID")?;
    let mut fields = value.split(':');
    fields.next()?;
    Some((
        u32::from_str_radix(fields.next()?, 16).ok()? as u16,
        u32::from_str_radix(fields.next()?, 16).ok()? as u16,
    ))
}

fn uevent_value<'a>(uevent: &'a str, key: &str) -> Option<&'a str> {
    let prefix = format!("{key}=");
    uevent.lines().find_map(|line| line.strip_prefix(&prefix))
}

fn report_ids(descriptor: &[u8]) -> BTreeSet<u8> {
    let mut ids = BTreeSet::new();
    let mut index = 0;
    while index < descriptor.len() {
        let prefix = descriptor[index];
        if prefix == 0xfe {
            let length = descriptor.get(index + 1).copied().unwrap_or(0) as usize;
            index = index.saturating_add(3 + length);
            continue;
        }
        let size = match prefix & 0x03 {
            0 => 0,
            1 => 1,
            2 => 2,
            _ => 4,
        };
        if prefix == 0x85
            && let Some(id) = descriptor.get(index + 1)
        {
            ids.insert(*id);
        }
        index = index.saturating_add(1 + size);
    }
    ids
}

fn physical_parent(path: &Path) -> String {
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    for component in canonical.components().rev() {
        let value = component.as_os_str().to_string_lossy();
        if let Some((parent, _)) = value.split_once(":1.") {
            return parent.to_owned();
        }
    }
    read_trim(path.join("uevent"))
        .and_then(|uevent| uevent_value(&uevent, "HID_PHYS").map(str::to_owned))
        .unwrap_or_else(|| "unresolved".into())
}

fn ancestor_usb_id(path: &Path) -> Option<(u16, u16)> {
    for ancestor in path.ancestors() {
        let vendor = read_hex_u16(ancestor.join("idVendor"));
        let product = read_hex_u16(ancestor.join("idProduct"));
        if let (Some(vendor), Some(product)) = (vendor, product) {
            return Some((vendor, product));
        }
    }
    None
}

fn read_hex_u16(path: impl AsRef<Path>) -> Option<u16> {
    let value = read_trim(path)?;
    u16::from_str_radix(value.trim_start_matches("0x"), 16).ok()
}

fn link_basename(path: PathBuf) -> Option<String> {
    let target = fs::read_link(path).ok()?;
    Some(basename(&target))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_report_ids_without_treating_payload_as_items() {
        let descriptor = [0x06, 0x31, 0xff, 0x85, 0x5d, 0x95, 0x3f, 0xb1, 0x02];
        assert_eq!(report_ids(&descriptor), BTreeSet::from([0x5d]));
    }

    #[test]
    fn parses_asus_hid_id() {
        assert_eq!(
            parse_hid_id("HID_ID=0003:00000B05:000019B6\nHID_NAME=ASUS"),
            Some((0x0b05, 0x19b6))
        );
    }
}
