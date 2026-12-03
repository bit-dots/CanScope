use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeFormat {
    #[default]
    RelativeSecs,
    RelativeMmSs,
    Clock,
}

pub fn format_time(seconds: f64, format: TimeFormat, session_start_secs: Option<f64>) -> String {
    let Some(relative) = relative_seconds(seconds, session_start_secs) else {
        return "—".to_string();
    };
    match format {
        TimeFormat::RelativeSecs => format!("{relative:.2}s"),
        TimeFormat::RelativeMmSs => {
            let total_centiseconds = (relative * 100.0).round() as u64;
            let minutes = total_centiseconds / 6000;
            let seconds = (total_centiseconds % 6000) as f64 / 100.0;
            format!("{minutes:02}:{seconds:05.2}")
        }
        TimeFormat::Clock => {
            let Some(total_millis) = rounded_millis(relative) else {
                return "—".to_string();
            };
            let hours = total_millis / 3_600_000;
            let minutes = total_millis / 60_000 % 60;
            let seconds = total_millis / 1_000 % 60;
            let millis = total_millis % 1_000;
            format!("{hours:02}:{minutes:02}:{seconds:02}.{millis:03}")
        }
    }
}

pub fn format_axis_tick(
    seconds: f64,
    format: TimeFormat,
    session_start_secs: Option<f64>,
) -> String {
    format_time(seconds, format, session_start_secs)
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

    #[test]
    fn formats_relative_time_and_clock_from_session_start() {
        assert_eq!(
            format_time(12.345, TimeFormat::RelativeSecs, None),
            "12.35s"
        );
        assert_eq!(
            format_time(62.3, TimeFormat::RelativeMmSs, None),
            "01:02.30"
        );
        assert_eq!(
            format_time(3_723.456, TimeFormat::Clock, Some(0.0)),
            "01:02:03.456"
        );
        assert_eq!(
            format_time(12.5, TimeFormat::Clock, Some(10.0)),
            "00:00:02.500"
        );
    }

    #[test]
    fn time_format_handles_rounding_negative_and_invalid_values() {
        assert_eq!(
            format_time(59.999, TimeFormat::RelativeMmSs, None),
            "01:00.00"
        );
        assert_eq!(format_time(-2.0, TimeFormat::RelativeSecs, None), "0.00s");
        assert_eq!(format_time(f64::NAN, TimeFormat::Clock, None), "—");
        assert_eq!(format_time(f64::INFINITY, TimeFormat::Clock, None), "—");
    }

    #[test]
    fn axis_tick_uses_the_selected_time_format() {
        assert_eq!(
            format_axis_tick(90.0, TimeFormat::RelativeMmSs, None),
            "01:30.00"
        );
    }
}
