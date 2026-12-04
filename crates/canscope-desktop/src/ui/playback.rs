use std::collections::BTreeSet;

use canscope_app_core::{
    AppState, Command, Event, LoopScope, PlaybackCommand, PlaybackMode, PlaybackSnapshot,
    PlaybackStatus, PlaylistEntrySnapshot, SourceChannelMapping,
};
use egui::{Pos2, Rect, Sense, Ui, Vec2, pos2};

#[derive(Default)]
pub struct PlaybackPanelState {
    selected_entries: BTreeSet<usize>,
    seek_preview: Option<f64>,
    range_drag: Option<(usize, RangeHandle)>,
    range_preview: Option<(usize, f64, f64)>,
    dragging_entry: Option<usize>,
    drag_target: Option<usize>,
}

#[derive(Clone, Copy, PartialEq)]
enum RangeHandle {
    Start,
    End,
}

const RANGE_HANDLE_RADIUS: f32 = 6.0;

fn range_handle_x(rect: Rect, duration: f64, offset: f64) -> f32 {
    let left = rect.left() + RANGE_HANDLE_RADIUS;
    let right = rect.right() - RANGE_HANDLE_RADIUS;
    left + (right - left) * (offset / duration) as f32
}

fn move_range_handle(
    handle: RangeHandle,
    pointer_x: f32,
    rect: Rect,
    duration: f64,
    start: f64,
    end: f64,
) -> (f64, f64) {
    let left = rect.left() + RANGE_HANDLE_RADIUS;
    let right = rect.right() - RANGE_HANDLE_RADIUS;
    let offset = (f64::from((pointer_x - left) / (right - left)) * duration).clamp(0.0, duration);
    let min_span = 0.1_f64.min(duration);
    match handle {
        RangeHandle::Start => (offset.min((end - min_span).max(0.0)), end),
        RangeHandle::End => (start, offset.max((start + min_span).min(duration))),
    }
}

fn playlist_reorder_destination(from: usize, pointer: Pos2, rows: &[Rect]) -> Option<usize> {
    let (to, row) = rows
        .iter()
        .enumerate()
        .find(|(_, rect)| rect.contains(pointer))?;
    let insertion = to + usize::from(pointer.y >= row.center().y);
    let destination = if insertion > from {
        insertion - 1
    } else {
        insertion
    };
    (destination < rows.len() && destination != from).then_some(destination)
}

fn file_range_timeline(
    ui: &mut Ui,
    index: usize,
    duration: f64,
    start: f64,
    end: f64,
    played_until: Option<f64>,
    enabled: bool,
    panel_state: &mut PlaybackPanelState,
) -> Option<(f64, f64)> {
    let original = (start, end);
    let mut values = panel_state
        .range_preview
        .filter(|(active_index, _, _)| *active_index == index)
        .map_or(original, |(_, start, end)| (start, end));
    let mut committed = None;

    ui.horizontal(|ui| {
        ui.label("播放区间");
        ui.label(format!("{:.3}s", values.0));
        let width = (ui.available_width() - 62.0).clamp(80.0, 300.0);
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(width, 24.0), Sense::click_and_drag());

        if response.drag_started()
            && let Some(pointer) = response.interact_pointer_pos()
        {
            let start_x = range_handle_x(rect, duration, values.0);
            let end_x = range_handle_x(rect, duration, values.1);
            let handle = if (pointer.x - start_x).abs() <= (pointer.x - end_x).abs() {
                RangeHandle::Start
            } else {
                RangeHandle::End
            };
            panel_state.range_drag = Some((index, handle));
        }

        if (response.dragged() || response.drag_stopped())
            && let Some((active_index, handle)) = panel_state.range_drag
            && active_index == index
            && let Some(pointer) = response.interact_pointer_pos()
        {
            values = move_range_handle(handle, pointer.x, rect, duration, values.0, values.1);
            panel_state.range_preview = Some((index, values.0, values.1));
        }

        let visuals = ui.visuals();
        let painter = ui.painter();
        let center = rect.center();
        let left = rect.left() + RANGE_HANDLE_RADIUS;
        let right = rect.right() - RANGE_HANDLE_RADIUS;
        let start_x = range_handle_x(rect, duration, values.0);
        let end_x = range_handle_x(rect, duration, values.1);
        let track_rect =
            Rect::from_min_max(pos2(left, center.y - 3.0), pos2(right, center.y + 3.0));
        painter.rect_filled(track_rect, 3.0, visuals.widgets.inactive.bg_fill);
        painter.rect_filled(
            Rect::from_min_max(pos2(start_x, center.y - 3.0), pos2(end_x, center.y + 3.0)),
            3.0,
            visuals.selection.bg_fill,
        );
        if let Some(played_until) = played_until {
            let played_x = range_handle_x(rect, duration, played_until.clamp(values.0, values.1));
            if played_x > start_x {
                painter.rect_filled(
                    Rect::from_min_max(
                        pos2(start_x, center.y - 3.0),
                        pos2(played_x, center.y + 3.0),
                    ),
                    3.0,
                    visuals.widgets.active.bg_fill,
                );
            }
        }
        painter.circle_filled(
            pos2(start_x, center.y),
            RANGE_HANDLE_RADIUS,
            visuals.selection.bg_fill,
        );
        painter.circle_filled(
            pos2(end_x, center.y),
            RANGE_HANDLE_RADIUS,
            visuals.selection.stroke.color,
        );
        if response.hovered() || response.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }

        if response.drag_stopped()
            && panel_state
                .range_drag
                .is_some_and(|(active_index, _)| active_index == index)
        {
            panel_state.range_drag = None;
            panel_state.range_preview = None;
            if values != original {
                committed = Some(values);
            }
        }

        ui.label(format!("{:.3}s", values.1));
    });

    if !enabled
        && panel_state
            .range_drag
            .is_some_and(|(active_index, _)| active_index == index)
    {
        panel_state.range_drag = None;
        panel_state.range_preview = None;
    }
    committed
}

