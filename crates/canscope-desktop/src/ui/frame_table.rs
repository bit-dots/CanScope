use std::collections::VecDeque;
use std::time::Duration;

use canscope_app_core::{
    FrameDirection, FrameFilter, FramePage, FrameTimeFormat, FrameType, format_frame_time,
    matches_frame_filter,
};
use egui::Ui;

use crate::data::session_runtime::{FrameLog, SessionRuntime};

const ROW_HEIGHT: f32 = 28.0;
const SOURCE_PAGE_SIZE: usize = 512;
const FILTER_DEBOUNCE_SECONDS: f64 = 0.2;

#[derive(Default)]
pub struct FrameTableState {
    pub filter: FrameFilter,
    pub time_format: FrameTimeFormat,
    pending_filter: FrameFilter,
    applied_filter: FrameFilter,
    filter_changed_at: f64,
    cached_filter: Option<FrameFilter>,
    matching_sequences: VecDeque<u64>,
    scanned_until: u64,
    source_filter: Option<FrameFilter>,
    source_revision: u64,
    source_page: Option<FramePage>,
    source_total: Option<u64>,
    requested_source_page: Option<u64>,
    source_error: Option<String>,
}

impl FrameTableState {
    fn update_debounced_filter(&mut self, now: f64) -> Option<f64> {
        if self.pending_filter != self.filter {
            self.pending_filter.clone_from(&self.filter);
            self.filter_changed_at = now;
        }

        if self.applied_filter == self.pending_filter {
            return None;
        }

        let remaining = FILTER_DEBOUNCE_SECONDS - (now - self.filter_changed_at);
        if remaining <= 0.0 {
            self.applied_filter.clone_from(&self.pending_filter);
            None
        } else {
            Some(remaining)
        }
    }

    fn refresh(&mut self, log: &FrameLog) {
        let first = log.first_sequence();
        let next = log.next_sequence();
        if self.cached_filter.as_ref() != Some(&self.applied_filter) {
            self.matching_sequences.clear();
            self.scanned_until = first;
            self.cached_filter = Some(self.applied_filter.clone());
        } else {
            while self
                .matching_sequences
                .front()
                .is_some_and(|sequence| *sequence < first)
            {
                self.matching_sequences.pop_front();
            }
            self.scanned_until = self.scanned_until.max(first);
        }

        for sequence in self.scanned_until..next {
            if let Some(row) = log.row(sequence)
                && matches_frame_filter(
                    &row.frame,
                    row.message_name.as_deref(),
                    &self.applied_filter,
                )
            {
                self.matching_sequences.push_back(sequence);
            }
        }
        self.scanned_until = next;
    }

    fn prepare_source_query(&mut self, revision: u64, filter: &FrameFilter) {
        if self.source_filter.as_ref() != Some(filter) || self.source_revision != revision {
            self.source_filter = Some(filter.clone());
            self.source_revision = revision;
            self.source_page = None;
            self.source_total = None;
            self.requested_source_page = Some(0);
            self.source_error = None;
        }
    }

    fn load_requested_source_page(&mut self, session: &SessionRuntime, filter: &FrameFilter) {
        let Some(offset) = self.requested_source_page.take() else {
            return;
        };
        if self
            .source_page
            .as_ref()
            .is_some_and(|page| page.offset == offset)
            || self.source_error.is_some()
        {
            return;
        }
        match session.query_frame_page(filter, offset, SOURCE_PAGE_SIZE) {
            Ok(page) => {
                self.source_total.get_or_insert(page.total);
                self.source_page = Some(page);
            }
            Err(error) => {
                tracing::error!(error = %error, "frame source query failed");
                self.source_error = Some(error.to_string());
            }
        }
    }

    fn request_source_page(&mut self, offset: u64) {
        if self
            .source_page
            .as_ref()
            .is_none_or(|page| page.offset != offset)
            && self.requested_source_page != Some(offset)
            && self.source_error.is_none()
        {
            self.requested_source_page = Some(offset);
        }
    }
}

