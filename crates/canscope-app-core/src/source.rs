use std::path::{Path, PathBuf};

use canscope_core::{
    CanFrame, CanFrameStream, SeekError, StreamMetadata, TraceRecord, TraceRecordStream,
};
use canscope_parser::{AscReader, ParseError};

pub struct AscSource {
    reader: AscReader,
    path: PathBuf,
}

impl AscSource {
    pub fn open(path: impl AsRef<Path>, cache_dir: impl AsRef<Path>) -> Result<Self, ParseError> {
        let path = path.as_ref();
        let reader = AscReader::open_with_cache(path, cache_dir)?;
        Ok(Self {
            reader,
            path: path.to_path_buf(),
        })
    }

    pub fn from_reader(reader: AscReader, path: impl Into<PathBuf>) -> Self {
        Self {
            reader,
            path: path.into(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn query_index_path(&self) -> &Path {
        self.reader.query_index_path()
    }

    pub fn metadata(&self) -> &StreamMetadata {
        self.reader.metadata()
    }

    pub fn into_reader(self) -> AscReader {
        self.reader
    }
}

impl CanFrameStream for AscSource {
    fn next(&mut self) -> Result<Option<CanFrame>, SeekError> {
        self.reader.next()
    }

    fn seek(&mut self, timestamp: f64) -> Result<(), SeekError> {
        self.reader.seek(timestamp)
    }

    fn metadata(&self) -> &StreamMetadata {
        self.reader.metadata()
    }

    fn timestamp_origin(&self) -> f64 {
        self.reader.timestamp_origin()
    }

    fn progress(&self) -> Option<f64> {
        self.reader.progress()
    }
}

impl TraceRecordStream for AscSource {
    fn next_record(&mut self) -> Result<Option<TraceRecord>, SeekError> {
        self.reader.next_record()
    }

    fn seek_record(&mut self, timestamp: f64) -> Result<(), SeekError> {
        self.reader.seek_record(timestamp)
    }

    fn record_count(&self) -> u64 {
        self.reader.trace_record_count()
    }
}