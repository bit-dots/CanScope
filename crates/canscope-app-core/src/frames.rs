use canscope_core::CanFrame;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FrameType {
    #[default]
    Any,
    Can,
    CanFd,
    Error,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FrameDirection {
    #[default]
    Any,
    Rx,
    Tx,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FrameTimeFormat {
    #[default]
    RelativeToStart,
    RelativeToPrev,
    Absolute,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FrameFilter {
    pub time_start: Option<f64>,
    pub time_end: Option<f64>,
    pub channel: Option<u8>,
    pub can_id: String,
    pub frame_type: FrameType,
    pub direction: FrameDirection,
    pub dlc: Option<u8>,
    pub data_hex: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FrameRow {
    pub frame: CanFrame,
    pub message_name: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FramePage {
    pub total: u64,
    pub offset: u64,
    pub rows: Vec<FrameRow>,
}

pub fn parse_can_id(value: &str) -> Option<u32> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    if let Some(hex) = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        u32::from_str_radix(hex, 16).ok()
    } else {
        value
            .parse::<u32>()
            .ok()
            .or_else(|| u32::from_str_radix(value, 16).ok())
    }
}

pub fn logical_bus_id(source_bus_id: u8, mapping: &[(u8, u8)]) -> u8 {
    mapping
        .iter()
        .find_map(|(source, logical)| (*source == source_bus_id).then_some(*logical))
        .unwrap_or(source_bus_id)
}

pub fn matches_frame_filter(
    frame: &CanFrame,
    message_name: Option<&str>,
    filter: &FrameFilter,
) -> bool {
    if filter
        .time_start
        .is_some_and(|start| frame.timestamp < start)
        || filter.time_end.is_some_and(|end| frame.timestamp > end)
        || filter
            .channel
            .is_some_and(|channel| frame.bus_id != channel)
        || (!filter.can_id.trim().is_empty() && parse_can_id(&filter.can_id) != Some(frame.can_id))
        || filter.dlc.is_some_and(|dlc| frame.dlc != dlc)
    {
        return false;
    }

    let type_matches = match filter.frame_type {
        FrameType::Any => true,
        FrameType::Can => !frame.is_fd && !frame.is_error,
        FrameType::CanFd => frame.is_fd,
        FrameType::Error => frame.is_error,
    };
    let direction_matches = match filter.direction {
        FrameDirection::Any => true,
        FrameDirection::Rx => !frame.is_tx,
        FrameDirection::Tx => frame.is_tx,
    };
    if !type_matches || !direction_matches {
        return false;
    }

    let data_filter: String = filter
        .data_hex
        .chars()
        .filter(|character| !character.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    let data = frame
        .payload()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let data_matches = data_filter.is_empty() || data.contains(&data_filter);
    let name_matches = filter.name.is_empty()
        || message_name
            .is_some_and(|name| name.to_lowercase().contains(&filter.name.to_lowercase()));
    data_matches && name_matches
}

pub fn format_frame_time(
    timestamp: f64,
    previous_timestamp: Option<f64>,
    origin: f64,
    format: FrameTimeFormat,
    start_time: Option<&str>,
) -> String {
    match format {
        FrameTimeFormat::RelativeToStart => format!("{:.6}", timestamp - origin),
        FrameTimeFormat::RelativeToPrev => format!(
            "{:.6}",
            previous_timestamp.map_or(0.0, |previous| timestamp - previous)
        ),
        FrameTimeFormat::Absolute => {
            let relative = (timestamp - origin).max(0.0);
            if let Some(start_time) = start_time {
                format!("{start_time} +{relative:.3}s")
            } else {
                let total_millis = (relative * 1000.0).round() as u64;
                let hours = total_millis / 3_600_000;
                let minutes = total_millis / 60_000 % 60;
                let seconds = total_millis / 1000 % 60;
                let millis = total_millis % 1000;
                format!("{hours:02}:{minutes:02}:{seconds:02}.{millis:03}")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> CanFrame {
        let mut data = [0; 64];
        data[0] = 0xab;
        data[1] = 0xcd;
        CanFrame {
            timestamp: 1.5,
            bus_id: 1,
            can_id: 0x123,
            is_extended: false,
            is_remote: false,
            is_fd: false,
            is_brs: false,
            is_error: false,
            is_tx: false,
            dlc: 2,
            data,
        }
    }

    #[test]
    fn parses_decimal_and_hexadecimal_can_ids() {
        assert_eq!(parse_can_id("291"), Some(0x123));
        assert_eq!(parse_can_id("0x123"), Some(0x123));
        assert_eq!(parse_can_id(""), None);
    }

    #[test]
    fn frame_filter_matches_payload_and_channel() {
        let filter = FrameFilter {
            channel: Some(1),
            can_id: "0x123".into(),
            data_hex: "AB CD".into(),
            name: "speed".into(),
            ..FrameFilter::default()
        };
        assert!(matches_frame_filter(&frame(), Some("EngineSpeed"), &filter));
        assert!(!matches_frame_filter(&frame(), Some("EngineTemp"), &filter));
    }

    #[test]
    fn absolute_time_without_start_time_uses_clock_format() {
        assert_eq!(
            format_frame_time(3661.25, None, 0.0, FrameTimeFormat::Absolute, None),
            "01:01:01.250"
        );
    }

    #[test]
    fn relative_frame_time_formats_use_start_and_previous_timestamps() {
        assert_eq!(
            format_frame_time(1.5, None, 1.0, FrameTimeFormat::RelativeToStart, None),
            "0.500000"
        );
        assert_eq!(
            format_frame_time(1.5, Some(1.25), 1.0, FrameTimeFormat::RelativeToPrev, None),
            "0.250000"
        );
        assert_eq!(
            format_frame_time(1.5, None, 1.0, FrameTimeFormat::RelativeToPrev, None),
            "0.000000"
        );
    }

    #[test]
    fn frame_time_format_uses_legacy_serde_names() {
        assert_eq!(
            serde_json::to_string(&FrameTimeFormat::RelativeToStart).unwrap(),
            "\"relative-to-start\""
        );
        assert_eq!(
            serde_json::from_str::<FrameTimeFormat>("\"relative-to-prev\"").unwrap(),
            FrameTimeFormat::RelativeToPrev
        );
    }
}
