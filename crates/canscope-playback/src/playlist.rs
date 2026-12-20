use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use canscope_core::TraceRecordStream;
use canscope_dbc::Dbc;
use serde::{Deserialize, Serialize};

use crate::engine::{PlaybackEngine, PlaybackFrame, PlaybackState};
use crate::error::PlaybackError;

const TIMED_BATCH_BUDGET: Duration = Duration::from_millis(8);
const TIMED_PREFETCH_BATCH_SIZE: usize = 128;

/// 播放列表中的一个文件条目
pub struct PlaylistEntry<S: TraceRecordStream> {
    pub engine: PlaybackEngine<S>,
    pub file_name: String,
    pub file_path: String,
    pub enabled: bool,
    /// 该文件在全局时间线上的起始偏移（秒）
    pub global_start_offset: f64,
    /// 该文件在全局时间线上的结束偏移（秒），None 表示未知
    pub global_end_offset: Option<f64>,
    /// 文件内播放起始偏移（秒），0.0 表示从文件开头播放
    pub play_start_offset: f64,
    /// 文件内播放结束偏移（秒），None 表示播放到文件末尾
    pub play_end_offset: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlaybackMode {
    #[default]
    Continuous,
    Single,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LoopScope {
    #[default]
    All,
    Single,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum PlaybackSpeed {
    /// Emit 10 * multiplier records per second.
    Rate { multiplier: f64 },
    /// Emit records as quickly as the per-tick time budget allows.
    Max,
}

impl PlaybackSpeed {
    pub fn rate(multiplier: f64) -> Self {
        Self::Rate {
            multiplier: if multiplier.is_finite() {
                multiplier.clamp(1.0, 32.0)
            } else {
                1.0
            },
        }
    }

    pub fn normalized(self) -> Self {
        match self {
            Self::Rate { multiplier } => Self::rate(multiplier),
            Self::Max => Self::Max,
        }
    }
}

impl Default for PlaybackSpeed {
    fn default() -> Self {
        Self::Rate { multiplier: 1.0 }
    }
}

/// 串联播放引擎：按列表顺序首尾相连播放多个 CAN 日志文件
///
/// 文件按原始时间戳自动排序。启用复选框的文件参与串联播放：
/// File1 (0~30min) → File2 (30~45min) → File3 (45~55min)
/// 时间轴无间隙，平滑衔接。
pub struct PlaylistEngine<S: TraceRecordStream> {
    entries: Vec<PlaylistEntry<S>>,
    state: PlaybackState,
    speed: PlaybackSpeed,
    rate_accumulator: f64,
    last_rate_sample: Option<Instant>,
    loop_enabled: bool,
    playback_mode: PlaybackMode,
    loop_scope: LoopScope,
    dbcs: HashMap<u8, Dbc>,
    channel_mappings: HashMap<String, HashMap<u8, u8>>,
    current_entry_index: usize,
    global_time: Option<f64>,
    global_frame_count: u64,
    pending_frame: Option<PlaybackFrame>,
    prefetched_frames: VecDeque<PlaybackFrame>,
    source_exhausted: bool,
    resume_from_stopped_seek: bool,
}

impl<S: TraceRecordStream> PlaylistEngine<S> {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            state: PlaybackState::Stopped,
            speed: PlaybackSpeed::default(),
            rate_accumulator: 1.0,
            last_rate_sample: None,
            loop_enabled: false,
            playback_mode: PlaybackMode::Continuous,
            loop_scope: LoopScope::All,
            dbcs: HashMap::new(),
            channel_mappings: HashMap::new(),
            current_entry_index: 0,
            global_time: None,
            global_frame_count: 0,
            pending_frame: None,
            prefetched_frames: VecDeque::new(),
            source_exhausted: false,
            resume_from_stopped_seek: false,
        }
    }

    pub fn state(&self) -> PlaybackState {
        self.state
    }

    fn clear_pending_frames(&mut self) {
        self.pending_frame = None;
        self.prefetched_frames.clear();
        self.source_exhausted = false;
    }

    fn next_pending_frame(&self) -> Option<&PlaybackFrame> {
        self.pending_frame
            .as_ref()
            .or_else(|| self.prefetched_frames.front())
    }

    fn take_pending_frame(&mut self) -> Option<PlaybackFrame> {
        self.pending_frame
            .take()
            .or_else(|| self.prefetched_frames.pop_front())
    }

    fn rewind_pending_tail(&mut self) -> Result<(), PlaybackError> {
        let current_source = self
            .next_pending_frame()
            .and_then(|frame| frame.source_index);
        let sources: Vec<_> = self
            .prefetched_frames
            .iter()
            .skip(usize::from(self.pending_frame.is_none()))
            .rev()
            .filter_map(|frame| frame.source_index)
            .collect();
        for index in sources {
            if let Some(entry) = self.entries.get_mut(index) {
                let _ = entry.engine.step_back()?;
            }
        }
        if let Some(index) = current_source {
            self.current_entry_index = index;
        }
        self.clear_pending_frames();
        Ok(())
    }

    pub fn speed(&self) -> PlaybackSpeed {
        self.speed
    }

    pub fn set_speed(&mut self, speed: PlaybackSpeed) {
        self.speed = speed.normalized();
        self.last_rate_sample = None;
    }

    fn reset_rate_clock(&mut self) {
        self.rate_accumulator = 1.0;
        self.last_rate_sample = None;
    }

    pub fn set_loop(&mut self, enabled: bool) {
        self.loop_enabled = enabled;
    }

    pub fn loop_enabled(&self) -> bool {
        self.loop_enabled
    }

    pub fn set_playback_mode(&mut self, mode: PlaybackMode) {
        self.playback_mode = mode;
    }

    pub fn set_loop_scope(&mut self, scope: LoopScope) {
        self.loop_scope = scope;
    }

    pub fn set_dbcs(&mut self, dbcs: HashMap<u8, Dbc>) -> Result<(), PlaybackError> {
        if self.dbcs == dbcs {
            return Ok(());
        }
        self.dbcs = dbcs.clone();
        for entry in &mut self.entries {
            entry.engine.set_dbcs(dbcs.clone());
        }

        for frame in self
            .pending_frame
            .iter_mut()
            .chain(self.prefetched_frames.iter_mut())
        {
            if let Some(index) = frame.source_index {
                if let Some(entry) = self.entries.get(index) {
                    if let Some(logical_bus_id) =
                        frame.can_frame().map(|can_frame| can_frame.bus_id)
                    {
                        entry.engine.remap_playback_frame(frame, logical_bus_id)?;
                    }
                }
            }
        }
        Ok(())
    }

    pub fn set_file_channel_mapping(
        &mut self,
        file_path: &str,
        mut mapping: HashMap<u8, u8>,
    ) -> Result<(), PlaybackError> {
        mapping.retain(|source_bus_id, logical_bus_id| source_bus_id != logical_bus_id);
        self.channel_mappings
            .insert(file_path.to_string(), mapping.clone());
        for entry in &mut self.entries {
            if entry.file_path == file_path {
                entry.engine.set_channel_mapping(mapping.clone());
            }
        }
        for frame in self
            .pending_frame
            .iter_mut()
            .chain(self.prefetched_frames.iter_mut())
        {
            if let Some(index) = frame.source_index.filter(|&index| {
                self.entries
                    .get(index)
                    .is_some_and(|entry| entry.file_path == file_path)
            }) {
                if let Some(source_bus_id) = frame.source_bus_id {
                    let logical_bus_id = mapping
                        .get(&source_bus_id)
                        .copied()
                        .unwrap_or(source_bus_id);
                    self.entries[index]
                        .engine
                        .remap_playback_frame(frame, logical_bus_id)?;
                }
            }
        }
        Ok(())
    }

    pub fn file_channel_mapping(&self, file_path: &str) -> HashMap<u8, u8> {
        self.channel_mappings
            .get(file_path)
            .cloned()
            .unwrap_or_default()
    }

    pub fn global_time(&self) -> Option<f64> {
        self.global_time
    }

    pub fn global_frame_count(&self) -> u64 {
        self.global_frame_count
    }

    pub fn current_entry_index(&self) -> usize {
        self.current_entry_index
    }

    pub fn focus_entry(&mut self, index: usize) -> bool {
        if self.state != PlaybackState::Stopped || index >= self.entries.len() {
            return false;
        }
        self.current_entry_index = index;
        true
    }

    pub fn entries(&self) -> &[PlaylistEntry<S>] {
        &self.entries
    }

    pub fn entries_mut(&mut self) -> &mut Vec<PlaylistEntry<S>> {
        &mut self.entries
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.state = PlaybackState::Stopped;
        self.current_entry_index = 0;
        self.global_time = None;
        self.global_frame_count = 0;
        self.clear_pending_frames();
        self.reset_rate_clock();
        self.resume_from_stopped_seek = false;
    }

    /// 添加文件到播放列表，自动按 start_time 排序后重新计算全局偏移
    pub fn add_entry(&mut self, entry: PlaylistEntry<S>) {
        let current_position = self.current_timeline_position();
        self.entries.push(entry);
        self.sort_and_recalc_offsets();
        self.rebase_current_position(current_position);
    }

    /// 移除指定索引的文件
    pub fn remove_entry(&mut self, index: usize) -> Result<(), PlaybackError> {
        if index >= self.entries.len() {
            return Ok(());
        }
        let was_current = index == self.current_entry_index;
        let previous_state = self.state;
        let current_position = self.current_timeline_position();
        self.entries.remove(index);
        if index < self.current_entry_index {
            self.current_entry_index -= 1;
        } else if was_current && self.current_entry_index >= self.entries.len() {
            self.current_entry_index = self.entries.len().saturating_sub(1);
        }
        self.recalc_offsets();

        if was_current {
            self.advance_after_current_change(index, previous_state)?;
        } else {
            self.rebase_current_position(current_position);
        }
        Ok(())
    }

    /// 切换文件的启用/禁用状态
    pub fn toggle_entry(&mut self, index: usize, enabled: bool) -> Result<(), PlaybackError> {
        if self
            .entries
            .get(index)
            .is_none_or(|entry| entry.enabled == enabled)
        {
            return Ok(());
        }
        let was_current = index == self.current_entry_index;
        let previous_state = self.state;
        let current_position = self.current_timeline_position();
        if let Some(entry) = self.entries.get_mut(index) {
            entry.enabled = enabled;
        }
        self.recalc_offsets();
        if was_current && !enabled {
            self.advance_after_current_change(index.saturating_add(1), previous_state)?;
        } else {
            self.rebase_current_position(current_position);
        }
        Ok(())
    }

    /// 设置文件的播放裁剪区间
    pub fn set_entry_offsets(
        &mut self,
        index: usize,
        play_start_offset: f64,
        play_end_offset: Option<f64>,
    ) {
        if let Some(entry) = self.entries.get_mut(index) {
            if let Some(duration) = entry.engine.metadata().duration {
                let min_span = 0.1_f64.min(duration);
                let start = play_start_offset.clamp(0.0, (duration - min_span).max(0.0));
                let end = play_end_offset
                    .unwrap_or(duration)
                    .clamp(start + min_span, duration);
                entry.play_start_offset = start;
                entry.play_end_offset = (end < duration).then_some(end);
            } else {
                entry.play_start_offset = play_start_offset.max(0.0);
                entry.play_end_offset = play_end_offset;
            }
        }
        self.recalc_offsets();
    }

    /// 调整文件播放顺序
    pub fn reorder(&mut self, from: usize, to: usize) {
        if from >= self.entries.len() || to >= self.entries.len() || from == to {
            return;
        }
        let current_position = self.current_timeline_position();
        let entry = self.entries.remove(from);
        self.entries.insert(to, entry);
        if self.current_entry_index == from {
            self.current_entry_index = to;
        } else if from < self.current_entry_index && to >= self.current_entry_index {
            self.current_entry_index = self.current_entry_index.saturating_sub(1);
        } else if from > self.current_entry_index && to <= self.current_entry_index {
            self.current_entry_index += 1;
        }
        self.recalc_offsets();
        self.rebase_current_position(current_position);
    }

    /// 按原始时间戳排序并重新计算所选播放范围的全局时间偏移
    fn sort_and_recalc_offsets(&mut self) {
        let current_index = self.current_entry_index;
        let mut entries: Vec<_> = std::mem::take(&mut self.entries)
            .into_iter()
            .enumerate()
            .map(|(index, entry)| (index == current_index, entry))
            .collect();
        entries.sort_by(|(_, a), (_, b)| {
            let ta = a.engine.metadata().start_time.as_deref().unwrap_or("");
            let tb = b.engine.metadata().start_time.as_deref().unwrap_or("");
            ta.cmp(tb)
        });
        if let Some(index) = entries.iter().position(|(is_current, _)| *is_current) {
            self.current_entry_index = index;
        }
        self.entries = entries.into_iter().map(|(_, entry)| entry).collect();
        self.recalc_offsets();
    }

    fn current_timeline_position(&self) -> Option<(f64, f64)> {
        let entry = self.entries.get(self.current_entry_index)?;
        let timestamp = self.global_time?;
        Some((timestamp, entry.global_start_offset))
    }

    fn rebase_current_position(&mut self, position: Option<(f64, f64)>) {
        let Some((old_timestamp, old_start_offset)) = position else {
            return;
        };
        let Some(entry) = self.entries.get(self.current_entry_index) else {
            return;
        };

        let new_timestamp = entry.global_start_offset + (old_timestamp - old_start_offset).max(0.0);
        let shift = new_timestamp - old_timestamp;
        if let Some(timestamp) = self.global_time.as_mut() {
            *timestamp = new_timestamp;
        }
        if let Some(frame) = self.pending_frame.as_mut() {
            frame.set_timestamp(frame.timestamp + shift);
        }
        for frame in &mut self.prefetched_frames {
            frame.set_timestamp(frame.timestamp + shift);
        }
    }

    fn advance_after_current_change(
        &mut self,
        start_index: usize,
        previous_state: PlaybackState,
    ) -> Result<(), PlaybackError> {
        self.clear_pending_frames();
        self.last_rate_sample = None;
        self.resume_from_stopped_seek = false;

        if previous_state == PlaybackState::Stopped {
            self.global_time = None;
            return Ok(());
        }

        let next_index = (start_index..self.entries.len())
            .find(|&index| self.entries[index].enabled)
            .or_else(|| {
                self.loop_enabled
                    .then(|| {
                        (0..start_index.min(self.entries.len()))
                            .find(|&index| self.entries[index].enabled)
                    })
                    .flatten()
            });

        if let Some(index) = next_index {
            self.activate_entry(index)?;
            let timestamp = self.entries[index].global_start_offset;
            self.global_time = Some(timestamp);
            self.state = previous_state;
            return Ok(());
        }

        self.current_entry_index = self
            .current_entry_index
            .min(self.entries.len().saturating_sub(1));
        self.global_time = None;
        self.state = PlaybackState::Stopped;
        Ok(())
    }

    fn recalc_offsets(&mut self) {
        let mut cumulative = 0.0;
        for entry in &mut self.entries {
            entry.global_start_offset = cumulative;
            if entry.enabled {
                if let Some(dur) = Self::entry_play_duration(entry) {
                    cumulative += dur;
                }
            }
            if entry.enabled {
                if Self::entry_play_duration(entry).is_some() {
                    entry.global_end_offset = Some(cumulative);
                } else {
                    entry.global_end_offset = None;
                }
            } else {
                entry.global_end_offset = Some(cumulative);
            }
        }
    }

    fn entry_play_end(entry: &PlaylistEntry<S>) -> Option<f64> {
        entry.engine.metadata().duration.map(|duration| {
            entry.engine.stream().timestamp_origin()
                + entry.play_end_offset.unwrap_or(duration).min(duration)
        })
    }

    fn entry_play_duration(entry: &PlaylistEntry<S>) -> Option<f64> {
        let duration = entry.engine.metadata().duration?;
        let end = entry.play_end_offset.unwrap_or(duration).min(duration);
        Some((end - entry.play_start_offset).max(0.0))
    }

    fn activate_entry(&mut self, index: usize) -> Result<(), PlaybackError> {
        let dbcs = self.dbcs.clone();
        let channel_mapping = self
            .channel_mappings
            .get(&self.entries[index].file_path)
            .cloned()
            .unwrap_or_default();
        let entry = &mut self.entries[index];
        entry
            .engine
            .seek_to(entry.engine.stream().timestamp_origin() + entry.play_start_offset)?;
        entry.engine.play();
        entry.engine.set_dbcs(dbcs);
        entry.engine.set_channel_mapping(channel_mapping);
        self.current_entry_index = index;
        Ok(())
    }

    /// 获取所有启用文件的所选播放范围总时长，单位秒
    pub fn total_duration(&self) -> Option<f64> {
        let mut sum = 0.0;
        for entry in &self.entries {
            if entry.enabled {
                sum += Self::entry_play_duration(entry)?;
            }
        }
        Some(sum)
    }

    /// 获取所有启用文件的总帧数
    pub fn total_frames(&self) -> Option<u64> {
        let mut sum: u64 = 0;
        let mut all_known = true;
        for entry in &self.entries {
            if entry.enabled {
                if let Some(n) = entry.engine.total_frames() {
                    sum += n;
                } else {
                    all_known = false;
                }
            }
        }
        if all_known { Some(sum) } else { None }
    }

    pub fn play(&mut self) -> Result<(), PlaybackError> {
        match self.state {
            PlaybackState::Stopped => {
                if self.resume_from_stopped_seek {
                    if self.global_time.is_some()
                        && let Some(entry) = self.entries.get_mut(self.current_entry_index)
                        && entry.enabled
                    {
                        entry.engine.play();
                        entry.engine.set_dbcs(self.dbcs.clone());
                        self.state = PlaybackState::Playing;
                        self.last_rate_sample = None;
                    }
                    self.resume_from_stopped_seek = false;
                } else {
                    self.reset_all_entries();
                    self.current_entry_index = self.advance_to_next_enabled(0);
                    self.global_time = None;
                    self.global_frame_count = 0;
                    self.clear_pending_frames();
                    self.reset_rate_clock();
                    if self
                        .entries
                        .get(self.current_entry_index)
                        .is_some_and(|entry| entry.enabled)
                    {
                        self.activate_entry(self.current_entry_index)?;
                        self.state = PlaybackState::Playing;
                    }
                }
            }
            PlaybackState::Paused => {
                self.state = PlaybackState::Playing;
                self.last_rate_sample = None;
            }
            PlaybackState::Playing => {}
        }
        Ok(())
    }

    pub fn pause(&mut self) {
        if self.state == PlaybackState::Playing {
            self.state = PlaybackState::Paused;
            self.last_rate_sample = None;
        }
    }

    pub fn stop(&mut self) {
        self.state = PlaybackState::Stopped;
        self.global_time = None;
        self.global_frame_count = 0;
        self.clear_pending_frames();
        self.reset_rate_clock();
        self.resume_from_stopped_seek = false;
        self.reset_all_entries();
    }

    fn reset_all_entries(&mut self) {
        let dbcs = self.dbcs.clone();
        for entry in &mut self.entries {
            entry.engine.stop();
            let _ = entry.engine.rewind();
            entry.engine.set_loop(false);
            entry.engine.set_dbcs(dbcs.clone());
        }
        self.current_entry_index = 0;
    }

    fn advance_to_next_enabled(&self, start_from: usize) -> usize {
        let len = self.entries.len();
        for i in 0..len {
            let idx = (start_from + i) % len;
            if self.entries[idx].enabled {
                return idx;
            }
        }
        start_from
    }

    /// 推进到下一个启用的条目；返回 false 表示没有更多条目可播放
    fn advance_entry(&mut self) -> Result<bool, PlaybackError> {
        let start = self.current_entry_index;
        let len = self.entries.len();
        if len == 0 {
            return Ok(false);
        }

        let single_file_loop = self.loop_enabled && self.loop_scope == LoopScope::Single;
        let steps = if single_file_loop {
            1
        } else if self.loop_enabled {
            len
        } else if self.playback_mode == PlaybackMode::Single {
            0
        } else {
            len.saturating_sub(start + 1)
        };
        for step in 1..=steps {
            let idx = if single_file_loop {
                start
            } else if self.loop_enabled {
                (start + step) % len
            } else {
                start + step
            };
            if self.entries[idx].enabled {
                self.activate_entry(idx)?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// 获取下一批帧（串联播放，自动跨文件切换）
    pub fn next_batch(&mut self, max_count: usize) -> Result<Vec<PlaybackFrame>, PlaybackError> {
        if self.state != PlaybackState::Playing || self.entries.is_empty() {
            return Ok(Vec::new());
        }

        let mut batch = Vec::with_capacity(max_count.min(256));
        while batch.len() < max_count {
            let Some(frame) = self.take_pending_frame() else {
                break;
            };
            self.global_time = Some(frame.timestamp);
            self.global_frame_count += 1;
            batch.push(frame);
        }
        if self.source_exhausted {
            if self.next_pending_frame().is_none() {
                self.state = PlaybackState::Stopped;
                self.source_exhausted = false;
            }
            return Ok(batch);
        }
        let mut remaining = max_count - batch.len();
        let enabled_entry_count = self.entries.iter().filter(|entry| entry.enabled).count();
        let mut consecutive_empty_entries = 0;

        while remaining > 0 {
            if self.current_entry_index >= self.entries.len() {
                self.state = PlaybackState::Stopped;
                break;
            }

            if !self.entries[self.current_entry_index].enabled {
                if !self.advance_entry()? {
                    self.state = PlaybackState::Stopped;
                    break;
                }
                continue;
            }

            let (inner_batch, start, end, global_start, engine_stopped) = {
                let entry = &mut self.entries[self.current_entry_index];
                if entry.engine.state() != PlaybackState::Playing {
                    entry.engine.play();
                    entry.engine.set_dbcs(self.dbcs.clone());
                }
                entry.engine.set_channel_mapping(
                    self.channel_mappings
                        .get(&entry.file_path)
                        .cloned()
                        .unwrap_or_default(),
                );
                let inner_batch = entry.engine.next_batch(remaining)?;
                (
                    inner_batch,
                    entry.engine.stream().timestamp_origin() + entry.play_start_offset,
                    Self::entry_play_end(entry).unwrap_or(f64::MAX),
                    entry.global_start_offset,
                    entry.engine.state() == PlaybackState::Stopped,
                )
            };

            let mut range_ended = false;
            let before_count = batch.len();
            for mut frame in inner_batch {
                if frame.timestamp < start {
                    continue;
                }
                if frame.timestamp > end {
                    range_ended = true;
                    break;
                }
                frame.set_timestamp(global_start + frame.timestamp - start);
                frame.source_index = Some(self.current_entry_index);
                self.global_time = Some(frame.timestamp);
                batch.push(frame);
            }
            let count = batch.len() - before_count;
            self.global_frame_count += count as u64;
            remaining = remaining.saturating_sub(count);

            if count == 0 {
                consecutive_empty_entries += 1;
                if consecutive_empty_entries > enabled_entry_count {
                    self.state = PlaybackState::Stopped;
                    break;
                }
            } else {
                consecutive_empty_entries = 0;
            }

            if range_ended || engine_stopped || count == 0 {
                if !self.advance_entry()? {
                    self.state = PlaybackState::Stopped;
                    break;
                }
            }
        }

        Ok(batch)
    }

    /// Return frames at the selected record rate, regardless of timestamp gaps.
    pub fn next_batch_timed(
        &mut self,
        max_count: usize,
        now: Instant,
    ) -> Result<Vec<PlaybackFrame>, PlaybackError> {
        self.next_batch_timed_with_budget(max_count, now, TIMED_BATCH_BUDGET)
    }

    fn next_batch_timed_with_budget(
        &mut self,
        max_count: usize,
        now: Instant,
        time_budget: Duration,
    ) -> Result<Vec<PlaybackFrame>, PlaybackError> {
        if self.state != PlaybackState::Playing || max_count == 0 {
            return Ok(Vec::new());
        }

        let target = match self.speed {
            PlaybackSpeed::Max => usize::MAX,
            PlaybackSpeed::Rate { multiplier } => {
                if let Some(last) = self.last_rate_sample {
                    let elapsed = now.saturating_duration_since(last).as_secs_f64();
                    self.rate_accumulator += elapsed * 10.0 * multiplier;
                }
                self.last_rate_sample = Some(now);
                let frames_due = self.rate_accumulator.floor();
                self.rate_accumulator -= frames_due;
                frames_due as usize
            }
        }
        .min(max_count);
        let started = Instant::now();
        let mut batch = Vec::with_capacity(target.min(TIMED_PREFETCH_BATCH_SIZE));

        while batch.len() < target && started.elapsed() < time_budget {
            if self.pending_frame.is_none() {
                self.pending_frame = self.prefetched_frames.pop_front();
            }
            if self.pending_frame.is_none() {
                if self.source_exhausted {
                    break;
                }
                let last_emitted_time = self.global_time;
                let frames = self.next_batch(TIMED_PREFETCH_BATCH_SIZE)?;
                self.source_exhausted = self.state == PlaybackState::Stopped;
                if frames.is_empty() {
                    break;
                }
                self.global_frame_count =
                    self.global_frame_count.saturating_sub(frames.len() as u64);
                self.global_time = batch
                    .last()
                    .map(|frame: &PlaybackFrame| frame.timestamp)
                    .or(last_emitted_time);
                let mut frames = frames.into_iter();
                self.pending_frame = frames.next();
                self.prefetched_frames.extend(frames);
            }

            let frame = self.take_pending_frame().expect("pending frame was loaded");
            self.global_time = Some(frame.timestamp);
            self.global_frame_count += 1;
            batch.push(frame);
        }

        if self.source_exhausted {
            if self.next_pending_frame().is_none() {
                self.state = PlaybackState::Stopped;
                self.last_rate_sample = None;
                self.source_exhausted = false;
            } else {
                self.state = PlaybackState::Playing;
            }
        }

        Ok(batch)
    }

    /// 在全局时间线上定位到指定时间戳
    pub fn seek_to(&mut self, global_timestamp: f64) -> Result<(), PlaybackError> {
        self.resume_from_stopped_seek = self.state == PlaybackState::Stopped;
        self.clear_pending_frames();
        self.reset_rate_clock();
        self.global_time = Some(global_timestamp);

        for (i, entry) in self.entries.iter_mut().enumerate() {
            let end = entry.global_end_offset.unwrap_or(f64::MAX);
            if entry.enabled
                && global_timestamp >= entry.global_start_offset
                && global_timestamp < end
            {
                let local_ts = entry.engine.stream().timestamp_origin()
                    + entry.play_start_offset
                    + global_timestamp
                    - entry.global_start_offset;
                entry.engine.seek_to(local_ts)?;
                entry.engine.play();
                self.current_entry_index = i;
                return Ok(());
            }
        }

        // 超出所有文件范围：定位到最后一个启用文件的播放范围末尾
        if let Some((index, last)) = self
            .entries
            .iter_mut()
            .enumerate()
            .rev()
            .find(|(_, entry)| entry.enabled)
        {
            if let Some(end) = Self::entry_play_end(last) {
                last.engine.seek_to(end)?;
            }
            last.engine.play();
            self.current_entry_index = index;
        }

        Ok(())
    }

    /// 当前位置在全局时间线上的进度（0.0 ~ 1.0）
    pub fn progress(&self) -> Option<f64> {
        let total = self.total_duration()?;
        if total <= 0.0 {
            return None;
        }
        let current_time = self.global_time?;
        Some((current_time / total).clamp(0.0, 1.0))
    }

    /// 前进一帧
    pub fn step_forward(&mut self) -> Result<Option<PlaybackFrame>, PlaybackError> {
        self.reset_rate_clock();
        if let Some(frame) = self.take_pending_frame() {
            self.global_time = Some(frame.timestamp);
            self.global_frame_count += 1;
            if self.source_exhausted && self.next_pending_frame().is_none() {
                self.state = PlaybackState::Stopped;
                self.source_exhausted = false;
            }
            return Ok(Some(frame));
        }
        if self.entries.is_empty() {
            return Ok(None);
        }

        if self.state == PlaybackState::Stopped && self.global_time.is_none() {
            self.reset_all_entries();
            self.current_entry_index = self.advance_to_next_enabled(0);
            if !self
                .entries
                .get(self.current_entry_index)
                .is_some_and(|entry| entry.enabled)
            {
                return Ok(None);
            }
            self.activate_entry(self.current_entry_index)?;
        }

        let previous_state = self.state;
        self.state = PlaybackState::Playing;
        let result = self.next_batch(1);
        if previous_state != PlaybackState::Playing {
            match &result {
                Ok(frames) if !frames.is_empty() => self.state = previous_state,
                Err(_) => self.state = previous_state,
                _ => {}
            }
        }
        self.reset_rate_clock();
        Ok(result?.into_iter().next())
    }

    /// 后退一帧
    pub fn step_back(&mut self) -> Result<Option<PlaybackFrame>, PlaybackError> {
        self.reset_rate_clock();
        self.rewind_pending_tail()?;
        if self.entries.is_empty() {
            return Ok(None);
        }

        if self.current_entry_index >= self.entries.len() {
            self.current_entry_index = self.entries.len().saturating_sub(1);
        }

        let entry = &mut self.entries[self.current_entry_index];
        entry.engine.set_channel_mapping(
            self.channel_mappings
                .get(&entry.file_path)
                .cloned()
                .unwrap_or_default(),
        );

        match entry.engine.step_back() {
            Ok(Some(mut frame)) => {
                let origin = entry.engine.stream().timestamp_origin();
                if frame.timestamp >= origin + entry.play_start_offset
                    && Self::entry_play_end(entry).map_or(true, |end| frame.timestamp <= end)
                {
                    frame.set_timestamp(
                        entry.global_start_offset + frame.timestamp
                            - origin
                            - entry.play_start_offset,
                    );
                    frame.source_index = Some(self.current_entry_index);
                    self.global_time = Some(frame.timestamp);
                    self.global_frame_count = self.global_frame_count.saturating_sub(1);
                    return Ok(Some(frame));
                }
            }
            Ok(None) => {}
            Err(e) => return Err(e),
        }

        // 当前条目无法后退：切换到前一个启用条目的播放范围末尾
        if let Some(prev_idx) = (0..self.current_entry_index)
            .rev()
            .find(|&index| self.entries[index].enabled)
        {
            let prev_entry = &mut self.entries[prev_idx];
            if let Some(end) = Self::entry_play_end(prev_entry) {
                let origin = prev_entry.engine.stream().timestamp_origin();
                let seek_ts = (end - 0.001).max(origin + prev_entry.play_start_offset);
                prev_entry.engine.seek_to(seek_ts)?;
                prev_entry.engine.play();
                prev_entry.engine.set_channel_mapping(
                    self.channel_mappings
                        .get(&prev_entry.file_path)
                        .cloned()
                        .unwrap_or_default(),
                );
                self.current_entry_index = prev_idx;
                if let Some(mut frame) = prev_entry.engine.next_batch(1)?.into_iter().next() {
                    if frame.timestamp <= end
                        && frame.timestamp >= origin + prev_entry.play_start_offset
                    {
                        let local_ts = frame.timestamp;
                        frame.set_timestamp(
                            prev_entry.global_start_offset + frame.timestamp
                                - origin
                                - prev_entry.play_start_offset,
                        );
                        prev_entry.engine.seek_to(local_ts)?;
                        prev_entry.engine.play();
                        self.global_time = Some(frame.timestamp);
                        frame.source_index = Some(prev_idx);
                        return Ok(Some(frame));
                    }
                }
            }
        }

        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use canscope_core::{
        CanFrame, CanFrameStream, FileFormat, SeekError, SourceType, StreamMetadata, TraceRecord,
    };
    use std::path::PathBuf;
    use std::time::Duration;

    struct MockStream {
        frames: Vec<CanFrame>,
        cursor: usize,
        timestamp_origin: f64,
        metadata: StreamMetadata,
    }

    impl MockStream {
        fn new(frames: Vec<CanFrame>, start_time: &str, duration: Option<f64>) -> Self {
            let total = frames.len() as u64;
            Self {
                frames,
                cursor: 0,
                timestamp_origin: 0.0,
                metadata: StreamMetadata {
                    source_type: SourceType::File {
                        path: PathBuf::from("mock.asc"),
                        format: FileFormat::Asc,
                    },
                    bus_type: canscope_core::BusType::Can,
                    bus_count: 1,
                    start_time: Some(start_time.to_string()),
                    total_frames: Some(total),
                    duration,
                },
            }
        }

        fn with_timestamp_origin(mut self, timestamp_origin: f64) -> Self {
            self.timestamp_origin = timestamp_origin;
            self
        }
    }

    impl CanFrameStream for MockStream {
        fn next(&mut self) -> Result<Option<CanFrame>, SeekError> {
            if self.cursor >= self.frames.len() {
                return Ok(None);
            }

            let frame = self.frames[self.cursor].clone();
            self.cursor += 1;
            Ok(Some(frame))
        }

        fn seek(&mut self, timestamp: f64) -> Result<(), SeekError> {
            self.cursor = self
                .frames
                .binary_search_by(|f| f.timestamp.partial_cmp(&timestamp).unwrap())
                .unwrap_or_else(|i| i);
            Ok(())
        }

        fn rewind(&mut self) -> Result<(), SeekError> {
            self.cursor = 0;
            Ok(())
        }

        fn metadata(&self) -> &StreamMetadata {
            &self.metadata
        }

        fn timestamp_origin(&self) -> f64 {
            self.timestamp_origin
        }

        fn progress(&self) -> Option<f64> {
            if self.frames.is_empty() {
                return None;
            }
            Some(self.cursor as f64 / self.frames.len() as f64)
        }
    }

    impl TraceRecordStream for MockStream {
        fn next_record(&mut self) -> Result<Option<TraceRecord>, SeekError> {
            self.next().map(|frame| frame.map(TraceRecord::Can))
        }

        fn seek_record(&mut self, timestamp: f64) -> Result<(), SeekError> {
            self.seek(timestamp)
        }

        fn record_count(&self) -> u64 {
            self.frames.len() as u64
        }
    }

    fn make_frame(ts: f64, can_id: u32) -> CanFrame {
        CanFrame {
            timestamp: ts,
            bus_id: 0,
            can_id,
            is_extended: false,
            is_remote: false,
            is_fd: false,
            is_brs: false,
            is_error: false,
            is_tx: false,
            dlc: 8,
            data: [0u8; 64],
        }
    }

    fn timed_engine_with_frames(count: usize) -> PlaylistEngine<MockStream> {
        let frames: Vec<_> = (0..count)
            .map(|index| make_frame(index as f64 * 10.0, index as u32))
            .collect();
        let mut engine = PlaylistEngine::new();
        engine.add_entry(PlaylistEntry {
            engine: PlaybackEngine::new(MockStream::new(
                frames,
                "2026-01-01T10:00:00",
                Some(count.saturating_sub(1) as f64 * 10.0),
            )),
            file_name: "dense.asc".into(),
            file_path: "dense.asc".into(),
            enabled: true,
            global_start_offset: 0.0,
            global_end_offset: None,
            play_start_offset: 0.0,
            play_end_offset: None,
        });
        engine.set_speed(PlaybackSpeed::Max);
        engine.play().unwrap();
        engine
    }

    fn make_entry(
        file_name: &str,
        start_time: &str,
        first_can_id: u32,
        duration: u32,
    ) -> PlaylistEntry<MockStream> {
        let frames = (0..=duration)
            .map(|offset| make_frame(offset as f64, first_can_id + offset))
            .collect();
        PlaylistEntry {
            engine: PlaybackEngine::new(MockStream::new(frames, start_time, Some(duration as f64))),
            file_name: file_name.into(),
            file_path: file_name.into(),
            enabled: true,
            global_start_offset: 0.0,
            global_end_offset: None,
            play_start_offset: 0.0,
            play_end_offset: None,
        }
    }

    fn make_empty_entry(file_name: &str, start_time: &str) -> PlaylistEntry<MockStream> {
        PlaylistEntry {
            engine: PlaybackEngine::new(MockStream::new(Vec::new(), start_time, Some(0.0))),
            file_name: file_name.into(),
            file_path: file_name.into(),
            enabled: true,
            global_start_offset: 0.0,
            global_end_offset: None,
            play_start_offset: 0.0,
            play_end_offset: None,
        }
    }

    fn make_test_dbc() -> Dbc {
        let path =
            std::env::temp_dir().join(format!("canscope_playback_dbc_{}.dbc", std::process::id()));
        std::fs::write(
            &path,
            "VERSION \"\"\n\nBU_: ECU\n\nBO_ 256 TestMessage: 8 ECU\n SG_ TestSignal : 0|8@1+ (1,0) [0|255] \"\" ECU\n",
        )
        .unwrap();
        let dbc = canscope_dbc::parse_dbc(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        dbc
    }

    #[test]
    fn concatenation_plays_files_in_sequence() {
        let stream_a = MockStream::new(
            vec![make_frame(0.0, 0x100), make_frame(1.0, 0x101)],
            "2026-01-01T10:00:00",
            Some(2.0),
        );
        let stream_b = MockStream::new(
            vec![make_frame(0.5, 0x200), make_frame(1.5, 0x201)],
            "2026-01-01T11:00:00",
            Some(2.0),
        );

        let mut engine = PlaylistEngine::new();
        engine.add_entry(PlaylistEntry {
            engine: PlaybackEngine::new(stream_a),
            file_name: "a.asc".into(),
            file_path: "a.asc".into(),
            enabled: true,
            global_start_offset: 0.0,
            global_end_offset: None,
            play_start_offset: 0.0,
            play_end_offset: None,
        });
        engine.add_entry(PlaylistEntry {
            engine: PlaybackEngine::new(stream_b),
            file_name: "b.asc".into(),
            file_path: "b.asc".into(),
            enabled: true,
            global_start_offset: 0.0,
            global_end_offset: None,
            play_start_offset: 0.0,
            play_end_offset: None,
        });

        engine.play().unwrap();
        let batch = engine.next_batch(10).unwrap();

        assert_eq!(batch.len(), 4);
        // File A plays first (earlier start_time)
        assert_eq!(batch[0].can_frame().unwrap().can_id, 0x100);
        assert_eq!(batch[0].source_index, Some(0));
        assert!(batch[0].timestamp < 2.0);
        assert_eq!(batch[1].can_frame().unwrap().can_id, 0x101);
        // File B comes after, timestamps offset by file A's duration
        assert_eq!(batch[2].can_frame().unwrap().can_id, 0x200);
        assert_eq!(batch[2].source_index, Some(1));
        assert!(batch[2].timestamp >= 2.0);
        assert_eq!(batch[3].can_frame().unwrap().can_id, 0x201);
    }

    #[test]
    fn rate_playback_releases_frames_without_waiting_for_timestamp_gaps() {
        let stream = MockStream::new(
            vec![
                make_frame(0.0, 0x100),
                make_frame(10.0, 0x101),
                make_frame(100.0, 0x102),
            ],
            "2026-01-01T10:00:00",
            Some(100.0),
        );
        let mut engine = PlaylistEngine::new();
        engine.add_entry(PlaylistEntry {
            engine: PlaybackEngine::new(stream),
            file_name: "a.asc".into(),
            file_path: "a.asc".into(),
            enabled: true,
            global_start_offset: 0.0,
            global_end_offset: None,
            play_start_offset: 0.0,
            play_end_offset: None,
        });
        engine.play().unwrap();

        let start = Instant::now();
        assert_eq!(
            engine
                .next_batch_timed(100, start)
                .unwrap()
                .iter()
                .map(|frame| frame.can_frame().unwrap().can_id)
                .collect::<Vec<_>>(),
            [0x100]
        );
        assert!(
            engine
                .next_batch_timed(100, start + Duration::from_millis(50))
                .unwrap()
                .is_empty()
        );

        let second = engine
            .next_batch_timed(100, start + Duration::from_millis(100))
            .unwrap();
        assert_eq!(
            second
                .iter()
                .map(|frame| frame.can_frame().unwrap().can_id)
                .collect::<Vec<_>>(),
            [0x101]
        );

        let third = engine
            .next_batch_timed(100, start + Duration::from_millis(300))
            .unwrap();
        assert_eq!(
            third
                .iter()
                .map(|frame| frame.can_frame().unwrap().can_id)
                .collect::<Vec<_>>(),
            [0x102]
        );
    }

    #[test]
    fn rate_32_emits_320_frames_per_second_even_with_sparse_timestamps() {
        let mut engine = timed_engine_with_frames(3_000);
        engine.set_speed(PlaybackSpeed::rate(32.0));
        let start = Instant::now();

        let first = engine
            .next_batch_timed_with_budget(usize::MAX, start, Duration::from_secs(1))
            .unwrap();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].can_frame().unwrap().can_id, 0);
        let batch = engine
            .next_batch_timed_with_budget(
                usize::MAX,
                start + Duration::from_millis(100),
                Duration::from_secs(1),
            )
            .unwrap();

        assert_eq!(batch.len(), 32);
        assert_eq!(batch[0].can_frame().unwrap().can_id, 1);
        assert_eq!(batch.last().unwrap().can_frame().unwrap().can_id, 32);
    }

    #[test]
    fn max_speed_emits_many_frames_without_dropping_or_reordering() {
        let mut engine = timed_engine_with_frames(3_000);
        let start = Instant::now();

        let batch = engine
            .next_batch_timed_with_budget(usize::MAX, start, Duration::from_secs(1))
            .unwrap();

        assert_eq!(batch.len(), 3_000);
        assert!(batch.len() > 1_000);
        assert!(
            batch
                .iter()
                .enumerate()
                .all(|(index, frame)| frame.can_frame().unwrap().can_id == index as u32)
        );
    }

    #[test]
    fn max_speed_preserves_prefetched_frames_across_ticks() {
        let mut engine = timed_engine_with_frames(3_000);
        let start = Instant::now();
        let mut frames = engine
            .next_batch_timed_with_budget(1, start, Duration::from_secs(1))
            .unwrap();
        assert!(
            engine
                .next_batch_timed_with_budget(700, start, Duration::ZERO)
                .unwrap()
                .is_empty()
        );

        while frames.len() < 3_000 {
            let batch = engine
                .next_batch_timed_with_budget(
                    700,
                    start + Duration::from_millis(100),
                    Duration::from_secs(1),
                )
                .unwrap();
            assert!(!batch.is_empty());
            frames.extend(batch);
        }

        assert_eq!(frames.len(), 3_000);
        assert!(
            frames
                .iter()
                .enumerate()
                .all(|(index, frame)| frame.can_frame().unwrap().can_id == index as u32)
        );
    }

    #[test]
    fn step_back_rewinds_unemitted_prefetched_frames() {
        let mut engine = timed_engine_with_frames(1_000);
        engine.set_speed(PlaybackSpeed::rate(32.0));
        let start = Instant::now();

        let first = engine
            .next_batch_timed_with_budget(1, start, Duration::from_secs(1))
            .unwrap();
        assert_eq!(first[0].can_frame().unwrap().can_id, 0);
        let emitted = engine
            .next_batch_timed_with_budget(
                usize::MAX,
                start + Duration::from_millis(100),
                Duration::from_secs(1),
            )
            .unwrap();
        assert_eq!(emitted.len(), 32);
        assert_eq!(emitted.last().unwrap().can_frame().unwrap().can_id, 32);
        assert!(engine.next_pending_frame().is_some());

        let stepped_back = engine.step_back().unwrap().unwrap();
        assert_eq!(stepped_back.can_frame().unwrap().can_id, 32);
        assert!(engine.prefetched_frames.is_empty());
        assert!(engine.pending_frame.is_none());
    }

    #[test]
    fn progress_tracks_last_emitted_frame_between_sparse_frames() {
        let stream = MockStream::new(
            vec![make_frame(5.0, 0x100), make_frame(9.0, 0x101)],
            "2026-01-01T10:00:00",
            Some(10.0),
        );
        let mut engine = PlaylistEngine::new();
        engine.add_entry(PlaylistEntry {
            engine: PlaybackEngine::new(stream),
            file_name: "a.asc".into(),
            file_path: "a.asc".into(),
            enabled: true,
            global_start_offset: 0.0,
            global_end_offset: None,
            play_start_offset: 0.0,
            play_end_offset: None,
        });
        engine.set_speed(PlaybackSpeed::Max);
        engine.play().unwrap();

        let first = engine.next_batch_timed(1, Instant::now()).unwrap();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].timestamp, 5.0);
        assert_eq!(engine.progress(), Some(0.5));
    }

    #[test]
    fn playback_progress_is_relative_to_nonzero_timestamp_origin() {
        let stream = MockStream::new(
            vec![
                make_frame(5.0, 0x100),
                make_frame(7.0, 0x101),
                make_frame(9.0, 0x102),
            ],
            "2026-01-01T10:00:00",
            Some(4.0),
        )
        .with_timestamp_origin(5.0);
        let mut engine = PlaylistEngine::new();
        engine.add_entry(PlaylistEntry {
            engine: PlaybackEngine::new(stream),
            file_name: "a.asc".into(),
            file_path: "a.asc".into(),
            enabled: true,
            global_start_offset: 0.0,
            global_end_offset: None,
            play_start_offset: 0.0,
            play_end_offset: None,
        });
        engine.set_speed(PlaybackSpeed::Max);
        engine.play().unwrap();

        let first = engine.next_batch_timed(1, Instant::now()).unwrap();
        assert_eq!(first[0].timestamp, 0.0);
        assert!(engine.progress().unwrap() < 0.01);
        assert_eq!(engine.total_duration(), Some(4.0));

        engine.seek_to(1.0).unwrap();
        let sought = engine.next_batch(1).unwrap();
        assert_eq!(sought[0].can_frame().unwrap().can_id, 0x101);
        assert_eq!(sought[0].timestamp, 2.0);
    }

    #[test]
    fn playback_uses_each_entry_play_range() {
        let frames_a = (0..=5).map(|i| make_frame(i as f64, 0x100 + i)).collect();
        let frames_b = (0..=2).map(|i| make_frame(i as f64, 0x200 + i)).collect();
        let mut engine = PlaylistEngine::new();
        engine.add_entry(PlaylistEntry {
            engine: PlaybackEngine::new(MockStream::new(
                frames_a,
                "2026-01-01T10:00:00",
                Some(5.0),
            )),
            file_name: "a.asc".into(),
            file_path: "a.asc".into(),
            enabled: true,
            global_start_offset: 0.0,
            global_end_offset: None,
            play_start_offset: 0.0,
            play_end_offset: None,
        });
        engine.add_entry(PlaylistEntry {
            engine: PlaybackEngine::new(MockStream::new(
                frames_b,
                "2026-01-01T11:00:00",
                Some(2.0),
            )),
            file_name: "b.asc".into(),
            file_path: "b.asc".into(),
            enabled: true,
            global_start_offset: 0.0,
            global_end_offset: None,
            play_start_offset: 0.0,
            play_end_offset: None,
        });

        engine.set_entry_offsets(0, 1.0, Some(3.0));
        assert_eq!(engine.total_duration(), Some(4.0));
        engine.play().unwrap();

        let frames = engine.next_batch(10).unwrap();
        assert_eq!(
            frames
                .iter()
                .map(|frame| frame.can_frame().unwrap().can_id)
                .collect::<Vec<_>>(),
            [0x101, 0x102, 0x103, 0x200, 0x201, 0x202]
        );
        assert_eq!(
            frames
                .iter()
                .map(|frame| frame.timestamp)
                .collect::<Vec<_>>(),
            [0.0, 1.0, 2.0, 2.0, 3.0, 4.0]
        );
    }

    #[test]
    fn seek_uses_clipped_entry_offsets() {
        let frames = (0..=5).map(|i| make_frame(i as f64, 0x100 + i)).collect();
        let mut engine = PlaylistEngine::new();
        engine.add_entry(PlaylistEntry {
            engine: PlaybackEngine::new(MockStream::new(frames, "2026-01-01T10:00:00", Some(5.0))),
            file_name: "a.asc".into(),
            file_path: "a.asc".into(),
            enabled: true,
            global_start_offset: 0.0,
            global_end_offset: None,
            play_start_offset: 0.0,
            play_end_offset: None,
        });
        engine.set_entry_offsets(0, 2.0, Some(4.0));
        engine.play().unwrap();
        engine.seek_to(1.0).unwrap();

        let frame = engine.next_batch(1).unwrap().remove(0);
        assert_eq!(frame.can_frame().unwrap().can_id, 0x103);
        assert_eq!(frame.timestamp, 1.0);
    }

    #[test]
    fn play_after_seek_while_stopped_starts_at_seek_position() {
        let frames = (0..=2).map(|i| make_frame(i as f64, 0x100 + i)).collect();
        let mut engine = PlaylistEngine::new();
        engine.add_entry(PlaylistEntry {
            engine: PlaybackEngine::new(MockStream::new(frames, "2026-01-01T10:00:00", Some(2.0))),
            file_name: "a.asc".into(),
            file_path: "a.asc".into(),
            enabled: true,
            global_start_offset: 0.0,
            global_end_offset: None,
            play_start_offset: 0.0,
            play_end_offset: None,
        });

        engine.seek_to(1.0).unwrap();
        engine.set_speed(PlaybackSpeed::Max);
        engine.play().unwrap();
        let frame = engine
            .next_batch_timed(1, Instant::now())
            .unwrap()
            .remove(0);

        assert_eq!(frame.can_frame().unwrap().can_id, 0x101);
        assert_eq!(frame.timestamp, 1.0);
    }

    #[test]
    fn adding_an_earlier_file_keeps_current_file_and_playhead() {
        let mut engine = PlaylistEngine::new();
        engine.add_entry(make_entry("current.asc", "2026-01-01T11:00:00", 0x200, 2));
        engine.set_speed(PlaybackSpeed::Max);
        engine.play().unwrap();

        let first = engine
            .next_batch_timed(1, Instant::now())
            .unwrap()
            .remove(0);
        assert_eq!(first.can_frame().unwrap().can_id, 0x200);
        engine.add_entry(make_entry("earlier.asc", "2026-01-01T10:00:00", 0x100, 5));

        assert_eq!(engine.current_entry_index(), 1);
        let start = Instant::now();
        let next = engine
            .next_batch_timed(1, start + Duration::from_secs(1))
            .unwrap()
            .remove(0);
        assert_eq!(next.can_frame().unwrap().can_id, 0x201);
        assert!(next.timestamp >= 6.0);
    }

    #[test]
    fn removing_an_entry_before_current_keeps_current_file_playable() {
        let mut engine = PlaylistEngine::new();
        engine.add_entry(make_entry("first.asc", "2026-01-01T10:00:00", 0x100, 1));
        engine.add_entry(make_entry("current.asc", "2026-01-01T11:00:00", 0x200, 1));
        engine.set_speed(PlaybackSpeed::Max);
        engine.play().unwrap();
        assert_eq!(engine.next_batch(2).unwrap().len(), 2);
        assert_eq!(
            engine.next_batch(1).unwrap()[0].can_frame().unwrap().can_id,
            0x200
        );
        assert_eq!(engine.current_entry_index(), 1);

        engine.remove_entry(0).unwrap();

        assert_eq!(engine.current_entry_index(), 0);
        assert_eq!(engine.state(), PlaybackState::Playing);
        let next = engine
            .next_batch_timed(1, Instant::now())
            .unwrap()
            .remove(0);
        assert_eq!(next.can_frame().unwrap().can_id, 0x201);
        assert_eq!(next.timestamp, 1.0);
    }

    #[test]
    fn disabling_current_file_advances_to_next_enabled_file() {
        let mut engine = PlaylistEngine::new();
        engine.add_entry(make_entry("first.asc", "2026-01-01T10:00:00", 0x100, 1));
        engine.add_entry(make_entry("current.asc", "2026-01-01T11:00:00", 0x200, 1));
        engine.add_entry(make_entry("next.asc", "2026-01-01T12:00:00", 0x300, 1));
        engine.set_speed(PlaybackSpeed::Max);
        engine.play().unwrap();
        assert_eq!(engine.next_batch(2).unwrap().len(), 2);
        assert_eq!(
            engine.next_batch(1).unwrap()[0].can_frame().unwrap().can_id,
            0x200
        );
        assert_eq!(engine.current_entry_index(), 1);

        engine.toggle_entry(1, false).unwrap();

        assert_eq!(engine.current_entry_index(), 2);
        assert_eq!(engine.state(), PlaybackState::Playing);
        let next = engine
            .next_batch_timed(1, Instant::now())
            .unwrap()
            .remove(0);
        assert_eq!(next.can_frame().unwrap().can_id, 0x300);
        assert_eq!(next.timestamp, 1.0);
    }

    #[test]
    fn removing_current_file_advances_to_next_enabled_file() {
        let mut engine = PlaylistEngine::new();
        engine.add_entry(make_entry("first.asc", "2026-01-01T10:00:00", 0x100, 1));
        engine.add_entry(make_entry("current.asc", "2026-01-01T11:00:00", 0x200, 1));
        engine.add_entry(make_entry("next.asc", "2026-01-01T12:00:00", 0x300, 1));
        engine.set_speed(PlaybackSpeed::Max);
        engine.play().unwrap();
        assert_eq!(engine.next_batch(2).unwrap().len(), 2);
        assert_eq!(
            engine.next_batch(1).unwrap()[0].can_frame().unwrap().can_id,
            0x200
        );
        assert_eq!(engine.current_entry_index(), 1);

        engine.remove_entry(1).unwrap();

        assert_eq!(engine.current_entry_index(), 1);
        assert_eq!(engine.state(), PlaybackState::Playing);
        let next = engine
            .next_batch_timed(1, Instant::now())
            .unwrap()
            .remove(0);
        assert_eq!(next.can_frame().unwrap().can_id, 0x300);
        assert_eq!(next.timestamp, 1.0);
    }

    #[test]
    fn removing_last_current_file_without_loop_stops_playback() {
        let mut engine = PlaylistEngine::new();
        engine.add_entry(make_entry("only.asc", "2026-01-01T10:00:00", 0x100, 1));
        engine.play().unwrap();

        engine.remove_entry(0).unwrap();

        assert_eq!(engine.state(), PlaybackState::Stopped);
        assert!(engine.entries().is_empty());
        assert_eq!(engine.next_batch(1).unwrap().len(), 0);
    }

    #[test]
    fn toggle_disabled_file_skipped() {
        let stream_a = MockStream::new(
            vec![make_frame(0.0, 0x100)],
            "2026-01-01T10:00:00",
            Some(1.0),
        );
        let stream_b = MockStream::new(
            vec![make_frame(0.0, 0x200)],
            "2026-01-01T11:00:00",
            Some(1.0),
        );

        let mut engine = PlaylistEngine::new();
        engine.add_entry(PlaylistEntry {
            engine: PlaybackEngine::new(stream_a),
            file_name: "a.asc".into(),
            file_path: "a.asc".into(),
            enabled: true,
            global_start_offset: 0.0,
            global_end_offset: None,
            play_start_offset: 0.0,
            play_end_offset: None,
        });
        engine.add_entry(PlaylistEntry {
            engine: PlaybackEngine::new(stream_b),
            file_name: "b.asc".into(),
            file_path: "b.asc".into(),
            enabled: false, // disabled
            global_start_offset: 0.0,
            global_end_offset: None,
            play_start_offset: 0.0,
            play_end_offset: None,
        });

        engine.play().unwrap();
        let batch = engine.next_batch(10).unwrap();

        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0].can_frame().unwrap().can_id, 0x100);
    }

