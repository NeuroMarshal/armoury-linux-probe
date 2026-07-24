use std::path::PathBuf;

use crate::Result;
use crate::aura::{Endpoint, discover_endpoints};
use crate::hid_feature::FeatureDevice;
use crate::output::{item, row, section};

const REPORT_ID: u8 = 0x5d;
const STATUS_REQUEST: [u8; 6] = [0x5d, 0x05, 0x20, 0x31, 0x00, 0x10];

pub fn run(args: &[String]) -> Result<()> {
    match args.first().map(String::as_str).unwrap_or("probe") {
        "probe" | "show" => probe(args),
        "set" => set_single(args),
        "bulk" => set_bulk(args),
        other => Err(format!("unknown hotkeys command {other:?}").into()),
    }
}

fn probe(args: &[String]) -> Result<()> {
    let endpoints = selected_endpoints(args)?;
    if endpoints.is_empty() {
        item("no ASUS Feature Report 0x5D endpoint found");
        return Ok(());
    }
    for endpoint in endpoints {
        section(&format!("Hotkeys {}", endpoint.devnode.display()));
        let device = FeatureDevice::open(&endpoint.devnode, REPORT_ID, endpoint.feature_len)?;
        let status = device.query(&STATUS_REQUEST)?;
        let capability = parse_capability(&status)?;
        row("Generation", format!("0x{:02X}", capability.generation));
        row(
            "Custom hotkeys",
            if capability.supported {
                "supported"
            } else {
                "not advertised"
            },
        );
        row("Status raw", hex(&status));
        if !capability.supported {
            continue;
        }
        let layout = device.query(&[REPORT_ID, 0x9f, 0x01, 0])?;
        let positions = parse_layout(&layout)?;
        row("Key positions", describe_positions(&positions));
        row("Layout raw", hex(&layout));
        let config = device.query(&[REPORT_ID, 0x9f, 0x02, 0])?;
        let assignments = parse_config(&config, &positions)?;
        row("Current assignments", describe_assignments(&assignments));
        row("Config raw", hex(&config));
    }
    Ok(())
}

fn set_single(args: &[String]) -> Result<()> {
    let key: u8 = parse_number(args.get(1).ok_or(
        "usage: hotkeys set KEY_INDEX FUNCTION_ID [--device PATH] [--apply --allow-no-readback]",
    )?)?;
    let function: u8 = parse_number(args.get(2).ok_or("missing FUNCTION_ID")?)?;
    if function > 0x17 {
        return Err("FUNCTION_ID must be 0..0x17".into());
    }
    let packet = single_assignment(key, function);
    apply_packets(args, &[packet], "single custom-hotkey assignment")
}

fn set_bulk(args: &[String]) -> Result<()> {
    let encoded = args.get(1).ok_or(
        "usage: hotkeys bulk FUNCTION:KEY,... [--device PATH] [--apply --allow-no-readback]",
    )?;
    let mut assignments = Vec::new();
    for pair in encoded.split(',') {
        let (function, key) = pair
            .split_once(':')
            .ok_or("bulk assignments must be FUNCTION:KEY")?;
        let function = parse_number(function)?;
        if function > 0x17 {
            return Err("FUNCTION_ID must be 0..0x17".into());
        }
        assignments.push((function, parse_number(key)?));
    }
    let packets = bulk_assignments(&assignments)?;
    apply_packets(args, &packets, "bulk custom-hotkey assignments")
}

