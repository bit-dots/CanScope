use std::collections::BTreeSet;

use canscope_app_core::{
    AppState, ChannelBinding, Command, DbcCommand, DbcResource, Event, LoopScope, PlaybackCommand,
    PlaybackMode, PlaybackSnapshot, PlaybackStatus, PlaylistEntrySnapshot, SourceChannelMapping,
};
use egui::Ui;

#[derive(Default)]
pub struct PlaybackPanelState {
    selected_entries: BTreeSet<usize>,
    seek_preview: Option<f64>,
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
    dbc_resources: &[DbcResource],
    channel_bindings: &[ChannelBinding],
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
            .selected_text(format!("{speed:.2}×"))
            .show_ui(ui, |ui| {
                for option in [0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 4.0, 8.0, 16.0, 32.0] {
                    ui.selectable_value(&mut speed, option, format!("{option:.2}×"));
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
            for (index, entry) in playlist_entries.iter().enumerate() {
                ui.group(|ui| {
                    ui.horizontal_wrapped(|ui| {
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
                    if let Some(duration) = entry.duration.filter(|duration| *duration > 0.0) {
                        let mut start = entry.play_start_offset;
                        let mut end = entry.play_end_offset.unwrap_or(duration);
                        let mut changed = false;
                        ui.horizontal(|ui| {
                            ui.label("播放区间");
                            changed |= ui
                                .add_enabled(
                                    playlist_mutable,
                                    egui::DragValue::new(&mut start)
                                        .range(0.0..=duration)
                                        .speed(0.05)
                                        .suffix("s"),
                                )
                                .changed();
                            ui.label("至");
                            changed |= ui
                                .add_enabled(
                                    playlist_mutable,
                                    egui::DragValue::new(&mut end)
                                        .range(0.0..=duration)
                                        .speed(0.05)
                                        .suffix("s"),
                                )
                                .changed();
                        });
                        if changed {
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
        .map_or_else(|| "—".to_string(), |time| format!("{time:.3}s"));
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
    root.separator();
    egui::CollapsingHeader::new("通道 DBC 绑定")
        .default_open(false)
        .show(root, |ui| {
            if dbc_resources.is_empty() {
                ui.label("没有已加载的 DBC（可通过命令行传入 .dbc 文件）");
            }
            for bus_id in 0..16 {
                egui::CollapsingHeader::new(format!("CAN {}", bus_id + 1))
                    .default_open(false)
                    .show(ui, |ui| {
                        let binding = channel_bindings
                            .iter()
                            .find(|binding| binding.bus_id == bus_id);
                        let mut enabled = binding.is_none_or(|binding| binding.enabled);
                        let mut paths = binding
                            .map(|binding| binding.dbc_paths.clone())
                            .unwrap_or_default();
                        let mut changed = ui.checkbox(&mut enabled, "启用解码").changed();
                        for resource in dbc_resources {
                            let mut selected = paths.contains(&resource.path);
                            if ui.checkbox(&mut selected, &resource.name).changed() {
                                changed = true;
                                if selected {
                                    paths.push(resource.path.clone());
                                } else {
                                    paths.retain(|path| path != &resource.path);
                                }
                            }
                        }
                        if changed {
                            events.push(state.apply(Command::Dbc(
                                DbcCommand::SetChannelBindings {
                                    bus_id,
                                    enabled,
                                    paths,
                                },
                            )));
                        }
                    });
            }
        });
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
                &[],
                &[],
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
                &[],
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
            events = render(
                ui,
                &mut state,
                &mut panel_state,
                &PlaybackSnapshot::default(),
                PlaybackMode::Continuous,
                LoopScope::All,
                &[],
                &[],
                &playlist,
            );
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
                &[],
                &[],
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
}