fn seek_submission_time(
    panel_state: &mut PlaybackPanelState,
    changed: bool,
    dragged: bool,
    drag_stopped: bool,
    clicked: bool,
    seek_time: f64,
) -> Option<f64> {
    if dragged {
        panel_state.seek_preview = Some(seek_time);
    }

    if drag_stopped || (clicked && changed) {
        panel_state.seek_preview = None;
        Some(seek_time)
    } else {
        None
    }
}

pub fn render(
    root: &mut Ui,
    state: &mut AppState,
    panel_state: &mut PlaybackPanelState,
    playback: &PlaybackSnapshot,
    playback_mode: PlaybackMode,
    loop_scope: LoopScope,
    playlist_entries: &[PlaylistEntrySnapshot],
) -> Vec<Event> {
    let mut events = Vec::new();
    let playlist_mutable = playback.state == PlaybackStatus::Stopped;
    root.horizontal_wrapped(|ui| {
        let has_source = state.session.load == canscope_app_core::LoadState::Ready
            && playlist_entries.iter().any(|entry| entry.enabled);
        if ui
            .add_enabled(playlist_mutable, egui::Button::new("添加文件"))
            .clicked()
        {
            events.push(Event::PlaybackCommandRequested(
                PlaybackCommand::OpenFileDialog,
            ));
        }
        if ui
            .add_enabled(playlist_mutable, egui::Button::new("添加文件夹"))
            .clicked()
        {
            events.push(Event::PlaybackCommandRequested(
                PlaybackCommand::OpenFolderDialog,
            ));
        }
        if ui
            .add_enabled(has_source, egui::Button::new("播放"))
            .clicked()
        {
            events.push(state.apply(Command::Playback(PlaybackCommand::Play)));
        }
        if ui
            .add_enabled(
                playback.state == PlaybackStatus::Playing,
                egui::Button::new("暂停"),
            )
            .clicked()
        {
            events.push(state.apply(Command::Playback(PlaybackCommand::Pause)));
        }
        if ui
            .add_enabled(
                playback.state != PlaybackStatus::Stopped,
                egui::Button::new("停止"),
            )
            .clicked()
        {
            events.push(state.apply(Command::Playback(PlaybackCommand::Stop)));
        }
        if ui
            .add_enabled(
                playback.state != PlaybackStatus::Playing,
                egui::Button::new("上一步"),
            )
            .clicked()
        {
            events.push(state.apply(Command::Playback(PlaybackCommand::StepBack)));
        }
        if ui
            .add_enabled(
                playback.state != PlaybackStatus::Playing,
                egui::Button::new("下一步"),
            )
            .clicked()
        {
            events.push(state.apply(Command::Playback(PlaybackCommand::StepForward)));
        }
        let mut loop_enabled = playback.loop_enabled;
        if ui.checkbox(&mut loop_enabled, "循环").changed() {
            events.push(state.apply(Command::Playback(PlaybackCommand::SetLoop(loop_enabled))));
        }
        let mut speed = playback.speed;
        egui::ComboBox::from_label("倍速")
            .selected_text(format!("{speed:.2} 倍"))
            .show_ui(ui, |ui| {
                for option in [0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 4.0, 8.0, 16.0, 32.0] {
                    ui.selectable_value(&mut speed, option, format!("{option:.2} 倍"));
                }
            });
        if speed != playback.speed {
            events.push(state.apply(Command::Playback(PlaybackCommand::SetSpeed(speed))));
        }
        let mut mode = playback_mode;
        egui::ComboBox::from_label("模式")
            .selected_text(playback_mode_label(mode))
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut mode,
                    PlaybackMode::Continuous,
                    playback_mode_label(PlaybackMode::Continuous),
                );
                ui.selectable_value(
                    &mut mode,
                    PlaybackMode::Single,
                    playback_mode_label(PlaybackMode::Single),
                );
            });
        if mode != playback_mode {
            events.push(state.apply(Command::Playback(PlaybackCommand::SetPlaybackMode(mode))));
        }
        let mut selected_loop_scope = loop_scope;
        egui::ComboBox::from_label("循环范围")
            .selected_text(loop_scope_label(selected_loop_scope))
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut selected_loop_scope,
                    LoopScope::All,
                    loop_scope_label(LoopScope::All),
                );
                ui.selectable_value(
                    &mut selected_loop_scope,
                    LoopScope::Single,
                    loop_scope_label(LoopScope::Single),
                );
            });
        if selected_loop_scope != loop_scope {
            events.push(state.apply(Command::Playback(PlaybackCommand::SetLoopScope(
                selected_loop_scope,
            ))));
        }
    });
    root.separator();
    egui::CollapsingHeader::new(format!("播放列表 ({})", playlist_entries.len()))
        .default_open(true)
        .show(root, |ui| {
            ui.horizontal(|ui| {
                ui.label(format!(
                    "已启用 {}/{} · 已选 {}",
                    playlist_entries
                        .iter()
                        .filter(|entry| entry.enabled)
                        .count(),
                    playlist_entries.len(),
                    panel_state.selected_entries.len()
                ));
                if ui
                    .add_enabled(
                        playlist_mutable && !panel_state.selected_entries.is_empty(),
                        egui::Button::new("移除所选"),
                    )
                    .clicked()
                {
                    events.push(state.apply(Command::Playback(
                        PlaybackCommand::RemovePlaylistEntries(
                            panel_state.selected_entries.iter().copied().collect(),
                        ),
                    )));
                    panel_state.selected_entries.clear();
                }
            });
            if playlist_entries.is_empty() {
                ui.label("没有已加载的文件");
            }
            let mut row_rects = Vec::with_capacity(playlist_entries.len());
            for (index, entry) in playlist_entries.iter().enumerate() {
                let entry_row = ui.group(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        let drag_handle = ui
                            .add_enabled(
                                playlist_mutable,
                                egui::Button::new(format!("排序 {}", index + 1))
                                    .sense(Sense::drag())
                                    .small(),
                            )
                            .on_hover_text("拖动以调整播放顺序");
                        if drag_handle.drag_started() {
                            panel_state.dragging_entry = Some(index);
                        }
                        let mut selected = panel_state.selected_entries.contains(&index);
                        if ui
                            .checkbox(&mut selected, format!("选择第 {} 项", index + 1))
                            .changed()
                        {
                            if selected {
                                panel_state.selected_entries.insert(index);
                            } else {
                                panel_state.selected_entries.remove(&index);
                            }
                        }
                        let mut enabled = entry.enabled;
                        if ui
                            .add_enabled(
                                playback.state == PlaybackStatus::Stopped,
                                egui::Checkbox::new(&mut enabled, "启用"),
                            )
                            .changed()
                        {
                            events.push(state.apply(Command::Playback(
                                PlaybackCommand::SetPlaylistEntryEnabled { index, enabled },
                            )));
                        }
                        if entry.current {
                            ui.strong(&entry.file_name);
                        } else {
                            ui.label(&entry.file_name);
                        }
                        ui.label(format!(
                            "{} 帧 · {}",
                            entry
                                .total_frames
                                .map_or_else(|| "未知".to_string(), |frames| frames.to_string()),
                            entry.duration.map_or_else(
                                || "时长未知".to_string(),
                                |duration| format!("{duration:.3}s")
                            )
                        ));
                        if ui
                            .add_enabled(playlist_mutable, egui::Button::new("移除"))
                            .clicked()
                        {
                            events.push(state.apply(Command::Playback(
                                PlaybackCommand::RemovePlaylistEntries(vec![index]),
                            )));
                            panel_state.selected_entries.clear();
                        }
                    });
                    if let Some(duration) = entry
                        .duration
                        .filter(|duration| duration.is_finite() && *duration > 0.0)
                    {
                        let start = entry.play_start_offset;
                        let end = entry.play_end_offset.unwrap_or(duration);
                        let played_until = if entry.current {
                            playback.current_time.map(|current_time| {
                                current_time - entry.global_start_offset + entry.play_start_offset
                            })
                        } else {
                            None
                        };
                        if let Some((start, end)) = ui
                            .add_enabled_ui(playlist_mutable, |ui| {
                                file_range_timeline(
                                    ui,
                                    index,
                                    duration,
                                    start,
                                    end,
                                    played_until,
                                    playlist_mutable,
                                    panel_state,
                                )
                            })
                            .inner
                        {
                            events.push(state.apply(Command::Playback(
                                PlaybackCommand::SetPlaylistEntryOffsets {
                                    index,
                                    start,
                                    end: Some(end),
                                },
                            )));
                        }
                    }
                    egui::CollapsingHeader::new("通道映射")
                        .default_open(false)
                        .show(ui, |ui| {
                            for source_bus in 0..entry.bus_count {
                                let mut logical_bus = entry
                                    .channel_mappings
                                    .iter()
                                    .find(|mapping| mapping.source_bus_id == source_bus)
                                    .map_or(source_bus, |mapping| mapping.logical_bus_id);
                                let mut mapping_changed = false;
                                ui.add_enabled_ui(playlist_mutable, |ui| {
                                    egui::ComboBox::from_id_salt((
                                        "playlist-channel-mapping",
                                        index,
                                        source_bus,
                                    ))
                                    .selected_text(format!(
                                        "源 CAN {} → CAN {}",
                                        source_bus + 1,
                                        logical_bus + 1
                                    ))
                                    .show_ui(ui, |ui| {
                                        for target in 0..16 {
                                            mapping_changed |= ui
                                                .selectable_value(
                                                    &mut logical_bus,
                                                    target,
                                                    format!("CAN {}", target + 1),
                                                )
                                                .changed();
                                        }
                                    });
                                });
                                if mapping_changed {
                                    let mut mappings = entry.channel_mappings.clone();
                                    mappings.retain(|mapping| mapping.source_bus_id != source_bus);
                                    if logical_bus != source_bus {
                                        mappings.push(SourceChannelMapping {
                                            source_bus_id: source_bus,
                                            logical_bus_id: logical_bus,
                                        });
                                    }
                                    events.push(state.apply(Command::Playback(
                                        PlaybackCommand::SetFileChannelMapping {
                                            file_path: entry.file_path.clone(),
                                            mappings,
                                        },
                                    )));
                                }
                            }
                        });
                });
                row_rects.push(entry_row.response.rect);
            }
            if let Some(from) = panel_state.dragging_entry {
                if let Some(pointer) = ui.input(|input| input.pointer.hover_pos()) {
                    panel_state.drag_target =
                        playlist_reorder_destination(from, pointer, &row_rects);
                }
            }
            if ui.input(|input| input.pointer.any_released()) {
                let from = panel_state.dragging_entry.take();
                let to = panel_state.drag_target.take();
                if playlist_mutable && let (Some(from), Some(to)) = (from, to) {
                    events.push(state.apply(Command::Playback(
                        PlaybackCommand::ReorderPlaylistEntry { from, to },
                    )));
                    panel_state.selected_entries.clear();
                }
            }
            let enabled_entries: Vec<_> = playlist_entries
                .iter()
                .filter(|entry| entry.enabled)
                .collect();
            let total_duration = enabled_entries
                .iter()
                .map(|entry| entry.duration)
                .collect::<Option<Vec<_>>>()
                .map(|durations| durations.into_iter().sum::<f64>());
            let total_frames = enabled_entries
                .iter()
                .map(|entry| entry.total_frames)
                .collect::<Option<Vec<_>>>()
                .map(|frames| frames.into_iter().sum::<u64>());
            ui.label(format!(
                "启用列表合计：{} 帧 · {}",
                total_frames.map_or_else(|| "未知".to_string(), |frames| frames.to_string()),
                total_duration.map_or_else(
                    || "时长未知".to_string(),
                    |duration| { format!("{duration:.3}s") }
                )
            ));
        });
    root.separator();
    let position = playback
        .current_time
        .map_or_else(|| "未知".to_string(), |time| format!("{time:.3}s"));
    let duration = state
        .session
        .source_meta
        .total_duration
        .map_or_else(|| "未知".to_string(), |time| format!("{time:.3}s"));
    let frames = state
        .session
        .source_meta
        .total_frames
        .map_or_else(|| "未知".to_string(), |count| count.to_string());
    root.horizontal(|ui| {
        ui.label(format!("{:?}", playback.state));
        ui.separator();
        ui.label(format!("位置 {position} / {duration}"));
        ui.separator();
        ui.label(format!("帧数 {frames}"));
        ui.separator();
        ui.label(format!("已处理 {}", playback.frame_count));
        if let Some(progress) = playback.progress {
            ui.add(
                egui::ProgressBar::new(progress as f32)
                    .desired_width(120.0)
                    .show_percentage(),
            );
        }
    });
    if let Some(duration) = state.session.source_meta.total_duration
        && duration.is_finite()
        && duration > 0.0
    {
        let current_time = playback.current_time.unwrap_or(0.0).clamp(0.0, duration);
        let mut seek_time = panel_state.seek_preview.unwrap_or(current_time);
        let response = root.add(
            egui::Slider::new(&mut seek_time, 0.0..=duration)
                .text("时间")
                .show_value(true),
        );
        if let Some(timestamp) = seek_submission_time(
            panel_state,
            response.changed(),
            response.dragged(),
            response.drag_stopped(),
            response.clicked(),
            seek_time,
        ) {
            events.push(state.apply(Command::Playback(PlaybackCommand::Seek { timestamp })));
        }
    }
    events
}

