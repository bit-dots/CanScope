use canscope_core::CanFrame;

use crate::error::DbcError;
use crate::types::{ByteOrder, Dbc, DbcMessage, DecodedSignal, SigValType, SigValueType};

impl Dbc {
    pub fn decode_frame(&self, frame: &CanFrame) -> Result<Vec<DecodedSignal>, DbcError> {
        if frame.dlc > 64 || (!frame.is_fd && frame.dlc > 8) {
            return Err(DbcError::InvalidFrameData {
                can_id: frame.can_id,
                reason: format!("invalid payload length {} for frame", frame.dlc),
            });
        }

        if frame.is_fd && frame.is_remote {
            return Err(DbcError::InvalidFrameData {
                can_id: frame.can_id,
                reason: "CAN FD does not support remote frames".to_string(),
            });
        }

        if frame.is_remote || frame.is_error {
            return Ok(Vec::new());
        }

        let msg = match self.message_index.get(&(frame.can_id, frame.is_extended)) {
            Some(&idx) => &self.messages[idx],
            None => return Ok(Vec::new()),
        };

        decode_message(msg, frame)
    }

    pub fn get_message(&self, can_id: u32) -> Option<&DbcMessage> {
        self.get_message_for_frame(can_id, false)
            .or_else(|| self.get_message_for_frame(can_id, true))
    }

    pub fn get_message_for_frame(&self, can_id: u32, is_extended: bool) -> Option<&DbcMessage> {
        self.message_index
            .get(&(can_id, is_extended))
            .map(|&idx| &self.messages[idx])
    }

    pub fn merge_messages(&mut self, other: &Self, override_existing: bool) -> usize {
        let mut conflict_count = 0;
        for message in &other.messages {
            let key = (message.can_id, message.is_extended);
            if let Some(&index) = self.message_index.get(&key) {
                let existing = &self.messages[index];
                let existing_signal_count = existing.signals.len();
                let incoming_signal_count = message.signals.len();
                if existing != message && existing_signal_count == incoming_signal_count {
                    conflict_count += 1;
                }
                if incoming_signal_count > existing_signal_count
                    || (incoming_signal_count == existing_signal_count && override_existing)
                {
                    self.messages[index] = message.clone();
                }
            } else {
                self.message_index.insert(key, self.messages.len());
                self.messages.push(message.clone());
            }
        }
        conflict_count
    }
}

fn decode_message(msg: &DbcMessage, frame: &CanFrame) -> Result<Vec<DecodedSignal>, DbcError> {
    let mut result = Vec::with_capacity(msg.signals.len());

    let payload = frame.payload();
    let mux_val = resolve_multiplexor(msg, payload);

    for sig in &msg.signals {
        if !should_decode(&sig.multiplexer, mux_val) {
            continue;
        }

        let Some(raw) = extract_raw(payload, sig) else {
            continue;
        };

        let physical = raw_to_physical(raw, sig);

        let mask = if sig.bit_length >= 64 {
            u64::MAX
        } else {
            (1u64 << sig.bit_length) - 1
        };
        let unsigned_raw = raw & mask;
        let label = sig.value_descriptions.get(&(unsigned_raw as u32)).cloned();

        result.push(DecodedSignal {
            name: sig.name.clone(),
            raw_value: raw,
            physical_value: physical,
            unit: sig.unit.clone(),
            label,
            comment: sig.comment.clone(),
        });
    }

    Ok(result)
}

fn resolve_multiplexor(msg: &DbcMessage, payload: &[u8]) -> Option<u32> {
    for sig in &msg.signals {
        if sig.multiplexer == crate::types::Multiplexer::Multiplexor {
            let raw = extract_raw(payload, sig)?;
            let mask = if sig.bit_length >= 64 {
                u64::MAX
            } else {
                (1u64 << sig.bit_length) - 1
            };
            return Some((raw & mask) as u32);
        }
    }
    None
}

fn should_decode(mux: &crate::types::Multiplexer, mux_val: Option<u32>) -> bool {
    match mux {
        crate::types::Multiplexer::None | crate::types::Multiplexer::Multiplexor => true,
        crate::types::Multiplexer::Multiplexed(expected) => mux_val == Some(*expected),
    }
}

