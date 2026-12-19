use std::fs::File;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::error::ParseError;
use canscope_core::{
    BusType, CanFrame, CanFrameStream, FileFormat, LinFrame, SeekError, SourceType, StreamMetadata,
    TraceRecord, TraceRecordStream,
};

const MONTH_NAMES: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const MAX_PAGE_SIZE: usize = 4096;
const SPARSE_INDEX_INTERVAL: u64 = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraceRecordType {
    Can,
    Lin,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrameQuery {
    pub record_type: Option<TraceRecordType>,
    pub can_id: Option<u32>,
    pub time_start: Option<f64>,
    pub time_end: Option<f64>,
    pub bus_ids: Option<Vec<u8>>,
    pub flags_mask: u8,
    pub flags_value: u8,
    pub dlc: Option<u8>,
    pub data_hex_contains: Option<String>,
}

fn normalized_csv_header(value: &str) -> String {
    value
        .trim_start_matches('\u{feff}')
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
        .collect::<String>()
        .trim_matches('_')
        .to_string()
}

fn find_csv_column(headers: &[String], aliases: &[&str]) -> Option<usize> {
    headers
        .iter()
        .position(|header| aliases.contains(&header.as_str()))
}

fn parse_trace_record(line: &str) -> Result<TraceRecord, ()> {
    if let Ok(frame) = AscReader::parse_frame_line(line) {
        return Ok(TraceRecord::Can(frame));
    }
    AscReader::parse_lin_frame_line(line).map(TraceRecord::Lin)
}

fn record_bus_id(record: &TraceRecord) -> Option<u8> {
    match record {
        TraceRecord::Can(frame) => Some(frame.bus_id),
        TraceRecord::Lin(frame) => frame
            .channel
            .strip_prefix(['L', 'l'])
            .and_then(|number| number.parse::<u8>().ok()),
    }
}

fn record_flags(record: &TraceRecord) -> u8 {
    match record {
        TraceRecord::Can(frame) => {
            u8::from(frame.is_extended)
                | (u8::from(frame.is_remote) << 1)
                | (u8::from(frame.is_fd) << 2)
                | (u8::from(frame.is_tx) << 3)
                | (u8::from(frame.is_brs) << 4)
                | (u8::from(frame.is_error) << 5)
        }
        TraceRecord::Lin(frame) => u8::from(frame.is_tx) << 3,
    }
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte.to_ascii_uppercase() {
        b'0'..=b'9' => Some(byte - b'0'),
        b'A'..=b'F' => Some(byte.to_ascii_uppercase() - b'A' + 10),
        _ => None,
    }
}

fn payload_contains_hex(payload: &[u8], needle: &str) -> bool {
    let needle = needle.as_bytes();
    if needle.is_empty() {
        return true;
    }
    if needle.len() > payload.len() * 2 || needle.iter().any(|byte| hex_nibble(*byte).is_none()) {
        return false;
    }

    (0..=payload.len() * 2 - needle.len()).any(|start| {
        needle.iter().enumerate().all(|(index, byte)| {
            let nibble_index = start + index;
            let payload_byte = payload[nibble_index / 2];
            let payload_nibble = if nibble_index % 2 == 0 {
                payload_byte >> 4
            } else {
                payload_byte & 0x0F
            };
            hex_nibble(*byte) == Some(payload_nibble)
        })
    })
}

fn record_matches_query(record: &TraceRecord, query: &FrameQuery, trace: bool) -> bool {
    if !trace && !matches!(record, TraceRecord::Can(_)) {
        return false;
    }
    if trace
        && query.record_type.is_some_and(|record_type| {
            !matches!(
                (record_type, record),
                (TraceRecordType::Can, TraceRecord::Can(_))
                    | (TraceRecordType::Lin, TraceRecord::Lin(_))
            )
        })
    {
        return false;
    }
    let timestamp = record.timestamp();
    if query.time_start.is_some_and(|start| timestamp < start)
        || query.time_end.is_some_and(|end| timestamp > end)
        || query
            .can_id
            .is_some_and(|can_id| record.identifier() != can_id)
        || query.dlc.is_some_and(|dlc| record.length() != dlc)
        || query
            .bus_ids
            .as_ref()
            .is_some_and(|bus_ids| !record_bus_id(record).is_some_and(|bus| bus_ids.contains(&bus)))
    {
        return false;
    }
    let flags = record_flags(record);
    if trace && query.flags_mask & 7 != 0 && !matches!(record, TraceRecord::Can(_)) {
        return false;
    }
    if query.flags_mask != 0 && flags & query.flags_mask != query.flags_value & query.flags_mask {
        return false;
    }
    if let Some(needle) = query.data_hex_contains.as_deref() {
        if !payload_contains_hex(record.payload(), needle) {
            return false;
        }
    }
    true
}

fn can_frame_matches_query(frame: &CanFrame, query: &FrameQuery) -> bool {
    if query
        .time_start
        .is_some_and(|start| frame.timestamp < start)
        || query.time_end.is_some_and(|end| frame.timestamp > end)
        || query.can_id.is_some_and(|can_id| frame.can_id != can_id)
        || query.dlc.is_some_and(|dlc| frame.dlc != dlc)
        || query
            .bus_ids
            .as_ref()
            .is_some_and(|bus_ids| !bus_ids.contains(&frame.bus_id))
    {
        return false;
    }

    let flags = u8::from(frame.is_extended)
        | (u8::from(frame.is_remote) << 1)
        | (u8::from(frame.is_fd) << 2)
        | (u8::from(frame.is_tx) << 3)
        | (u8::from(frame.is_brs) << 4)
        | (u8::from(frame.is_error) << 5);
    if query.flags_mask != 0 && flags & query.flags_mask != query.flags_value & query.flags_mask {
        return false;
    }

    if let Some(needle) = query.data_hex_contains.as_deref() {
        if !payload_contains_hex(frame.payload(), needle) {
            return false;
        }
    }
    true
}

fn trace_record_matches(record: &TraceRecord, query: &FrameQuery) -> bool {
    record_matches_query(record, query, true)
}

fn is_trigger_block_marker(line: &str, action: &str) -> bool {
    let mut parts = line.split_whitespace();
    parts
        .next()
        .is_some_and(|part| part.eq_ignore_ascii_case(action))
        && parts
            .next()
            .is_some_and(|part| part.eq_ignore_ascii_case("TriggerBlock"))
}

fn is_measurement_marker(line: &str) -> bool {
    let Some((timestamp, marker)) = line.split_once(char::is_whitespace) else {
        return false;
    };
    timestamp.parse::<f64>().is_ok_and(f64::is_finite)
        && matches!(
            marker.trim().to_ascii_lowercase().as_str(),
            "start of measurement" | "end of measurement"
        )
}

fn parse_csv_timestamp(value: &str, header: &str) -> Result<f64, ()> {
    let value = value.trim().replace(',', ".");
    let mut timestamp = value.parse::<f64>().map_err(|_| ())?;
    let normalized = normalized_csv_header(header);
    if normalized.contains("ms")
        || normalized.contains("millisecond")
        || normalized.contains("milliseconds")
    {
        timestamp /= 1000.0;
    }
    if !timestamp.is_finite() || timestamp < 0.0 {
        return Err(());
    }
    Ok(timestamp)
}

fn parse_csv_can_id(value: &str) -> Result<(u32, bool), ()> {
    let value = value.trim();
    if value.is_empty() {
        return Err(());
    }
    let (digits, explicit_hex) = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
        .map_or((value, false), |digits| (digits, true));
    let can_id = if explicit_hex {
        u32::from_str_radix(digits, 16).map_err(|_| ())?
    } else if digits.chars().all(|ch| ch.is_ascii_digit()) {
        digits.parse::<u32>().map_err(|_| ())?
    } else {
        u32::from_str_radix(digits, 16).map_err(|_| ())?
    };
    if can_id > 0x1fff_ffff {
        return Err(());
    }
    Ok((can_id, can_id > 0x7ff))
}

fn parse_csv_bus_id(value: Option<&str>) -> Result<u8, ()> {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(0);
    };
    let bus_id = if let Some(hex) = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        u8::from_str_radix(hex, 16).map_err(|_| ())?
    } else {
        value.parse::<u8>().map_err(|_| ())?
    };
    Ok(bus_id)
}

fn parse_csv_data(value: &str) -> Result<(u8, [u8; 64]), ()> {
    let mut data = [0u8; 64];
    let value = value.trim();
    if value.is_empty() {
        return Ok((0, data));
    }
    let has_byte_separators = value
        .chars()
        .any(|ch| matches!(ch, ' ' | ',' | ';' | '\t' | '-' | ':'));
    let bytes = if has_byte_separators {
        value
            .split(|ch| matches!(ch, ' ' | ',' | ';' | '\t' | '-' | ':'))
            .filter(|token| !token.trim().is_empty())
            .map(|token| {
                let token = token
                    .trim()
                    .trim_start_matches("0x")
                    .trim_start_matches("0X");
                if token.len() != 2 {
                    return Err(());
                }
                u8::from_str_radix(token, 16).map_err(|_| ())
            })
            .collect::<Result<Vec<_>, ()>>()?
    } else {
        let compact = value.trim_start_matches("0x").trim_start_matches("0X");
        if compact.len() % 2 != 0 {
            return Err(());
        }
        compact
            .as_bytes()
            .chunks(2)
            .map(|pair| {
                std::str::from_utf8(pair)
                    .ok()
                    .and_then(|hex| u8::from_str_radix(hex, 16).ok())
                    .ok_or(())
            })
            .collect::<Result<Vec<_>, ()>>()?
    };
    if bytes.len() > 64 {
        return Err(());
    }
    let dlc = bytes.len() as u8;
    data[..bytes.len()].copy_from_slice(&bytes);
    Ok((dlc, data))
}

fn parse_asc_can_id(value: &str) -> Result<(u32, bool), ()> {
    let (digits, explicit_extended) = value
        .strip_suffix('x')
        .or_else(|| value.strip_suffix('X'))
        .map_or((value, false), |digits| (digits, true));
    let can_id = u32::from_str_radix(digits, 16).map_err(|_| ())?;
    if can_id > 0x1FFF_FFFF {
        return Err(());
    }
    Ok((can_id, explicit_extended || can_id > 0x7FF))
}

fn canfd_byte_count(dlc: u8) -> Option<usize> {
    match dlc {
        0..=8 => Some(dlc as usize),
        9 => Some(12),
        10 => Some(16),
        11 => Some(20),
        12 => Some(24),
        13 => Some(32),
        14 => Some(48),
        15 => Some(64),
        _ => None,
    }
}

