use std::collections::VecDeque;

use canscope_app_core::{
    FrameDirection, FrameFilter, FrameTimeFormat, FrameType, format_frame_time,
    matches_frame_filter,
};
use egui::Ui;

use crate::data::session_runtime::FrameLog;

const ROW_HEIGHT: f32 = 24.0;

#[derive(Default)]
pub struct FrameTableState {
    pub filter: FrameFilter,
    pub time_format: FrameTimeFormat,
    cached_filter: Option<FrameFilter>,
    matching_sequences: VecDeque<u64>,
    scanned_until: u64,
}

impl FrameTableState {
    fn refresh(&mut self, log: &FrameLog) {
        let first = log.first_sequence();
        let next = log.next_sequence();
        if self.cached_filter.as_ref() != Some(&self.filter) {
            self.matching_sequences.clear();
            self.scanned_until = first;
            self.cached_filter = Some(self.filter.clone());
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
                && matches_frame_filter(&row.frame, row.message_name.as_deref(), &self.filter)
            {
                self.matching_sequences.push_back(sequence);
            }
        }
        self.scanned_until = next;
    }
}

pub fn render(
    ui: &mut Ui,
    state: &mut FrameTableState,
    log: &FrameLog,
    time_origin: f64,
    start_time: Option<&str>,
) {
    state.refresh(log);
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
        ui.label(format!(
            "{} / {}",
            state.matching_sequences.len(),
            log.len()
        ));
    });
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
    let sequences = &state.matching_sequences;
    let time_format = state.time_format;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show_rows(ui, ROW_HEIGHT, sequences.len(), |ui, row_range| {
            for index in row_range {
                let sequence = sequences[index];
                let Some(row) = log.row(sequence) else {
                    continue;
                };
                let previous_timestamp = sequence
                    .checked_sub(1)
                    .and_then(|previous| log.row(previous))
                    .map(|previous| previous.frame.timestamp);
                let timestamp = format_frame_time(
                    row.frame.timestamp,
                    previous_timestamp,
                    time_origin,
                    time_format,
                    start_time,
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
        }
    }
}
