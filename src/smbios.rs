use std::collections::BTreeMap;
use std::fs;

use crate::Result;
use crate::output::{row, section};

const DMI_TABLE: &str = "/sys/firmware/dmi/tables/DMI";

#[derive(Debug, Default)]
struct DecodedSmbios {
    bios_vendor: Option<String>,
    bios_version: Option<String>,
    bios_date: Option<String>,
    board_manufacturer: Option<String>,
    board_product: Option<String>,
    board_version: Option<String>,
    board_serial: Option<String>,
    chassis_manufacturer: Option<String>,
    chassis_type: Option<u8>,
    chassis_version: Option<String>,
    chassis_serial: Option<String>,
    type40: BTreeMap<String, Vec<u8>>,
}

pub fn print_smbios() -> Result<()> {
    section("SMBIOS decoded with Armoury Type 40 rules");
    let raw = match fs::read(DMI_TABLE) {
        Ok(raw) => raw,
        Err(error) => {
            row("Raw table", format!("unavailable: {error} ({DMI_TABLE})"));
            row(
                "Run with",
                "sudo armoury-linux-probe full-probe (table is normally root-only)",
            );
            return Ok(());
        }
    };
    let decoded = decode_table(&raw)?;
    row("Raw table", format!("{} bytes from {DMI_TABLE}", raw.len()));
    row("BIOS vendor", value(&decoded.bios_vendor));
    row("BIOS version", value(&decoded.bios_version));
    row("BIOS date", value(&decoded.bios_date));
    row("Board manufacturer", value(&decoded.board_manufacturer));
    row("Board product", value(&decoded.board_product));
    row("Board version", value(&decoded.board_version));
    row("Board serial", value(&decoded.board_serial));
    row("Chassis manufacturer", value(&decoded.chassis_manufacturer));
    row(
        "Chassis type",
        decoded
            .chassis_type
            .map(|kind| format!("{kind} ({})", chassis_name(kind)))
            .unwrap_or_else(|| "not present".into()),
    );
    row("Chassis version", value(&decoded.chassis_version));
    row("Chassis serial", value(&decoded.chassis_serial));

    for key in ["PRODUCT_LINE", "PRODUCT_SKU", "YEAR", "FEATURES"] {
        match decoded.type40.get(key) {
            Some(bytes) => row(
                &format!("Type 40 {key}"),
                format!("{} (raw {})", decode_type40_value(key, bytes), hex(bytes)),
            ),
            None => row(&format!("Type 40 {key}"), "not present"),
        }
    }

    let line = decoded
        .type40
        .get("PRODUCT_LINE")
        .and_then(|value| value.first())
        .copied();
    let sku = decoded
        .type40
        .get("PRODUCT_SKU")
        .and_then(|value| value.first())
        .copied();
    if let (Some(line), Some(sku)) = (line, sku) {
        let code = u16::from(line) + 10 * u16::from(sku);
        row("ASUS product code", code);
        row("Product line", product_line_name(line));
        row("Product SKU", product_sku_name(sku));
        row("Sub-brand", sub_brand_name(sku));
    }
    Ok(())
}

fn value(value: &Option<String>) -> &str {
    value.as_deref().unwrap_or("not present")
}

fn decode_table(raw: &[u8]) -> Result<DecodedSmbios> {
    let mut decoded = DecodedSmbios::default();
    let mut offset = 0usize;
    while offset + 4 <= raw.len() {
        let kind = raw[offset];
        let length = raw[offset + 1] as usize;
        if length < 4 || offset + length > raw.len() {
            return Err(format!("invalid SMBIOS structure at offset {offset:#x}").into());
        }
        let formatted = &raw[offset..offset + length];
        let strings_start = offset + length;
        let Some(strings_end) = find_double_nul(raw, strings_start) else {
            return Err(format!("unterminated SMBIOS strings at offset {offset:#x}").into());
        };
        let strings = parse_strings(&raw[strings_start..strings_end]);
        match kind {
            0 => decode_type0(formatted, &strings, &mut decoded),
            2 => decode_type2(formatted, &strings, &mut decoded),
            3 => decode_type3(formatted, &strings, &mut decoded),
            40 => decode_type40(formatted, &strings, &mut decoded),
            127 => break,
            _ => {}
        }
        offset = strings_end + 2;
    }
    Ok(decoded)
}

fn decode_type0(formatted: &[u8], strings: &[String], out: &mut DecodedSmbios) {
    out.bios_vendor = string_field(formatted, 4, strings);
    out.bios_version = string_field(formatted, 5, strings);
    out.bios_date = string_field(formatted, 8, strings);
}