fn extract_raw(payload: &[u8], sig: &crate::types::DbcSignal) -> Option<u64> {
    let bit_sequence = match sig.byte_order {
        ByteOrder::Motorola => motorola_bit_sequence(sig.start_bit as u32, sig.bit_length as u32),
        ByteOrder::Intel => intel_bit_sequence(sig.start_bit as u32, sig.bit_length as u32),
    };

    let mut raw = 0u64;
    for (i, &(byte_idx, bit_idx)) in bit_sequence.iter().enumerate() {
        let bit_val = (payload.get(byte_idx)? >> bit_idx) & 1;
        match sig.byte_order {
            ByteOrder::Motorola => raw = (raw << 1) | bit_val as u64,
            ByteOrder::Intel => raw |= (bit_val as u64) << i,
        }
    }

    if sig.value_type == SigValueType::Signed {
        Some(sign_extend(raw, sig.bit_length))
    } else {
        Some(raw)
    }
}

fn motorola_bit_sequence(start_bit: u32, length: u32) -> Vec<(usize, usize)> {
    let mut bits = Vec::with_capacity(length as usize);
    let mut byte_idx = (start_bit / 8) as usize;
    let mut bit_idx = start_bit % 8;
    for _ in 0..length {
        bits.push((byte_idx, bit_idx as usize));
        if bit_idx == 0 {
            byte_idx += 1;
            bit_idx = 7;
        } else {
            bit_idx -= 1;
        }
    }
    bits
}

fn intel_bit_sequence(start_bit: u32, length: u32) -> Vec<(usize, usize)> {
    let mut bits = Vec::with_capacity(length as usize);
    for i in 0..length {
        let byte_offset = i / 8;
        let bit_offset = i % 8;
        let bit_pos = start_bit + byte_offset * 8 + bit_offset;
        let byte_idx = (bit_pos / 8) as usize;
        let bit_idx = (bit_pos % 8) as usize;
        bits.push((byte_idx, bit_idx));
    }
    bits
}

fn sign_extend(raw: u64, bit_length: u8) -> u64 {
    let bit_len = bit_length as u32;
    if bit_len == 0 || bit_len >= 64 {
        return raw;
    }
    let sign_mask = 1u64 << (bit_len - 1);
    if raw & sign_mask != 0 {
        raw | (!0u64 << bit_len)
    } else {
        raw
    }
}

fn raw_to_physical(raw: u64, sig: &crate::types::DbcSignal) -> f64 {
    if sig.factor == 0.0 {
        return sig.offset;
    }

    match (sig.val_type, sig.value_type) {
        (Some(SigValType::Float32), _) => {
            f32::from_bits(raw as u32) as f64 * sig.factor + sig.offset
        }
        (Some(SigValType::Double64), _) => f64::from_bits(raw) * sig.factor + sig.offset,
        _ => {
            let base = match sig.value_type {
                SigValueType::Unsigned => raw as f64,
                SigValueType::Signed => raw as i64 as f64,
            };
            base * sig.factor + sig.offset
        }
    }
}

#[cfg(test)]
mod tests {
    use canscope_core::CanFrame;

    use crate::parser::parse_dbc;

    fn make_frame(can_id: u32, data: &[u8]) -> CanFrame {
        let mut frame_data = [0u8; 64];
        let len = data.len().min(64);
        frame_data[..len].copy_from_slice(&data[..len]);
        CanFrame {
            timestamp: 0.0,
            bus_id: 0,
            can_id,
            is_extended: false,
            is_remote: false,
            is_fd: false,
            is_brs: false,
            is_error: false,
            is_tx: false,
            dlc: len as u8,
            data: frame_data,
        }
    }

    fn write_temp_dbc(name: &str, content: &str) -> String {
        let dir = std::env::temp_dir();
        let path = dir.join(format!(
            "canscope_test_{}_{}.dbc",
            std::process::id(),
            name
        ));
        std::fs::write(&path, content).unwrap();
        path.to_string_lossy().to_string()
    }

