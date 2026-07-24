use crate::Result;

// Matrix/AniMe direct HID (reconstructed, not tested)
// Slash direct HID (reconstructed, not tested)

pub fn matrix_setting(report_id: u8, command: u8, enabled: bool) -> Result<Vec<u8>> {
    if !matches!(command, 0xc3 | 0xc4) {
        return Err("Matrix setting command must be C3 or C4".into());
    }
    Ok(vec![
        report_id,
        command,
        0x01,
        if enabled { 0 } else { 0x80 },
    ])
}

pub fn matrix_mode(report_id: u8, mode: u8) -> Vec<u8> {
    vec![report_id, 0xc0, 0x04, mode, 0x00]
}

pub fn matrix_ga401_led(report_id: u8) -> Vec<u8> {
    vec![report_id, 0xbc, 0, 0, 0]
}

pub fn matrix_power(
    report_id: u8,
    start: bool,
    shutdown: bool,
    sleep: bool,
    save: bool,
) -> Vec<u8> {
    let mask = ((start as u8) << 3) | ((shutdown as u8) << 2) | ((sleep as u8) << 1) | save as u8;
    vec![report_id, 0xc5, mask]
}

pub fn parse_matrix_power(raw: &[u8], report_id: u8) -> Result<[bool; 4]> {
    if raw.get(..2) != Some(&[report_id, 0xc6]) || raw.len() < 3 {
        return Err("invalid Matrix C6 response".into());
    }
    let mask = raw[2];
    Ok([mask & 8 != 0, mask & 4 != 0, mask & 2 != 0, mask & 1 != 0])
}

pub fn slash_support_request(report_id: u8) -> Vec<u8> {
    vec![report_id, 0xd1, 0x01, 0x00, 0x01]
}

pub fn parse_slash_support(raw: &[u8], report_id: u8) -> Result<bool> {
    if raw.get(..5) != Some(slash_support_request(report_id).as_slice()) || raw.len() < 6 {
        return Err("invalid Slash support response".into());
    }
    Ok(raw[5] & 1 != 0)
}

pub fn slash_mapping_request(report_id: u8, event: u8) -> Vec<u8> {
    vec![report_id, 0xd2, 0x02, 0x01, 0x08, event]
}

pub fn parse_slash_mapping(raw: &[u8], report_id: u8, event: u8) -> Result<bool> {
    let request = slash_mapping_request(report_id, event);
    if !raw.starts_with(&request) || raw.len() < 7 {
        return Err("invalid Slash mapping response".into());
    }
    Ok(raw[6] != 0)
}

pub fn slash_assignment(report_id: u8, caller_payload: &[u8]) -> Vec<u8> {
    let mut report = vec![report_id, 0xd3, 0x03, 0x01, 0x08];
    report.extend_from_slice(caller_payload);
    report
}

pub fn slash_trigger(report_id: u8, event: u8) -> Vec<u8> {
    vec![report_id, 0xd4, 0, 0, 1, event]
}

pub fn slash_stop_software(report_id: u8, ac: u8) -> Vec<u8> {
    vec![report_id, 0xd7, 0, 0, 1, ac]
}

pub fn slash_power_saving(report_id: u8, enabled: bool, threshold: u16) -> Vec<u8> {
    vec![
        report_id,
        0xd5,
        0,
        0,
        3,
        if enabled { 0 } else { 0x80 },
        encode_threshold(threshold),
    ]
}

pub fn slash_master(report_id: u8, selector: u8, enabled: bool) -> Vec<u8> {
    let state = if enabled { 0 } else { 0x80 };
    if selector == 0 {
        vec![report_id, 0xd8, 0, 0, 2, 0xa5, state]
    } else {
        vec![report_id, 0xd8, selector, 0, 1, state]
    }
}

pub fn slash_effect_table_query(report_id: u8) -> Vec<u8> {
    vec![report_id, 0xd2, 0x03, 0, 0x0c]
}

pub fn slash_power_saving_query(report_id: u8) -> Vec<u8> {
    vec![report_id, 0xd5, 0, 1, 3]
}

