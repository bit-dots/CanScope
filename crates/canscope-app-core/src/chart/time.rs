use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeFormat {
    #[default]
    RelativeSecs,
    #[serde(alias = "RelativeMmSs")]
    RelativeDays,
    #[serde(alias = "Clock")]
    Absolute,
}

pub fn format_time(seconds: f64, format: TimeFormat, session_start_secs: Option<f64>) -> String {
    let Some(relative) = relative_seconds(seconds, session_start_secs) else {
        return "—".to_string();
    };
    match format {
        TimeFormat::RelativeSecs => format!("{relative:.2}s"),
        TimeFormat::RelativeDays => format_relative_days(relative),
        TimeFormat::Absolute => format!("相对 {}", format_relative_days(relative)),
    }
}

pub fn format_axis_tick(
    seconds: f64,
    format: TimeFormat,
    session_start_secs: Option<f64>,
) -> String {
    format_time(seconds, format, session_start_secs)
}

pub fn format_chart_time(
    seconds: f64,
    format: TimeFormat,
    playlist: &[crate::PlaylistEntrySnapshot],
) -> String {
    if format != TimeFormat::Absolute {
        return format_time(seconds, format, None);
    }

    source_datetime(seconds, playlist).unwrap_or_else(|| {
        format!(
            "相对 {}",
            format_time(seconds, TimeFormat::RelativeDays, None)
        )
    })
}

pub fn format_chart_axis_tick(
    seconds: f64,
    format: TimeFormat,
    step: f64,
    playlist: &[crate::PlaylistEntrySnapshot],
) -> String {
    match format {
        TimeFormat::Absolute => source_datetime_with_fraction(seconds, playlist)
            .and_then(|(datetime, fractional_millisecond)| {
                format_datetime_tick(&datetime, fractional_millisecond, step)
            })
            .unwrap_or_else(|| format_relative_axis_tick(seconds, step)),
        TimeFormat::RelativeDays | TimeFormat::RelativeSecs => {
            format_relative_axis_tick(seconds, step)
        }
    }
}

pub fn format_chart_axis_unit(step: f64) -> String {
    if step < 1.0 {
        "[ms]".to_owned()
    } else if step < 60.0 {
        "[s]".to_owned()
    } else if step < 3_600.0 {
        "[min:s]".to_owned()
    } else if step < 86_400.0 {
        "[h:min]".to_owned()
    } else {
        "[d]".to_owned()
    }
}

pub fn format_chart_axis_context(
    seconds: f64,
    format: TimeFormat,
    step: f64,
    playlist: &[crate::PlaylistEntrySnapshot],
) -> String {
    match format {
        TimeFormat::RelativeSecs => format_relative_seconds_context(seconds, step),
        TimeFormat::RelativeDays => format_relative_days_context(seconds, step),
        TimeFormat::Absolute => source_datetime(seconds, playlist)
            .and_then(|datetime| format_absolute_context(&datetime, step))
            .unwrap_or_else(|| {
                let context = format_relative_days_context(seconds, step);
                if context.is_empty() {
                    context
                } else {
                    format!("相对 {context}")
                }
            }),
    }
}

pub fn format_chart_axis_boundary(
    seconds: f64,
    previous_seconds: f64,
    format: TimeFormat,
    step: f64,
    playlist: &[crate::PlaylistEntrySnapshot],
) -> Option<String> {
    let context = format_chart_axis_context(seconds, format, step, playlist);
    let previous_context = format_chart_axis_context(previous_seconds, format, step, playlist);
    if context.is_empty() || previous_context.is_empty() || context == previous_context {
        return None;
    }

    match format {
        TimeFormat::RelativeSecs => Some(format!(
            "{}{}",
            context,
            format_relative_axis_tick(seconds, step)
        )),
        TimeFormat::RelativeDays => Some(format_relative_days(seconds)),
        TimeFormat::Absolute => {
            let current = source_datetime(seconds, playlist);
            let previous = source_datetime(previous_seconds, playlist);
            Some(
                current
                    .as_deref()
                    .zip(previous.as_deref())
                    .and_then(|(current, previous)| {
                        format_absolute_boundary(current, previous, step)
                    })
                    .unwrap_or_else(|| {
                        format!(
                            "相对 {}",
                            format_time(seconds, TimeFormat::RelativeDays, None)
                        )
                    }),
            )
        }
    }
}