fn apply_packets(args: &[String], packets: &[Vec<u8>], operation: &str) -> Result<()> {
    section("Custom-hotkey write");
    row("Operation", operation);
    for (index, packet) in packets.iter().enumerate() {
        row(&format!("Packet {index}"), hex(packet));
    }
    let apply = args.iter().any(|arg| arg == "--apply");
    row("Mode", if apply { "APPLY" } else { "DRY RUN" });
    if !apply {
        return Ok(());
    }
    if !args.iter().any(|arg| arg == "--allow-no-readback") {
        return Err(
            "hotkey writes have no acknowledgement/readback; add --allow-no-readback".into(),
        );
    }
    let endpoint = select_one(args)?;
    let device = FeatureDevice::open(&endpoint.devnode, REPORT_ID, endpoint.feature_len)?;
    let capability = parse_capability(&device.query(&STATUS_REQUEST)?)?;
    if !capability.supported {
        return Err("endpoint does not advertise custom-hotkey support".into());
    }
    for packet in packets {
        device.set(packet)?;
    }
    row("Transport", "all SetFeature calls succeeded");
    row(
        "Firmware acceptance",
        "Unknown: Armoury performs no acknowledgement/readback",
    );
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Capability {
    generation: u8,
    supported: bool,
}

fn parse_capability(raw: &[u8]) -> Result<Capability> {
    if raw.len() < 11 || raw[..5] != STATUS_REQUEST[..5] {
        return Err("invalid custom-hotkey status response".into());
    }
    let generation = raw[10];
    let supported = if generation >= 0x22 {
        raw.get(15).is_some_and(|value| value & 1 != 0)
    } else {
        raw.get(6).is_some_and(|value| value & 2 != 0)
    };
    Ok(Capability {
        generation,
        supported,
    })
}

fn parse_layout(raw: &[u8]) -> Result<Vec<u8>> {
    require_prefix(raw, &[REPORT_ID, 0x9f, 0x01, 0])?;
    let count = *raw.get(4).ok_or("short custom-hotkey layout response")? as usize;
    Ok(raw
        .get(5..5 + count)
        .ok_or("custom-hotkey layout count exceeds response")?
        .to_vec())
}

fn describe_positions(positions: &[u8]) -> String {
    positions
        .iter()
        .map(|position| {
            format!(
                "0x{position:02X}({})",
                if *position < 0x20 {
                    "horizontal"
                } else {
                    "vertical"
                }
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn parse_config(raw: &[u8], positions: &[u8]) -> Result<Vec<(u8, u8)>> {
    require_prefix(raw, &[REPORT_ID, 0x9f, 0x02, 0])?;
    let count = *raw.get(4).ok_or("short custom-hotkey config response")? as usize;
    if count != positions.len() {
        return Err(format!(
            "config count {count} does not match layout count {}",
            positions.len()
        )
        .into());
    }
    let functions = raw
        .get(5..5 + count)
        .ok_or("custom-hotkey config count exceeds response")?;
    Ok(positions
        .iter()
        .copied()
        .zip(functions.iter().copied())
        .collect())
}

fn describe_assignments(assignments: &[(u8, u8)]) -> String {
    assignments
        .iter()
        .map(|(position, function)| format!("position 0x{position:02X} -> function {function}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn single_assignment(key_index: u8, function_id: u8) -> Vec<u8> {
    vec![REPORT_ID, 0x9f, 0x03, 0x01, key_index, function_id]
}

fn bulk_assignments(assignments: &[(u8, u8)]) -> Result<Vec<Vec<u8>>> {
    if assignments.is_empty() {
        return Err("at least one hotkey assignment is required".into());
    }
    Ok(assignments
        .chunks(16)
        .map(|chunk| {
            let mut packet = vec![REPORT_ID, 0x9f, 0x03, chunk.len() as u8];
            for (function_id, key_index) in chunk {
                packet.extend_from_slice(&[*function_id, *key_index]);
            }
            packet
        })
        .collect())
}

fn selected_endpoints(args: &[String]) -> Result<Vec<Endpoint>> {
    let selected = option_value(args, "--device").map(PathBuf::from);
    Ok(discover_endpoints()?
        .into_iter()
        .filter(|endpoint| {
            selected
                .as_ref()
                .is_none_or(|path| endpoint.devnode == *path)
        })
        .collect())
}

fn select_one(args: &[String]) -> Result<Endpoint> {
    match selected_endpoints(args)?.as_slice() {
        [endpoint] => Ok(endpoint.clone()),
        [] => Err("no matching Feature Report 0x5D endpoint".into()),
        _ => Err("multiple endpoints; select one with --device /dev/hidrawN".into()),
    }
}

fn option_value<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.windows(2)
        .find(|pair| pair[0] == name)
        .map(|pair| pair[1].as_str())
}

fn parse_number<T>(value: &str) -> Result<T>
where
    T: TryFrom<u64>,
{
    let number = if let Some(hex) = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        u64::from_str_radix(hex, 16)?
    } else {
        value.parse()?
    };
    T::try_from(number).map_err(|_| format!("numeric value {value:?} is out of range").into())
}

fn require_prefix(raw: &[u8], prefix: &[u8]) -> Result<()> {
    if raw.starts_with(prefix) {
        Ok(())
    } else {
        Err(format!("response prefix mismatch: expected {}", hex(prefix)).into())
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn support_bit_depends_on_generation() {
        let mut modern = [0u8; 16];
        modern[..5].copy_from_slice(&STATUS_REQUEST[..5]);
        modern[10] = 0x22;
        modern[15] = 1;
        assert!(parse_capability(&modern).unwrap().supported);

        let mut legacy = [0u8; 11];
        legacy[..5].copy_from_slice(&STATUS_REQUEST[..5]);
        legacy[10] = 0x21;
        legacy[6] = 2;
        assert!(parse_capability(&legacy).unwrap().supported);
    }

    #[test]
    fn parses_bounded_layout() {
        assert_eq!(
            parse_layout(&[0x5d, 0x9f, 1, 0, 3, 1, 2, 0x20]).unwrap(),
            [1, 2, 0x20]
        );
        assert!(parse_layout(&[0x5d, 0x9f, 1, 0, 3, 1]).is_err());
    }

    #[test]
    fn config_functions_follow_layout_order() {
        let positions = [3, 4, 5, 6];
        assert_eq!(
            parse_config(&[0x5d, 0x9f, 2, 0, 4, 2, 3, 1, 4], &positions).unwrap(),
            [(3, 2), (4, 3), (5, 1), (6, 4)]
        );
    }

    #[test]
    fn single_and_bulk_have_the_observed_field_order() {
        assert_eq!(single_assignment(4, 7), [0x5d, 0x9f, 3, 1, 4, 7]);
        let bulk = bulk_assignments(&[(7, 4), (8, 5)]).unwrap();
        assert_eq!(bulk[0], [0x5d, 0x9f, 3, 2, 7, 4, 8, 5]);
    }

    #[test]
    fn bulk_chunks_at_sixteen_records() {
        let assignments = (0..17).map(|value| (1, value)).collect::<Vec<_>>();
        let packets = bulk_assignments(&assignments).unwrap();
        assert_eq!(packets.len(), 2);
        assert_eq!(packets[0][3], 16);
        assert_eq!(packets[1][3], 1);
    }
}
