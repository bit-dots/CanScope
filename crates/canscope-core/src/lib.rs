use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use thiserror::Error;

/// 一帧 CAN 报文。
///
/// 兼容 CAN 2.0（8 字节）和 CAN FD（最长 64 字节）。
/// 时间戳统一为相对偏移（秒），由上层决定零点含义。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CanFrame {
    /// 相对时间偏移（秒），零点由数据源定义
    pub timestamp: f64,

    /// 总线通道号（0-based）
    pub bus_id: u8,

    /// CAN 报文 ID（11-bit 或 29-bit）
    pub can_id: u32,

    /// 是否为扩展帧（29-bit ID）
    pub is_extended: bool,

    /// 是否为远程传输请求帧
    pub is_remote: bool,

    /// 是否为 CAN FD 帧
    pub is_fd: bool,

    /// 是否启用 CAN FD 位速率切换
    #[serde(default)]
    pub is_brs: bool,

    /// 是否为 CAN 错误帧
    #[serde(default)]
    pub is_error: bool,

    /// 是否为发送帧（false = RX, true = TX）
    pub is_tx: bool,

    /// 数据长度码（CAN 2.0: 0-8, CAN FD: 0-64）
    pub dlc: u8,

    /// 数据负载，CAN FD 最长 64 字节
    #[serde(with = "serde_bytes")]
    pub data: [u8; 64],
}

impl CanFrame {
    /// 有效数据切片，按 `dlc` 截取
    pub fn payload(&self) -> &[u8] {
        let len = (self.dlc as usize).min(64);
        &self.data[..len]
    }
}

/// A LIN frame read from a trace file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinFrame {
    /// Relative timestamp in seconds.
    pub timestamp: f64,
    /// Original ASC channel label, for example `L17`.
    pub channel: String,
    /// Six-bit LIN frame identifier.
    pub id: u8,
    /// Whether the frame was transmitted.
    pub is_tx: bool,
    /// Payload length and bytes.
    pub dlc: u8,
    pub data: [u8; 8],
    /// Checksum recorded by the ASC exporter, when present.
    pub checksum: Option<u8>,
}

/// A typed record in a multi-bus trace.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TraceRecord {
    Can(CanFrame),
    Lin(LinFrame),
}

impl TraceRecord {
    pub fn timestamp(&self) -> f64 {
        match self {
            Self::Can(frame) => frame.timestamp,
            Self::Lin(frame) => frame.timestamp,
        }
    }

    pub fn channel_label(&self) -> String {
        match self {
            Self::Can(frame) => format!("CAN {}", frame.bus_id + 1),
            Self::Lin(frame) => format!("LIN {}", frame.channel.trim_start_matches('L')),
        }
    }

    pub fn payload(&self) -> &[u8] {
        match self {
            Self::Can(frame) => frame.payload(),
            Self::Lin(frame) => &frame.data[..frame.dlc as usize],
        }
    }

    pub fn set_timestamp(&mut self, timestamp: f64) {
        match self {
            Self::Can(frame) => frame.timestamp = timestamp,
            Self::Lin(frame) => frame.timestamp = timestamp,
        }
    }

    pub fn is_tx(&self) -> bool {
        match self {
            Self::Can(frame) => frame.is_tx,
            Self::Lin(frame) => frame.is_tx,
        }
    }

    pub fn identifier(&self) -> u32 {
        match self {
            Self::Can(frame) => frame.can_id,
            Self::Lin(frame) => u32::from(frame.id),
        }
    }

    pub fn length(&self) -> u8 {
        match self {
            Self::Can(frame) => frame.dlc,
            Self::Lin(frame) => frame.dlc,
        }
    }

    pub fn can_frame(&self) -> Option<&CanFrame> {
        match self {
            Self::Can(frame) => Some(frame),
            Self::Lin(_) => None,
        }
    }

    pub fn is_fd(&self) -> bool {
        matches!(self, Self::Can(frame) if frame.is_fd)
    }

    pub fn is_error(&self) -> bool {
        matches!(self, Self::Can(frame) if frame.is_error)
    }

    pub fn is_brs(&self) -> bool {
        matches!(self, Self::Can(frame) if frame.is_brs)
    }

    pub fn is_extended(&self) -> bool {
        matches!(self, Self::Can(frame) if frame.is_extended)
    }

    pub fn can_bus_id(&self) -> Option<u8> {
        self.can_frame().map(|frame| frame.bus_id)
    }