fn source_datetime(seconds: f64, playlist: &[crate::PlaylistEntrySnapshot]) -> Option<String> {
    let (start_time, source_offset) = source_start_time(seconds, playlist)?;
    crate::frames::format_absolute_datetime(start_time, seconds + source_offset)
}

fn source_datetime_with_fraction(
    seconds: f64,
    playlist: &[crate::PlaylistEntrySnapshot],
) -> Option<(String, f64)> {
    let (start_time, source_offset) = source_start_time(seconds, playlist)?;
    crate::frames::format_absolute_datetime_with_fraction(start_time, seconds + source_offset)
}

fn source_start_time<'a>(
    seconds: f64,
    playlist: &'a [crate::PlaylistEntrySnapshot],
) -> Option<(&'a str, f64)> {
    if !seconds.is_finite() {
        return None;
    }

    let mut enabled = playlist.iter().filter(|entry| entry.enabled).peekable();
    let first = enabled.peek().copied()?;
    let mut last = first;
    let mut matching_entry = None;
    while let Some(entry) = enabled.next() {
        last = entry;
        let end_offset = entry
            .play_end_offset
            .or(entry.duration)
            .map(|end| entry.global_start_offset + (end - entry.play_start_offset).max(0.0))
            .or_else(|| enabled.peek().map(|next| next.global_start_offset));
        if seconds >= entry.global_start_offset && end_offset.is_none_or(|end| seconds < end) {
            matching_entry = Some(entry);
            break;
        }
    }
    let entry = matching_entry.unwrap_or_else(|| {
        if seconds < first.global_start_offset {
            first
        } else {
            last
        }
    });
    let start_time = entry.start_time.as_deref()?;
    let source_offset =
        entry.timestamp_origin + entry.play_start_offset - entry.global_start_offset;
    Some((start_time, source_offset))
}

fn format_datetime_tick(datetime: &str, fractional_millisecond: f64, step: f64) -> Option<String> {
    let (date, time) = datetime.split_once(' ')?;
    if step >= 86_400.0 {
        Some(date.to_owned())
    } else if step >= 3_600.0 {
        time.get(..5).map(str::to_owned)
    } else if step >= 60.0 {
        time.get(3..8).map(str::to_owned)
    } else if step >= 1.0 {
        let (whole_seconds, milliseconds) = time.get(6..)?.split_once('.')?;
        let seconds = whole_seconds.parse::<f64>().ok()?
            + (milliseconds.parse::<f64>().ok()? + fractional_millisecond) / 1000.0;
        Some(format!("{seconds:06.3}"))
    } else {
        let milliseconds = time.split_once('.')?.1.parse::<f64>().ok()? + fractional_millisecond;
        Some(format!("{milliseconds:07.3}"))
    }
}

fn format_absolute_boundary(datetime: &str, previous_datetime: &str, step: f64) -> Option<String> {
    let (date, time) = datetime.split_once(' ')?;
    let (previous_date, _) = previous_datetime.split_once(' ')?;
    let time = if step < 60.0 {
        time.to_owned()
    } else if step < 3_600.0 {
        time.get(..8)?.to_owned()
    } else {
        time.get(..5)?.to_owned()
    };
    if step >= 86_400.0 {
        return Some(format!("{date} {}", time.get(..5)?));
    }
    if date == previous_date {
        return Some(time);
    }

    let date_label = if date.get(..4)? == previous_date.get(..4)? {
        date.get(5..)?.replace('-', "/")
    } else {
        date.to_owned()
    };
    Some(format!("{date_label} {time}"))
}

