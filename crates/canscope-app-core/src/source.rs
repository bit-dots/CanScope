use std::path::{Path, PathBuf};

use canscope_core::{
    CanFrame, CanFrameStream, SeekError, StreamMetadata, TraceRecord, TraceRecordStream,
};
use canscope_parser::{AscReader, FrameQuery, ParseError};

pub trait FrameSource: CanFrameStream + TraceRecordStream {
    fn frame_count(&self) -> u64;
    fn trace_record_count(&self) -> u64;
    fn read_page(&self, start: u64, limit: usize) -> Result<Vec<CanFrame>, ParseError>;
    fn query_page(
        &self,
        offset: u64,
        limit: usize,
        can_id: Option<u32>,
        time_start: Option<f64>,
        time_end: Option<f64>,
    ) -> Result<(u64, Vec<CanFrame>), ParseError>;
    fn query_page_by_bus_ids(
        &self,
        offset: u64,
        limit: usize,
        can_id: Option<u32>,
        time_start: Option<f64>,
        time_end: Option<f64>,
        bus_ids: Option<&[u8]>,
    ) -> Result<(u64, Vec<CanFrame>), ParseError>;
    fn query_page_by_filter(
        &self,
        offset: u64,
        limit: usize,
        query: &FrameQuery,
    ) -> Result<(u64, Vec<CanFrame>), ParseError>;
    fn count_by_filter(&self, query: &FrameQuery) -> Result<u64, ParseError>;
    fn read_query_page_by_filter(
        &self,
        offset: u64,
        limit: usize,
        query: &FrameQuery,
    ) -> Result<Vec<CanFrame>, ParseError>;
    fn for_each_frame(
        &self,
        start: f64,
        end: f64,
        visit: &mut dyn FnMut(CanFrame) -> Result<(), String>,
    ) -> Result<(), ParseError>;
    fn query_trace_page(
        &self,
        offset: u64,
        limit: usize,
        query: &FrameQuery,
    ) -> Result<(u64, Vec<(TraceRecord, Option<f64>)>), ParseError>;
}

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

impl FrameSource for AscSource {
    fn frame_count(&self) -> u64 {
        self.reader.frame_count()
    }

    fn trace_record_count(&self) -> u64 {
        self.reader.trace_record_count()
    }

    fn read_page(&self, start: u64, limit: usize) -> Result<Vec<CanFrame>, ParseError> {
        self.reader.read_page(start, limit)
    }

    fn query_page(
        &self,
        offset: u64,
        limit: usize,
        can_id: Option<u32>,
        time_start: Option<f64>,
        time_end: Option<f64>,
    ) -> Result<(u64, Vec<CanFrame>), ParseError> {
        self.reader
            .query_page(offset, limit, can_id, time_start, time_end)
    }

    fn query_page_by_bus_ids(
        &self,
        offset: u64,
        limit: usize,
        can_id: Option<u32>,
        time_start: Option<f64>,
        time_end: Option<f64>,
        bus_ids: Option<&[u8]>,
    ) -> Result<(u64, Vec<CanFrame>), ParseError> {
        self.reader
            .query_page_by_bus_ids(offset, limit, can_id, time_start, time_end, bus_ids)
    }

    fn query_page_by_filter(
        &self,
        offset: u64,
        limit: usize,
        query: &FrameQuery,
    ) -> Result<(u64, Vec<CanFrame>), ParseError> {
        self.reader.query_page_by_filter(offset, limit, query)
    }

    fn count_by_filter(&self, query: &FrameQuery) -> Result<u64, ParseError> {
        self.reader.count_by_filter(query)
    }

    fn read_query_page_by_filter(
        &self,
        offset: u64,
        limit: usize,
        query: &FrameQuery,
    ) -> Result<Vec<CanFrame>, ParseError> {
        self.reader.read_query_page_by_filter(offset, limit, query)
    }

    fn for_each_frame(
        &self,
        start: f64,
        end: f64,
        visit: &mut dyn FnMut(CanFrame) -> Result<(), String>,
    ) -> Result<(), ParseError> {
        self.reader.for_each_frame(start, end, visit)
    }

    fn query_trace_page(
        &self,
        offset: u64,
        limit: usize,
        query: &FrameQuery,
    ) -> Result<(u64, Vec<(TraceRecord, Option<f64>)>), ParseError> {
        self.reader.query_trace_page(offset, limit, query)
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