    pub fn type_label(&self) -> &'static str {
        match self {
            Self::Can(frame) if frame.is_error => "Error",
            Self::Can(frame) if frame.is_fd => "CAN FD",
            Self::Can(_) => "CAN",
            Self::Lin(_) => "LIN",
        }
    }

    pub fn same_identity(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Can(left), Self::Can(right)) => {
                left.bus_id == right.bus_id
                    && left.can_id == right.can_id
                    && left.is_extended == right.is_extended
            }
            (Self::Lin(left), Self::Lin(right)) => {
                left.channel == right.channel && left.id == right.id
            }
            _ => false,
        }
    }
}

/// 数据源类型。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SourceType {
    /// 来自文件的离线数据
    File { path: PathBuf, format: FileFormat },
    /// 来自硬件适配器的实时数据
    Live { adapter: String },
}

/// 总线/通道类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BusType {
    Can,
    Lin,
    FlexRay,
    Most,
    Ethernet,
    Unknown,
}

impl Default for BusType {
    fn default() -> Self {
        Self::Unknown
    }
}

/// 支持的 CAN 日志文件格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileFormat {
    /// Vector ASC 文本格式
    Asc,
    /// 通用 CSV 格式
    Csv,
    /// Vector BLF 二进制格式（Phase 2）
    Blf,
    /// PEAK TRC 格式（Phase 2）
    Trc,
    /// MDF/MF4 格式（Phase 3+）
    Mdf,
}

/// 数据源的元数据。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamMetadata {
    /// 数据源类型
    pub source_type: SourceType,

    /// 总线/通道类型（CAN / LIN / FlexRay ...）
    pub bus_type: BusType,

    /// 总线通道数
    pub bus_count: u8,

    /// 数据起始时刻（绝对时间，文件模式从文件头解析，实时模式为连接时刻）
    pub start_time: Option<String>,

    /// 总帧数（文件模式：已知；实时模式：None）
    pub total_frames: Option<u64>,

    /// 总时长（文件模式：已知；实时模式：None），单位秒
    pub duration: Option<f64>,
}

/// Seek 操作的错误类型。
#[derive(Debug, Error)]
pub enum SeekError {
    /// 该数据源不支持 Seek（例如实时硬件源）
    #[error("seek is not supported for this source type")]
    NotSupported,

    /// 请求的时间戳超出数据范围
    #[error("timestamp {requested} is out of range [{min}, {max}]")]
    OutOfRange { requested: f64, min: f64, max: f64 },

    /// Seek 过程发生 I/O 错误
    #[error("seek failed: {0}")]
    IoError(String),
}

/// 统一的 CAN 帧数据流抽象。
///
/// 无论是从文件读取还是从实时硬件接收，上层都通过这个 Trait
/// 消费 CAN 帧，实现数据源与业务逻辑的完全解耦。
///
/// Phase 1 只有文件源实现；Phase 3 添加实时硬件源。
pub trait CanFrameStream: Send + Sync {
    /// 获取下一帧。返回 `None` 表示数据流已结束。
    fn next(&mut self) -> Result<Option<CanFrame>, SeekError>;

    /// 定位到指定时间偏移（秒）。
    ///
    /// 文件源支持任意跳转；实时源应返回 `SeekError::NotSupported`。
    fn seek(&mut self, timestamp: f64) -> Result<(), SeekError>;

    /// Reset the stream to the beginning without interpreting a timestamp.
    fn rewind(&mut self) -> Result<(), SeekError> {
        self.seek(0.0)
    }

    /// 返回数据源的元数据。
    fn metadata(&self) -> &StreamMetadata;

    /// 返回帧时间戳原点。播放进度以此值作为文件内的 0 秒。
    fn timestamp_origin(&self) -> f64 {
        0.0
    }

    /// 当前进度（0.0 ~ 1.0）。
    ///
    /// 文件源返回已消费数据的比例；实时源因无法预知终点，返回 `None`。
    fn progress(&self) -> Option<f64>;
}

/// A stream that may contain records from multiple bus protocols.
pub trait TraceRecordStream: CanFrameStream {
    fn next_record(&mut self) -> Result<Option<TraceRecord>, SeekError>;
    fn seek_record(&mut self, timestamp: f64) -> Result<(), SeekError>;
    fn record_count(&self) -> u64;
}