/// 将 ASC 文件头部的 date 字符串（如 `Sun Oct 17 14:30:00.000 2026`）
/// 转换为 ISO 8601 格式（`2026-10-17T14:30:00.000`）。
/// Tauri WebView 的 JS 引擎无法可靠解析 ASC 原始格式，必须标准化。
fn parse_asc_date(raw: &str) -> Option<String> {
    let parts: Vec<&str> = raw.split_whitespace().collect();
    // 支持两种格式:
    // 5 部分: "Fri Oct 23 09:41:04.039 2026"
    // 6 部分: "Fri Oct 23 09:41:04.039 AM 2026"
    if parts.len() < 5 {
        return None;
    }
    let month_idx = MONTH_NAMES
        .iter()
        .position(|&m| m.eq_ignore_ascii_case(parts[1]))?;
    let month = month_idx + 1;
    let day: u32 = parts[2].parse().ok()?;
    let time = parts[3];
    let year: u32 = if parts.len() >= 6 {
        parts[5].parse().ok()?
    } else {
        parts[4].parse().ok()?
    };
    Some(format!("{:04}-{:02}-{:02}T{}", year, month, day, time))
}

#[derive(Clone, Copy)]
struct SparseEntry {
    timestamp: f64,
    offset: u64,
    record_seq: u64,
    can_seq: u64,
    line_number: usize,
}

#[derive(Clone, Copy)]
struct SortedIndexEntry {
    timestamp: f64,
    offset: u64,
    record_seq: u64,
    can_seq: u64,
    line_number: usize,
    is_can: bool,
}

struct LineReader {
    path: PathBuf,
    reader: BufReader<File>,
    offset: u64,
    line_buffer: Vec<u8>,
    eof: bool,
}

impl LineReader {
    fn open(path: &Path) -> Result<Self, ParseError> {
        let file = File::open(path).map_err(|source| ParseError::FileRead {
            path: path.to_path_buf(),
            source,
        })?;
        Ok(Self {
            path: path.to_path_buf(),
            reader: BufReader::new(file),
            offset: 0,
            line_buffer: Vec::new(),
            eof: false,
        })
    }

    fn seek(&mut self, offset: u64) -> Result<(), ParseError> {
        self.reader
            .seek(SeekFrom::Start(offset))
            .map_err(|source| ParseError::FileRead {
                path: self.path.clone(),
                source,
            })?;
        self.offset = offset;
        self.line_buffer.clear();
        self.eof = false;
        Ok(())
    }

    fn next_line(&mut self) -> Result<Option<(u64, &[u8])>, ParseError> {
        if self.eof {
            return Ok(None);
        }
        self.line_buffer.clear();
        let start = self.offset;
        loop {
            let (consumed, has_newline, at_eof) = {
                let buffer = self
                    .reader
                    .fill_buf()
                    .map_err(|source| ParseError::FileRead {
                        path: self.path.clone(),
                        source,
                    })?;
                if buffer.is_empty() {
                    (0, false, true)
                } else if let Some(newline) = memchr::memchr(b'\n', buffer) {
                    self.line_buffer.extend_from_slice(&buffer[..newline]);
                    (newline + 1, true, false)
                } else {
                    self.line_buffer.extend_from_slice(buffer);
                    (buffer.len(), false, false)
                }
            };
            if at_eof {
                self.eof = true;
                break;
            }
            self.reader.consume(consumed);
            self.offset += consumed as u64;
            if has_newline {
                break;
            }
        }
        if self.line_buffer.is_empty() && self.eof {
            return Ok(None);
        }
        if self.line_buffer.last() == Some(&b'\r') {
            self.line_buffer.pop();
        }
        Ok(Some((start, &self.line_buffer)))
    }
}

struct RecordCursor {
    lines: LineReader,
    in_data: bool,
    line_number: usize,
    start_time: Option<String>,
    next_record_seq: u64,
    can_record_seq: u64,
    pending: Option<(u64, TraceRecord)>,
    ended: bool,
}

impl RecordCursor {
    fn open(path: &Path) -> Result<Self, ParseError> {
        Ok(Self {
            lines: LineReader::open(path)?,
            in_data: false,
            line_number: 0,
            start_time: None,
            next_record_seq: 0,
            can_record_seq: 0,
            pending: None,
            ended: false,
        })
    }

    fn seek_to(
        &mut self,
        path: &Path,
        offset: u64,
        record_seq: u64,
        can_seq: u64,
        line_number: usize,
    ) -> Result<(), ParseError> {
        if self.lines.path != path {
            self.lines = LineReader::open(path)?;
        }
        self.lines.seek(offset)?;
        self.in_data = offset > 0;
        self.line_number = line_number.saturating_sub(1);
        self.next_record_seq = record_seq;
        self.can_record_seq = can_seq;
        self.pending = None;
        self.ended = false;
        Ok(())
    }

    fn rewind(&mut self, path: &Path) -> Result<(), ParseError> {
        self.seek_to(path, 0, 0, 0, 0)
    }

    fn next_record(&mut self, path: &Path) -> Result<Option<(u64, TraceRecord)>, ParseError> {
        if self.ended {
            return Ok(None);
        }
        if let Some(record) = self.pending.take() {
            return Ok(Some(record));
        }
        while let Some((offset, bytes)) = self.lines.next_line()? {
            self.line_number += 1;
            let line = std::str::from_utf8(bytes).map_err(|error| ParseError::FileRead {
                path: path.to_path_buf(),
                source: std::io::Error::new(std::io::ErrorKind::InvalidData, error),
            })?;
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with("//") {
                continue;
            }
            if !self.in_data {
                if let Some(date) = trimmed.strip_prefix("date ") {
                    if self.start_time.is_none() {
                        self.start_time = parse_asc_date(date);
                    }
                    continue;
                }
                if trimmed.starts_with("base ") || trimmed.starts_with("no ") {
                    continue;
                }
                if is_trigger_block_marker(trimmed, "Begin") {
                    self.in_data = true;
                    continue;
                }
                if trimmed.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                    self.in_data = true;
                } else {
                    continue;
                }
            }
            if is_trigger_block_marker(trimmed, "End") {
                self.ended = true;
                return Ok(None);
            }
            if is_measurement_marker(trimmed) {
                continue;
            }
            let record = parse_trace_record(trimmed).map_err(|()| ParseError::InvalidFrame {
                line: self.line_number,
                text: trimmed.to_owned(),
            })?;
            self.next_record_seq += 1;
            if matches!(record, TraceRecord::Can(_)) {
                self.can_record_seq += 1;
            }
            return Ok(Some((offset, record)));
        }
        Ok(None)
    }
}

struct AscFileSource {
    path: PathBuf,
    sparse_index: Vec<SparseEntry>,
    sorted_index: Option<Vec<SortedIndexEntry>>,
    timestamps_monotonic: bool,
    trace_cursor: RecordCursor,
    can_cursor: RecordCursor,
}

enum ReaderSource {
    Asc(AscFileSource),
    Csv {
        records: Vec<TraceRecord>,
        trace_cursor: usize,
        can_cursor: usize,
        can_consumed: u64,
        timestamps_monotonic: bool,
    },
}

/// ASC 格式读取器。ASC 报文按需从源文件流式解析，内存只保留稀疏 seek 索引。
pub struct AscReader {
    metadata: StreamMetadata,
    timestamp_origin: f64,
    can_frame_count: u64,
    trace_record_count: u64,
    source: ReaderSource,
    count_cache: Mutex<Option<(FrameQuery, u64)>>,
}

impl AscReader {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, ParseError> {
        Self::open_with_progress(path, |_| Ok(()))
    }

    pub fn open_with_cache(
        path: impl AsRef<Path>,
        _cache_dir: impl AsRef<Path>,
    ) -> Result<Self, ParseError> {
        Self::open_with_progress(path, |_| Ok(()))
    }

    pub fn open_with_cache_and_progress(
        path: impl AsRef<Path>,
        _cache_dir: impl AsRef<Path>,
        progress: impl FnMut(u64) -> Result<(), String>,
    ) -> Result<Self, ParseError> {
        Self::open_with_progress(path, progress)
    }