    #[test]
    fn decode_intel_unsigned() {
        let dbc_content = r#"VERSION ""

BU_: BCM

BO_ 256 EngineData: 8 BCM
 SG_ EngineSpeed : 0|16@1+ (1,0) [0|65535] "rpm" IC
 SG_ EngineTemp : 16|8@1+ (1,-40) [-40|215] "degC" IC

"#;
        let path = write_temp_dbc("decode_intel", dbc_content);
        let dbc = parse_dbc(&path).unwrap();

        let frame = make_frame(256, &[0x34, 0x12, 0x64, 0x00, 0x00, 0x00, 0x00, 0x00]);
        let signals = dbc.decode_frame(&frame).unwrap();

        assert_eq!(signals.len(), 2);

        let speed = &signals[0];
        assert_eq!(speed.name, "EngineSpeed");
        assert_eq!(speed.raw_value, 0x1234);
        assert!((speed.physical_value - 4660.0).abs() < 0.01);
        assert_eq!(speed.unit, "rpm");

        let temp = &signals[1];
        assert_eq!(temp.name, "EngineTemp");
        assert_eq!(temp.raw_value, 0x64);
        assert!((temp.physical_value - 60.0).abs() < 0.01);
        assert_eq!(temp.unit, "degC");
    }

    #[test]
    fn decode_intel_signal_across_byte_boundary() {
        let dbc_content = r#"BO_ 256 Msg: 2 ECU
 SG_ Value : 4|12@1+ (1,0) [0|4095] "" ECU
"#;
        let dbc = parse_dbc(&write_temp_dbc("intel_cross_byte", dbc_content)).unwrap();
        let signals = dbc.decode_frame(&make_frame(256, &[0xA0, 0xBC])).unwrap();

        assert_eq!(signals[0].raw_value, 0xBCA);
    }