fn decode_type2(formatted: &[u8], strings: &[String], out: &mut DecodedSmbios) {
    out.board_manufacturer = string_field(formatted, 4, strings);
    out.board_product = string_field(formatted, 5, strings);
    out.board_version = string_field(formatted, 6, strings);
    out.board_serial = string_field(formatted, 7, strings);
}

fn decode_type3(formatted: &[u8], strings: &[String], out: &mut DecodedSmbios) {
    out.chassis_manufacturer = string_field(formatted, 4, strings);
    out.chassis_type = formatted.get(5).map(|value| value & 0x7f);
    out.chassis_version = string_field(formatted, 6, strings);
    out.chassis_serial = string_field(formatted, 7, strings);
}

fn decode_type40(formatted: &[u8], strings: &[String], out: &mut DecodedSmbios) {
    let Some(&count) = formatted.get(4) else {
        return;
    };
    let mut offset = 5usize;
    for _ in 0..count {
        let Some(&length) = formatted.get(offset) else {
            break;
        };
        let length = length as usize;
        if length < 5 || offset + length > formatted.len() {
            break;
        }
        let entry = &formatted[offset..offset + length];
        let name = string_by_index(entry[4], strings);
        if let Some(name) = name {
            out.type40.insert(name.to_owned(), entry[5..].to_vec());
        }
        offset += length;
    }
}

fn string_field(formatted: &[u8], offset: usize, strings: &[String]) -> Option<String> {
    string_by_index(*formatted.get(offset)?, strings).map(str::to_owned)
}

fn string_by_index(index: u8, strings: &[String]) -> Option<&str> {
    if index == 0 {
        None
    } else {
        strings.get(index as usize - 1).map(String::as_str)
    }
}

fn find_double_nul(raw: &[u8], start: usize) -> Option<usize> {
    (start..raw.len().saturating_sub(1)).find(|&index| raw[index] == 0 && raw[index + 1] == 0)
}

fn parse_strings(raw: &[u8]) -> Vec<String> {
    raw.split(|byte| *byte == 0)
        .filter(|bytes| !bytes.is_empty())
        .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
        .collect()
}

fn decode_type40_value(name: &str, bytes: &[u8]) -> String {
    match name {
        "PRODUCT_LINE" | "PRODUCT_SKU" if !bytes.is_empty() => bytes[0].to_string(),
        "YEAR" if bytes.len() >= 2 => u16::from_le_bytes([bytes[0], bytes[1]]).to_string(),
        "FEATURES" if bytes.len() >= 4 => format!(
            "0x{:08X}",
            u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
        ),
        _ => "unknown encoding".into(),
    }
}

fn product_line_name(value: u8) -> &'static str {
    match value {
        0 => "Motherboard",
        1 => "Server",
        2 => "WS",
        3 => "AIO",
        4 => "Desktop",
        5 => "Notebook",
        6 => "Mini PC",
        _ => "Unknown",
    }
}

fn product_sku_name(value: u8) -> &'static str {
    match value {
        0 => "PRIME",
        1 => "ROG",
        2 => "TUF",
        3 => "TUF-Gaming",
        4 => "ROG-Strix",
        5 => "XU",
        6 => "Pro",
        7 => "ProArt",
        _ => "Unknown",
    }
}

fn sub_brand_name(value: u8) -> &'static str {
    match value {
        0 | 5 | 6 => "ASUS",
        1 | 4 => "ROG",
        2 | 3 => "TUF",
        7 => "PROART",
        _ => "UNKNOWN",
    }
}

fn chassis_name(value: u8) -> &'static str {
    match value {
        3 => "desktop",
        8 => "portable",
        9 => "laptop",
        10 => "notebook",
        14 => "sub-notebook",
        30 => "tablet",
        31 => "convertible",
        32 => "detachable",
        _ => "other/unknown",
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
    fn parses_asus_type40_entries() {
        let mut formatted = vec![40, 33, 0, 0, 4];
        formatted.extend([6, 0, 0, 0, 1, 5]);
        formatted.extend([6, 0, 0, 0, 2, 1]);
        formatted.extend([7, 0, 0, 0, 3, 0xe8, 0x07]);
        formatted.extend([9, 0, 0, 0, 4, 0x78, 0x56, 0x34, 0x12]);
        formatted.extend(b"PRODUCT_LINE\0PRODUCT_SKU\0YEAR\0FEATURES\0\0");
        formatted.extend([127, 4, 0, 0, 0, 0]);
        let decoded = decode_table(&formatted).unwrap();
        assert_eq!(decoded.type40["PRODUCT_LINE"], [5]);
        assert_eq!(decoded.type40["PRODUCT_SKU"], [1]);
        assert_eq!(decode_type40_value("YEAR", &decoded.type40["YEAR"]), "2024");
        assert_eq!(
            decode_type40_value("FEATURES", &decoded.type40["FEATURES"]),
            "0x12345678"
        );
    }
}