    fn open_with_progress(
        path: impl AsRef<Path>,
        mut progress: impl FnMut(u64) -> Result<(), String>,
    ) -> Result<Self, ParseError> {
        let path = path.as_ref();
        let canonical_path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let source_format = if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("csv"))
        {
            FileFormat::Csv
        } else {
            FileFormat::Asc
        };
        let (metadata, timestamp_origin, can_frame_count, trace_record_count, source) =
            if source_format == FileFormat::Csv {
                Self::open_csv(path, canonical_path.clone(), &mut progress)?
            } else {
                Self::open_asc(path, canonical_path.clone(), &mut progress)?
            };
        Ok(Self {
            metadata,
            timestamp_origin,
            can_frame_count,
            trace_record_count,
            source,
            count_cache: Mutex::new(None),
        })
    }

    fn open_asc(
        path: &Path,
        canonical_path: PathBuf,
        progress: &mut impl FnMut(u64) -> Result<(), String>,
    ) -> Result<(StreamMetadata, f64, u64, u64, ReaderSource), ParseError> {
        let mut cursor = RecordCursor::open(path)?;
        let mut sparse_index = Vec::new();
        let mut total_records = 0u64;
        let mut can_records = 0u64;
        let mut lin_records = 0u64;
        let mut timestamp_origin = f64::INFINITY;
        let mut max_timestamp = f64::NEG_INFINITY;
        let mut previous_timestamp = None;
        let mut timestamps_monotonic = true;
        let mut max_bus = 0u8;

        while let Some((offset, record)) = cursor.next_record(path)? {
            let timestamp = record.timestamp();
            if total_records % SPARSE_INDEX_INTERVAL == 0 {
                sparse_index.push(SparseEntry {
                    timestamp,
                    offset,
                    record_seq: total_records,
                    can_seq: can_records,
                    line_number: cursor.line_number,
                });
            }
            if previous_timestamp.is_some_and(|previous| timestamp < previous) {
                timestamps_monotonic = false;
            }
            previous_timestamp = Some(timestamp);
            timestamp_origin = timestamp_origin.min(timestamp);
            max_timestamp = max_timestamp.max(timestamp);
            match &record {
                TraceRecord::Can(frame) => {
                    can_records += 1;
                    max_bus = max_bus.max(frame.bus_id.saturating_add(1));
                }
                TraceRecord::Lin(_) => lin_records += 1,
            }
            total_records += 1;
            if total_records % 10_000 == 0 {
                progress(total_records).map_err(ParseError::IndexError)?;
            }
        }
        progress(total_records).map_err(ParseError::IndexError)?;
        let start_time = cursor.start_time;

        if total_records == 0 {
            timestamp_origin = 0.0;
            max_timestamp = 0.0;
        }

        let mut metadata = StreamMetadata {
            source_type: SourceType::File {
                path: canonical_path,
                format: FileFormat::Asc,
            },
            bus_type: if lin_records > 0 {
                BusType::Unknown
            } else {
                BusType::Can
            },
            bus_count: max_bus,
            start_time,
            total_frames: Some(total_records),
            duration: Some((max_timestamp - timestamp_origin).max(0.0)),
        };
        if total_records == 0 {
            metadata.duration = Some(0.0);
        }

        let sorted_index = if timestamps_monotonic {
            None
        } else {
            let mut sorted_entries = Vec::new();
            let mut scan = RecordCursor::open(path)?;
            let mut record_seq = 0u64;
            let mut can_seq = 0u64;
            while let Some((offset, record)) = scan.next_record(path)? {
                let is_can = matches!(record, TraceRecord::Can(_));
                sorted_entries.push(SortedIndexEntry {
                    timestamp: record.timestamp(),
                    offset,
                    record_seq,
                    can_seq,
                    line_number: scan.line_number,
                    is_can,
                });
                record_seq += 1;
                can_seq += u64::from(is_can);
            }
            sorted_entries.sort_by(|left, right| {
                left.timestamp
                    .total_cmp(&right.timestamp)
                    .then_with(|| left.record_seq.cmp(&right.record_seq))
            });
            Some(sorted_entries)
        };

        let source = ReaderSource::Asc(AscFileSource {
            path: path.to_path_buf(),
            sparse_index,
            sorted_index,
            timestamps_monotonic,
            trace_cursor: RecordCursor::open(path)?,
            can_cursor: RecordCursor::open(path)?,
        });
        Ok((
            metadata,
            timestamp_origin,
            can_records,
            total_records,
            source,
        ))
    }

    fn open_csv(
        path: &Path,
        canonical_path: PathBuf,
        progress: &mut impl FnMut(u64) -> Result<(), String>,
    ) -> Result<(StreamMetadata, f64, u64, u64, ReaderSource), ParseError> {
        let mut first_line = String::new();
        std::io::BufRead::read_line(
            &mut BufReader::new(File::open(path).map_err(|source| ParseError::FileRead {
                path: path.to_path_buf(),
                source,
            })?),
            &mut first_line,
        )
        .map_err(|source| ParseError::FileRead {
            path: path.to_path_buf(),
            source,
        })?;
        let delimiter = if first_line.contains(';') && !first_line.contains(',') {
            b';'
        } else {
            b','
        };
        let mut csv_reader = csv::ReaderBuilder::new()
            .has_headers(true)
            .delimiter(delimiter)
            .flexible(true)
            .from_path(path)
            .map_err(|error| ParseError::FileRead {
                path: path.to_path_buf(),
                source: std::io::Error::new(std::io::ErrorKind::InvalidData, error),
            })?;
        let headers = csv_reader
            .headers()
            .map_err(|error| ParseError::InvalidHeader {
                line: 1,
                text: error.to_string(),
            })?
            .iter()
            .map(normalized_csv_header)
            .collect::<Vec<_>>();
        let timestamp_column = find_csv_column(
            &headers,
            &[
                "timestamp",
                "timestamp_s",
                "time",
                "time_s",
                "seconds",
                "timestamp_ms",
                "time_ms",
                "millisecond",
                "milliseconds",
            ],
        )
        .ok_or_else(|| ParseError::InvalidHeader {
            line: 1,
            text: "missing timestamp/time column".to_string(),
        })?;
        let can_id_column = find_csv_column(
            &headers,
            &[
                "can_id",
                "canid",
                "identifier",
                "arbitration_id",
                "arb_id",
                "id",
            ],
        )
        .ok_or_else(|| ParseError::InvalidHeader {
            line: 1,
            text: "missing can_id/identifier column".to_string(),
        })?;
        let data_column = find_csv_column(
            &headers,
            &["data", "payload", "bytes", "data_bytes", "data_hex"],
        )
        .ok_or_else(|| ParseError::InvalidHeader {
            line: 1,
            text: "missing data/payload column".to_string(),
        })?;
        let dlc_column = find_csv_column(&headers, &["dlc", "data_length", "length"]);
        let bus_column = find_csv_column(
            &headers,
            &["bus_id", "bus", "channel", "channel_id", "can_channel"],
        );
        let extended_column = find_csv_column(
            &headers,
            &["is_extended", "extended", "frame_format", "ide"],
        );
        let remote_column = find_csv_column(&headers, &["is_remote", "remote", "rtr"]);
        let fd_column = find_csv_column(&headers, &["is_fd", "fd", "canfd"]);
        let tx_column = find_csv_column(&headers, &["is_tx", "tx", "direction"]);
        let timestamp_header = headers[timestamp_column].clone();
        let mut records = Vec::new();
        let mut max_bus = 0u8;
        let mut min_timestamp = f64::INFINITY;
        let mut max_timestamp = f64::NEG_INFINITY;
        let mut timestamps_monotonic = true;
        let mut previous_timestamp = None;

        for (record_index, row) in csv_reader.records().enumerate() {
            let line_number = record_index + 2;
            let row = row.map_err(|error| ParseError::InvalidFrame {
                line: line_number,
                text: error.to_string(),
            })?;
            let get = |column: usize| row.get(column).unwrap_or("").trim();
            let timestamp =
                parse_csv_timestamp(get(timestamp_column), &timestamp_header).map_err(|_| {
                    ParseError::InvalidFrame {
                        line: line_number,
                        text: format!("invalid timestamp '{}'", get(timestamp_column)),
                    }
                })?;
            let (can_id, inferred_extended) =
                parse_csv_can_id(get(can_id_column)).map_err(|_| ParseError::InvalidFrame {
                    line: line_number,
                    text: format!("invalid CAN ID '{}'", get(can_id_column)),
                })?;
            let (data_dlc, data) =
                parse_csv_data(get(data_column)).map_err(|_| ParseError::InvalidFrame {
                    line: line_number,
                    text: format!("invalid data payload '{}'", get(data_column)),
                })?;
            let dlc = if let Some(column) = dlc_column {
                get(column)
                    .parse::<u8>()
                    .map_err(|_| ParseError::InvalidFrame {
                        line: line_number,
                        text: format!("invalid DLC '{}'", get(column)),
                    })?
            } else {
                data_dlc
            };
            if dlc > 64 {
                return Err(ParseError::InvalidFrame {
                    line: line_number,
                    text: format!("DLC exceeds 64: {dlc}"),
                });
            }
            let bus_id = if let Some(column) = bus_column {
                parse_csv_bus_id(Some(get(column))).map_err(|_| ParseError::InvalidFrame {
                    line: line_number,
                    text: format!("invalid bus/channel '{}'", get(column)),
                })?
            } else {
                0
            };
            let parse_flag = |column: Option<usize>, values: &[&str]| {
                column.is_some_and(|column| {
                    values
                        .iter()
                        .any(|value| get(column).eq_ignore_ascii_case(value))
                })
            };
            let frame = CanFrame {
                timestamp,
                bus_id,
                can_id,
                is_extended: extended_column
                    .map(|column| {
                        matches!(
                            get(column).to_ascii_lowercase().as_str(),
                            "1" | "true" | "yes" | "y" | "extended"
                        )
                    })
                    .unwrap_or(inferred_extended),
                is_remote: parse_flag(remote_column, &["1", "true", "yes", "y", "rtr"]),
                is_fd: parse_flag(fd_column, &["1", "true", "yes", "y"]),
                is_brs: false,
                is_error: false,
                is_tx: parse_flag(tx_column, &["1", "true", "tx", "yes", "y"]),
                dlc,
                data,
            };
            min_timestamp = min_timestamp.min(timestamp);
            max_timestamp = max_timestamp.max(timestamp);
            max_bus = max_bus.max(bus_id.saturating_add(1));
            if previous_timestamp.is_some_and(|previous| timestamp < previous) {
                timestamps_monotonic = false;
            }
            previous_timestamp = Some(timestamp);
            records.push(TraceRecord::Can(frame));
            if records.len() % 10_000 == 0 {
                progress(records.len() as u64).map_err(ParseError::IndexError)?;
            }
        }
        if records.is_empty() {
            return Err(ParseError::InvalidHeader {
                line: 1,
                text: "CSV contains no CAN frames".to_string(),
            });
        }
        progress(records.len() as u64).map_err(ParseError::IndexError)?;
        let metadata = StreamMetadata {
            source_type: SourceType::File {
                path: canonical_path,
                format: FileFormat::Csv,
            },
            bus_type: BusType::Can,
            bus_count: max_bus,
            start_time: None,
            total_frames: Some(records.len() as u64),
            duration: Some((max_timestamp - min_timestamp).max(0.0)),
        };
        let total_records = records.len() as u64;
        Ok((
            metadata,
            min_timestamp,
            total_records,
            total_records,
            ReaderSource::Csv {
                records,
                trace_cursor: 0,
                can_cursor: 0,
                can_consumed: 0,
                timestamps_monotonic,
            },
        ))
    }

    pub fn frame_count(&self) -> u64 {
        self.can_frame_count
    }

    pub fn trace_record_count(&self) -> u64 {
        self.trace_record_count
    }

    fn for_each_record(
        &self,
        mut visit: impl FnMut(u64, &TraceRecord, Option<f64>) -> Result<bool, ParseError>,
    ) -> Result<(), ParseError> {
        let mut previous_timestamp = None;
        match &self.source {
            ReaderSource::Asc(source) => {
                let mut cursor = RecordCursor::open(&source.path)?;
                while let Some((_, record)) = cursor.next_record(&source.path)? {
                    let sequence = cursor.next_record_seq - 1;
                    if !visit(sequence, &record, previous_timestamp)? {
                        break;
                    }
                    previous_timestamp = Some(record.timestamp());
                }
            }
            ReaderSource::Csv { records, .. } => {
                for (sequence, record) in records.iter().enumerate() {
                    if !visit(sequence as u64, record, previous_timestamp)? {
                        break;
                    }
                    previous_timestamp = Some(record.timestamp());
                }
            }
        }
        Ok(())
    }

    fn timestamps_monotonic(&self) -> bool {
        match &self.source {
            ReaderSource::Asc(source) => source.timestamps_monotonic,
            ReaderSource::Csv {
                timestamps_monotonic,
                ..
            } => *timestamps_monotonic,
        }
    }

    pub fn read_trace_page(
        &self,
        start: u64,
        limit: usize,
    ) -> Result<Vec<TraceRecord>, ParseError> {
        let limit = limit.min(MAX_PAGE_SIZE);
        let end = start.saturating_add(limit as u64);
        let mut records = Vec::with_capacity(limit);
        self.for_each_record(|sequence, record, _| {
            if sequence >= start && sequence < end {
                records.push(record.clone());
            }
            Ok(sequence < end)
        })?;
        Ok(records)
    }

    pub fn query_trace_page(
        &self,
        offset: u64,
        limit: usize,
        query: &FrameQuery,
    ) -> Result<(u64, Vec<(TraceRecord, Option<f64>)>), ParseError> {
        if query.bus_ids.as_ref().is_some_and(Vec::is_empty) {
            return Ok((0, Vec::new()));
        }
        let limit = limit.min(MAX_PAGE_SIZE);
        let end = offset.saturating_add(limit as u64);
        let monotonic = self.timestamps_monotonic();
        let mut total = 0u64;
        let mut page = Vec::with_capacity(limit);
        let mut matching = Vec::new();
        self.for_each_record(|sequence, record, previous_timestamp| {
            if trace_record_matches(record, query) {
                total += 1;
                if monotonic {
                    if total > offset && total <= end {
                        page.push((record.clone(), previous_timestamp));
                    }
                } else {
                    matching.push((sequence, record.clone(), previous_timestamp));
                }
            }
            Ok(!(monotonic && limit > 0 && total > end))
        })?;
        if !monotonic {
            matching.sort_by(|left, right| {
                left.1
                    .timestamp()
                    .total_cmp(&right.1.timestamp())
                    .then_with(|| left.0.cmp(&right.0))
            });
            total = matching.len() as u64;
            page.extend(
                matching
                    .into_iter()
                    .skip(offset.min(usize::MAX as u64) as usize)
                    .take(limit)
                    .map(|(_, record, previous)| (record, previous)),
            );
        }
        Ok((total, page))
    }

    pub fn query_page(
        &self,
        offset: u64,
        limit: usize,
        can_id: Option<u32>,
        time_start: Option<f64>,
        time_end: Option<f64>,
    ) -> Result<(u64, Vec<CanFrame>), ParseError> {
        self.query_page_by_filter(
            offset,
            limit,
            &FrameQuery {
                can_id,
                time_start,
                time_end,
                ..FrameQuery::default()
            },
        )
    }

    pub fn query_page_by_bus_ids(
        &self,
        offset: u64,
        limit: usize,
        can_id: Option<u32>,
        time_start: Option<f64>,
        time_end: Option<f64>,
        bus_ids: Option<&[u8]>,
    ) -> Result<(u64, Vec<CanFrame>), ParseError> {
        self.query_page_by_filter(
            offset,
            limit,
            &FrameQuery {
                can_id,
                time_start,
                time_end,
                bus_ids: bus_ids.map(<[u8]>::to_vec),
                ..FrameQuery::default()
            },
        )
    }

    pub fn query_page_by_filter(
        &self,
        offset: u64,
        limit: usize,
        query: &FrameQuery,
    ) -> Result<(u64, Vec<CanFrame>), ParseError> {
        if query.bus_ids.as_ref().is_some_and(Vec::is_empty) {
            return Ok((0, Vec::new()));
        }
        let limit = limit.min(MAX_PAGE_SIZE);
        let end = offset.saturating_add(limit as u64);
        let monotonic = self.timestamps_monotonic();
        let mut total = 0u64;
        let mut page = Vec::with_capacity(limit);
        let mut matching = Vec::new();
        self.for_each_record(|sequence, record, _| {
            if let TraceRecord::Can(frame) = record {
                if can_frame_matches_query(frame, query) {
                    total += 1;
                    if monotonic {
                        if total > offset && total <= end {
                            page.push(frame.clone());
                        }
                    } else {
                        matching.push((sequence, frame.clone()));
                    }
                }
            }
            Ok(!(monotonic && limit > 0 && total > end))
        })?;
        if !monotonic {
            matching.sort_by(|left, right| {
                left.1
                    .timestamp
                    .total_cmp(&right.1.timestamp)
                    .then_with(|| left.0.cmp(&right.0))
            });
            total = matching.len() as u64;
            page.extend(
                matching
                    .into_iter()
                    .skip(offset.min(usize::MAX as u64) as usize)
                    .take(limit)
                    .map(|(_, frame)| frame),
            );
        }
        Ok((total, page))
    }

    pub fn count_by_filter(&self, query: &FrameQuery) -> Result<u64, ParseError> {
        if let Some((_, total)) = self
            .count_cache
            .lock()
            .map_err(|error| ParseError::IndexError(error.to_string()))?
            .as_ref()
            .filter(|(cached_query, _)| cached_query == query)
        {
            return Ok(*total);
        }
        let (total, _) = self.query_page_by_filter(0, 0, query)?;
        *self
            .count_cache
            .lock()
            .map_err(|error| ParseError::IndexError(error.to_string()))? =
            Some((query.clone(), total));
        Ok(total)
    }

    pub fn read_query_page_by_filter(
        &self,
        offset: u64,
        limit: usize,
        query: &FrameQuery,
    ) -> Result<Vec<CanFrame>, ParseError> {
        Ok(self.query_page_by_filter(offset, limit, query)?.1)
    }

    pub fn read_page(&self, start: u64, limit: usize) -> Result<Vec<CanFrame>, ParseError> {
        let limit = limit.min(MAX_PAGE_SIZE);
        let end = start.saturating_add(limit as u64);
        let mut can_sequence = 0u64;
        let mut frames = Vec::with_capacity(limit);
        self.for_each_record(|_, record, _| {
            if let TraceRecord::Can(frame) = record {
                if can_sequence >= start && can_sequence < end {
                    frames.push(frame.clone());
                }
                can_sequence += 1;
                if can_sequence >= end {
                    return Ok(false);
                }
            }
            Ok(true)
        })?;
        Ok(frames)
    }

    pub fn for_each_frame(
        &self,
        time_start: f64,
        time_end: f64,
        mut visit: impl FnMut(CanFrame) -> Result<(), String>,
    ) -> Result<(), ParseError> {
        if !(time_start <= time_end) {
            return Ok(());
        }
        if self.timestamps_monotonic() {
            match &self.source {
                ReaderSource::Asc(source) => {
                    let mut cursor = RecordCursor::open(&source.path)?;
                    seek_file_cursor(
                        &source.path,
                        &source.sparse_index,
                        source.sorted_index.as_deref(),
                        source.timestamps_monotonic,
                        &mut cursor,
                        time_start,
                        false,
                        self.trace_record_count,
                        self.can_frame_count,
                    )?;
                    while let Some((_, record)) = cursor.next_record(&source.path)? {
                        if record.timestamp() > time_end {
                            break;
                        }
                        if let TraceRecord::Can(frame) = record {
                            visit(frame).map_err(ParseError::IndexError)?;
                        }
                    }
                }
                ReaderSource::Csv { records, .. } => {
                    let start = records.partition_point(|record| record.timestamp() < time_start);
                    for record in &records[start..] {
                        if record.timestamp() > time_end {
                            break;
                        }
                        if let TraceRecord::Can(frame) = record {
                            visit(frame.clone()).map_err(ParseError::IndexError)?;
                        }
                    }
                }
            }
            return Ok(());
        }

        let mut frames = Vec::new();
        self.for_each_record(|_, record, _| {
            if let TraceRecord::Can(frame) = record {
                if frame.timestamp >= time_start && frame.timestamp <= time_end {
                    frames.push(frame.clone());
                }
            }
            Ok(true)
        })?;
        frames.sort_by(|left, right| left.timestamp.total_cmp(&right.timestamp));
        for frame in frames {
            visit(frame).map_err(ParseError::IndexError)?;
        }
        Ok(())
    }

    /// 解析一行 ASC CAN 帧（支持标准 CAN、CAN FD 和 CAN/CAN FD 错误帧）。
    ///
    /// 标准 CAN 格式：`<timestamp> <channel> <can_id>[x] Rx|Tx d|r <dlc> [<hex_byte>...]`
    /// CAN FD 格式：  `<timestamp> CANFD <channel> <can_id>[x] Rx|Tx <BRS> <ESI> d|r <dlc> <byte_count> [<hex_byte>...]`
    ///
    /// - `can_id` 后缀 `x` 表示扩展帧；标准帧无后缀
    /// - `d` = data frame, `r` = remote frame
    fn parse_frame_line(line: &str) -> Result<CanFrame, ()> {
        if let Ok(frame) = crate::asc_fast::parse_can_frame_line(line.as_bytes()) {
            return Ok(frame);
        }

        Self::parse_frame_line_legacy(line)
    }

    fn parse_frame_line_legacy(line: &str) -> Result<CanFrame, ()> {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 6 {
            return Err(());
        }

        let timestamp: f64 = parts[0].parse().map_err(|_| ())?;
        if !timestamp.is_finite() {
            return Err(());
        }

        if parts
            .get(4)
            .is_some_and(|part| part.eq_ignore_ascii_case("ErrorFrame"))
        {
            return Self::parse_error_frame(timestamp, &parts);
        }

        // parts[1] 可能是 channel 号，也可能是 "CANFD" 标记
        let is_fd = parts[1].eq_ignore_ascii_case("CANFD");

        if is_fd {
            // CAN FD 格式 (parts 索引加 1)
            Self::parse_canfd_line(timestamp, &parts)
        } else {
            // 标准 CAN 格式
            Self::parse_standard_can_line(timestamp, &parts)
        }
    }

    fn parse_lin_frame_line(line: &str) -> Result<LinFrame, ()> {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 5 {
            return Err(());
        }

        let timestamp = parts[0].parse::<f64>().map_err(|_| ())?;
        if !timestamp.is_finite() || timestamp < 0.0 {
            return Err(());
        }

        let channel = parts[1];
        let channel_number = channel
            .strip_prefix('L')
            .or_else(|| channel.strip_prefix('l'))
            .filter(|number| !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()))
            .ok_or(())?;
        channel_number.parse::<u16>().map_err(|_| ())?;

        let id = u8::from_str_radix(parts[2], 16).map_err(|_| ())?;
        if id > 0x3f {
            return Err(());
        }
        let is_tx = match parts[3].to_ascii_lowercase().as_str() {
            "tx" => true,
            "rx" => false,
            _ => return Err(()),
        };
        let dlc = parts[4].parse::<u8>().map_err(|_| ())?;
        if dlc > 8 {
            return Err(());
        }

        let data_end = 5 + dlc as usize;
        if parts.len() < data_end {
            return Err(());
        }
        let mut data = [0; 8];
        for (index, byte) in parts[5..data_end].iter().enumerate() {
            data[index] = u8::from_str_radix(byte, 16).map_err(|_| ())?;
        }

        let checksum = if parts.len() == data_end {
            None
        } else if parts.len() == data_end + 3
            && parts[data_end].eq_ignore_ascii_case("checksum")
            && parts[data_end + 1] == "="
        {
            Some(u8::from_str_radix(parts[data_end + 2], 16).map_err(|_| ())?)
        } else {
            return Err(());
        };

        Ok(LinFrame {
            timestamp,
            channel: format!("L{channel_number}"),
            id,
            is_tx,
            dlc,
            data,
            checksum,
        })
    }

    fn parse_standard_can_line(timestamp: f64, parts: &[&str]) -> Result<CanFrame, ()> {
        let bus_id: u8 = parts[1].parse::<u8>().map_err(|_| ())?.saturating_sub(1);

        let (can_id, is_extended) = parse_asc_can_id(parts[2])?;

        let direction = parts[3];
        let is_tx = match direction.to_ascii_lowercase().as_str() {
            "tx" => true,
            "rx" => false,
            _ => return Err(()),
        };

        let (is_remote, _is_fd) = match parts[4] {
            "d" => (false, false),
            "r" => (true, false),
            _ => return Err(()),
        };

        let dlc: u8 = parts[5].parse().map_err(|_| ())?;
        if dlc > 8 {
            return Err(());
        }
        let dlc_usize = dlc as usize;

        let expected_data_parts = if is_remote { 0 } else { dlc_usize };
        let data_start = 6;

        if parts.len() < data_start + expected_data_parts {
            return Err(());
        }

        let mut data = [0u8; 64];
        for (i, hex_str) in parts[data_start..data_start + expected_data_parts]
            .iter()
            .enumerate()
        {
            data[i] = u8::from_str_radix(hex_str, 16).map_err(|_| ())?;
        }

        Ok(CanFrame {
            timestamp,
            bus_id,
            can_id,
            is_extended,
            is_remote,
            is_fd: false,
            is_brs: false,
            is_error: false,
            is_tx,
            dlc,
            data,
        })
    }

    fn parse_canfd_line(timestamp: f64, parts: &[&str]) -> Result<CanFrame, ()> {
        // 格式: <ts> CANFD <channel> <can_id> <Rx|Tx> <BRS> <ESI> d|r <dlc> <byte_count> <data...>
        // parts: [0]=ts [1]=CANFD [2]=ch [3]=id [4]=dir [5]=BRS [6]=ESI [7]=d/r [8]=dlc [9]=byte_cnt
        if parts.len() < 10 {
            return Err(());
        }

        let bus_id: u8 = parts[2].parse::<u8>().map_err(|_| ())?.saturating_sub(1);

        let (can_id, is_extended) = parse_asc_can_id(parts[3])?;

        let direction = parts[4];
        let is_tx = match direction.to_ascii_lowercase().as_str() {
            "tx" => true,
            "rx" => false,
            _ => return Err(()),
        };
        let is_brs = match parts[5] {
            "0" => false,
            "1" => true,
            _ => return Err(()),
        };

        match parts[6] {
            "0" | "1" => {}
            _ => return Err(()),
        }
        let is_remote = match parts[7].to_ascii_lowercase().as_str() {
            "d" => false,
            "r" => true,
            _ => return Err(()),
        };
        if is_remote {
            return Err(());
        }

        let dlc: u8 = parts[8].parse().map_err(|_| ())?;
        let expected_byte_count = canfd_byte_count(dlc).ok_or(())?;
        let byte_count: usize = parts[9].parse().map_err(|_| ())?;
        if byte_count != expected_byte_count {
            return Err(());
        }

        let expected_data_parts = byte_count;
        let data_start = 10;

        if parts.len() < data_start + expected_data_parts {
            return Err(());
        }

        let mut data = [0u8; 64];
        for (i, hex_str) in parts[data_start..data_start + expected_data_parts]
            .iter()
            .enumerate()
        {
            data[i] = u8::from_str_radix(hex_str, 16).map_err(|_| ())?;
        }

        Ok(CanFrame {
            timestamp,
            bus_id,
            can_id,
            is_extended,
            is_remote,
            is_fd: true,
            is_brs,
            is_error: false,
            is_tx,
            // CAN FD 的 DLC 是编码值(0-15)，需用 byte_count 作为实际数据长度
            dlc: byte_count as u8,
            data,
        })
    }

    fn parse_error_frame(timestamp: f64, parts: &[&str]) -> Result<CanFrame, ()> {
        if parts.len() < 22 || !parts[1].eq_ignore_ascii_case("CANFD") {
            return Err(());
        }
        let bus_id = parts[2].parse::<u8>().map_err(|_| ())?.saturating_sub(1);
        let is_tx = match parts[3].to_ascii_lowercase().as_str() {
            "tx" => true,
            "rx" => false,
            _ => return Err(()),
        };

        // ErrorText varies in length; extFlags and its fixed trailer identify the payload layout.
        let ext_flags_index = parts.len().checked_sub(6).ok_or(())?;
        let ext_flags = u8::from_str_radix(parts[ext_flags_index], 16).map_err(|_| ())?;
        if ext_flags & !0x1f != 0 {
            return Err(());
        }

        let is_fd = ext_flags & 1 != 0;
        for field_start in 5..ext_flags_index {
            let duration_index;
            let data_start;
            let data_len;

            if is_fd {
                if field_start + 10 > ext_flags_index {
                    continue;
                }
                let Ok(length) = parts[field_start + 9].parse::<usize>() else {
                    continue;
                };
                if length > 64 || ext_flags_index != field_start + 11 + length {
                    continue;
                }
                data_len = length;
                data_start = field_start + 10;
                duration_index = data_start + data_len;
            } else {
                if ext_flags_index != field_start + 10 {
                    continue;
                }
                data_len = 0;
                data_start = field_start + 9;
                duration_index = data_start;
            }

            if u32::from_str_radix(parts[field_start], 16).is_err()
                || u32::from_str_radix(parts[field_start + 1], 16).is_err()
                || u32::from_str_radix(parts[field_start + 2], 16).is_err()
                || parts[field_start + 4].parse::<u32>().is_err()
                || parts[duration_index].parse::<u64>().is_err()
            {
                continue;
            }
            let can_id_str = parts[field_start + 5]
                .strip_suffix('x')
                .unwrap_or(parts[field_start + 5]);
            let Ok(can_id) = u32::from_str_radix(can_id_str, 16) else {
                continue;
            };
            let Ok(brs) = parts[field_start + 6].parse::<u8>() else {
                continue;
            };
            let Ok(esi) = parts[field_start + 7].parse::<u8>() else {
                continue;
            };
            let Ok(dlc) = u8::from_str_radix(parts[field_start + 8], 16) else {
                continue;
            };
            if brs > 1 || esi > 1 || dlc > 15 || (!is_fd && dlc > 8) {
                continue;
            }

            let mut data = [0u8; 64];
            let mut valid_data = true;
            for (index, byte) in parts[data_start..data_start + data_len].iter().enumerate() {
                match u8::from_str_radix(byte, 16) {
                    Ok(value) => data[index] = value,
                    Err(_) => {
                        valid_data = false;
                        break;
                    }
                }
            }
            if !valid_data {
                continue;
            }

            return Ok(CanFrame {
                timestamp,
                bus_id,
                can_id,
                is_extended: can_id > 0x7ff,
                is_remote: false,
                is_fd,
                is_brs: ext_flags & 2 != 0,
                is_error: true,
                is_tx,
                dlc: data_len as u8,
                data,
            });
        }

        Err(())
    }
}

