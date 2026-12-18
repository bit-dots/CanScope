use std::collections::VecDeque;
use std::collections::hash_map::DefaultHasher;
use std::fs::{self, File};
use std::hash::{Hash, Hasher};
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use canscope_core::{
    BusType, CanFrame, CanFrameStream, FileFormat, LinFrame, SeekError, SourceType, StreamMetadata,
    TraceRecord, TraceRecordStream,
};
use rusqlite::{Connection, OptionalExtension, params};

use crate::error::ParseError;

const MONTH_NAMES: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const READ_PAGE_SIZE: usize = 512;
const MAX_PAGE_SIZE: usize = 4096;
const INDEX_SCHEMA_VERSION: i64 = 6;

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

fn frame_query_where(query: &FrameQuery) -> Option<(String, Vec<rusqlite::types::Value>)> {
    let mut predicates = Vec::new();
    let mut values = Vec::new();
    if let Some(bus_ids) = &query.bus_ids {
        if bus_ids.is_empty() {
            return None;
        }
        predicates.push(format!(
            "bus_id IN ({})",
            std::iter::repeat_n("?", bus_ids.len())
                .collect::<Vec<_>>()
                .join(", ")
        ));
        values.extend(
            bus_ids
                .iter()
                .map(|bus_id| rusqlite::types::Value::Integer(i64::from(*bus_id))),
        );
    }
    if let Some(can_id) = query.can_id {
        predicates.push("can_id = ?".to_string());
        values.push(rusqlite::types::Value::Integer(i64::from(can_id)));
    }
    if let Some(time_start) = query.time_start {
        predicates.push("timestamp >= ?".to_string());
        values.push(rusqlite::types::Value::Real(time_start));
    }
    if let Some(time_end) = query.time_end {
        predicates.push("timestamp <= ?".to_string());
        values.push(rusqlite::types::Value::Real(time_end));
    }
    if query.flags_mask != 0 {
        predicates.push("(flags & ?) = ?".to_string());
        values.push(rusqlite::types::Value::Integer(i64::from(query.flags_mask)));
        values.push(rusqlite::types::Value::Integer(i64::from(
            query.flags_value & query.flags_mask,
        )));
    }
    if let Some(dlc) = query.dlc {
        predicates.push("dlc = ?".to_string());
        values.push(rusqlite::types::Value::Integer(i64::from(dlc)));
    }
    if let Some(data_hex) = query.data_hex_contains.as_deref() {
        predicates.push("instr(hex(substr(data, 1, dlc)), ?) > 0".to_string());
        values.push(rusqlite::types::Value::Text(data_hex.to_ascii_uppercase()));
    }
    let where_clause = if predicates.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", predicates.join(" AND "))
    };
    Some((where_clause, values))
}

fn trace_query_where(query: &FrameQuery) -> Option<(String, Vec<rusqlite::types::Value>)> {
    let mut predicates = Vec::new();
    let mut values = Vec::new();
    if let Some(record_type) = query.record_type {
        predicates.push("record_type = ?".to_string());
        values.push(rusqlite::types::Value::Integer(match record_type {
            TraceRecordType::Can => 0,
            TraceRecordType::Lin => 1,
        }));
    }
    if let Some(bus_ids) = &query.bus_ids {
        if bus_ids.is_empty() {
            return None;
        }
        predicates.push(format!(
            "(CASE WHEN record_type = 0 THEN CAST(channel AS INTEGER) ELSE CAST(substr(channel, 2) AS INTEGER) END) IN ({})",
            std::iter::repeat_n("?", bus_ids.len())
                .collect::<Vec<_>>()
                .join(", ")
        ));
        values.extend(
            bus_ids
                .iter()
                .map(|bus_id| rusqlite::types::Value::Integer(i64::from(*bus_id))),
        );
    }
    if let Some(can_id) = query.can_id {
        predicates.push("identifier = ?".to_string());
        values.push(rusqlite::types::Value::Integer(i64::from(can_id)));
    }
    if let Some(time_start) = query.time_start {
        predicates.push("timestamp >= ?".to_string());
        values.push(rusqlite::types::Value::Real(time_start));
    }
    if let Some(time_end) = query.time_end {
        predicates.push("timestamp <= ?".to_string());
        values.push(rusqlite::types::Value::Real(time_end));
    }
    if query.flags_mask != 0 {
        predicates.push("(flags & ?) = ?".to_string());
        values.push(rusqlite::types::Value::Integer(i64::from(query.flags_mask)));
        values.push(rusqlite::types::Value::Integer(i64::from(
            query.flags_value & query.flags_mask,
        )));
        if query.flags_mask & 7 != 0 {
            predicates.push("record_type = 0".to_string());
        }
    }
    if let Some(dlc) = query.dlc {
        predicates.push("dlc = ?".to_string());
        values.push(rusqlite::types::Value::Integer(i64::from(dlc)));
    }
    if let Some(data_hex) = query.data_hex_contains.as_deref() {
        predicates.push("instr(hex(substr(data, 1, dlc)), ?) > 0".to_string());
        values.push(rusqlite::types::Value::Text(data_hex.to_ascii_uppercase()));
    }
    let where_clause = if predicates.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", predicates.join(" AND "))
    };
    Some((where_clause, values))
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