    #[test]
    fn updating_dbcs_during_timed_playback_decodes_pending_and_future_frames() {
        let frames = vec![
            make_frame(0.0, 0x100),
            make_frame(0.1, 0x100),
            make_frame(0.2, 0x100),
            make_frame(0.3, 0x100),
        ];
        let mut engine = PlaylistEngine::new();
        engine.add_entry(PlaylistEntry {
            engine: PlaybackEngine::new(MockStream::new(frames, "2026-01-01T10:00:00", Some(0.3))),
            file_name: "a.asc".into(),
            file_path: "a.asc".into(),
            enabled: true,
            global_start_offset: 0.0,
            global_end_offset: None,
            play_start_offset: 0.0,
            play_end_offset: None,
        });
        engine
            .set_file_channel_mapping("a.asc", HashMap::from([(0, 2)]))
            .unwrap();
        engine.play().unwrap();

        let start = Instant::now();
        let first = engine.next_batch_timed(1, start).unwrap();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].can_frame().unwrap().bus_id, 2);
        assert!(first[0].signals.is_none());

        let second = engine
            .next_batch_timed(1, start + Duration::from_millis(100))
            .unwrap();
        assert_eq!(second.len(), 1);
        assert!(second[0].signals.is_none());
        assert!(
            engine
                .next_batch_timed(1, start + Duration::from_millis(100))
                .unwrap()
                .is_empty()
        );
        assert!(engine.next_pending_frame().unwrap().signals.is_none());

        engine
            .set_dbcs(HashMap::from([(2, make_test_dbc())]))
            .unwrap();

        let pending = engine.next_pending_frame().unwrap();
        assert_eq!(pending.can_frame().unwrap().bus_id, 2);
        assert_eq!(pending.signals.as_ref().unwrap()[0].name, "TestSignal");
        engine.set_speed(PlaybackSpeed::Max);
        let after_update = engine
            .next_batch_timed(2, start + Duration::from_millis(150))
            .unwrap();
        assert_eq!(after_update.len(), 2);
        assert!(after_update.iter().all(|frame| {
            frame
                .signals
                .as_ref()
                .is_some_and(|signals| !signals.is_empty())
        }));
    }

    #[test]
    fn loop_wraps_around_all_files() {
        let stream = MockStream::new(
            vec![make_frame(0.0, 0x100)],
            "2026-01-01T10:00:00",
            Some(1.0),
        );

        let mut engine = PlaylistEngine::new();
        engine.add_entry(PlaylistEntry {
            engine: PlaybackEngine::new(stream),
            file_name: "a.asc".into(),
            file_path: "a.asc".into(),
            enabled: true,
            global_start_offset: 0.0,
            global_end_offset: None,
            play_start_offset: 0.0,
            play_end_offset: None,
        });
        engine.set_loop(true);
        engine.play().unwrap();

        let batch = engine.next_batch(3).unwrap();
        assert_eq!(batch.len(), 3);
        assert_eq!(batch[0].can_frame().unwrap().can_id, 0x100);
        assert_eq!(batch[1].can_frame().unwrap().can_id, 0x100);
        assert_eq!(batch[2].can_frame().unwrap().can_id, 0x100);
    }

    #[test]
    fn looping_empty_playlist_entries_stops_after_skipping_them() {
        let mut engine = PlaylistEngine::new();
        engine.add_entry(make_empty_entry("empty-a.asc", "2026-01-01T10:00:00"));
        engine.add_entry(make_empty_entry("empty-b.asc", "2026-01-01T11:00:00"));
        engine.set_loop(true);
        engine.play().unwrap();

        let batch = engine.next_batch(10).unwrap();

        assert!(batch.is_empty());
        assert_eq!(engine.state(), PlaybackState::Stopped);
    }

    #[test]
    fn file_channel_mapping_is_applied_to_playback_frames() {
        let mut engine = PlaylistEngine::new();
        engine.add_entry(make_entry("capture.asc", "2026-01-01T10:00:00", 0x100, 2));
        engine
            .set_file_channel_mapping("capture.asc", HashMap::from([(0, 2)]))
            .unwrap();
        engine.play().unwrap();

        let batch = engine.next_batch(2).unwrap();

        assert_eq!(batch[0].can_frame().unwrap().bus_id, 2);
        assert_eq!(
            engine
                .step_back()
                .unwrap()
                .unwrap()
                .can_frame()
                .unwrap()
                .bus_id,
            2
        );
    }

    #[test]
    fn identity_mapping_is_not_saved_and_preserves_source_channel() {
        let mut engine = PlaylistEngine::new();
        engine.add_entry(make_entry("capture.asc", "2026-01-01T10:00:00", 0x100, 0));
        engine
            .set_file_channel_mapping("capture.asc", HashMap::from([(0, 0)]))
            .unwrap();
        engine.play().unwrap();

        assert!(engine.file_channel_mapping("capture.asc").is_empty());
        assert_eq!(
            engine.next_batch(1).unwrap()[0].can_frame().unwrap().bus_id,
            0
        );
    }

    #[test]
    fn changing_mapping_remaps_a_buffered_playback_frame() {
        let mut engine = PlaylistEngine::new();
        engine.add_entry(make_entry("capture.asc", "2026-01-01T10:00:00", 0x100, 2));
        engine.set_speed(PlaybackSpeed::Max);
        engine
            .set_file_channel_mapping("capture.asc", HashMap::from([(0, 1)]))
            .unwrap();
        engine.play().unwrap();
        let now = Instant::now();

        assert_eq!(
            engine.next_batch_timed(1, now).unwrap()[0]
                .can_frame()
                .unwrap()
                .bus_id,
            1
        );

        engine
            .set_file_channel_mapping("capture.asc", HashMap::from([(0, 2)]))
            .unwrap();

        let batch = engine.next_batch_timed(1, now).unwrap();
        assert_eq!(batch[0].timestamp, 1.0);
        assert_eq!(batch[0].can_frame().unwrap().bus_id, 2);
    }

    #[test]
    fn looping_skips_empty_files_when_another_file_has_frames() {
        let mut engine = PlaylistEngine::new();
        engine.add_entry(make_empty_entry("empty.asc", "2026-01-01T10:00:00"));
        engine.add_entry(make_entry("frames.asc", "2026-01-01T11:00:00", 0x100, 0));
        engine.set_loop(true);
        engine.play().unwrap();

        let batch = engine.next_batch(3).unwrap();

        assert_eq!(
            batch
                .iter()
                .map(|frame| frame.can_frame().unwrap().can_id)
                .collect::<Vec<_>>(),
            [0x100, 0x100, 0x100]
        );
        assert_eq!(engine.state(), PlaybackState::Playing);
    }

    #[test]
    fn timed_looping_skips_empty_files_and_repeats_files_with_frames() {
        let mut engine = PlaylistEngine::new();
        engine.add_entry(make_empty_entry("empty.asc", "2026-01-01T10:00:00"));
        engine.add_entry(make_entry("frames.asc", "2026-01-01T11:00:00", 0x100, 0));
        engine.set_speed(PlaybackSpeed::Max);
        engine.set_loop(true);
        engine.play().unwrap();

        let now = Instant::now();
        let mut batch = Vec::new();
        for _ in 0..3 {
            batch.extend(engine.next_batch_timed(1, now).unwrap());
        }

        assert_eq!(
            batch
                .iter()
                .map(|frame| frame.can_frame().unwrap().can_id)
                .collect::<Vec<_>>(),
            [0x100, 0x100, 0x100]
        );
        assert_eq!(engine.state(), PlaybackState::Playing);
    }

    #[test]
    fn single_playback_mode_stops_after_current_file() {
        let mut engine = PlaylistEngine::new();
        engine.add_entry(make_entry("first.asc", "2026-01-01T10:00:00", 0x100, 1));
        engine.add_entry(make_entry("second.asc", "2026-01-01T11:00:00", 0x200, 1));
        engine.set_playback_mode(PlaybackMode::Single);
        engine.play().unwrap();

        let batch = engine.next_batch(10).unwrap();

        assert_eq!(
            batch
                .iter()
                .map(|frame| frame.can_frame().unwrap().can_id)
                .collect::<Vec<_>>(),
            [0x100, 0x101]
        );
        assert_eq!(engine.state(), PlaybackState::Stopped);
    }

    #[test]
    fn single_loop_scope_repeats_only_the_current_file() {
        let mut engine = PlaylistEngine::new();
        engine.add_entry(make_entry("first.asc", "2026-01-01T10:00:00", 0x100, 1));
        engine.add_entry(make_entry("second.asc", "2026-01-01T11:00:00", 0x200, 1));
        engine.set_loop(true);
        engine.set_loop_scope(LoopScope::Single);
        engine.play().unwrap();
        engine.seek_to(1.0).unwrap();

        let batch = engine.next_batch(4).unwrap();

        assert_eq!(
            batch
                .iter()
                .map(|frame| frame.can_frame().unwrap().can_id)
                .collect::<Vec<_>>(),
            [0x200, 0x201, 0x200, 0x201]
        );
        assert_eq!(engine.current_entry_index(), 1);
        assert_eq!(engine.state(), PlaybackState::Playing);
    }

    #[test]
    fn all_loop_scope_takes_precedence_over_single_playback_mode() {
        let mut engine = PlaylistEngine::new();
        engine.add_entry(make_entry("first.asc", "2026-01-01T10:00:00", 0x100, 1));
        engine.add_entry(make_entry("second.asc", "2026-01-01T11:00:00", 0x200, 1));
        engine.set_playback_mode(PlaybackMode::Single);
        engine.set_loop(true);
        engine.set_loop_scope(LoopScope::All);
        engine.play().unwrap();

        let batch = engine.next_batch(5).unwrap();

        assert_eq!(
            batch
                .iter()
                .map(|frame| frame.can_frame().unwrap().can_id)
                .collect::<Vec<_>>(),
            [0x100, 0x101, 0x200, 0x201, 0x100]
        );
        assert_eq!(engine.state(), PlaybackState::Playing);
    }

    #[test]
    fn seek_to_second_file() {
        let stream_a = MockStream::new(
            vec![make_frame(0.0, 0x100), make_frame(1.0, 0x101)],
            "2026-01-01T10:00:00",
            Some(2.0),
        );
        let stream_b = MockStream::new(
            vec![make_frame(0.5, 0x200), make_frame(1.5, 0x201)],
            "2026-01-01T11:00:00",
            Some(2.0),
        );

        let mut engine = PlaylistEngine::new();
        engine.add_entry(PlaylistEntry {
            engine: PlaybackEngine::new(stream_a),
            file_name: "a.asc".into(),
            file_path: "a.asc".into(),
            enabled: true,
            global_start_offset: 0.0,
            global_end_offset: None,
            play_start_offset: 0.0,
            play_end_offset: None,
        });
        engine.add_entry(PlaylistEntry {
            engine: PlaybackEngine::new(stream_b),
            file_name: "b.asc".into(),
            file_path: "b.asc".into(),
            enabled: true,
            global_start_offset: 0.0,
            global_end_offset: None,
            play_start_offset: 0.0,
            play_end_offset: None,
        });

        // File A duration=2.0, File B starts at global 2.0
        // Seek to global 3.0 = File B local 1.0
        engine.play().unwrap();
        engine.seek_to(3.0).unwrap();

        let batch = engine.next_batch(1).unwrap();
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0].can_frame().unwrap().can_id, 0x201); // frame at local 1.5
        assert!(batch[0].timestamp >= 3.0);
    }

    #[test]
    fn empty_playlist_returns_no_frames() {
        let mut engine: PlaylistEngine<MockStream> = PlaylistEngine::new();
        engine.play().unwrap();
        let batch = engine.next_batch(10).unwrap();
        assert!(batch.is_empty());
    }

    #[test]
    fn clear_stops_playback_and_resets_playlist_state() {
        let stream = MockStream::new(
            vec![make_frame(0.0, 0x100), make_frame(1.0, 0x101)],
            "2026-01-01T10:00:00",
            Some(1.0),
        );
        let mut engine = PlaylistEngine::new();
        engine.add_entry(PlaylistEntry {
            engine: PlaybackEngine::new(stream),
            file_name: "a.asc".into(),
            file_path: "a.asc".into(),
            enabled: true,
            global_start_offset: 0.0,
            global_end_offset: None,
            play_start_offset: 0.0,
            play_end_offset: None,
        });
        engine.set_speed(PlaybackSpeed::Max);
        engine.set_loop(true);
        engine.play().unwrap();
        let start = Instant::now();
        engine.next_batch_timed(1, start).unwrap();
        assert!(engine.next_pending_frame().is_some());

        engine.clear();

        assert!(engine.entries().is_empty());
        assert_eq!(engine.state(), PlaybackState::Stopped);
        assert_eq!(engine.current_entry_index(), 0);
        assert_eq!(engine.global_time(), None);
        assert_eq!(engine.global_frame_count(), 0);
        assert!(engine.pending_frame.is_none());
        assert!(engine.prefetched_frames.is_empty());
        assert!(engine.last_rate_sample.is_none());
        assert_eq!(engine.speed(), PlaybackSpeed::Max);
        assert!(engine.loop_enabled());
    }
}