fn format_relative_seconds_context(seconds: f64, step: f64) -> String {
    if !seconds.is_finite() || !step.is_finite() || step >= 86_400.0 {
        return String::new();
    }
    let absolute = seconds.abs();
    let sign = if seconds < 0.0 { "-" } else { "" };
    let days = (absolute / 86_400.0).floor() as u64;
    if step >= 3_600.0 {
        format!("{sign}{days}d:")
    } else if step >= 60.0 {
        format!("{sign}{}h:", (absolute / 3_600.0).floor() as u64)
    } else if step >= 1.0 {
        format!("{sign}{}m:", (absolute / 60.0).floor() as u64)
    } else {
        format!("{sign}{}.", absolute.floor() as u64)
    }
}

fn format_absolute_context(datetime: &str, step: f64) -> Option<String> {
    let (date, time) = datetime.split_once(' ')?;
    if step >= 86_400.0 {
        Some(String::new())
    } else if step >= 3_600.0 {
        Some(format!("{date} "))
    } else if step >= 60.0 {
        Some(format!("{date} {}:", time.get(..2)?))
    } else if step >= 1.0 {
        Some(format!("{date} {}:", time.get(..5)?))
    } else {
        Some(format!("{date} {}.", time.get(..8)?))
    }
}

fn format_relative_days_context(seconds: f64, step: f64) -> String {
    if !seconds.is_finite() || !step.is_finite() || step >= 86_400.0 {
        return String::new();
    }

    let absolute = seconds.abs();
    let sign = if seconds < 0.0 { "-" } else { "" };
    let whole_seconds = absolute.floor() as u64;
    let days = whole_seconds / 86_400;
    let hours = whole_seconds / 3_600 % 24;
    let minutes = whole_seconds / 60 % 60;
    if step >= 3_600.0 {
        format!("{sign}{days}:")
    } else if step >= 60.0 {
        format!("{sign}{days}:{hours:02}:")
    } else if step >= 1.0 {
        format!("{sign}{days}:{hours:02}:{minutes:02}:")
    } else {
        let seconds = whole_seconds % 60;
        format!("{sign}{days}:{hours:02}:{minutes:02}:{seconds:02}.")
    }
}

fn format_relative_axis_tick(seconds: f64, step: f64) -> String {
    if !seconds.is_finite() || !step.is_finite() {
        return "—".to_owned();
    }
    let absolute = seconds.abs();
    let sign = if seconds < 0.0 { "-" } else { "" };
    if step >= 86_400.0 {
        format!("{sign}{}", (absolute / 86_400.0).floor() as u64)
    } else if step >= 3_600.0 {
        let hours = (absolute / 3_600.0).floor() as u64 % 24;
        let minutes = (absolute / 60.0).floor() as u64 % 60;
        format!("{hours:02}:{minutes:02}")
    } else if step >= 60.0 {
        let minutes = (absolute / 60.0).floor() as u64 % 60;
        let seconds = absolute.floor() as u64 % 60;
        format!("{minutes:02}:{seconds:02}")
    } else if step >= 1.0 {
        format!("{:06.3}", absolute % 60.0)
    } else {
        let millis = (absolute.fract() * 1_000.0).round();
        format!("{millis:07.3}")
    }
}

fn format_relative_days(seconds: f64) -> String {
    let Some(total_millis) = rounded_millis(seconds) else {
        return "—".to_owned();
    };
    let days = total_millis / 86_400_000;
    let hours = total_millis / 3_600_000 % 24;
    let minutes = total_millis / 60_000 % 60;
    let seconds = total_millis / 1_000 % 60;
    let millis = total_millis % 1_000;
    format!("{days}:{hours:02}:{minutes:02}:{seconds:02}.{millis:03}")
}

fn relative_seconds(seconds: f64, session_start_secs: Option<f64>) -> Option<f64> {
    if !seconds.is_finite() {
        return None;
    }
    let session_start = session_start_secs.unwrap_or(0.0);
    if !session_start.is_finite() {
        return None;
    }
    let relative = seconds - session_start;
    relative.is_finite().then(|| relative.max(0.0))
}