pub fn render(
    ui: &mut Ui,
    state: &mut FrameTableState,
    log: &FrameLog,
    session: &SessionRuntime,
    revision: u64,
    start_time: Option<&str>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label("筛选");
        ui.add(
            egui::TextEdit::singleline(&mut state.filter.can_id)
                .hint_text("CAN ID")
                .desired_width(90.0),
        );
        egui::ComboBox::from_id_salt("frame-channel-filter")
            .selected_text(state.filter.channel.map_or_else(
                || "所有通道".to_string(),
                |channel| format!("CAN {}", channel + 1),
            ))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut state.filter.channel, None, "所有通道");
                for channel in 0..16 {
                    ui.selectable_value(
                        &mut state.filter.channel,
                        Some(channel),
                        format!("CAN {}", channel + 1),
                    );
                }
            });
        ui.add(
            egui::TextEdit::singleline(&mut state.filter.name)
                .hint_text("报文名")
                .desired_width(100.0),
        );
        ui.add(
            egui::TextEdit::singleline(&mut state.filter.data_hex)
                .hint_text("数据字节")
                .desired_width(90.0),
        );
        let mut filter_dlc = state.filter.dlc.is_some();
        if ui.checkbox(&mut filter_dlc, "DLC").changed() {
            state.filter.dlc = filter_dlc.then_some(0);
        }
        if let Some(dlc) = &mut state.filter.dlc {
            ui.add(egui::DragValue::new(dlc).range(0..=64));
        }
        let mut filter_time_start = state.filter.time_start.is_some();
        if ui.checkbox(&mut filter_time_start, "从").changed() {
            state.filter.time_start = filter_time_start.then_some(0.0);
        }
        if let Some(time_start) = &mut state.filter.time_start {
            ui.add(egui::DragValue::new(time_start).speed(0.1).suffix("s"));
        }
        let mut filter_time_end = state.filter.time_end.is_some();
        if ui.checkbox(&mut filter_time_end, "到").changed() {
            state.filter.time_end = filter_time_end.then_some(0.0);
        }
        if let Some(time_end) = &mut state.filter.time_end {
            ui.add(egui::DragValue::new(time_end).speed(0.1).suffix("s"));
        }
        egui::ComboBox::from_id_salt("frame-type-filter")
            .selected_text(frame_type_label(state.filter.frame_type))
            .show_ui(ui, |ui| {
                for frame_type in [
                    FrameType::Any,
                    FrameType::Can,
                    FrameType::CanFd,
                    FrameType::Error,
                ] {
                    ui.selectable_value(
                        &mut state.filter.frame_type,
                        frame_type,
                        frame_type_label(frame_type),
                    );
                }
            });
        egui::ComboBox::from_id_salt("frame-direction-filter")
            .selected_text(direction_label(state.filter.direction))
            .show_ui(ui, |ui| {
                for direction in [FrameDirection::Any, FrameDirection::Rx, FrameDirection::Tx] {
                    ui.selectable_value(
                        &mut state.filter.direction,
                        direction,
                        direction_label(direction),
                    );
                }
            });
        if ui.small_button("清除").clicked() {
            state.filter = FrameFilter::default();
        }
        egui::ComboBox::from_id_salt("frame-time-format")
            .selected_text(time_format_label(state.time_format))
            .show_ui(ui, |ui| {
                for format in [
                    FrameTimeFormat::Absolute,
                    FrameTimeFormat::RelativeToStart,
                    FrameTimeFormat::RelativeToPrev,
                ] {
                    ui.selectable_value(&mut state.time_format, format, time_format_label(format));
                }
            });
    });
    if let Some(remaining) = state.update_debounced_filter(ui.input(|input| input.time)) {
        ui.ctx()
            .request_repaint_after(Duration::from_secs_f64(remaining));
    }
    let active_filter = state.applied_filter.clone();
    let source_mode = active_filter != FrameFilter::default();
    if source_mode {
        state.prepare_source_query(revision, &active_filter);
        state.load_requested_source_page(session, &active_filter);
    } else {
        state.refresh(log);
    }
    let total = if source_mode {
        state.source_total.unwrap_or(0)
    } else {
        state.matching_sequences.len() as u64
    };
    ui.label(if source_mode {
        format!("{total} 条源查询结果")
    } else {
        format!("{} / {}", state.matching_sequences.len(), log.len())
    });
    if let Some(error) = &state.source_error {
        ui.colored_label(egui::Color32::RED, format!("源查询失败：{error}"));
    }
    ui.separator();
    ui.horizontal(|ui| {
        ui.strong("时间");
        ui.add_space(64.0);
        ui.strong("通道");
        ui.add_space(34.0);
        ui.strong("CAN ID");
        ui.add_space(24.0);
        ui.strong("名称");
        ui.add_space(100.0);
        ui.strong("方向");
        ui.add_space(24.0);
        ui.strong("DLC");
        ui.add_space(12.0);
        ui.strong("数据");
    });
    let time_format = state.time_format;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show_rows(ui, ROW_HEIGHT, total as usize, |ui, row_range| {
            for index in row_range {
                let (row, previous_timestamp) = if source_mode {
                    let page_offset = (index / SOURCE_PAGE_SIZE * SOURCE_PAGE_SIZE) as u64;
                    if state
                        .source_page
                        .as_ref()
                        .is_none_or(|page| page.offset != page_offset)
                    {
                        state.request_source_page(page_offset);
                        ui.ctx().request_repaint();
                        continue;
                    }
                    let Some(page) = state.source_page.as_ref() else {
                        continue;
                    };
                    let local_index = index as u64 - page.offset;
                    let Some(row) = page.rows.get(local_index as usize).cloned() else {
                        continue;
                    };
                    let previous_timestamp = if local_index > 0 {
                        page.rows
                            .get(local_index as usize - 1)
                            .map(|previous| previous.frame.timestamp)
                    } else {
                        page.previous_timestamp
                    };
                    (row, previous_timestamp)
                } else {
                    let sequence = state.matching_sequences[index];
                    let Some(row) = log.row(sequence).cloned() else {
                        continue;
                    };
                    let previous_timestamp = sequence
                        .checked_sub(1)
                        .and_then(|previous| log.row(previous))
                        .map(|previous| previous.frame.timestamp);
                    (row, previous_timestamp)
                };
                let timestamp = format_frame_time(
                    row.frame.timestamp,
                    previous_timestamp,
                    row.time_origin,
                    time_format,
                    row.start_time.as_deref().or(start_time),
                );
                ui.horizontal(|ui| {
                    ui.monospace(timestamp);
                    ui.add_space(12.0);
                    ui.label(format!("CAN {}", row.frame.bus_id + 1));
                    ui.add_space(12.0);
                    ui.monospace(format!(
                        "{:0width$X}",
                        row.frame.can_id,
                        width = if row.frame.is_extended { 8 } else { 3 }
                    ));
                    ui.add_space(12.0);
                    ui.label(row.message_name.as_deref().unwrap_or("—"));
                    ui.add_space(12.0);
                    ui.label(if row.frame.is_tx { "TX" } else { "RX" });
                    ui.add_space(12.0);
                    ui.label(row.frame.dlc.to_string());
                    ui.add_space(12.0);
                    ui.monospace(
                        row.frame
                            .payload()
                            .iter()
                            .map(|byte| format!("{byte:02X}"))
                            .collect::<Vec<_>>()
                            .join(" "),
                    );
                });
            }
        });
}