fn seek_file_cursor(
    path: &Path,
    sparse_index: &[SparseEntry],
    sorted_index: Option<&[SortedIndexEntry]>,
    timestamps_monotonic: bool,
    cursor: &mut RecordCursor,
    timestamp: f64,
    can_only: bool,
    trace_record_count: u64,
    can_frame_count: u64,
) -> Result<(), ParseError> {
    if timestamps_monotonic {
        let insertion = sparse_index.partition_point(|entry| entry.timestamp < timestamp);
        let checkpoint = sparse_index.get(insertion.saturating_sub(1));
        if let Some(checkpoint) = checkpoint {
            cursor.seek_to(
                path,
                checkpoint.offset,
                checkpoint.record_seq,
                checkpoint.can_seq,
                checkpoint.line_number,
            )?;
        } else {
            cursor.seek_to(path, 0, 0, 0, 0)?;
        }
        while let Some((_, record)) = cursor.next_record(path)? {
            let matches_type = !can_only || matches!(record, TraceRecord::Can(_));
            if matches_type && record.timestamp() >= timestamp {
                cursor.pending = Some((cursor.next_record_seq - 1, record));
                return Ok(());
            }
        }
    } else {
        if let Some(sorted_index) = sorted_index {
            let insertion = sorted_index.partition_point(|entry| {
                entry.timestamp.total_cmp(&timestamp).is_lt()
            });
            let entry = sorted_index[insertion..]
                .iter()
                .find(|entry| !can_only || entry.is_can);
            if let Some(entry) = entry {
                cursor.seek_to(
                    path,
                    entry.offset,
                    entry.record_seq,
                    entry.can_seq,
                    entry.line_number,
                )?;
                if let Some((_, record)) = cursor.next_record(path)? {
                    cursor.pending = Some((entry.record_seq, record));
                    return Ok(());
                }
            }
        }
    }

    let end = std::fs::metadata(path)
        .map_err(|source| ParseError::FileRead {
            path: path.to_path_buf(),
            source,
        })?
        .len();
    cursor.seek_to(path, end, trace_record_count, can_frame_count, usize::MAX)?;
    Ok(())
}

