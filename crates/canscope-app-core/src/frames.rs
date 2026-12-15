use canscope_core::{CanFrame, TraceRecord};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FrameType {
    #[default]
    Any,
    Can,
    CanFd,
    Lin,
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
    pub time_text: String,
    pub channel_text: String,
    pub dlc_text: String,
    pub time_start: Option<f64>,
    pub time_end: Option<f64>,
    pub channel: Option<u8>,
    pub can_id: String,
    pub frame_type: FrameType,
    pub direction: FrameDirection,
    pub dlc: Option<u8>,
    pub data_hex: String,
    pub name: String,
    pub time_format: FrameTimeFormat,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FrameRow {
    pub frame: TraceRecord,
    pub message_name: Option<String>,
    pub time_origin: f64,
    pub start_time: Option<String>,
    /// Timestamp of the record that immediately precedes this one in the raw
    /// source stream (file order), regardless of ID or filtering. Used for the
    /// "相邻间隔" (`RelativeToPrev`) time format.
    pub previous_timestamp: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FramePage {
    pub total: u64,
    pub offset: u64,
    pub previous_timestamp: Option<f64>,
    pub previous_frame: Option<TraceRecord>,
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
    matches_frame_filter_with_time(frame, message_name, filter, None)
}

pub fn matches_frame_filter_with_time(
    frame: &CanFrame,
    message_name: Option<&str>,
    filter: &FrameFilter,
    formatted_time: Option<&str>,
) -> bool {
    matches_trace_filter_with_time(
        &TraceRecord::Can(frame.clone()),
        message_name,
        filter,
        formatted_time,
    )
}

pub fn matches_trace_filter_with_time(
    record: &TraceRecord,
    message_name: Option<&str>,
    filter: &FrameFilter,
    formatted_time: Option<&str>,
) -> bool {
    let time_text = filter.time_text.trim().to_ascii_lowercase();
    if !time_text.is_empty()
        && !formatted_time.is_some_and(|time| time.to_ascii_lowercase().contains(&time_text))
    {
        return false;
    }

    let channel_text = filter.channel_text.trim().to_ascii_lowercase();
    if !channel_text.is_empty() {
        let label = record.channel_label().to_ascii_lowercase();
        let mut label_parts = label.split_whitespace();
        let label_type = label_parts.next().unwrap_or_default();
        let label_number = label_parts.next().unwrap_or_default();
        let mut query_parts = channel_text.split_whitespace();
        let first = query_parts.next().unwrap_or_default();
        let channel_matches = match query_parts.next() {
            Some(second) => label_type == first && label_number == second,
            None => label_number == first || label_type == first,
        };
        if !channel_matches {
            return false;
        }
    }

    let dlc_text = filter.dlc_text.trim();
    if !dlc_text.is_empty() && record.length().to_string() != dlc_text {
        return false;
    }

    if filter
        .time_start
        .is_some_and(|start| record.timestamp() < start)
        || filter.time_end.is_some_and(|end| record.timestamp() > end)
        || filter.dlc.is_some_and(|dlc| record.length() != dlc)
        || filter.channel.is_some_and(|channel| match record {
            TraceRecord::Can(frame) => frame.bus_id != channel,
            TraceRecord::Lin(_) => true,
        })
    {
        return false;
    }

    let can_id_filter = filter.can_id.trim().to_ascii_lowercase();
    if !can_id_filter.is_empty() {
        let padded_hex = match record {
            TraceRecord::Can(frame) => format!(
                "{:0width$x}",
                frame.can_id,
                width = if frame.is_extended { 8 } else { 3 }
            ),
            TraceRecord::Lin(frame) => format!("{:02x}", frame.id),
        };
        let minimal_hex = match record {
            TraceRecord::Can(frame) => format!("{:x}", frame.can_id),
            TraceRecord::Lin(frame) => format!("{:x}", frame.id),
        };
        let identifier = record.identifier();
        let hex_prefix = can_id_filter.strip_prefix("0x").unwrap_or(&can_id_filter);
        if !padded_hex.starts_with(hex_prefix)
            && !minimal_hex.starts_with(hex_prefix)
            && !identifier.to_string().starts_with(&can_id_filter)
        {
            return false;
        }
    }

    let type_matches = match (filter.frame_type, record) {
        (FrameType::Any, _) => true,
        (FrameType::Can, TraceRecord::Can(frame)) => !frame.is_fd && !frame.is_error,
        (FrameType::CanFd, TraceRecord::Can(frame)) => frame.is_fd,
        (FrameType::Lin, TraceRecord::Lin(_)) => true,
        (FrameType::Error, TraceRecord::Can(frame)) => frame.is_error,
        _ => false,
    };
    let direction_matches = match filter.direction {
        FrameDirection::Any => true,
        FrameDirection::Rx => !record.is_tx(),
        FrameDirection::Tx => record.is_tx(),
    };
    if !type_matches || !direction_matches {
        return false;
    }

    let data_matches = filter.data_hex.trim().is_empty()
        || parse_hex_bytes(&filter.data_hex).is_some_and(|bytes| {
            !bytes.is_empty()
                && record
                    .payload()
                    .windows(bytes.len())
                    .any(|window| window == bytes.as_slice())
        });
    let name_matches = filter.name.is_empty()
        || matches!(record, TraceRecord::Can(_))
            && message_name
                .is_some_and(|name| name.to_lowercase().contains(&filter.name.to_lowercase()));
    data_matches && name_matches
}

/// Parse a whitespace-insensitive hexadecimal byte sequence, e.g. `"AB CD"` or `"abcd"`.
///
/// Returns `None` for an odd number of hex digits or any non-hex character, so the
/// data filter only ever matches at whole-byte boundaries.
fn parse_hex_bytes(value: &str) -> Option<Vec<u8>> {
    let compact: String = value
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    if compact.is_empty() {
        return Some(Vec::new());
    }
    if compact.len() % 2 != 0 {
        return None;
    }
    compact
        .as_bytes()
        .chunks(2)
        .map(|pair| {
            let hex = std::str::from_utf8(pair).ok()?;
            u8::from_str_radix(hex, 16).ok()
        })
        .collect()
}

pub fn format_frame_time(
    timestamp: f64,
    previous_timestamp: Option<f64>,
    origin: f64,
    format: FrameTimeFormat,
    start_time: Option<&str>,
) -> String {
    match format {
        FrameTimeFormat::RelativeToStart => format!("{timestamp:.6}"),
        FrameTimeFormat::RelativeToPrev => format!(
            "{:.6}",
            previous_timestamp.map_or(0.0, |previous| timestamp - previous)
        ),
        FrameTimeFormat::Absolute => {
            if let Some(start_time) = start_time
                && let Some(formatted) = format_absolute_datetime(start_time, timestamp + origin)
            {
                return formatted;
            }
            let total_millis = ((timestamp + origin).max(0.0) * 1000.0).round() as u64;
            let hours = total_millis / 3_600_000;
            let minutes = total_millis / 60_000 % 60;
            let seconds = total_millis / 1000 % 60;
            let millis = total_millis % 1000;
            format!("{hours:02}:{minutes:02}:{seconds:02}.{millis:03}")
        }
    }
}

pub(crate) fn format_absolute_datetime(start_time: &str, relative_secs: f64) -> Option<String> {
    let base_millis = absolute_datetime_base_millis(start_time)?;
    if !relative_secs.is_finite() {
        return None;
    }

    let offset_millis = (relative_secs.max(0.0) * 1000.0).round() as i64;
    let total_millis = base_millis.checked_add(offset_millis)?;
    Some(format_absolute_datetime_millis(total_millis))
}

pub(crate) fn format_absolute_datetime_with_fraction(
    start_time: &str,
    relative_secs: f64,
) -> Option<(String, f64)> {
    let base_millis = absolute_datetime_base_millis(start_time)?;
    if !relative_secs.is_finite() {
        return None;
    }

    let total_millis = base_millis as f64 + relative_secs.max(0.0) * 1000.0;
    let whole_millis = total_millis.floor();
    if !total_millis.is_finite()
        || whole_millis < i64::MIN as f64
        || whole_millis >= i64::MAX as f64
    {
        return None;
    }

    let whole_millis = whole_millis as i64;
    Some((
        format_absolute_datetime_millis(whole_millis),
        total_millis - whole_millis as f64,
    ))
}

fn absolute_datetime_base_millis(start_time: &str) -> Option<i64> {
    let (date, time) = start_time.split_once('T')?;
    let mut date_parts = date.split('-');
    let year = date_parts.next()?.parse::<i64>().ok()?;
    let month = date_parts.next()?.parse::<u32>().ok()?;
    let day = date_parts.next()?.parse::<u32>().ok()?;
    if date_parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    if civil_from_days(days_from_civil(year, month, day)) != (year, month, day) {
        return None;
    }

    let mut time_parts = time.split(':');
    let hours = time_parts.next()?.parse::<i64>().ok()?;
    let minutes = time_parts.next()?.parse::<i64>().ok()?;
    let seconds = time_parts.next()?.parse::<f64>().ok()?;
    if time_parts.next().is_some()
        || !(0..=23).contains(&hours)
        || !(0..=59).contains(&minutes)
        || !seconds.is_finite()
        || !(0.0..60.0).contains(&seconds)
    {
        return None;
    }

    let day_millis = 86_400_000_i64;
    days_from_civil(year, month, day)
        .checked_mul(day_millis)?
        .checked_add(hours.checked_mul(3_600_000)?)?
        .checked_add(minutes.checked_mul(60_000)?)?
        .checked_add((seconds * 1000.0).round() as i64)
}

fn format_absolute_datetime_millis(total_millis: i64) -> String {
    let day_millis = 86_400_000_i64;
    let days = total_millis.div_euclid(day_millis);
    let millis_of_day = total_millis.rem_euclid(day_millis);
    let (year, month, day) = civil_from_days(days);
    let hours = millis_of_day / 3_600_000;
    let minutes = millis_of_day / 60_000 % 60;
    let seconds = millis_of_day / 1000 % 60;
    let millis = millis_of_day % 1000;
    format!("{year:04}-{month:02}-{day:02} {hours:02}:{minutes:02}:{seconds:02}.{millis:03}")
}

fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let adjusted_month = i64::from(month) + if month > 2 { -3 } else { 9 };
    let day_of_year = (153 * adjusted_month + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    (year, month as u32, day as u32)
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
    fn can_id_filter_matches_standard_and_extended_ids_without_leading_zeros() {
        let mut standard = frame();
        standard.can_id = 0x662;
        let standard_filter = FrameFilter {
            can_id: "662".into(),
            ..FrameFilter::default()
        };
        assert!(matches_frame_filter(&standard, None, &standard_filter));

        let mut extended = frame();
        extended.can_id = 0x662;
        extended.is_extended = true;
        assert!(matches_frame_filter(&extended, None, &standard_filter));

        let mut leading_zero = frame();
        leading_zero.can_id = 0x62;
        let leading_filter = FrameFilter {
            can_id: "62".into(),
            ..FrameFilter::default()
        };
        assert!(matches_frame_filter(&leading_zero, None, &leading_filter));

        let extended_prefix = FrameFilter {
            can_id: "0x662".into(),
            ..FrameFilter::default()
        };
        assert!(matches_frame_filter(&extended, None, &extended_prefix));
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
    fn channel_text_filter_matches_exact_label_or_bare_number() {
        // frame() has bus_id 1, so its label is "CAN 2".
        let exact = FrameFilter {
            channel_text: "CAN 2".into(),
            ..FrameFilter::default()
        };
        assert!(matches_frame_filter(&frame(), None, &exact));

        let bare_number = FrameFilter {
            channel_text: "2".into(),
            ..FrameFilter::default()
        };
        assert!(matches_frame_filter(&frame(), None, &bare_number));

        let type_only = FrameFilter {
            channel_text: "CAN".into(),
            ..FrameFilter::default()
        };
        assert!(matches_frame_filter(&frame(), None, &type_only));

        // "CAN 2" must not match a channel labelled "CAN 20".
        let mut channel_20 = frame();
        channel_20.bus_id = 19;
        assert!(!matches_frame_filter(&channel_20, None, &exact));

        // A different channel number must not match.
        let wrong = FrameFilter {
            channel_text: "CAN 1".into(),
            ..FrameFilter::default()
        };
        assert!(!matches_frame_filter(&frame(), None, &wrong));
    }

    #[test]
    fn data_hex_filter_matches_at_whole_byte_boundaries() {
        // frame() payload is [0xAB, 0xCD].
        let spaced = FrameFilter {
            data_hex: "AB CD".into(),
            ..FrameFilter::default()
        };
        assert!(matches_frame_filter(&frame(), None, &spaced));

        let compact = FrameFilter {
            data_hex: "abcd".into(),
            ..FrameFilter::default()
        };
        assert!(matches_frame_filter(&frame(), None, &compact));

        let single_byte = FrameFilter {
            data_hex: "AB".into(),
            ..FrameFilter::default()
        };
        assert!(matches_frame_filter(&frame(), None, &single_byte));

        // "BC" straddles the AB|CD boundary and must not match.
        let cross_boundary = FrameFilter {
            data_hex: "BC".into(),
            ..FrameFilter::default()
        };
        assert!(!matches_frame_filter(&frame(), None, &cross_boundary));

        // An odd number of hex digits is not a whole byte and must not match.
        let odd = FrameFilter {
            data_hex: "ABC".into(),
            ..FrameFilter::default()
        };
        assert!(!matches_frame_filter(&frame(), None, &odd));
    }

    #[test]
    fn legacy_text_filters_match_time_channel_dlc_and_can_id_prefix() {
        let filter = FrameFilter {
            time_text: "1.50".into(),
            channel_text: "can 2".into(),
            can_id: "0x12".into(),
            dlc_text: "2".into(),
            ..FrameFilter::default()
        };

        assert!(matches_frame_filter_with_time(
            &frame(),
            None,
            &filter,
            Some("1.500000")
        ));
        assert!(!matches_frame_filter_with_time(
            &frame(),
            None,
            &filter,
            Some("2.500000")
        ));

        let mut channel_mismatch = filter.clone();
        channel_mismatch.channel_text = "CAN 3".into();
        assert!(!matches_frame_filter_with_time(
            &frame(),
            None,
            &channel_mismatch,
            Some("1.500000")
        ));

        let mut dlc_mismatch = filter.clone();
        dlc_mismatch.dlc_text = "1".into();
        assert!(!matches_frame_filter_with_time(
            &frame(),
            None,
            &dlc_mismatch,
            Some("1.500000")
        ));

        let mut id_mismatch = filter;
        id_mismatch.can_id = "0x2".into();
        assert!(!matches_frame_filter_with_time(
            &frame(),
            None,
            &id_mismatch,
            Some("1.500000")
        ));
    }

    #[test]
    fn absolute_time_without_start_time_uses_clock_format() {
        assert_eq!(
            format_frame_time(3661.25, None, 0.0, FrameTimeFormat::Absolute, None),
            "01:01:01.250"
        );
    }

    #[test]
    fn absolute_frame_time_includes_the_date_and_rolls_over_at_midnight() {
        assert_eq!(
            format_frame_time(
                1.0,
                None,
                0.0,
                FrameTimeFormat::Absolute,
                Some("2025-12-31T23:59:59.500")
            ),
            "2026-01-01 00:00:00.500"
        );
    }

    #[test]
    fn absolute_frame_time_applies_source_timestamp_origin() {
        assert_eq!(
            format_frame_time(
                0.1,
                None,
                10.0,
                FrameTimeFormat::Absolute,
                Some("2026-01-01T10:00:00"),
            ),
            "2026-01-01 10:00:10.100"
        );
    }

    #[test]
    fn relative_frame_time_formats_use_session_and_previous_timestamps() {
        assert_eq!(
            format_frame_time(1.5, None, 47_730.0, FrameTimeFormat::RelativeToStart, None),
            "1.500000"
        );
        assert_eq!(
            format_frame_time(
                1.5,
                Some(1.25),
                47_730.0,
                FrameTimeFormat::RelativeToPrev,
                None
            ),
            "0.250000"
        );
        assert_eq!(
            format_frame_time(1.5, None, 47_730.0, FrameTimeFormat::RelativeToPrev, None),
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