    #[test]
    fn does_not_decode_bits_beyond_the_actual_payload() {
        let dbc_content = r#"BO_ 256 Msg: 2 ECU
 SG_ Present : 0|8@1+ (1,0) [0|255] "" ECU
 SG_ Missing : 8|8@1+ (1,0) [0|255] "" ECU
"#;
        let dbc = parse_dbc(&write_temp_dbc("truncated_payload", dbc_content)).unwrap();
        let signals = dbc.decode_frame(&make_frame(256, &[0x5A])).unwrap();

        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].name, "Present");
        assert_eq!(signals[0].raw_value, 0x5A);
    }

    #[test]
    fn decodes_ieee754_float32_and_float64() {
        let dbc_content = r#"BO_ 256 Msg: 12 ECU
 SG_ Single : 0|32@1+ (1,0) [-1|1] "" ECU
 SG_ Double : 32|64@1+ (1,0) [-1|1] "" ECU
SIG_VALTYPE_ 256 Single : 1;
SIG_VALTYPE_ 256 Double : 2;
"#;
        let dbc = parse_dbc(&write_temp_dbc("float_types", dbc_content)).unwrap();
        let mut bytes = [0u8; 12];
        bytes[..4].copy_from_slice(&12.5f32.to_bits().to_le_bytes());
        bytes[4..].copy_from_slice(&(-123.25f64).to_bits().to_le_bytes());
        let mut frame = make_frame(256, &bytes);
        frame.is_fd = true;
        let signals = dbc.decode_frame(&frame).unwrap();

        assert_eq!(signals[0].physical_value, 12.5);
        assert_eq!(signals[1].physical_value, -123.25);
    }

    #[test]
    fn decodes_signed_motorola_signal_across_byte_boundary() {
        let dbc_content = r#"BO_ 256 Msg: 2 ECU
 SG_ Value : 7|12@0- (1,0) [-2048|2047] "" ECU
"#;
        let dbc = parse_dbc(&write_temp_dbc("signed_motorola_cross_byte", dbc_content)).unwrap();
        let signals = dbc.decode_frame(&make_frame(256, &[0xFF, 0xF0])).unwrap();

        assert_eq!(signals[0].raw_value as i64, -1);
        assert_eq!(signals[0].physical_value, -1.0);
    }

    #[test]
    fn does_not_select_a_multiplexed_signal_when_mux_is_truncated() {
        let dbc_content = r#"BO_ 256 Msg: 2 ECU
 SG_ Mux M : 0|4@1+ (1,0) [0|15] "" ECU
 SG_ Value m0 : 8|8@1+ (1,0) [0|255] "" ECU
"#;
        let dbc = parse_dbc(&write_temp_dbc("truncated_mux", dbc_content)).unwrap();
        let signals = dbc.decode_frame(&make_frame(256, &[])).unwrap();

        assert!(signals.is_empty());
    }

    #[test]
    fn does_not_decode_remote_frames_as_zero_data() {
        let dbc_content = r#"BO_ 256 Msg: 1 ECU
 SG_ Value : 0|8@1+ (1,0) [0|255] "" ECU
"#;
        let dbc = parse_dbc(&write_temp_dbc("remote_frame", dbc_content)).unwrap();
        let mut frame = make_frame(256, &[]);
        frame.is_remote = true;

        assert!(dbc.decode_frame(&frame).unwrap().is_empty());
    }

    #[test]
    fn rejects_invalid_frame_lengths_and_canfd_remote_frames() {
        let dbc = parse_dbc(&write_temp_dbc("invalid_frame", "BO_ 256 Msg: 8 ECU\n")).unwrap();
        let mut frame = make_frame(256, &[]);
        frame.dlc = 9;
        assert!(matches!(
            dbc.decode_frame(&frame),
            Err(crate::error::DbcError::InvalidFrameData { .. })
        ));

        frame.dlc = 0;
        frame.is_fd = true;
        frame.is_remote = true;
        assert!(matches!(
            dbc.decode_frame(&frame),
            Err(crate::error::DbcError::InvalidFrameData { .. })
        ));
    }

    #[test]
    fn decodes_standard_and_extended_frames_with_same_id_separately() {
        let dbc_content = r#"VERSION ""

BU_: ECU

BO_ 256 StandardMessage: 8 ECU
 SG_ Signal : 0|8@1+ (1,0) [0|255] "" ECU
BO_ 2147483904 ExtendedMessage: 8 ECU
 SG_ Signal : 0|8@1+ (1,0) [0|255] "" ECU
CM_ BO_ 256 "standard comment";
CM_ BO_ 2147483904 "extended comment";
CM_ SG_ 256 Signal "standard signal";
CM_ SG_ 2147483904 Signal "extended signal";
VAL_ 256 Signal 1 "standard";
VAL_ 2147483904 Signal 2 "extended";

"#;
        let path = write_temp_dbc("frame_format", dbc_content);
        let dbc = parse_dbc(&path).unwrap();

        assert_eq!(dbc.messages.len(), 2);
        assert!(!dbc.messages[0].is_extended);
        assert!(dbc.messages[1].is_extended);
        assert_eq!(dbc.messages[0].comment.as_deref(), Some("standard comment"));
        assert_eq!(dbc.messages[1].comment.as_deref(), Some("extended comment"));

        let standard = dbc.decode_frame(&make_frame(256, &[1])).unwrap();
        let mut extended_frame = make_frame(256, &[2]);
        extended_frame.is_extended = true;
        let extended = dbc.decode_frame(&extended_frame).unwrap();

        assert_eq!(standard[0].label.as_deref(), Some("standard"));
        assert_eq!(extended[0].label.as_deref(), Some("extended"));
    }

    #[test]
    fn merge_messages_applies_policy_only_to_matching_frame_format() {
        let first = parse_dbc(&write_temp_dbc(
            "merge_first",
            "BO_ 256 First: 8 ECU\n SG_ FirstSignal : 0|8@1+ (1,0) [0|255] \"\" ECU\n",
        ))
        .unwrap();
        let later = parse_dbc(&write_temp_dbc(
            "merge_later",
            "BO_ 256 Later: 8 ECU\n SG_ LaterSignal : 0|8@1+ (1,0) [0|255] \"\" ECU\nBO_ 2147483904 Extended: 8 ECU\n SG_ ExtendedSignal : 0|8@1+ (1,0) [0|255] \"\" ECU\n",
        ))
        .unwrap();

        let mut later_wins = first.clone();
        assert_eq!(later_wins.merge_messages(&later, true), 1);
        assert_eq!(later_wins.messages.len(), 2);
        assert_eq!(
            later_wins.get_message_for_frame(256, false).unwrap().name,
            "Later"
        );
        assert_eq!(
            later_wins.get_message_for_frame(256, true).unwrap().name,
            "Extended"
        );

        let mut first_wins = first;
        assert_eq!(first_wins.merge_messages(&later, false), 1);
        assert_eq!(
            first_wins.get_message_for_frame(256, false).unwrap().name,
            "First"
        );
        assert_eq!(
            first_wins.get_message_for_frame(256, true).unwrap().name,
            "Extended"
        );
    }

    #[test]
    fn merge_messages_prefers_the_definition_with_more_signals() {
        let generic = parse_dbc(&write_temp_dbc(
            "merge_generic",
            "BO_ 1208 DKM_Log_4B8: 64 ECU\n SG_ DKM_Log1 : 7|64@0+ (1,0) [0|18446744073709551615] \"\" ECU\n",
        ))
        .unwrap();
        let detailed = parse_dbc(&write_temp_dbc(
            "merge_detailed",
            "BO_ 1208 DKM_0x4B8: 64 ECU\n SG_ x4B8_FOB2_Battery : 0|8@1+ (1,0) [0|255] \"\" ECU\n SG_ x4B8_FOB1_Battery : 8|8@1+ (1,0) [0|255] \"\" ECU\n",
        ))
        .unwrap();

        let mut generic_first = generic.clone();
        assert_eq!(generic_first.merge_messages(&detailed, false), 0);
        assert_eq!(
            generic_first
                .get_message_for_frame(1208, false)
                .unwrap()
                .name,
            "DKM_0x4B8"
        );

        let mut detailed_first = detailed;
        assert_eq!(detailed_first.merge_messages(&generic, true), 0);
        assert_eq!(
            detailed_first
                .get_message_for_frame(1208, false)
                .unwrap()
                .name,
            "DKM_0x4B8"
        );
    }

    #[test]
    fn merge_messages_prefers_a_signal_definition_over_an_empty_message() {
        let empty = parse_dbc(&write_temp_dbc(
            "merge_empty",
            "BO_ 256 Placeholder: 8 ECU\n",
        ))
        .unwrap();
        let detailed = parse_dbc(&write_temp_dbc(
            "merge_nonempty",
            "BO_ 256 Detailed: 8 ECU\n SG_ Signal : 0|8@1+ (1,0) [0|255] \"\" ECU\n",
        ))
        .unwrap();

        let mut merged = empty;
        assert_eq!(merged.merge_messages(&detailed, false), 0);
        assert_eq!(
            merged.get_message_for_frame(256, false).unwrap().name,
            "Detailed"
        );
    }

    #[test]
    fn decode_motorola_unsigned() {
        let dbc_content = r#"VERSION ""

BU_: ABS

BO_ 512 ABS_Data: 6 ABS
 SG_ WheelSpeed : 0|12@0+ (0.1,0) [0|409.5] "km/h" IC

"#;
        let path = write_temp_dbc("decode_motorola", dbc_content);
        let dbc = parse_dbc(&path).unwrap();

        let frame = make_frame(512, &[0x01, 0x00, 0x20, 0x00, 0x00, 0x00]);
        let signals = dbc.decode_frame(&frame).unwrap();

        assert_eq!(signals.len(), 1);
        let ws = &signals[0];
        assert_eq!(ws.raw_value, 0x801);
        assert!((ws.physical_value - 204.9).abs() < 0.01);
    }

    #[test]
    fn decodes_motorola_signal_from_asc_example() {
        let dbc_content = r#"VERSION ""

BU_: DKM

BO_ 1117 DKM_BLE4: 8 DKM
 SG_ DKM_BLEKeyNum : 6|3@0+ (1,0) [0|7] "" Vector__XXX

"#;
        let path = write_temp_dbc("motorola_asc_example", dbc_content);
        let dbc = parse_dbc(&path).unwrap();

        let frame = make_frame(1117, &[0x20, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
        let signals = dbc.decode_frame(&frame).unwrap();

        assert_eq!(signals[0].name, "DKM_BLEKeyNum");
        assert_eq!(signals[0].raw_value, 2);
        assert_eq!(signals[0].physical_value, 2.0);
    }

    #[test]
    fn decode_signed() {
        let dbc_content = r#"VERSION ""

BU_: BCM

BO_ 256 Msg1: 8 BCM
 SG_ SignedVal : 0|8@1- (1,0) [-128|127] "" IC

"#;
        let path = write_temp_dbc("decode_signed", dbc_content);
        let dbc = parse_dbc(&path).unwrap();

        let frame_neg = make_frame(256, &[0xFF, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
        let signals = dbc.decode_frame(&frame_neg).unwrap();
        assert_eq!(signals[0].raw_value as i64, -1i64);
        assert!((signals[0].physical_value - -1.0).abs() < 0.01);

        let frame_pos = make_frame(256, &[0x2A, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
        let signals = dbc.decode_frame(&frame_pos).unwrap();
        assert_eq!(signals[0].raw_value, 42);
        assert!((signals[0].physical_value - 42.0).abs() < 0.01);
    }

    #[test]
    fn decode_unknown_id() {
        let dbc_content = r#"VERSION ""

BU_: BCM

BO_ 256 Msg1: 8 BCM
 SG_ Val : 0|8@1+ (1,0) [0|255] "" IC

"#;
        let path = write_temp_dbc("decode_unknown", dbc_content);
        let dbc = parse_dbc(&path).unwrap();

        let frame = make_frame(0x999, &[0x42]);
        let signals = dbc.decode_frame(&frame).unwrap();
        assert!(signals.is_empty());
    }

    #[test]
    fn decode_with_value_labels() {
        let dbc_content = r#"VERSION ""

BU_: BCM

BO_ 256 Msg1: 1 BCM
 SG_ State : 0|2@1+ (1,0) [0|3] "" IC

VAL_ 256 State 0 "Off" 1 "On" 2 "Error" 3 "Reserved" ;

"#;
        let path = write_temp_dbc("decode_labels", dbc_content);
        let dbc = parse_dbc(&path).unwrap();

        let frame = make_frame(256, &[0x02]);
        let signals = dbc.decode_frame(&frame).unwrap();

        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].raw_value, 2);
        assert_eq!(signals[0].label.as_deref(), Some("Error"));
    }

    #[test]
    fn decode_includes_signal_comment() {
        let dbc_content = r#"BO_ 256 Msg: 1 ECU
 SG_ Value : 0|8@1+ (1,0) [0|255] "" ECU
CM_ SG_ 256 Value "Bluetooth key count";
"#;
        let dbc = parse_dbc(&write_temp_dbc("signal_comment", dbc_content)).unwrap();
        let signals = dbc.decode_frame(&make_frame(256, &[2])).unwrap();

        assert_eq!(
            signals[0].comment.as_deref(),
            Some("Bluetooth key count")
        );
    }

    #[test]
    fn decode_signed_with_value_labels() {
        let dbc_content = r#"VERSION ""

BU_: BCM

BO_ 256 Msg1: 1 BCM
 SG_ Level : 0|8@1- (1,0) [-128|127] "" IC

VAL_ 256 Level 255 "Error" 0 "OK" 1 "Warning" ;

"#;
        let path = write_temp_dbc("decode_signed_labels", dbc_content);
        let dbc = parse_dbc(&path).unwrap();

        let frame = make_frame(256, &[0xFF]);
        let signals = dbc.decode_frame(&frame).unwrap();

        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].raw_value as i64, -1);
        assert_eq!(signals[0].label.as_deref(), Some("Error"));
    }

    #[test]
    fn decode_multiplexed() {
        let dbc_content = r#"VERSION ""

BU_: BCM

BO_ 256 MuxMsg: 8 BCM
 SG_ MuxSel M : 0|4@1+ (1,0) [0|15] "" IC
 SG_ ValA m0 : 4|8@1+ (1,0) [0|255] "" IC
 SG_ ValB m1 : 4|8@1+ (1,0) [0|255] "" IC

"#;
        let path = write_temp_dbc("decode_mux", dbc_content);
        let dbc = parse_dbc(&path).unwrap();

        let frame_mux0 = make_frame(256, &[0x30, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
        let signals = dbc.decode_frame(&frame_mux0).unwrap();
        let names: Vec<&str> = signals.iter().map(|s| s.name.as_str()).collect();
        assert!(names.contains(&"MuxSel"));
        assert!(names.contains(&"ValA"));
        assert!(!names.contains(&"ValB"));
        assert_eq!(signals.iter().find(|s| s.name == "ValA").unwrap().raw_value, 0x03);

        let frame_mux1 = make_frame(256, &[0x41, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
        let signals = dbc.decode_frame(&frame_mux1).unwrap();
        let names: Vec<&str> = signals.iter().map(|s| s.name.as_str()).collect();
        assert!(names.contains(&"ValB"));
        assert!(!names.contains(&"ValA"));
    }
}