impl CanFrameStream for AscReader {
    fn next(&mut self) -> Result<Option<CanFrame>, SeekError> {
        match &mut self.source {
            ReaderSource::Asc(source) => loop {
                let Some((_, record)) = source
                    .can_cursor
                    .next_record(&source.path)
                    .map_err(|error| SeekError::IoError(error.to_string()))?
                else {
                    return Ok(None);
                };
                if let TraceRecord::Can(frame) = record {
                    return Ok(Some(frame));
                }
            },
            ReaderSource::Csv {
                records,
                can_cursor,
                can_consumed,
                ..
            } => {
                while let Some(record) = records.get(*can_cursor) {
                    *can_cursor += 1;
                    if let TraceRecord::Can(frame) = record {
                        *can_consumed += 1;
                        return Ok(Some(frame.clone()));
                    }
                }
                Ok(None)
            }
        }
    }

    fn seek(&mut self, timestamp: f64) -> Result<(), SeekError> {
        match &mut self.source {
            ReaderSource::Asc(source) => seek_file_cursor(
                &source.path,
                &source.sparse_index,
                source.sorted_index.as_deref(),
                source.timestamps_monotonic,
                &mut source.can_cursor,
                timestamp,
                true,
                self.trace_record_count,
                self.can_frame_count,
            )
            .map_err(|error| SeekError::IoError(error.to_string())),
            ReaderSource::Csv {
                records,
                can_cursor,
                can_consumed,
                timestamps_monotonic,
                ..
            } => {
                let best = if *timestamps_monotonic {
                    records.iter().position(|record| {
                        matches!(record, TraceRecord::Can(_)) && record.timestamp() >= timestamp
                    })
                } else {
                    records
                        .iter()
                        .enumerate()
                        .filter(|(_, record)| {
                            matches!(record, TraceRecord::Can(_)) && record.timestamp() >= timestamp
                        })
                        .min_by(|(left_seq, left), (right_seq, right)| {
                            left.timestamp()
                                .total_cmp(&right.timestamp())
                                .then_with(|| left_seq.cmp(right_seq))
                        })
                        .map(|(sequence, _)| sequence)
                };
                *can_cursor = best.unwrap_or(records.len());
                *can_consumed = records[..*can_cursor]
                    .iter()
                    .filter(|record| matches!(record, TraceRecord::Can(_)))
                    .count() as u64;
                Ok(())
            }
        }
    }