pub fn parse_slash_power_saving(raw: &[u8], report_id: u8) -> Result<(bool, u16)> {
    if !raw.starts_with(&slash_power_saving_query(report_id)) || raw.len() < 7 {
        return Err("invalid Slash power-saving response".into());
    }
    Ok((raw[5] == 0, decode_threshold(raw[6])))
}

pub fn slash_uuid_query(report_id: u8, page: u8) -> Vec<u8> {
    vec![report_id, 0xd2, 0x01, page, 0x40]
}

pub fn slash_uuid_frames(
    report_id: u8,
    page: u8,
    records: &[[u8; 7]],
    report_len: usize,
) -> Result<Vec<Vec<u8>>> {
    if report_len < 63 {
        return Err("Slash UUID frame requires Feature report through byte 62".into());
    }
    if records.is_empty() {
        return Ok(Vec::new());
    }
    let frame_count = records.len().div_ceil(8);
    if frame_count > u8::MAX as usize {
        return Err("too many Slash records".into());
    }
    let mut frames = Vec::with_capacity(frame_count);
    for frame_index in 0..frame_count {
        let first = frame_index * 8;
        let last = (first + 8).min(records.len());
        let mut report = vec![0u8; report_len];
        report[..6].copy_from_slice(&[report_id, 0xd3, 0x01, page, 0x40, frame_count as u8]);
        report[6] = frame_index as u8;
        for (slot, record) in records[first..last].iter().enumerate() {
            let offset = 7 + slot * 7;
            report[offset..offset + 7].copy_from_slice(record);
        }
        if frame_index + 1 == frame_count {
            // Literal Armoury behavior: a full final group has remainder zero,
            // therefore byte 4 becomes 8 rather than 0x40.
            report[4] = (7 * (records.len() % 8) + 8) as u8;
        }
        frames.push(report);
    }
    Ok(frames)
}

fn encode_threshold(value: u16) -> u8 {
    match value {
        10 | 20 | 30 | 40 | 50 => value as u8,
        100 => 0xff,
        _ => 20,
    }
}

fn decode_threshold(value: u8) -> u16 {
    match value {
        0xff => 100,
        10 | 20 | 30 | 40 | 50 => value as u16,
        _ => 20,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matrix_power_round_trip() {
        let command = matrix_power(0x5d, true, false, true, false);
        assert_eq!(command, [0x5d, 0xc5, 0x0a]);
        assert_eq!(
            parse_matrix_power(&[0x5d, 0xc6, 0x0a], 0x5d).unwrap(),
            [true, false, true, false]
        );
    }

    #[test]
    fn slash_boolean_encoding_is_inverted_on_wire() {
        assert_eq!(slash_master(0x5d, 1, true), [0x5d, 0xd8, 1, 0, 1, 0]);
        assert_eq!(
            slash_master(0x5d, 0, false),
            [0x5d, 0xd8, 0, 0, 2, 0xa5, 0x80]
        );
    }

    #[test]
    fn slash_threshold_table_matches_firmware_bytes() {
        assert_eq!(slash_power_saving(0x5d, true, 100)[6], 0xff);
        assert_eq!(slash_power_saving(0x5d, true, 77)[6], 20);
        assert_eq!(
            parse_slash_power_saving(&[0x5d, 0xd5, 0, 1, 3, 0, 0xff], 0x5d).unwrap(),
            (true, 100)
        );
    }

    #[test]
    fn slash_frames_have_eight_seven_byte_records() {
        let records = (0..9).map(|value| [value; 7]).collect::<Vec<_>>();
        let frames = slash_uuid_frames(0x5d, 2, &records, 64).unwrap();
        assert_eq!(frames.len(), 2);
        assert_eq!(&frames[0][..7], &[0x5d, 0xd3, 1, 2, 0x40, 2, 0]);
        assert_eq!(&frames[0][7..14], &[0; 7]);
        assert_eq!(&frames[1][..7], &[0x5d, 0xd3, 1, 2, 15, 2, 1]);
        assert_eq!(&frames[1][7..14], &[8; 7]);
    }
}