/// ASC 格式读取器。源帧存储于可复用的 SQLite 索引中，读取时按页进入内存。
pub struct AscReader {
    metadata: StreamMetadata,
    timestamp_origin: f64,
    can_frame_count: u64,
    index_path: PathBuf,
    connection: Mutex<Connection>,
    count_cache: Mutex<Option<(FrameQuery, u64)>>,
    cursor: u64,
    page: VecDeque<CanFrame>,
    trace_cursor: u64,
    trace_page: VecDeque<TraceRecord>,
}

impl AscReader {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, ParseError> {
        let cache_dir = std::env::temp_dir().join("canscope-frame-index");
        Self::open_with_cache(path, cache_dir)
    }

    pub fn open_with_cache(
        path: impl AsRef<Path>,
        cache_dir: impl AsRef<Path>,
    ) -> Result<Self, ParseError> {
        Self::open_with_cache_and_progress(path, cache_dir, |_| Ok(()))
    }

    pub fn open_with_cache_and_progress(
        path: impl AsRef<Path>,
        cache_dir: impl AsRef<Path>,
        mut progress: impl FnMut(u64) -> Result<(), String>,
    ) -> Result<Self, ParseError> {
        let path = path.as_ref();
        let canonical_path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let source_format = if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("csv"))
        {
            FileFormat::Csv
        } else {
            FileFormat::Asc
        };
        let file_metadata = fs::metadata(path).map_err(|e| ParseError::FileRead {
            path: path.to_path_buf(),
            source: e,
        })?;
        let modified_ns = file_metadata
            .modified()
            .ok()
            .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_nanos().min(i64::MAX as u128) as i64)
            .unwrap_or(0);
        let source_size = file_metadata.len().min(i64::MAX as u64) as i64;

        fs::create_dir_all(cache_dir.as_ref()).map_err(|e| ParseError::FileRead {
            path: cache_dir.as_ref().to_path_buf(),
            source: e,
        })?;
        let mut hasher = DefaultHasher::new();
        canonical_path.hash(&mut hasher);
        let cache_path = cache_dir
            .as_ref()
            .join(format!("{:016x}.sqlite3", hasher.finish()));
        let mut connection =
            Connection::open(&cache_path).map_err(|e| ParseError::IndexError(e.to_string()))?;
        connection
            .busy_timeout(std::time::Duration::from_secs(30))
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        connection
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS source_metadata (
                    id INTEGER PRIMARY KEY CHECK (id = 1),
                    schema_version INTEGER NOT NULL,
                    source_size INTEGER NOT NULL,
                    modified_ns INTEGER NOT NULL,
                    total_frames INTEGER NOT NULL,
                    duration REAL,
                    bus_count INTEGER NOT NULL,
                    start_time TEXT
                );
                CREATE TABLE IF NOT EXISTS frames (
                    seq INTEGER PRIMARY KEY,
                    timestamp REAL NOT NULL,
                    bus_id INTEGER NOT NULL,
                    can_id INTEGER NOT NULL,
                    flags INTEGER NOT NULL,
                    dlc INTEGER NOT NULL,
                    data BLOB NOT NULL
                );
                CREATE TABLE IF NOT EXISTS trace_records (
                    seq INTEGER PRIMARY KEY,
                    timestamp REAL NOT NULL,
                    record_type INTEGER NOT NULL,
                    channel TEXT NOT NULL,
                    identifier INTEGER NOT NULL,
                    flags INTEGER NOT NULL,
                    dlc INTEGER NOT NULL,
                    data BLOB NOT NULL,
                    checksum INTEGER
                );
                CREATE TABLE IF NOT EXISTS trace_metadata (
                    id INTEGER PRIMARY KEY CHECK (id = 1),
                    total_records INTEGER NOT NULL,
                    can_records INTEGER NOT NULL,
                    lin_records INTEGER NOT NULL
                );
                CREATE INDEX IF NOT EXISTS frames_timestamp_idx ON frames(timestamp, seq);
                CREATE INDEX IF NOT EXISTS frames_can_time_idx ON frames(can_id, timestamp, seq);
                CREATE INDEX IF NOT EXISTS trace_timestamp_idx ON trace_records(timestamp, seq);
                CREATE INDEX IF NOT EXISTS trace_identifier_idx ON trace_records(identifier, timestamp, seq);",
            )
            .map_err(|e| ParseError::IndexError(e.to_string()))?;

        let cached_metadata = connection
            .query_row(
                "SELECT schema_version, source_size, modified_ns, total_frames,
                        duration, bus_count, start_time
                 FROM source_metadata WHERE id = 1",
                [],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, Option<f64>>(4)?,
                        row.get::<_, i64>(5)?,
                        row.get::<_, Option<String>>(6)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| ParseError::IndexError(e.to_string()))?;

        let valid_cache = cached_metadata.as_ref().map_or(false, |cached| {
            cached.0 == INDEX_SCHEMA_VERSION && cached.1 == source_size && cached.2 == modified_ns
        });

        if !valid_cache {
            Self::build_index(
                path,
                &mut connection,
                source_size,
                modified_ns,
                &mut progress,
            )?;
        }

        let cached = connection
            .query_row(
                "SELECT total_frames, duration, bus_count, start_time
                 FROM source_metadata WHERE id = 1",
                [],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)? as u64,
                        row.get::<_, Option<f64>>(1)?,
                        row.get::<_, i64>(2)? as u8,
                        row.get::<_, Option<String>>(3)?,
                    ))
                },
            )
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        let (can_frame_count, lin_frame_count) = connection
            .query_row(
                "SELECT can_records, lin_records FROM trace_metadata WHERE id = 1",
                [],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
            )
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        let timestamp_origin = connection
            .query_row("SELECT MIN(timestamp) FROM trace_records", [], |row| {
                row.get::<_, Option<f64>>(0)
            })
            .map_err(|e| ParseError::IndexError(e.to_string()))?
            .unwrap_or(0.0);

        let mut metadata = StreamMetadata {
            source_type: SourceType::File {
                path: canonical_path,
                format: source_format,
            },
            bus_type: BusType::Can,
            bus_count: cached.2,
            start_time: cached.3,
            total_frames: Some(cached.0),
            duration: cached
                .1
                .map(|last_timestamp| (last_timestamp - timestamp_origin).max(0.0)),
        };
        if lin_frame_count > 0 {
            metadata.bus_type = BusType::Unknown;
        }

        Ok(Self {
            metadata,
            timestamp_origin,
            can_frame_count: can_frame_count as u64,
            index_path: cache_path,
            connection: Mutex::new(connection),
            count_cache: Mutex::new(None),
            cursor: 0,
            page: VecDeque::new(),
            trace_cursor: 0,
            trace_page: VecDeque::new(),
        })
    }

    pub fn open_query_index(
        index_path: impl AsRef<Path>,
        metadata: StreamMetadata,
        timestamp_origin: f64,
    ) -> Result<Self, ParseError> {
        let index_path = index_path.as_ref();
        let connection = Connection::open_with_flags(
            index_path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|error| ParseError::IndexError(error.to_string()))?;
        connection
            .busy_timeout(std::time::Duration::from_secs(30))
            .map_err(|error| ParseError::IndexError(error.to_string()))?;
        let can_frame_count = connection
            .query_row(
                "SELECT can_records FROM trace_metadata WHERE id = 1",
                [],
                |row| row.get::<_, i64>(0),
            )
            .map_err(|error| ParseError::IndexError(error.to_string()))?
            as u64;
        Ok(Self {
            metadata,
            timestamp_origin,
            can_frame_count,
            index_path: index_path.to_path_buf(),
            connection: Mutex::new(connection),
            count_cache: Mutex::new(None),
            cursor: 0,
            page: VecDeque::new(),
            trace_cursor: 0,
            trace_page: VecDeque::new(),
        })
    }

    pub fn query_index_path(&self) -> &Path {
        &self.index_path
    }

    fn build_csv_index(
        path: &Path,
        connection: &mut Connection,
        source_size: i64,
        modified_ns: i64,
        progress: &mut impl FnMut(u64) -> Result<(), String>,
    ) -> Result<(), ParseError> {
        let mut first_line = String::new();
        std::io::BufRead::read_line(
            &mut std::io::BufReader::new(File::open(path).map_err(|e| ParseError::FileRead {
                path: path.to_path_buf(),
                source: e,
            })?),
            &mut first_line,
        )
        .map_err(|e| ParseError::FileRead {
            path: path.to_path_buf(),
            source: e,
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
            .map_err(|e| ParseError::FileRead {
                path: path.to_path_buf(),
                source: std::io::Error::new(std::io::ErrorKind::InvalidData, e),
            })?;
        let headers = csv_reader
            .headers()
            .map_err(|e| ParseError::InvalidHeader {
                line: 1,
                text: e.to_string(),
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
        );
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
        );
        let data_column = find_csv_column(
            &headers,
            &["data", "payload", "bytes", "data_bytes", "data_hex"],
        );
        let timestamp_column = timestamp_column.ok_or_else(|| ParseError::InvalidHeader {
            line: 1,
            text: "missing timestamp/time column".to_string(),
        })?;
        let can_id_column = can_id_column.ok_or_else(|| ParseError::InvalidHeader {
            line: 1,
            text: "missing can_id/identifier column".to_string(),
        })?;
        let data_column = data_column.ok_or_else(|| ParseError::InvalidHeader {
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

        let transaction = connection
            .transaction()
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        transaction
            .execute("DELETE FROM frames", [])
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        transaction
            .execute("DELETE FROM trace_records", [])
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        transaction
            .execute("DELETE FROM source_metadata", [])
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        transaction
            .execute("DELETE FROM trace_metadata", [])
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        let mut insert_frame = transaction
            .prepare_cached(
                "INSERT INTO frames (seq, timestamp, bus_id, can_id, flags, dlc, data)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        let mut insert_trace = transaction
            .prepare_cached(
                "INSERT INTO trace_records
                 (seq, timestamp, record_type, channel, identifier, flags, dlc, data, checksum)
                 VALUES (?1, ?2, 0, ?3, ?4, ?5, ?6, ?7, NULL)",
            )
            .map_err(|e| ParseError::IndexError(e.to_string()))?;

        let timestamp_header = headers[timestamp_column].clone();
        let mut frame_count = 0u64;
        let mut min_timestamp = f64::INFINITY;
        let mut max_timestamp = f64::NEG_INFINITY;
        let mut max_bus = 0u8;

        for (record_index, record) in csv_reader.records().enumerate() {
            let line_number = record_index + 2;
            let record = record.map_err(|e| ParseError::InvalidFrame {
                line: line_number,
                text: e.to_string(),
            })?;
            let get = |column: usize| record.get(column).unwrap_or("").trim();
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
            let (dlc_from_data, data) =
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
                dlc_from_data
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
            let is_extended = if let Some(column) = extended_column {
                let value = get(column).to_ascii_lowercase();
                matches!(value.as_str(), "1" | "true" | "yes" | "y" | "extended")
            } else {
                inferred_extended
            };
            let is_remote = remote_column
                .map(|column| {
                    matches!(
                        get(column).to_ascii_lowercase().as_str(),
                        "1" | "true" | "yes" | "y" | "rtr"
                    )
                })
                .unwrap_or(false);
            let is_fd = fd_column
                .map(|column| {
                    matches!(
                        get(column).to_ascii_lowercase().as_str(),
                        "1" | "true" | "yes" | "y"
                    )
                })
                .unwrap_or(false);
            let is_tx = tx_column
                .map(|column| {
                    matches!(
                        get(column).to_ascii_lowercase().as_str(),
                        "1" | "true" | "tx" | "yes" | "y"
                    )
                })
                .unwrap_or(false);

            let flags = i64::from(is_extended)
                | (i64::from(is_remote) << 1)
                | (i64::from(is_fd) << 2)
                | (i64::from(is_tx) << 3);
            insert_frame
                .execute(params![
                    frame_count as i64,
                    timestamp,
                    bus_id,
                    can_id,
                    flags,
                    dlc,
                    &data[..],
                ])
                .map_err(|e| ParseError::IndexError(e.to_string()))?;
            insert_trace
                .execute(params![
                    frame_count as i64,
                    timestamp,
                    bus_id,
                    can_id,
                    flags,
                    dlc,
                    &data[..],
                ])
                .map_err(|e| ParseError::IndexError(e.to_string()))?;

            min_timestamp = min_timestamp.min(timestamp);
            max_timestamp = max_timestamp.max(timestamp);
            max_bus = max_bus.max(bus_id.saturating_add(1));
            frame_count += 1;
            if frame_count % 10_000 == 0 {
                progress(frame_count).map_err(ParseError::IndexError)?;
            }
        }

        if frame_count == 0 {
            return Err(ParseError::InvalidHeader {
                line: 1,
                text: "CSV contains no CAN frames".to_string(),
            });
        }
        progress(frame_count).map_err(ParseError::IndexError)?;
        drop(insert_frame);
        drop(insert_trace);
        transaction
            .execute(
                "INSERT INTO trace_metadata (id, total_records, can_records, lin_records)
                 VALUES (1, ?1, ?1, 0)",
                [frame_count as i64],
            )
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        transaction
            .execute(
                "INSERT INTO source_metadata
                 (id, schema_version, source_size, modified_ns, total_frames, duration, bus_count, start_time)
                 VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    INDEX_SCHEMA_VERSION,
                    source_size,
                    modified_ns,
                    frame_count as i64,
                    max_timestamp,
                    max_bus,
                    Option::<String>::None,
                ],
            )
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        transaction
            .commit()
            .map_err(|e| ParseError::IndexError(e.to_string()))
    }

    fn build_index(
        path: &Path,
        connection: &mut Connection,
        source_size: i64,
        modified_ns: i64,
        progress: &mut impl FnMut(u64) -> Result<(), String>,
    ) -> Result<(), ParseError> {
        if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("csv"))
        {
            return Self::build_csv_index(path, connection, source_size, modified_ns, progress);
        }
        let file = File::open(path).map_err(|e| ParseError::FileRead {
            path: path.to_path_buf(),
            source: e,
        })?;
        let mut reader = BufReader::new(file);

        let mut metadata = StreamMetadata {
            source_type: SourceType::File {
                path: path.to_path_buf(),
                format: FileFormat::Asc,
            },
            bus_type: BusType::Can,
            bus_count: 0,
            start_time: None,
            total_frames: None,
            duration: None,
        };

        let transaction = connection
            .transaction()
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        transaction
            .execute("DELETE FROM frames", [])
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        transaction
            .execute("DELETE FROM trace_records", [])
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        transaction
            .execute("DELETE FROM source_metadata", [])
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        transaction
            .execute("DELETE FROM trace_metadata", [])
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        let mut insert_frame = transaction
            .prepare_cached(
                "INSERT INTO frames (seq, timestamp, bus_id, can_id, flags, dlc, data)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        let mut insert_trace = transaction
            .prepare_cached(
                "INSERT INTO trace_records
                 (seq, timestamp, record_type, channel, identifier, flags, dlc, data, checksum)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        let mut frame_count: u64 = 0;
        let mut trace_count: u64 = 0;
        let mut lin_count: u64 = 0;
        let mut last_timestamp = None;
        let mut in_data = false;
        let mut max_bus: u8 = 0;

        let mut line_num = 0usize;
        let scan_result = crate::asc_fast::for_each_line(&mut reader, |line| {
            line_num += 1;
            let line = std::str::from_utf8(line).map_err(|error| ParseError::FileRead {
                path: path.to_path_buf(),
                source: std::io::Error::new(std::io::ErrorKind::InvalidData, error),
            })?;
            let trimmed = line.trim();

            if trimmed.is_empty() || trimmed.starts_with("//") {
                return Ok(true);
            }

            if !in_data {
                if let Some(date_str) = trimmed.strip_prefix("date ") {
                    metadata.start_time = parse_asc_date(date_str);
                    return Ok(true);
                }
                if trimmed.starts_with("base ") || trimmed.starts_with("no ") {
                    return Ok(true);
                }
                if is_trigger_block_marker(trimmed, "Begin") {
                    in_data = true;
                    return Ok(true);
                }
                if trimmed.chars().next().map_or(false, |c| c.is_ascii_digit()) {
                    in_data = true;
                } else {
                    return Ok(true);
                }
            }

            if is_trigger_block_marker(trimmed, "End") {
                return Ok(false);
            }

            if is_measurement_marker(trimmed) {
                return Ok(true);
            }

            if let Ok(frame) = Self::parse_frame_line(trimmed) {
                max_bus = max_bus.max(frame.bus_id.saturating_add(1));
                let flags = i64::from(frame.is_extended)
                    | (i64::from(frame.is_remote) << 1)
                    | (i64::from(frame.is_fd) << 2)
                    | (i64::from(frame.is_tx) << 3)
                    | (i64::from(frame.is_brs) << 4)
                    | (i64::from(frame.is_error) << 5);
                insert_frame
                    .execute(params![
                        frame_count as i64,
                        frame.timestamp,
                        frame.bus_id,
                        frame.can_id,
                        flags,
                        frame.dlc,
                        &frame.data[..],
                    ])
                    .map_err(|e| ParseError::IndexError(e.to_string()))?;
                insert_trace
                    .execute(params![
                        trace_count as i64,
                        frame.timestamp,
                        0,
                        frame.bus_id.to_string(),
                        frame.can_id,
                        flags,
                        frame.dlc,
                        &frame.data[..],
                        Option::<u8>::None,
                    ])
                    .map_err(|e| ParseError::IndexError(e.to_string()))?;
                frame_count += 1;
                last_timestamp = Some(
                    last_timestamp.map_or(frame.timestamp, |last: f64| last.max(frame.timestamp)),
                );
            } else if let Ok(frame) = Self::parse_lin_frame_line(trimmed) {
                let flags = i64::from(frame.is_tx) << 3;
                insert_trace
                    .execute(params![
                        trace_count as i64,
                        frame.timestamp,
                        1,
                        frame.channel,
                        frame.id,
                        flags,
                        frame.dlc,
                        &frame.data[..],
                        frame.checksum,
                    ])
                    .map_err(|e| ParseError::IndexError(e.to_string()))?;
                lin_count += 1;
                last_timestamp = Some(
                    last_timestamp.map_or(frame.timestamp, |last: f64| last.max(frame.timestamp)),
                );
            } else {
                return Err(ParseError::InvalidFrame {
                    line: line_num,
                    text: trimmed.to_string(),
                });
            }
            trace_count += 1;
            if trace_count % 10_000 == 0 {
                progress(trace_count).map_err(ParseError::IndexError)?;
            }
            Ok(true)
        });
        if let Err(error) = scan_result {
            return Err(match error {
                crate::asc_fast::LineScanError::Io(source) => ParseError::FileRead {
                    path: path.to_path_buf(),
                    source,
                },
                crate::asc_fast::LineScanError::Visit(error) => error,
            });
        }

        progress(trace_count).map_err(ParseError::IndexError)?;
        drop(insert_frame);
        drop(insert_trace);
        transaction
            .execute(
                "INSERT INTO source_metadata
                 (id, schema_version, source_size, modified_ns, total_frames, duration, bus_count, start_time)
                 VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    INDEX_SCHEMA_VERSION,
                    source_size,
                    modified_ns,
                    trace_count as i64,
                    last_timestamp,
                    max_bus,
                    metadata.start_time,
                ],
            )
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        transaction
            .execute(
                "INSERT INTO trace_metadata (id, total_records, can_records, lin_records)
                 VALUES (1, ?1, ?2, ?3)",
                params![trace_count as i64, frame_count as i64, lin_count as i64],
            )
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        if lin_count > 0 {
            metadata.bus_type = BusType::Unknown;
        }
        transaction
            .commit()
            .map_err(|e| ParseError::IndexError(e.to_string()))
    }

    pub fn frame_count(&self) -> u64 {
        self.can_frame_count
    }

    pub fn trace_record_count(&self) -> u64 {
        self.metadata.total_frames.unwrap_or(0)
    }

    pub fn read_trace_page(
        &self,
        start: u64,
        limit: usize,
    ) -> Result<Vec<TraceRecord>, ParseError> {
        let limit = limit.min(MAX_PAGE_SIZE);
        let connection = self
            .connection
            .lock()
            .map_err(|error| ParseError::IndexError(error.to_string()))?;
        let mut statement = connection
            .prepare(
                "SELECT timestamp, record_type, channel, identifier, flags, dlc, data, checksum
                 FROM trace_records WHERE seq >= ?1 ORDER BY seq LIMIT ?2",
            )
            .map_err(|error| ParseError::IndexError(error.to_string()))?;
        let rows = statement
            .query_map(
                params![start.min(i64::MAX as u64) as i64, limit as i64],
                Self::trace_record_from_row,
            )
            .map_err(|error| ParseError::IndexError(error.to_string()))?;
        rows.map(|row| row.map_err(|error| ParseError::IndexError(error.to_string())))
            .collect()
    }

    pub fn query_trace_page(
        &self,
        offset: u64,
        limit: usize,
        query: &FrameQuery,
    ) -> Result<(u64, Vec<(TraceRecord, Option<f64>)>), ParseError> {
        let Some((where_clause, mut values)) = trace_query_where(query) else {
            return Ok((0, Vec::new()));
        };
        let connection = self
            .connection
            .lock()
            .map_err(|error| ParseError::IndexError(error.to_string()))?;
        let total = connection
            .query_row(
                &format!("SELECT COUNT(*) FROM trace_records{where_clause}"),
                rusqlite::params_from_iter(values.iter()),
                |row| row.get::<_, i64>(0),
            )
            .map_err(|error| ParseError::IndexError(error.to_string()))? as u64;
        let mut statement = connection
            .prepare(&format!(
                "SELECT timestamp, record_type, channel, identifier, flags, dlc, data, checksum,
                        (SELECT prev.timestamp FROM trace_records prev
                         WHERE prev.seq = trace_records.seq - 1) AS previous_timestamp
                 FROM trace_records{where_clause}
                 ORDER BY timestamp, seq LIMIT ? OFFSET ?"
            ))
            .map_err(|error| ParseError::IndexError(error.to_string()))?;
        values.push(rusqlite::types::Value::Integer(
            limit.min(MAX_PAGE_SIZE) as i64
        ));
        values.push(rusqlite::types::Value::Integer(
            offset.min(i64::MAX as u64) as i64
        ));
        let rows = statement
            .query_map(
                rusqlite::params_from_iter(values.iter()),
                Self::trace_record_with_prev_from_row,
            )
            .map_err(|error| ParseError::IndexError(error.to_string()))?;
        let records = rows
            .map(|row| row.map_err(|error| ParseError::IndexError(error.to_string())))
            .collect::<Result<Vec<_>, _>>()?;
        Ok((total, records))
    }

    fn trace_record_with_prev_from_row(
        row: &rusqlite::Row<'_>,
    ) -> rusqlite::Result<(TraceRecord, Option<f64>)> {
        let record = Self::trace_record_from_row(row)?;
        let previous_timestamp: Option<f64> = row.get(8)?;
        Ok((record, previous_timestamp))
    }

    fn trace_record_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TraceRecord> {
        let timestamp: f64 = row.get(0)?;
        let record_type: i64 = row.get(1)?;
        let channel: String = row.get(2)?;
        let identifier: u32 = row.get(3)?;
        let flags: i64 = row.get(4)?;
        let dlc: u8 = row.get(5)?;
        let bytes: Vec<u8> = row.get(6)?;
        if record_type == 0 {
            let mut data = [0; 64];
            let copy_len = bytes.len().min(data.len());
            data[..copy_len].copy_from_slice(&bytes[..copy_len]);
            Ok(TraceRecord::Can(CanFrame {
                timestamp,
                bus_id: channel.parse::<u8>().map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        2,
                        rusqlite::types::Type::Text,
                        Box::new(error),
                    )
                })?,
                can_id: identifier,
                is_extended: flags & 1 != 0,
                is_remote: flags & 2 != 0,
                is_fd: flags & 4 != 0,
                is_tx: flags & 8 != 0,
                is_brs: flags & 16 != 0,
                is_error: flags & 32 != 0,
                dlc,
                data,
            }))
        } else {
            let mut data = [0; 8];
            let copy_len = bytes.len().min(data.len());
            data[..copy_len].copy_from_slice(&bytes[..copy_len]);
            Ok(TraceRecord::Lin(LinFrame {
                timestamp,
                channel,
                id: identifier as u8,
                is_tx: flags & 8 != 0,
                dlc,
                data,
                checksum: row.get(7)?,
            }))
        }
    }

    pub fn read_page(&self, start: u64, limit: usize) -> Result<Vec<CanFrame>, ParseError> {
        let limit = limit.min(MAX_PAGE_SIZE);
        let connection = self
            .connection
            .lock()
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        let mut statement = connection
            .prepare(
                "SELECT timestamp, bus_id, can_id, flags, dlc, data
                 FROM frames WHERE seq >= ?1 ORDER BY seq LIMIT ?2",
            )
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        let rows = statement
            .query_map(
                params![start.min(i64::MAX as u64) as i64, limit as i64],
                Self::frame_from_row,
            )
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        rows.map(|row| row.map_err(|e| ParseError::IndexError(e.to_string())))
            .collect()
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
        let total = self.count_by_filter(query)?;
        let frames = self.read_query_page_by_filter(offset, limit, query)?;
        Ok((total, frames))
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
        let Some((where_clause, values)) = frame_query_where(query) else {
            return Ok(0);
        };
        let connection = self
            .connection
            .lock()
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        let total: i64 = connection
            .query_row(
                &format!("SELECT COUNT(*) FROM frames{where_clause}"),
                rusqlite::params_from_iter(values),
                |row| row.get(0),
            )
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        let total = total as u64;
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
        let Some((where_clause, mut values)) = frame_query_where(query) else {
            return Ok(Vec::new());
        };
        let connection = self
            .connection
            .lock()
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        let mut statement = connection
            .prepare(&format!(
                "SELECT timestamp, bus_id, can_id, flags, dlc, data
                 FROM frames{where_clause}
                 ORDER BY timestamp, seq LIMIT ? OFFSET ?"
            ))
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        values.push(rusqlite::types::Value::Integer(
            limit.min(MAX_PAGE_SIZE) as i64
        ));
        values.push(rusqlite::types::Value::Integer(
            offset.min(i64::MAX as u64) as i64
        ));
        let rows = statement
            .query_map(
                rusqlite::params_from_iter(values.iter()),
                Self::frame_from_row,
            )
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        let frames = rows
            .map(|row| row.map_err(|e| ParseError::IndexError(e.to_string())))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(frames)
    }

    pub fn for_each_frame(
        &self,
        time_start: f64,
        time_end: f64,
        mut visit: impl FnMut(CanFrame) -> Result<(), String>,
    ) -> Result<(), ParseError> {
        let connection = self
            .connection
            .lock()
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        let mut statement = connection
            .prepare(
                "SELECT timestamp, bus_id, can_id, flags, dlc, data
                 FROM frames WHERE timestamp >= ?1 AND timestamp <= ?2
                 ORDER BY timestamp, seq",
            )
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        let rows = statement
            .query_map(params![time_start, time_end], Self::frame_from_row)
            .map_err(|e| ParseError::IndexError(e.to_string()))?;
        for row in rows {
            let frame = row.map_err(|e| ParseError::IndexError(e.to_string()))?;
            visit(frame).map_err(ParseError::IndexError)?;
        }
        Ok(())
    }

    fn frame_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<CanFrame> {
        let flags: i64 = row.get(3)?;
        let bytes: Vec<u8> = row.get(5)?;
        let data: [u8; 64] = bytes.try_into().map_err(|bytes: Vec<u8>| {
            rusqlite::Error::FromSqlConversionFailure(
                5,
                rusqlite::types::Type::Blob,
                Box::new(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("Expected 64 data bytes, got {}", bytes.len()),
                )),
            )
        })?;
        Ok(CanFrame {
            timestamp: row.get(0)?,
            bus_id: row.get(1)?,
            can_id: row.get(2)?,
            is_extended: flags & 1 != 0,
            is_remote: flags & 2 != 0,
            is_fd: flags & 4 != 0,
            is_tx: flags & 8 != 0,
            is_brs: flags & 16 != 0,
            is_error: flags & 32 != 0,
            dlc: row.get(4)?,
            data,
        })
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

impl CanFrameStream for AscReader {
    fn next(&mut self) -> Result<Option<CanFrame>, SeekError> {
        if self.page.is_empty() && self.cursor < self.frame_count() {
            let connection = self
                .connection
                .lock()
                .map_err(|e| SeekError::IoError(e.to_string()))?;
            let mut statement = connection
                .prepare(
                    "SELECT timestamp, bus_id, can_id, flags, dlc, data
                     FROM frames WHERE seq >= ?1 ORDER BY seq LIMIT ?2",
                )
                .map_err(|e| SeekError::IoError(e.to_string()))?;
            let rows = statement
                .query_map(
                    params![self.cursor as i64, READ_PAGE_SIZE as i64],
                    Self::frame_from_row,
                )
                .map_err(|e| SeekError::IoError(e.to_string()))?;
            for row in rows {
                self.page
                    .push_back(row.map_err(|e| SeekError::IoError(e.to_string()))?);
            }
        }
        let frame = self.page.pop_front();
        if frame.is_some() {
            self.cursor += 1;
        }
        Ok(frame)
    }

    fn seek(&mut self, timestamp: f64) -> Result<(), SeekError> {
        let connection = self
            .connection
            .lock()
            .map_err(|e| SeekError::IoError(e.to_string()))?;
        self.cursor = connection
            .query_row(
                "SELECT seq FROM frames WHERE timestamp >= ?1 ORDER BY timestamp, seq LIMIT 1",
                [timestamp],
                |row| row.get::<_, i64>(0),
            )
            .optional()
            .map_err(|e| SeekError::IoError(e.to_string()))?
            .map(|seq| seq as u64)
            .unwrap_or_else(|| self.frame_count());
        self.page.clear();
        Ok(())
    }

    fn metadata(&self) -> &StreamMetadata {
        &self.metadata
    }

    fn timestamp_origin(&self) -> f64 {
        self.timestamp_origin
    }

    fn progress(&self) -> Option<f64> {
        let total = self.frame_count();
        if total == 0 {
            return Some(0.0);
        }
        Some(self.cursor as f64 / total as f64)
    }
}

impl TraceRecordStream for AscReader {
    fn next_record(&mut self) -> Result<Option<TraceRecord>, SeekError> {
        if self.trace_page.is_empty() && self.trace_cursor < self.trace_record_count() {
            let connection = self
                .connection
                .lock()
                .map_err(|error| SeekError::IoError(error.to_string()))?;
            let mut statement = connection
                .prepare(
                    "SELECT timestamp, record_type, channel, identifier, flags, dlc, data, checksum
                     FROM trace_records WHERE seq >= ?1 ORDER BY seq LIMIT ?2",
                )
                .map_err(|error| SeekError::IoError(error.to_string()))?;
            let rows = statement
                .query_map(
                    params![self.trace_cursor as i64, READ_PAGE_SIZE as i64],
                    Self::trace_record_from_row,
                )
                .map_err(|error| SeekError::IoError(error.to_string()))?;
            for row in rows {
                self.trace_page
                    .push_back(row.map_err(|error| SeekError::IoError(error.to_string()))?);
            }
        }
        let record = self.trace_page.pop_front();
        if record.is_some() {
            self.trace_cursor += 1;
        }
        Ok(record)
    }

    fn seek_record(&mut self, timestamp: f64) -> Result<(), SeekError> {
        let connection = self
            .connection
            .lock()
            .map_err(|error| SeekError::IoError(error.to_string()))?;
        self.trace_cursor = connection
            .query_row(
                "SELECT seq FROM trace_records WHERE timestamp >= ?1 ORDER BY timestamp, seq LIMIT 1",
                [timestamp],
                |row| row.get::<_, i64>(0),
            )
            .optional()
            .map_err(|error| SeekError::IoError(error.to_string()))?
            .map(|sequence| sequence as u64)
            .unwrap_or_else(|| self.trace_record_count());
        self.trace_page.clear();
        Ok(())
    }

    fn record_count(&self) -> u64 {
        self.trace_record_count()
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use canscope_core::{CanFrameStream, FileFormat, TraceRecord, TraceRecordStream};

    use crate::asc_fast::parse_can_frame_line as parse_fast_can_frame_line;
    use crate::{AscReader, FrameQuery, TraceRecordType};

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
    fn sqlite_index_is_reused_and_pages_are_filtered() {
        let asc = r#"Begin Triggerblock
0.000000 1 100 Rx d 1 00
0.010000 1 200 Rx d 1 01
0.020000 1 100 Rx d 1 02
End Triggerblock
"#;
        let path = write_temp_asc("sqlite_page", asc);
        let cache_dir = std::env::temp_dir().join(format!(
            "canscope_index_test_{}_{}",
            std::process::id(),
            "sqlite_page"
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
        let mut reused_progress = Vec::new();
        let reused = AscReader::open_with_cache_and_progress(&path, &cache_dir, |count| {
            reused_progress.push(count);
            Ok(())
        })
        .unwrap();
        assert_eq!(reused.frame_count(), 3);
        assert!(reused_progress.is_empty());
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

        let (total, records) = reader.query_trace_page(0, 10, &FrameQuery::default()).unwrap();
        assert_eq!(total, 3);
        assert_eq!(records.len(), 3);
        assert_eq!(records[0].1, None);
        assert!((records[1].1.unwrap() - 0.0).abs() < 1e-9);
        assert!((records[2].1.unwrap() - 0.01).abs() < 1e-9);
    }
}