    fn rewind(&mut self) -> Result<(), SeekError> {
        match &mut self.source {
            ReaderSource::Asc(source) => {
                source
                    .trace_cursor
                    .rewind(&source.path)
                    .map_err(|error| SeekError::IoError(error.to_string()))?;
                source
                    .can_cursor
                    .rewind(&source.path)
                    .map_err(|error| SeekError::IoError(error.to_string()))
            }
            ReaderSource::Csv {
                trace_cursor,
                can_cursor,
                can_consumed,
                ..
            } => {
                *trace_cursor = 0;
                *can_cursor = 0;
                *can_consumed = 0;
                Ok(())
            }
        }
    }

    fn metadata(&self) -> &StreamMetadata {
        &self.metadata
    }

    fn timestamp_origin(&self) -> f64 {
        self.timestamp_origin
    }

    fn progress(&self) -> Option<f64> {
        if self.can_frame_count == 0 {
            return Some(0.0);
        }
        let consumed = match &self.source {
            ReaderSource::Asc(source) => {
                source.can_cursor.can_record_seq
                    - u64::from(
                        source
                            .can_cursor
                            .pending
                            .as_ref()
                            .is_some_and(|(_, record)| matches!(record, TraceRecord::Can(_))),
                    )
            }
            ReaderSource::Csv { can_consumed, .. } => *can_consumed,
        };
        Some(consumed as f64 / self.can_frame_count as f64)
    }
}

impl TraceRecordStream for AscReader {
    fn next_record(&mut self) -> Result<Option<TraceRecord>, SeekError> {
        match &mut self.source {
            ReaderSource::Asc(source) => source
                .trace_cursor
                .next_record(&source.path)
                .map(|record| record.map(|(_, record)| record))
                .map_err(|error| SeekError::IoError(error.to_string())),
            ReaderSource::Csv {
                records,
                trace_cursor,
                ..
            } => {
                let record = records.get(*trace_cursor).cloned();
                if record.is_some() {
                    *trace_cursor += 1;
                }
                Ok(record)
            }
        }
    }

    fn seek_record(&mut self, timestamp: f64) -> Result<(), SeekError> {
        match &mut self.source {
            ReaderSource::Asc(source) => seek_file_cursor(
                &source.path,
                &source.sparse_index,
                source.sorted_index.as_deref(),
                source.timestamps_monotonic,
                &mut source.trace_cursor,
                timestamp,
                false,
                self.trace_record_count,
                self.can_frame_count,
            )
            .map_err(|error| SeekError::IoError(error.to_string())),
            ReaderSource::Csv {
                records,
                trace_cursor,
                timestamps_monotonic,
                ..
            } => {
                *trace_cursor = if *timestamps_monotonic {
                    records
                        .iter()
                        .position(|record| record.timestamp() >= timestamp)
                        .unwrap_or(records.len())
                } else {
                    records
                        .iter()
                        .enumerate()
                        .filter(|(_, record)| record.timestamp() >= timestamp)
                        .min_by(|(left_seq, left), (right_seq, right)| {
                            left.timestamp()
                                .total_cmp(&right.timestamp())
                                .then_with(|| left_seq.cmp(right_seq))
                        })
                        .map(|(sequence, _)| sequence)
                        .unwrap_or(records.len())
                };
                Ok(())
            }
        }
    }