fn frame_type_label(frame_type: FrameType) -> &'static str {
    match frame_type {
        FrameType::Any => "所有类型",
        FrameType::Can => "CAN",
        FrameType::CanFd => "CAN FD",
        FrameType::Error => "错误帧",
    }
}

fn direction_label(direction: FrameDirection) -> &'static str {
    match direction {
        FrameDirection::Any => "任意方向",
        FrameDirection::Rx => "RX",
        FrameDirection::Tx => "TX",
    }
}

fn time_format_label(format: FrameTimeFormat) -> &'static str {
    match format {
        FrameTimeFormat::Absolute => "绝对时间",
        FrameTimeFormat::RelativeToStart => "相对起始",
        FrameTimeFormat::RelativeToPrev => "相邻间隔",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use canscope_app_core::FrameRow;
    use canscope_core::CanFrame;

    #[test]
    fn filter_cache_tracks_appended_and_evicted_log_rows() {
        let mut log = FrameLog::default();
        let mut state = FrameTableState::default();
        log.append_test_row(frame(0.0, 0x100));
        log.append_test_row(frame(1.0, 0x200));
        state.filter.can_id = "0x100".into();
        state.update_debounced_filter(0.0);
        state.update_debounced_filter(FILTER_DEBOUNCE_SECONDS + 0.01);

        state.refresh(&log);

        assert_eq!(
            state.matching_sequences.iter().copied().collect::<Vec<_>>(),
            vec![0]
        );

        log.clear_test_rows();
        log.append_test_row(frame(2.0, 0x100));
        state.refresh(&log);

        assert_eq!(
            state.matching_sequences.iter().copied().collect::<Vec<_>>(),
            vec![2]
        );
    }

    #[test]
    fn source_filter_is_applied_after_debounce_and_reschedules_on_change() {
        let mut state = FrameTableState::default();
        state.filter.can_id = "0x100".into();

        assert_eq!(state.update_debounced_filter(1.0), Some(0.2));
        assert_eq!(state.applied_filter, FrameFilter::default());
        let remaining = state.update_debounced_filter(1.1).unwrap();
        assert!((remaining - 0.1).abs() < 1e-9);
        assert!(state.update_debounced_filter(1.21).is_none());
        assert_eq!(state.applied_filter.can_id, "0x100");

        state.filter.can_id = "0x200".into();
        assert_eq!(state.update_debounced_filter(2.0), Some(0.2));
        assert_eq!(state.applied_filter.can_id, "0x100");
        assert!(state.update_debounced_filter(2.21).is_none());
        assert_eq!(state.applied_filter.can_id, "0x200");
    }

    #[test]
    fn source_page_scroll_requests_are_deferred_and_keep_cached_total() {
        let filter = FrameFilter {
            can_id: "0x100".into(),
            ..FrameFilter::default()
        };
        let mut state = FrameTableState::default();
        state.prepare_source_query(7, &filter);
        assert_eq!(state.requested_source_page, Some(0));

        state.source_page = Some(FramePage {
            total: 1_000,
            offset: 0,
            previous_timestamp: None,
            rows: Vec::new(),
        });
        state.source_total = Some(1_000);
        state.requested_source_page = None;
        state.request_source_page(512);

        assert_eq!(state.requested_source_page, Some(512));
        assert_eq!(state.source_page.as_ref().unwrap().offset, 0);
        assert_eq!(state.source_total, Some(1_000));
    }

    fn frame(timestamp: f64, can_id: u32) -> FrameRow {
        FrameRow {
            frame: CanFrame {
                timestamp,
                bus_id: 0,
                can_id,
                is_extended: false,
                is_remote: false,
                is_fd: false,
                is_brs: false,
                is_error: false,
                is_tx: false,
                dlc: 0,
                data: [0; 64],
            },
            message_name: None,
            time_origin: 0.0,
            start_time: None,
        }
    }
}
