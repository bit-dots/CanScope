use canscope_app_core::{
    AppState, ChannelBinding, Command, DbcCommand, DbcResource, Event, LoopScope, PlaybackCommand,
    PlaybackMode, PlaybackSnapshot, PlaybackStatus,
};
use egui::Ui;

pub fn render(
    root: &mut Ui,
    state: &mut AppState,
    playback: &PlaybackSnapshot,
    playback_mode: PlaybackMode,
    loop_scope: LoopScope,
    dbc_resources: &[DbcResource],
    channel_bindings: &[ChannelBinding],
) -> Vec<Event> {
    let mut events = Vec::new();
    root.horizontal_wrapped(|ui| {
        let has_source = state.session.load == canscope_app_core::LoadState::Ready;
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
        let mut seek_time = playback.current_time.unwrap_or(0.0).clamp(0.0, duration);
        if root
            .add(
                egui::Slider::new(&mut seek_time, 0.0..=duration)
                    .text("时间")
                    .show_value(true),
            )
            .changed()
        {
            events.push(state.apply(Command::Playback(PlaybackCommand::Seek {
                timestamp: seek_time,
            })));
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
    fn playback_controls_emit_app_core_events() {
        let mut state = AppState::default();
        state.session.load = canscope_app_core::LoadState::Ready;
        let mut events = Vec::new();
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            events.extend(render(
                ui,
                &mut state,
                &PlaybackSnapshot::default(),
                PlaybackMode::Continuous,
                LoopScope::All,
                &[],
                &[],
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
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            events = render(
                ui,
                &mut state,
                &PlaybackSnapshot::default(),
                PlaybackMode::Continuous,
                LoopScope::All,
                &[],
                &[],
            );
        });

        harness.get_by_label("播放").click();
        harness.run();
        drop(harness);
        assert!(events.is_empty());
    }
}