    fn record_count(&self) -> u64 {
        self.trace_record_count
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use canscope_core::{CanFrameStream, FileFormat, TraceRecord, TraceRecordStream};

    use super::{ReaderSource, payload_contains_hex};
    use crate::asc_fast::parse_can_frame_line as parse_fast_can_frame_line;
    use crate::{AscReader, FrameQuery, TraceRecordType};

    #[test]
    fn payload_hex_search_is_case_insensitive_and_supports_partial_nibbles() {
        let payload = [0x01, 0xAB, 0xC0];
        assert!(payload_contains_hex(&payload, "1aB"));
        assert!(payload_contains_hex(&payload, "AbC"));
        assert!(payload_contains_hex(&payload, ""));
        assert!(!payload_contains_hex(&payload, "ABC1"));
        assert!(!payload_contains_hex(&payload, "G"));
        assert!(!payload_contains_hex(&[], "0"));
    }

    #[test]
    fn fast_can_parser_matches_existing_parser() {
        let lines = [
            "  0.000000 1 100 Rx d 2 11 22",
            "0.010000\t2\t1000X\tTx\td\t1\tAA\r\n",
            "0.020000 1 100 Rx r 4",
            "0.030000 CANFD 1 100 Rx 1 0 d 9 12 00 01 02 03 04 05 06 07 08 09 0A 0B",
        ];

        for line in lines {
            assert_eq!(
                parse_fast_can_frame_line(line.as_bytes()),
                AscReader::parse_frame_line_legacy(line)
            );
        }
    }

    #[test]
    fn fast_can_parser_rejects_malformed_frames() {
        for line in [
            "NaN 1 100 Rx d 1 00",
            "0.0 1 100 Rx d 1 GG",
            "0.0 CANFD 1 100 Rx 2 0 d 8 8 00 00 00 00 00 00 00 00",
        ] {
            assert!(parse_fast_can_frame_line(line.as_bytes()).is_err());
            assert!(AscReader::parse_frame_line_legacy(line).is_err());
        }
    }

    #[test]
    #[ignore = "manual parser throughput benchmark"]
    fn benchmark_fast_against_legacy_can_parser() {
        const FRAME_COUNT: u64 = 2_446_403;
        let line = "0.000001 1 100 Rx d 8 11 22 33 44 55 66 77 88";

        let fast_started = std::time::Instant::now();
        let mut fast_checksum = 0u64;
        for _ in 0..FRAME_COUNT {
            let frame = std::hint::black_box(
                parse_fast_can_frame_line(std::hint::black_box(line.as_bytes())).unwrap(),
            );
            fast_checksum = fast_checksum.wrapping_add(u64::from(frame.can_id));
        }
        let fast_elapsed = fast_started.elapsed();

        let legacy_started = std::time::Instant::now();
        let mut legacy_checksum = 0u64;
        for _ in 0..FRAME_COUNT {
            let frame = std::hint::black_box(
                AscReader::parse_frame_line_legacy(std::hint::black_box(line)).unwrap(),
            );
            legacy_checksum = legacy_checksum.wrapping_add(u64::from(frame.can_id));
        }
        let legacy_elapsed = legacy_started.elapsed();

        assert_eq!(fast_checksum, legacy_checksum);
        eprintln!(
            "fast: {:.0} lines/s ({fast_elapsed:?}); legacy: {:.0} lines/s ({legacy_elapsed:?})",
            FRAME_COUNT as f64 / fast_elapsed.as_secs_f64(),
            FRAME_COUNT as f64 / legacy_elapsed.as_secs_f64(),
        );
    }

    fn write_temp_asc(name: &str, content: &str) -> String {
        let dir = std::env::temp_dir();
        let path = dir.join(format!("canscope_test_{}_{}.asc", std::process::id(), name));
        let mut file = std::fs::File::create(&path).unwrap();
        file.write_all(content.as_bytes()).unwrap();
        path.to_string_lossy().to_string()
    }

    fn write_temp_csv(name: &str, content: &str) -> String {
        let dir = std::env::temp_dir();
        let path = dir.join(format!("canscope_test_{}_{}.csv", std::process::id(), name));
        let mut file = std::fs::File::create(&path).unwrap();
        file.write_all(content.as_bytes()).unwrap();
        path.to_string_lossy().to_string()
    }

    #[test]
    fn parse_csv_seconds_and_hex_payload() {
        let csv = write_temp_csv(
            "seconds",
            "timestamp,can_id,dlc,data,bus_id\n0.000,0x100,2,0x11 0x22,0\n1.250,256,2,33 44,0\n",
        );
        let cache = std::env::temp_dir().join(format!(
            "canscope_test_cache_{}_seconds",
            std::process::id()
        ));
        let mut reader = AscReader::open_with_cache(&csv, cache).unwrap();

        assert_eq!(reader.frame_count(), 2);
        assert_eq!(
            reader.metadata().source_type,
            canscope_core::SourceType::File {
                path: std::fs::canonicalize(&csv).unwrap(),
                format: FileFormat::Csv,
            }
        );
        let first = reader.next().unwrap().unwrap();
        assert_eq!(first.timestamp, 0.0);
        assert_eq!(first.can_id, 0x100);
        assert_eq!(first.dlc, 2);
        assert_eq!(first.payload(), &[0x11, 0x22]);
        std::fs::remove_file(csv).ok();
    }

    #[test]
    fn parse_semicolon_csv_milliseconds() {
        let csv = write_temp_csv(
            "milliseconds",
            "timestamp_ms;can_id;data;channel\n1250;18DAF110;AA BB CC;1\n2500;512;0102;1\n",
        );
        let cache = std::env::temp_dir().join(format!(
            "canscope_test_cache_{}_milliseconds",
            std::process::id()
        ));
        let mut reader = AscReader::open_with_cache(&csv, cache).unwrap();
        let first = reader.next().unwrap().unwrap();
        assert!((first.timestamp - 1.25).abs() < 1e-9);
        assert_eq!(first.can_id, 0x18DAF110);
        assert_eq!(first.payload(), &[0xaa, 0xbb, 0xcc]);
        assert_eq!(first.bus_id, 1);
        std::fs::remove_file(csv).ok();
    }

    #[test]
    fn parse_simple_asc() {
        let asc = r#"date Wed Dec 31 00:00:00 2025
base hex  timestamps absolute
internal events logged
Begin Triggerblock Wed Dec 31 00:00:00 2025
   0.000000 1  100             Rx   d 8 11 22 33 44 55 66 77 88
   0.010000 1  200             Rx   d 4 AA BB CC DD
   0.020000 1  1A0             Rx   d 3 01 02 03
End Triggerblock
"#;
        let path = write_temp_asc("simple", asc);
        let mut reader = AscReader::open(&path).unwrap();

        let meta = reader.metadata();
        assert_eq!(meta.bus_count, 1);
        assert_eq!(meta.total_frames, Some(3));
        assert!(meta.duration.is_some());
        assert_eq!(meta.start_time.as_deref(), Some("2025-12-31T00:00:00"));

        let f1 = reader.next().unwrap().unwrap();
        assert!((f1.timestamp - 0.000000).abs() < 1e-9);
        assert_eq!(f1.bus_id, 0);
        assert_eq!(f1.can_id, 0x100);
        assert!(!f1.is_extended);
        assert!(!f1.is_remote);
        assert_eq!(f1.dlc, 8);
        assert_eq!(
            &f1.payload()[..8],
            &[0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88]
        );

        let f2 = reader.next().unwrap().unwrap();
        assert_eq!(f2.can_id, 0x200);
        assert_eq!(f2.dlc, 4);
        assert_eq!(&f2.payload()[..4], &[0xAA, 0xBB, 0xCC, 0xDD]);

        let f3 = reader.next().unwrap().unwrap();
        assert_eq!(f3.can_id, 0x1A0);
        assert_eq!(f3.dlc, 3);

        assert!(reader.next().unwrap().is_none());
    }

    #[test]
    fn indexes_lin_rows_and_measurement_markers_without_changing_can_reads() {
        let asc = r#"date Mon Dec 7 22:21:54.816 PM 2026
Begin TriggerBlock Mon Dec 7 22:21:54.816 PM 2026
0.000000 Start of measurement
0.000000 L17 1A Rx 8 00 50 32 00 00 00 00 00 checksum = 00
0.000010 1 100 Rx d 1 AA
0.000020 L18 17 Tx 2 80 00 checksum = 4F
End TriggerBlock
"#;
        let path = write_temp_asc("mixed_lin_can", asc);
        let cache = std::env::temp_dir().join(format!(
            "canscope_test_cache_{}_mixed_lin_can",
            std::process::id()
        ));
        let mut reader = AscReader::open_with_cache(&path, &cache).unwrap();

        assert_eq!(reader.metadata().total_frames, Some(3));
        assert_eq!(reader.frame_count(), 1);
        assert_eq!(reader.trace_record_count(), 3);
        assert_eq!(reader.timestamp_origin(), 0.0);

        let (lin_count, lin_records) = reader
            .query_trace_page(
                0,
                10,
                &FrameQuery {
                    record_type: Some(TraceRecordType::Lin),
                    ..FrameQuery::default()
                },
            )
            .unwrap();
        assert_eq!(lin_count, 2);
        assert_eq!(lin_records.len(), 2);
        let (TraceRecord::Lin(first_lin), _) = &lin_records[0] else {
            panic!("expected LIN record");
        };
        assert_eq!(first_lin.channel, "L17");
        assert_eq!(first_lin.id, 0x1a);
        assert!(!first_lin.is_tx);
        assert_eq!(first_lin.dlc, 8);
        assert_eq!(&first_lin.data, &[0x00, 0x50, 0x32, 0, 0, 0, 0, 0]);
        assert_eq!(first_lin.checksum, Some(0));
        let (TraceRecord::Lin(second_lin), _) = &lin_records[1] else {
            panic!("expected LIN record");
        };
        assert_eq!(second_lin.channel, "L18");
        assert!(second_lin.is_tx);
        assert_eq!(second_lin.checksum, Some(0x4f));

        let mut records = Vec::new();
        while let Some(record) = reader.next_record().unwrap() {
            records.push(record);
        }
        assert!(matches!(records[0], TraceRecord::Lin(_)));
        assert!(matches!(records[1], TraceRecord::Can(_)));
        assert!(matches!(records[2], TraceRecord::Lin(_)));

        reader.seek_record(0.000005).unwrap();
        assert!(matches!(
            reader.next_record().unwrap(),
            Some(TraceRecord::Can(_))
        ));

        let can = reader.next().unwrap().unwrap();
        assert_eq!(can.can_id, 0x100);
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn rejects_malformed_lin_row_instead_of_treating_it_as_can() {
        let asc = "Begin TriggerBlock\n\
                   0.000000 L17 1A Rx 8 00 50 checksum = ZZ\n\
                   End TriggerBlock\n";
        let path = write_temp_asc("malformed_lin", asc);
        let cache = std::env::temp_dir().join(format!(
            "canscope_test_cache_{}_malformed_lin",
            std::process::id()
        ));
        let error = match AscReader::open_with_cache(&path, cache) {
            Ok(_) => panic!("malformed LIN row should fail parsing"),
            Err(error) => error,
        };
        assert!(error.to_string().contains("L17"));
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn duration_is_relative_to_first_frame_timestamp() {
        let asc = r#"date Wed Dec 31 00:00:00 2025
base hex  timestamps absolute
Begin Triggerblock Wed Dec 31 00:00:00 2025
  10.000000 1  100             Rx   d 1 AA
  12.500000 1  200             Rx   d 1 BB
End Triggerblock
"#;
        let path = write_temp_asc("nonzero_origin", asc);
        let mut reader = AscReader::open(&path).unwrap();

        assert_eq!(reader.timestamp_origin(), 10.0);
        assert_eq!(reader.metadata().duration, Some(2.5));
        assert_eq!(reader.next().unwrap().unwrap().timestamp, 10.0);
    }

    #[test]
    fn parse_extended_frame() {
        let asc = r#"date Wed Dec 31 00:00:00 2025
base hex  timestamps absolute
Begin Triggerblock Wed Dec 31 00:00:00 2025
   0.000000 1  1000x            Rx   d 8 00 00 00 00 00 00 00 00
   0.001000 1  1FFFFFFF         Rx   d 1 FF
End Triggerblock
"#;
        let path = write_temp_asc("extended", asc);
        let mut reader = AscReader::open(&path).unwrap();

        let f1 = reader.next().unwrap().unwrap();
        assert_eq!(f1.can_id, 0x1000);
        assert!(f1.is_extended);

        let f2 = reader.next().unwrap().unwrap();
        assert_eq!(f2.can_id, 0x1FFFFFFF);
        assert!(f2.is_extended);
    }

    #[test]
    fn parse_remote_frame() {
        let asc = r#"date Wed Dec 31 00:00:00 2025
base hex  timestamps absolute
Begin Triggerblock Wed Dec 31 00:00:00 2025
   0.000000 1  100             Rx   r 4
End Triggerblock
"#;
        let path = write_temp_asc("remote", asc);
        let mut reader = AscReader::open(&path).unwrap();

        let f = reader.next().unwrap().unwrap();
        assert!(f.is_remote);
        assert_eq!(f.dlc, 4);
    }

    #[test]
    fn parse_canfd_brs_flags() {
        let asc = r#"Begin Triggerblock
0.000000 CANFD 1 100 Rx 1 0 d 8 8 00 01 02 03 04 05 06 07
0.010000 CANFD 1 101 Rx 0 0 d 8 8 00 01 02 03 04 05 06 07
End Triggerblock
"#;
        let path = write_temp_asc("canfd_brs", asc);
        let mut reader = AscReader::open(&path).unwrap();

        assert!(reader.next().unwrap().unwrap().is_brs);
        assert!(!reader.next().unwrap().unwrap().is_brs);
    }

    #[test]
    fn parses_canfd_dlc_as_actual_payload_length() {
        for (dlc, byte_count) in [
            (0, 0),
            (8, 8),
            (9, 12),
            (10, 16),
            (11, 20),
            (12, 24),
            (13, 32),
            (14, 48),
            (15, 64),
        ] {
            let data = vec!["00"; byte_count].join(" ");
            let line = format!("0 CANFD 1 100 Rx 0 0 d {dlc} {byte_count} {data}");
            let frame = AscReader::parse_frame_line(&line).unwrap();

            assert!(frame.is_fd);
            assert_eq!(frame.dlc as usize, byte_count);
            assert_eq!(frame.payload().len(), byte_count);
        }
    }

    #[test]
    fn rejects_invalid_asc_payload_lengths_and_flags() {
        let invalid_lines = [
            "0 1 100 Rx d 9 00 00 00 00 00 00 00 00 00",
            "0 CANFD 1 100 Rx 0 0 d 15 65",
            "0 CANFD 1 100 Rx 0 0 d 10 8 00 00 00 00 00 00 00 00",
            "0 CANFD 1 100 Rx 0 2 d 8 8 00 00 00 00 00 00 00 00",
            "0 CANFD 1 100 Rx 0 0 r 8 8",
        ];
        for line in invalid_lines {
            assert!(AscReader::parse_frame_line(line).is_err(), "{line}");
        }
    }

    #[test]
    fn parses_classic_and_canfd_error_frames() {
        let data = vec!["00"; 64].join(" ");
        let asc = format!(
            "Begin Triggerblock\n\
             0.051203 CANFD 1 Rx ErrorFrame Stuff Error fffe 82 20a2 Arb.5 0 0 0 0 0 11984 10 0 46500250 460a0250 20011736 20010205\n\
             10.006898 CANFD 1 Tx ErrorFrame Not Acknowledge error, dominant error flag fffe c7 31ca Arb.556 44 0 0 0 f 64 {data} 1331984 11 0 46500250 460a0250 20011736 20010205\n\
             End Triggerblock\n"
        );
        let path = write_temp_asc("error_frames", &asc);
        let mut reader = AscReader::open(&path).unwrap();

        assert_eq!(reader.metadata().total_frames, Some(2));

        let classic = reader.next().unwrap().unwrap();
        assert!(classic.is_error);
        assert!(!classic.is_fd);
        assert!(!classic.is_tx);
        assert_eq!(classic.timestamp, 0.051203);
        assert_eq!(classic.can_id, 0);
        assert_eq!(classic.dlc, 0);
        assert!(!classic.is_brs);

        let canfd = reader.next().unwrap().unwrap();
        assert!(canfd.is_error);
        assert!(canfd.is_fd);
        assert!(canfd.is_tx);
        assert_eq!(canfd.can_id, 0);
        assert_eq!(canfd.dlc, 64);
        assert_eq!(canfd.payload(), &[0; 64]);
        assert!(reader.next().unwrap().is_none());
    }

    #[test]
    fn parse_sample_trace() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("examples")
            .join("sample_trace.asc");
        assert!(path.exists(), "sample_trace.asc not found at {:?}", path);

        let mut reader = AscReader::open(&path).unwrap();
        let mut frames = Vec::new();
        while let Some(f) = reader.next().unwrap() {
            frames.push(f);
        }

        assert_eq!(frames.len(), 25, "expected 25 frames");

        let meta = reader.metadata();
        assert_eq!(meta.total_frames, Some(25));
        assert_eq!(meta.bus_count, 2);

        let f_ext = frames.iter().find(|f| f.can_id == 0x350).unwrap();
        assert!(f_ext.is_extended, "0x350 should be extended frame");

        let f_ch2 = frames.iter().find(|f| f.bus_id == 1).unwrap();
        assert_eq!(f_ch2.can_id, 0x200, "channel 2 should have SteeringInfo");
    }

    #[test]
    fn seek_and_progress() {
        let asc = r#"date Wed Dec 31 00:00:00 2025
base hex  timestamps absolute
Begin Triggerblock Wed Dec 31 00:00:00 2025
   0.000000 1  100             Rx   d 1 00
   0.010000 1  100             Rx   d 1 01
   0.020000 1  100             Rx   d 1 02
   0.030000 1  100             Rx   d 1 03
End Triggerblock
"#;
        let path = write_temp_asc("seek", asc);
        let mut reader = AscReader::open(&path).unwrap();

        reader.seek(0.015).unwrap();
        let f = reader.next().unwrap().unwrap();
        assert!((f.timestamp - 0.020000).abs() < 1e-6);

        reader.seek(0.0).unwrap();
        let progress = reader.progress().unwrap();
        assert!((progress - 0.0).abs() < 1e-9);
    }

    #[test]
    fn streaming_seek_uses_sparse_checkpoints() {
        let mut asc = String::from("Begin Triggerblock\n");
        for index in 0..1_200 {
            asc.push_str(&format!("{:.6} 1 100 Rx d 1 00\n", index as f64 / 1_000.0));
        }
        asc.push_str("End Triggerblock\n");
        let path = write_temp_asc("sparse_seek", &asc);
        let mut reader = AscReader::open(&path).unwrap();

        assert_eq!(reader.trace_record_count(), 1_200);
        assert!(matches!(
            &reader.source,
            ReaderSource::Asc(source) if source.sorted_index.is_none()
        ));
        reader.seek_record(0.777).unwrap();
        let record = reader.next_record().unwrap().unwrap();
        assert!((record.timestamp() - 0.777).abs() < 1e-9);
    }

    #[test]
    fn for_each_frame_limits_monotonic_scan_to_requested_time_range() {
        let mut asc = String::from("Begin Triggerblock\n");
        for index in 0..1_200 {
            asc.push_str(&format!("{:.6} 1 100 Rx d 1 00\n", index as f64 / 1_000.0));
        }
        asc.push_str("End Triggerblock\n");
        let path = write_temp_asc("bounded_frame_range", &asc);
        let reader = AscReader::open(&path).unwrap();
        let mut timestamps = Vec::new();

        reader
            .for_each_frame(0.777, 0.780, |frame| {
                timestamps.push(frame.timestamp);
                Ok(())
            })
            .unwrap();

        assert_eq!(timestamps, [0.777, 0.778, 0.779, 0.780]);
        let mut invalid_range = Vec::new();
        reader
            .for_each_frame(f64::NAN, 1.0, |frame| {
                invalid_range.push(frame.timestamp);
                Ok(())
            })
            .unwrap();
        assert!(invalid_range.is_empty());
    }

    #[test]
    fn non_monotonic_seek_and_trace_pages_keep_timestamp_order_semantics() {
        let asc = r#"Begin Triggerblock
0.300000 1 100 Rx d 1 00
0.100000 1 101 Rx d 1 01
0.200000 1 102 Rx d 1 02
End Triggerblock
"#;
        let path = write_temp_asc("non_monotonic", asc);
        let mut reader = AscReader::open(&path).unwrap();

        match &reader.source {
            ReaderSource::Asc(source) => {
                assert!(!source.timestamps_monotonic);
                assert_eq!(source.sorted_index.as_ref().map(Vec::len), Some(3));
            }
            ReaderSource::Csv { .. } => panic!("expected ASC source"),
        }

        reader.seek_record(0.15).unwrap();
        let record = reader.next_record().unwrap().unwrap();
        assert_eq!(record.timestamp(), 0.2);

        reader.seek_record(0.25).unwrap();
        let record = reader.next_record().unwrap().unwrap();
        assert_eq!(record.timestamp(), 0.3);

        let (total, records) = reader
            .query_trace_page(0, 10, &FrameQuery::default())
            .unwrap();
        assert_eq!(total, 3);
        assert_eq!(
            records
                .iter()
                .map(|(record, _)| record.timestamp())
                .collect::<Vec<_>>(),
            [0.1, 0.2, 0.3]
        );
        assert_eq!(records[1].1, Some(0.1));
        assert_eq!(records[2].1, None);
    }

    #[test]
    fn non_monotonic_can_seek_skips_sorted_lin_entries() {
        let asc = r#"Begin Triggerblock
2.000000 1 100 Rx d 1 00
1.000000 L18 17 Rx 0
3.000000 1 102 Rx d 1 02
End Triggerblock
"#;
        let path = write_temp_asc("non_monotonic_can_seek", asc);
        let mut reader = AscReader::open(&path).unwrap();

        reader.seek(0.5).unwrap();
        let frame = reader.next().unwrap().unwrap();

        assert_eq!(frame.timestamp, 2.0);
        assert_eq!(frame.can_id, 0x100);
    }

    #[test]
    fn monotonic_filtered_pages_stop_after_requested_page_but_count_scans_all() {
        let mut asc = String::from("Begin Triggerblock\n");
        for index in 0..1_200 {
            asc.push_str(&format!("{:.6} 1 100 Rx d 1 00\n", index as f64 / 1_000.0));
        }
        asc.push_str("End Triggerblock\n");
        let path = write_temp_asc("bounded_filtered_page", &asc);
        let reader = AscReader::open(&path).unwrap();
        let query = FrameQuery::default();

        let (page_total, page) = reader.query_page_by_filter(0, 10, &query).unwrap();
        assert_eq!(page_total, 11);
        assert_eq!(page.len(), 10);
        assert_eq!(reader.count_by_filter(&query).unwrap(), 1_200);

        let (trace_page_total, trace_page) = reader.query_trace_page(0, 10, &query).unwrap();
        assert_eq!(trace_page_total, 11);
        assert_eq!(trace_page.len(), 10);
    }

    #[test]
    fn streaming_reader_pages_filters_without_disk_cache() {
        let asc = r#"Begin Triggerblock
0.000000 1 100 Rx d 1 00
0.010000 1 200 Rx d 1 01
0.020000 1 100 Rx d 1 02
End Triggerblock
"#;
        let path = write_temp_asc("stream_page", asc);
        let cache_dir = std::env::temp_dir().join(format!(
            "canscope_stream_test_{}_{}",
            std::process::id(),
            "stream_page"
        ));
        let mut progress = Vec::new();
        let reader = AscReader::open_with_cache_and_progress(&path, &cache_dir, |count| {
            progress.push(count);
            Ok(())
        })
        .unwrap();
        assert_eq!(reader.frame_count(), 3);
        assert!(!progress.is_empty());

        let (total, frames) = reader.query_page(1, 1, Some(0x100), None, None).unwrap();
        assert_eq!(total, 2);
        assert_eq!(frames.len(), 1);
        assert!((frames[0].timestamp - 0.02).abs() < 1e-9);

        let (bus_total, bus_frames) = reader
            .query_page_by_bus_ids(0, 10, None, None, None, Some(&[0]))
            .unwrap();
        assert_eq!(bus_total, 3);
        assert!(bus_frames.iter().all(|frame| frame.bus_id == 0));
        let (empty_total, empty_frames) = reader
            .query_page_by_bus_ids(0, 10, None, None, None, Some(&[]))
            .unwrap();
        assert_eq!(empty_total, 0);
        assert!(empty_frames.is_empty());
        let query = FrameQuery {
            record_type: None,
            can_id: Some(0x100),
            time_start: Some(0.01),
            time_end: Some(0.02),
            bus_ids: Some(vec![0]),
            flags_mask: 8,
            flags_value: 0,
            dlc: Some(1),
            data_hex_contains: Some("02".into()),
        };
        let (query_total, query_frames) = reader.query_page_by_filter(0, 10, &query).unwrap();
        assert_eq!(query_total, 1);
        assert_eq!(query_frames[0].timestamp, 0.02);
        assert_eq!(reader.count_by_filter(&query).unwrap(), query_total);
        assert_eq!(
            reader.read_query_page_by_filter(0, 10, &query).unwrap(),
            query_frames
        );

        drop(reader);
        let mut rescanned_progress = Vec::new();
        let rescanned = AscReader::open_with_cache_and_progress(&path, &cache_dir, |count| {
            rescanned_progress.push(count);
            Ok(())
        })
        .unwrap();
        assert_eq!(rescanned.frame_count(), 3);
        assert!(!rescanned_progress.is_empty());
        assert!(!cache_dir.exists());
    }

    #[test]
    fn query_trace_page_returns_raw_previous_timestamp_in_file_order() {
        let asc = r#"Begin Triggerblock
0.000000 1 100 Rx d 1 00
0.010000 1 200 Rx d 1 01
0.020000 1 100 Rx d 1 02
End Triggerblock
"#;
        let path = write_temp_asc("raw_prev_timestamp", asc);
        let cache_dir = std::env::temp_dir().join(format!(
            "canscope_index_test_{}_raw_prev_timestamp",
            std::process::id()
        ));
        let reader = AscReader::open_with_cache(&path, &cache_dir).unwrap();

        let (total, records) = reader
            .query_trace_page(0, 10, &FrameQuery::default())
            .unwrap();
        assert_eq!(total, 3);
        assert_eq!(records.len(), 3);
        assert_eq!(records[0].1, None);
        assert!((records[1].1.unwrap() - 0.0).abs() < 1e-9);
        assert!((records[2].1.unwrap() - 0.01).abs() < 1e-9);
    }
}