fn playback_mode_label(mode: PlaybackMode) -> &'static str {
    match mode {
        PlaybackMode::Continuous => "连续",
        PlaybackMode::Single => "单文件",
    }
}

fn loop_scope_label(scope: LoopScope) -> &'static str {
    match scope {
        LoopScope::All => "全部文件",
        LoopScope::Single => "当前文件",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn range_handles_preserve_minimum_span_and_duration_bounds() {
        let rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 20.0));

        let (start, end) = move_range_handle(RangeHandle::Start, 200.0, rect, 10.0, 2.0, 8.0);
        assert_eq!((start, end), (7.9, 8.0));

        let (start, end) = move_range_handle(RangeHandle::End, -100.0, rect, 10.0, 2.0, 8.0);
        assert_eq!((start, end), (2.0, 2.1));
    }

    #[test]
    fn playlist_drop_position_maps_to_final_index() {
        let rows = [
            Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 40.0)),
            Rect::from_min_max(pos2(0.0, 40.0), pos2(100.0, 80.0)),
            Rect::from_min_max(pos2(0.0, 80.0), pos2(100.0, 120.0)),
        ];

        assert_eq!(
            playlist_reorder_destination(0, pos2(50.0, 81.0), &rows),
            Some(1)
        );
        assert_eq!(
            playlist_reorder_destination(0, pos2(50.0, 119.0), &rows),
            Some(2)
        );
        assert_eq!(
            playlist_reorder_destination(2, pos2(50.0, 19.0), &rows),
            Some(0)
        );
        assert_eq!(
            playlist_reorder_destination(0, pos2(50.0, 19.0), &rows),
            None
        );
        assert_eq!(
            playlist_reorder_destination(0, pos2(120.0, 20.0), &rows),
            None
        );
    }

    #[test]
    fn seeking_commits_once_when_drag_stops() {
        let mut panel_state = PlaybackPanelState::default();
        assert_eq!(
            seek_submission_time(&mut panel_state, true, true, false, false, 1.0),
            None
        );
        assert_eq!(panel_state.seek_preview, Some(1.0));
        assert_eq!(
            seek_submission_time(&mut panel_state, true, true, false, false, 2.0),
            None
        );
        assert_eq!(panel_state.seek_preview, Some(2.0));

        assert_eq!(
            seek_submission_time(&mut panel_state, false, false, true, false, 2.0),
            Some(2.0)
        );
        assert_eq!(panel_state.seek_preview, None);
        assert_eq!(
            seek_submission_time(&mut panel_state, false, false, false, false, 2.0),
            None
        );
    }

    #[test]
    fn playback_controls_emit_app_core_events() {
        let mut state = AppState::default();
        state.session.load = canscope_app_core::LoadState::Ready;
        let playlist = [PlaylistEntrySnapshot {
            file_name: "test.asc".into(),
            file_path: "test.asc".into(),
            enabled: true,
            current: true,
            start_time: None,
            duration: Some(1.0),
            total_frames: Some(1),
            bus_count: 1,
            global_start_offset: 0.0,
            play_start_offset: 0.0,
            play_end_offset: None,
            channel_mappings: Vec::new(),
        }];
        let mut events = Vec::new();
        let mut panel_state = PlaybackPanelState::default();
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            events.extend(render(
                ui,
                &mut state,
                &mut panel_state,
                &PlaybackSnapshot::default(),
                PlaybackMode::Continuous,
                LoopScope::All,
                &playlist,
            ));
        });

        harness.get_by_label("播放").click();
        harness.run();
        drop(harness);

        assert_eq!(
            events,
            vec![Event::PlaybackCommandRequested(PlaybackCommand::Play)]
        );
    }

    #[test]
    fn controls_are_disabled_without_a_loaded_source() {
        let mut state = AppState::default();
        let mut events = Vec::new();
        let mut panel_state = PlaybackPanelState::default();
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            events.extend(render(
                ui,
                &mut state,
                &mut panel_state,
                &PlaybackSnapshot::default(),
                PlaybackMode::Continuous,
                LoopScope::All,
                &[],
            ));
        });

        harness.get_by_label("播放").click();
        harness.run();
        drop(harness);
        assert!(events.is_empty());
    }

    #[test]
    fn selected_playlist_entries_can_be_removed_together() {
        let mut state = AppState::default();
        let playlist = (0..2)
            .map(|index| PlaylistEntrySnapshot {
                file_name: format!("test-{index}.asc"),
                file_path: format!("test-{index}.asc"),
                enabled: true,
                current: false,
                start_time: None,
                duration: Some(1.0),
                total_frames: Some(1),
                bus_count: 1,
                global_start_offset: 0.0,
                play_start_offset: 0.0,
                play_end_offset: None,
                channel_mappings: Vec::new(),
            })
            .collect::<Vec<_>>();
        let mut events = Vec::new();
        let mut panel_state = PlaybackPanelState::default();
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            events.extend(render(
                ui,
                &mut state,
                &mut panel_state,
                &PlaybackSnapshot::default(),
                PlaybackMode::Continuous,
                LoopScope::All,
                &playlist,
            ));
        });

        harness.get_by_label("选择第 1 项").click();
        harness.run();
        harness.get_by_label("选择第 2 项").click();
        harness.run();
        drop(harness);
        assert_eq!(panel_state.selected_entries, BTreeSet::from([0, 1]));

        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            events.extend(render(
                ui,
                &mut state,
                &mut panel_state,
                &PlaybackSnapshot::default(),
                PlaybackMode::Continuous,
                LoopScope::All,
                &playlist,
            ));
        });
        harness.get_by_label("移除所选").click();
        harness.run();
        drop(harness);

        assert!(panel_state.selected_entries.is_empty());
        assert_eq!(
            events,
            vec![Event::PlaybackCommandRequested(
                PlaybackCommand::RemovePlaylistEntries(vec![0, 1])
            )]
        );
    }

    #[test]
    fn dragging_playlist_entry_emits_reorder_command() {
        let mut state = AppState::default();
        let playlist = (0..3)
            .map(|index| PlaylistEntrySnapshot {
                file_name: format!("test-{index}.asc"),
                file_path: format!("test-{index}.asc"),
                enabled: true,
                current: false,
                start_time: None,
                duration: Some(1.0),
                total_frames: Some(1),
                bus_count: 1,
                global_start_offset: 0.0,
                play_start_offset: 0.0,
                play_end_offset: None,
                channel_mappings: Vec::new(),
            })
            .collect::<Vec<_>>();
        let mut events = Vec::new();
        let mut panel_state = PlaybackPanelState::default();
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            events.extend(render(
                ui,
                &mut state,
                &mut panel_state,
                &PlaybackSnapshot::default(),
                PlaybackMode::Continuous,
                LoopScope::All,
                &playlist,
            ));
        });
        let start = harness.get_by_label("排序 1").rect().center();
        let end = harness.get_by_label("排序 3").rect().center();

        harness.hover_at(start);
        harness.run();
        harness.drag_at(start);
        harness.run();
        harness.hover_at(end);
        harness.run();
        harness.drop_at(end);
        harness.run();
        drop(harness);

        assert_eq!(
            events,
            vec![Event::PlaybackCommandRequested(
                PlaybackCommand::ReorderPlaylistEntry { from: 0, to: 1 }
            )]
        );
    }
}