fn rounded_millis(seconds: f64) -> Option<u64> {
    let millis = seconds * 1000.0;
    if !millis.is_finite() || millis > u64::MAX as f64 {
        None
    } else {
        Some(millis.round() as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PlaylistEntrySnapshot;

    #[test]
    fn formats_relative_time_and_elapsed_days_from_session_start() {
        assert_eq!(
            format_time(12.345, TimeFormat::RelativeSecs, None),
            "12.35s"
        );
        assert_eq!(
            format_time(90_062.345, TimeFormat::RelativeDays, None),
            "1:01:01:02.345"
        );
        assert_eq!(
            format_time(90_062.345, TimeFormat::RelativeDays, Some(2.0)),
            "1:01:01:00.345"
        );
        assert_eq!(
            format_time(12.5, TimeFormat::Absolute, Some(10.0)),
            "相对 0:00:00:02.500"
        );
    }

    #[test]
    fn time_format_handles_rounding_negative_and_invalid_values() {
        assert_eq!(
            format_time(59.999, TimeFormat::RelativeDays, None),
            "0:00:00:59.999"
        );
        assert_eq!(format_time(-2.0, TimeFormat::RelativeSecs, None), "0.00s");
        assert_eq!(format_time(f64::NAN, TimeFormat::Absolute, None), "—");
        assert_eq!(format_time(f64::INFINITY, TimeFormat::Absolute, None), "—");
    }

    #[test]
    fn axis_tick_uses_the_selected_time_format() {
        assert_eq!(
            format_axis_tick(90.0, TimeFormat::RelativeDays, None),
            "0:00:01:30.000"
        );
    }

    #[test]
    fn absolute_axis_time_uses_the_matching_playback_file_and_clip_offset() {
        let playlist = [
            playlist_entry(Some("2025-03-04T10:00:00"), 0.0, 7.0, 2.0, 5.0, Some(7.0)),
            playlist_entry(Some("2025-03-04T11:00:00"), 2.0, 7.0, 2.0, 0.0, Some(8.0)),
        ];

        assert_eq!(
            format_chart_time(1.0, TimeFormat::Absolute, &playlist),
            "2025-03-04 10:00:08.000"
        );
        assert_eq!(
            format_chart_time(2.0, TimeFormat::Absolute, &playlist),
            "2025-03-04 11:00:02.000"
        );
    }

    #[test]
    fn absolute_format_falls_back_to_relative_days_without_source_time() {
        assert_eq!(
            format_chart_time(90_062.345, TimeFormat::Absolute, &[]),
            "相对 1:01:01:02.345"
        );
        assert_eq!(
            format_chart_axis_tick(3_661.0, TimeFormat::Absolute, 3_600.0, &[]),
            "01:01"
        );
        let invalid_source = [playlist_entry(
            Some("not a datetime"),
            0.0,
            100.0,
            0.0,
            0.0,
            None,
        )];
        assert_eq!(
            format_chart_time(3.0, TimeFormat::Absolute, &invalid_source),
            "相对 0:00:00:03.000"
        );
    }

    #[test]
    fn absolute_axis_labels_follow_tick_scale() {
        let playlist = [playlist_entry(
            Some("2025-03-04T10:00:00"),
            0.0,
            86_400.0,
            0.0,
            0.0,
            None,
        )];
        assert_eq!(
            format_chart_axis_tick(3_600.0, TimeFormat::Absolute, 3_600.0, &playlist),
            "11:00"
        );
        assert_eq!(
            format_chart_axis_tick(86_400.0, TimeFormat::Absolute, 86_400.0, &playlist),
            "2025-03-05"
        );
        assert_eq!(
            format_chart_axis_tick(0.001, TimeFormat::Absolute, 0.001, &playlist),
            "001.000"
        );
    }

    #[test]
    fn absolute_axis_ticks_preserve_fractional_milliseconds() {
        let playlist = [playlist_entry(
            Some("2025-03-04T10:00:00"),
            0.0,
            120.0,
            0.0005,
            0.0,
            None,
        )];
        assert_eq!(
            format_chart_axis_tick(0.001, TimeFormat::Absolute, 0.001, &playlist),
            "001.500"
        );

        let rollover = [playlist_entry(
            Some("2025-03-04T10:00:00"),
            0.0,
            120.0,
            0.0006,
            0.0,
            None,
        )];
        assert_eq!(
            format_chart_axis_tick(59.999, TimeFormat::Absolute, 1.0, &rollover),
            "60.000"
        );
    }

    #[test]
    fn axis_context_formats_the_prefix_for_the_selected_tick_scale() {
        assert_eq!(
            format_chart_axis_context(90_062.0, TimeFormat::RelativeDays, 60.0, &[]),
            "1:01:"
        );
        assert_eq!(
            format_chart_axis_context(90_062.0, TimeFormat::RelativeDays, 0.1, &[]),
            "1:01:01:02."
        );

        let playlist = [playlist_entry(
            Some("2025-03-04T10:00:00"),
            0.0,
            10_000.0,
            0.0,
            0.0,
            None,
        )];
        assert_eq!(
            format_chart_axis_context(3_661.0, TimeFormat::Absolute, 60.0, &playlist),
            "2025-03-04 11:"
        );
        assert_eq!(
            format_chart_axis_context(3_661.0, TimeFormat::Absolute, 0.1, &playlist),
            "2025-03-04 11:01:01."
        );
        assert_eq!(
            format_chart_axis_context(3_661.0, TimeFormat::Absolute, 60.0, &[]),
            "相对 0:01:"
        );
    }

    #[test]
    fn axis_units_and_relative_seconds_context_follow_tick_scale() {
        assert_eq!(format_chart_axis_unit(0.001), "[ms]");
        assert_eq!(format_chart_axis_unit(1.0), "[s]");
        assert_eq!(format_chart_axis_unit(60.0), "[min:s]");
        assert_eq!(format_chart_axis_unit(3_600.0), "[h:min]");
        assert_eq!(format_chart_axis_unit(86_400.0), "[d]");

        assert_eq!(
            format_chart_axis_context(3_661.0, TimeFormat::RelativeSecs, 3_600.0, &[]),
            "0d:"
        );
        assert_eq!(
            format_chart_axis_context(3_661.0, TimeFormat::RelativeSecs, 60.0, &[]),
            "1h:"
        );
        assert_eq!(
            format_chart_axis_tick(3_661.0, TimeFormat::RelativeSecs, 60.0, &[]),
            "01:01"
        );
        assert_eq!(
            format_chart_axis_tick(3.125, TimeFormat::RelativeSecs, 0.001, &[]),
            "125.000"
        );
    }

    #[test]
    fn axis_boundary_labels_mark_relative_and_absolute_context_changes() {
        assert_eq!(
            format_chart_axis_boundary(86_400.0, 82_800.0, TimeFormat::RelativeDays, 3_600.0, &[]),
            Some("1:00:00:00.000".to_owned())
        );

        let playlist = [playlist_entry(
            Some("2025-03-04T23:00:00"),
            0.0,
            7_200.0,
            0.0,
            0.0,
            None,
        )];
        assert_eq!(
            format_chart_axis_boundary(3_600.0, 0.0, TimeFormat::Absolute, 3_600.0, &playlist),
            Some("03/05 00:00".to_owned())
        );
    }

    #[test]
    fn old_serialized_time_formats_remain_loadable() {
        assert_eq!(
            serde_json::from_str::<TimeFormat>(r#""RelativeMmSs""#).unwrap(),
            TimeFormat::RelativeDays
        );
        assert_eq!(
            serde_json::from_str::<TimeFormat>(r#""Clock""#).unwrap(),
            TimeFormat::Absolute
        );
    }

    fn playlist_entry(
        start_time: Option<&str>,
        global_start_offset: f64,
        duration: f64,
        timestamp_origin: f64,
        play_start_offset: f64,
        play_end_offset: Option<f64>,
    ) -> PlaylistEntrySnapshot {
        PlaylistEntrySnapshot {
            file_name: "test.asc".to_owned(),
            file_path: "test.asc".to_owned(),
            enabled: true,
            current: false,
            start_time: start_time.map(str::to_owned),
            timestamp_origin,
            duration: Some(duration),
            total_frames: None,
            bus_count: 1,
            global_start_offset,
            play_start_offset,
            play_end_offset,
            channel_mappings: Vec::new(),
        }
    }
}
