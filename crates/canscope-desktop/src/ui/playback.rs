use std::collections::BTreeSet;

use canscope_app_core::{
    AppState, Command, Event, FrameTimeFormat, LoopScope, PlaybackCommand, PlaybackMode,
    PlaybackSnapshot, PlaybackStatus, PlaylistEntrySnapshot, SourceChannelMapping,
    format_frame_time,
};
use egui::{Align, Align2, Context, Layout, Pos2, Rect, Sense, Stroke, Ui, Vec2, pos2};
use egui_lucide::Lucide;

#[derive(Default)]
pub struct PlaybackPanelState {
    selected_entries: BTreeSet<usize>,
    selection_anchor: Option<usize>,
    seek_preview: Option<f64>,
    range_drag: Option<(usize, RangeHandle)>,
    range_preview: Option<(usize, f64, f64)>,
    dragging_entry: Option<usize>,
    drag_target: Option<usize>,
    settings_open: bool,
    settings_draft: Option<(PlaybackMode, LoopScope)>,
    settings_category: PlaybackSettingsCategory,
    mapping_entry: Option<usize>,
    mapping_draft: Vec<SourceChannelMapping>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum PlaybackSettingsCategory {
    #[default]
    PlaybackMode,
    LoopScope,
}

#[derive(Clone, Copy, PartialEq)]
enum RangeHandle {
    Start,
    End,
}

const RANGE_HANDLE_RADIUS: f32 = 6.0;
const PLAYBACK_FOOTER_HEIGHT: f32 = 44.0;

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
    timestamp_origin: f64,
    start_time: Option<&str>,
    start: f64,
    end: f64,
    played_until: Option<f64>,
    enabled: bool,
    panel_state: &mut PlaybackPanelState,
) -> Option<(f64, f64)> {
    let palette = crate::theme::palette(ui.ctx());
    let original = (start, end);
    let mut values = panel_state
        .range_preview
        .filter(|(active_index, _, _)| *active_index == index)
        .map_or(original, |(_, start, end)| (start, end));
    let mut committed = None;
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), 14.0),
        Sense::click_and_drag(),
    );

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

    let center = rect.center();
    let left = rect.left() + RANGE_HANDLE_RADIUS;
    let right = rect.right() - RANGE_HANDLE_RADIUS;
    let start_x = range_handle_x(rect, duration, values.0);
    let end_x = range_handle_x(rect, duration, values.1);
    let track_rect = Rect::from_min_max(pos2(left, center.y - 3.0), pos2(right, center.y + 3.0));
    let painter = ui.painter();
    painter.rect_filled(track_rect, 3.0, palette.bg_tertiary);
    painter.rect_filled(
        Rect::from_min_max(pos2(start_x, center.y - 3.0), pos2(end_x, center.y + 3.0)),
        3.0,
        palette.accent.gamma_multiply(0.45),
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
                palette.success,
            );
        }
    }
    painter.circle_filled(pos2(start_x, center.y), RANGE_HANDLE_RADIUS, palette.accent);
    painter.circle_filled(pos2(end_x, center.y), RANGE_HANDLE_RADIUS, palette.accent);
    if response.hovered() || response.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    let _ = response.clone().on_hover_text("拖动两端以设置文件播放区间");

    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(format_timeline_time(values.0, timestamp_origin, start_time))
                .font(crate::theme::mono_font(10.0, 400))
                .color(palette.text_muted),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                egui::RichText::new(format_timeline_time(values.1, timestamp_origin, start_time))
                    .font(crate::theme::mono_font(10.0, 400))
                    .color(palette.text_muted),
            );
        });
    });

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
    panel_state
        .selected_entries
        .retain(|index| *index < playlist_entries.len());
    let has_source = playlist_entries.iter().any(|entry| entry.enabled);
    let ctx = root.ctx().clone();
    let panel_size = root.available_size();

    root.allocate_ui_with_layout(panel_size, Layout::top_down(Align::Min), |ui| {
        ui.set_min_size(panel_size);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let width = ui.available_width();
        let name_width = ((width - 180.0).max(180.0) * 0.38)
            .clamp(180.0, 360.0)
            .min((width - 180.0).max(120.0));
        let timeline_width = (width - 40.0 - name_width).max(0.0);

        render_toolbar(
            ui,
            state,
            panel_state,
            playback,
            playback_mode,
            loop_scope,
            playlist_entries,
            has_source,
            playlist_mutable,
            &mut events,
        );
        playback_separator(ui, width);
        if !playlist_entries.is_empty() {
            render_playlist_header(
                ui,
                playlist_entries,
                playlist_mutable,
                width,
                name_width,
                timeline_width,
                state,
                &mut events,
            );
            playback_separator(ui, width);
        }

        let list_height = (ui.available_height() - PLAYBACK_FOOTER_HEIGHT - 1.0).max(0.0);
        ui.allocate_ui_with_layout(
            Vec2::new(width, list_height),
            Layout::top_down(Align::Min),
            |list_area| {
                list_area.set_min_size(Vec2::new(width, list_height));
                if playlist_entries.is_empty() {
                    render_empty_playlist(list_area);
                    return;
                }

                egui::ScrollArea::vertical()
                    .id_salt("playback-playlist-scroll")
                    .auto_shrink([false, false])
                    .show(list_area, |list| {
                        let mut row_rects = Vec::with_capacity(playlist_entries.len());
                        for (index, entry) in playlist_entries.iter().enumerate() {
                            row_rects.push(render_playlist_row(
                                list,
                                state,
                                panel_state,
                                playback,
                                entry,
                                index,
                                playlist_mutable,
                                name_width,
                                timeline_width,
                                width,
                                playlist_entries.len(),
                                &mut events,
                            ));
                        }

                        if let Some(from) = panel_state.dragging_entry
                            && let Some(pointer) = list.input(|input| input.pointer.hover_pos())
                        {
                            panel_state.drag_target =
                                playlist_reorder_destination(from, pointer, &row_rects);
                        }
                        if list.input(|input| input.pointer.any_released()) {
                            let from = panel_state.dragging_entry.take();
                            let to = panel_state.drag_target.take();
                            if playlist_mutable && let (Some(from), Some(to)) = (from, to) {
                                events.push(state.apply(Command::Playback(
                                    PlaybackCommand::ReorderPlaylistEntry { from, to },
                                )));
                                panel_state.selected_entries.clear();
                                panel_state.selection_anchor = None;
                            }
                        }
                    });
            },
        );

        playback_separator(ui, width);
        render_footer(
            ui,
            panel_state,
            playback,
            playlist_total_duration(playlist_entries),
            playlist_entries,
            &mut events,
            state,
        );
    });

    render_settings_modal(&ctx, state, panel_state, &mut events);
    render_mapping_modal(
        &ctx,
        state,
        panel_state,
        playlist_entries,
        playlist_mutable,
        &mut events,
    );
    events
}

fn playback_separator(ui: &mut Ui, width: f32) {
    let palette = crate::theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(1.0, palette.border),
    );
}

fn render_toolbar(
    ui: &mut Ui,
    state: &mut AppState,
    panel_state: &mut PlaybackPanelState,
    playback: &PlaybackSnapshot,
    playback_mode: PlaybackMode,
    loop_scope: LoopScope,
    playlist_entries: &[PlaylistEntrySnapshot],
    has_source: bool,
    playlist_mutable: bool,
    events: &mut Vec<Event>,
) {
    let palette = crate::theme::palette(ui.ctx());
    let mut speed = playback.speed;
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), 40.0),
        Layout::left_to_right(Align::Center),
        |toolbar| {
            toolbar.spacing_mut().item_spacing.x = 6.0;
            toolbar.add_space(10.0);
            if toolbar_icon_button(
                toolbar,
                Lucide::StepBack,
                "上一帧",
                playback.state != PlaybackStatus::Playing && has_source,
                false,
                palette.text_secondary,
            )
            .clicked()
            {
                events.push(state.apply(Command::Playback(PlaybackCommand::StepBack)));
            }

            let playing = playback.state == PlaybackStatus::Playing;
            if toolbar_icon_button(
                toolbar,
                if playing { Lucide::Pause } else { Lucide::Play },
                if playing { "暂停" } else { "播放" },
                has_source,
                playing,
                if playing {
                    palette.accent
                } else {
                    palette.success
                },
            )
            .clicked()
            {
                let command = if playing {
                    PlaybackCommand::Pause
                } else {
                    PlaybackCommand::Play
                };
                events.push(state.apply(Command::Playback(command)));
            }

            if toolbar_icon_button(
                toolbar,
                Lucide::StepForward,
                "下一帧",
                playback.state != PlaybackStatus::Playing && has_source,
                false,
                palette.text_secondary,
            )
            .clicked()
            {
                events.push(state.apply(Command::Playback(PlaybackCommand::StepForward)));
            }

            if toolbar_icon_button(
                toolbar,
                Lucide::Square,
                "停止",
                playback.state != PlaybackStatus::Stopped,
                false,
                palette.text_secondary,
            )
            .clicked()
            {
                events.push(state.apply(Command::Playback(PlaybackCommand::Stop)));
            }

            speed_menu_button(toolbar, playback.speed, &mut speed);
            if speed != playback.speed {
                events.push(state.apply(Command::Playback(PlaybackCommand::SetSpeed(speed))));
            }

            if toolbar_icon_button(
                toolbar,
                Lucide::Repeat,
                if playback.loop_enabled {
                    "循环播放: 开"
                } else {
                    "循环播放: 关"
                },
                has_source,
                playback.loop_enabled,
                if playback.loop_enabled {
                    palette.accent
                } else {
                    palette.text_secondary
                },
            )
            .clicked()
            {
                events.push(state.apply(Command::Playback(PlaybackCommand::SetLoop(
                    !playback.loop_enabled,
                ))));
            }

            toolbar_separator(toolbar);
            if toolbar_icon_button(
                toolbar,
                Lucide::FilePlusCorner,
                "添加文件",
                playlist_mutable,
                false,
                palette.text_secondary,
            )
            .clicked()
            {
                events.push(Event::PlaybackCommandRequested(
                    PlaybackCommand::OpenFileDialog,
                ));
            }
            if toolbar_icon_button(
                toolbar,
                Lucide::FolderPlus,
                "添加文件夹",
                playlist_mutable,
                false,
                palette.text_secondary,
            )
            .clicked()
            {
                events.push(Event::PlaybackCommandRequested(
                    PlaybackCommand::OpenFolderDialog,
                ));
            }
            if toolbar_icon_button(
                toolbar,
                Lucide::FileXCorner,
                "移除选中文件",
                playlist_mutable && !panel_state.selected_entries.is_empty(),
                false,
                palette.text_secondary,
            )
            .clicked()
            {
                events.push(state.apply(Command::Playback(
                    PlaybackCommand::RemovePlaylistEntries(
                        panel_state.selected_entries.iter().copied().collect(),
                    ),
                )));
                panel_state.selected_entries.clear();
                panel_state.selection_anchor = None;
            }
            if toolbar_icon_button(
                toolbar,
                Lucide::Trash,
                "清空列表",
                playlist_mutable && !playlist_entries.is_empty(),
                false,
                palette.text_secondary,
            )
            .clicked()
            {
                events.push(state.apply(Command::Playback(
                    PlaybackCommand::RemovePlaylistEntries((0..playlist_entries.len()).collect()),
                )));
                panel_state.selected_entries.clear();
                panel_state.selection_anchor = None;
            }

            toolbar_separator(toolbar);
            if toolbar_icon_button(
                toolbar,
                Lucide::Settings,
                "回放设置",
                true,
                false,
                palette.text_secondary,
            )
            .clicked()
            {
                panel_state.settings_open = true;
                panel_state.settings_draft = Some((playback_mode, loop_scope));
                panel_state.settings_category = PlaybackSettingsCategory::PlaybackMode;
            }
            toolbar.add_space(10.0);
        },
    );
}

fn toolbar_icon_button(
    ui: &mut Ui,
    icon: Lucide,
    tooltip: &str,
    enabled: bool,
    selected: bool,
    color: egui::Color32,
) -> egui::Response {
    let palette = crate::theme::palette(ui.ctx());
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        widgets.inactive.bg_fill = egui::Color32::TRANSPARENT;
        widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
        widgets.inactive.bg_stroke = Stroke::NONE;
        widgets.hovered.bg_fill = palette.bg_tertiary;
        widgets.hovered.weak_bg_fill = palette.bg_tertiary;
        widgets.hovered.bg_stroke = Stroke::new(1.0, palette.border);
        widgets.active.bg_fill = palette.bg_tertiary;
        widgets.active.weak_bg_fill = palette.bg_tertiary;
        widgets.active.bg_stroke = Stroke::new(1.0, palette.border);
        let response = ui.add_enabled(
            enabled,
            egui::Button::image(crate::ui::components::icon_with_color(icon, 14.0, color).image())
                .min_size(Vec2::new(28.0, 28.0))
                .corner_radius(4.0)
                .selected(selected)
                .frame_when_inactive(false),
        );
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tooltip));
        response
            .on_disabled_hover_text(tooltip)
            .on_hover_text(tooltip)
    })
    .inner
}

fn speed_menu_button(ui: &mut Ui, current_speed: f64, next_speed: &mut f64) {
    let palette = crate::theme::palette(ui.ctx());
    let button = egui::Button::image(
        crate::ui::components::icon_with_color(Lucide::Gauge, 14.0, palette.text_secondary).image(),
    )
    .right_text(crate::ui::components::icon(ui, Lucide::ChevronDown, 10.0).image())
    .min_size(Vec2::new(36.0, 28.0))
    .corner_radius(4.0)
    .frame_when_inactive(false);
    let (response, _) = egui::containers::menu::MenuButton::from_button(button).ui(ui, |menu| {
        for option in [0.1, 0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 4.0, 8.0, 16.0, 32.0] {
            menu.selectable_value(next_speed, option, format!("{option}x"));
        }
    });
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "播放速度"));
    response.on_hover_text(format!("播放速度: {current_speed}x"));
}

fn toolbar_separator(ui: &mut Ui) {
    let palette = crate::theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(Vec2::new(5.0, 20.0), Sense::hover());
    ui.painter().line_segment(
        [
            pos2(rect.center().x, rect.top()),
            pos2(rect.center().x, rect.bottom()),
        ],
        Stroke::new(1.0, palette.border),
    );
}

fn render_playlist_header(
    ui: &mut Ui,
    playlist_entries: &[PlaylistEntrySnapshot],
    playlist_mutable: bool,
    width: f32,
    name_width: f32,
    timeline_width: f32,
    state: &mut AppState,
    events: &mut Vec<Event>,
) {
    let palette = crate::theme::palette(ui.ctx());
    let mut all_enabled =
        !playlist_entries.is_empty() && playlist_entries.iter().all(|entry| entry.enabled);
    ui.allocate_ui_with_layout(
        Vec2::new(width, 30.0),
        Layout::left_to_right(Align::Center),
        |header| {
            header.spacing_mut().item_spacing.x = 0.0;
            header
                .painter()
                .rect_filled(header.max_rect(), 0.0, palette.bg_secondary);
            header.allocate_ui_with_layout(
                Vec2::new(40.0, 30.0),
                Layout::centered_and_justified(egui::Direction::LeftToRight),
                |cell| {
                    let response = cell
                        .add_enabled(playlist_mutable, egui::Checkbox::new(&mut all_enabled, ""));
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::CheckBox,
                            playlist_mutable,
                            all_enabled,
                            "全选或取消全选",
                        )
                    });
                    if response.changed() {
                        for (index, entry) in playlist_entries.iter().enumerate() {
                            if entry.enabled != all_enabled {
                                events.push(state.apply(Command::Playback(
                                    PlaybackCommand::SetPlaylistEntryEnabled {
                                        index,
                                        enabled: all_enabled,
                                    },
                                )));
                            }
                        }
                    }
                },
            );
            header.allocate_ui_with_layout(
                Vec2::new(name_width, 30.0),
                Layout::left_to_right(Align::Center),
                |cell| {
                    cell.add_space(10.0);
                    cell.label(
                        egui::RichText::new("文件名")
                            .font(crate::theme::sans_font(12.0, 600))
                            .color(palette.text_muted),
                    );
                },
            );
            header.allocate_ui_with_layout(
                Vec2::new(timeline_width, 30.0),
                Layout::centered_and_justified(egui::Direction::LeftToRight),
                |cell| {
                    cell.label(
                        egui::RichText::new("时间轴")
                            .font(crate::theme::sans_font(12.0, 600))
                            .color(palette.text_muted),
                    );
                },
            );
            for x in [
                header.max_rect().left() + 40.0,
                header.max_rect().left() + 40.0 + name_width,
            ] {
                header.painter().line_segment(
                    [
                        pos2(x, header.max_rect().top()),
                        pos2(x, header.max_rect().bottom()),
                    ],
                    Stroke::new(1.0, palette.border),
                );
            }
        },
    );
}

fn render_empty_playlist(ui: &mut Ui) {
    let palette = crate::theme::palette(ui.ctx());
    ui.centered_and_justified(|ui| {
        ui.vertical_centered(|ui| {
            ui.label(
                egui::RichText::new("暂无回放文件")
                    .font(crate::theme::sans_font(13.0, 400))
                    .color(palette.text_muted),
            );
            ui.horizontal(|line| {
                line.label(
                    egui::RichText::new("点击工具栏")
                        .font(crate::theme::sans_font(13.0, 400))
                        .color(palette.text_muted),
                );
                line.add(crate::ui::components::icon_with_color(
                    Lucide::FilePlusCorner,
                    12.0,
                    palette.text_muted,
                ));
                line.label(
                    egui::RichText::new("添加 CAN 日志文件")
                        .font(crate::theme::sans_font(13.0, 400))
                        .color(palette.text_muted),
                );
            });
            ui.label(
                egui::RichText::new("支持 ASC / CSV 格式")
                    .font(crate::theme::sans_font(13.0, 400))
                    .color(palette.text_muted),
            );
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn render_playlist_row(
    ui: &mut Ui,
    state: &mut AppState,
    panel_state: &mut PlaybackPanelState,
    playback: &PlaybackSnapshot,
    entry: &PlaylistEntrySnapshot,
    index: usize,
    playlist_mutable: bool,
    name_width: f32,
    timeline_width: f32,
    row_width: f32,
    total_entries: usize,
    events: &mut Vec<Event>,
) -> Rect {
    let palette = crate::theme::palette(ui.ctx());
    const ROW_HEIGHT: f32 = 56.0;
    let selected = panel_state.selected_entries.contains(&index);
    let playing = playback.state == PlaybackStatus::Playing && entry.current;
    let mut enabled = entry.enabled;
    let mut mapping_clicked = false;
    let mut row_click = false;
    let mut row_drag_started = false;
    let row = ui.allocate_ui_with_layout(
        Vec2::new(row_width, ROW_HEIGHT),
        Layout::left_to_right(Align::Center),
        |row| {
            row.spacing_mut().item_spacing.x = 0.0;
            let row_rect = row.max_rect();
            let row_fill = if playing {
                palette.success.gamma_multiply(0.10)
            } else if selected {
                row.visuals().selection.bg_fill.gamma_multiply(0.14)
            } else {
                egui::Color32::TRANSPARENT
            };
            row.painter().rect_filled(row_rect, 0.0, row_fill);
            row.painter().line_segment(
                [
                    pos2(row_rect.left(), row_rect.bottom()),
                    pos2(row_rect.right(), row_rect.bottom()),
                ],
                Stroke::new(1.0, palette.border.gamma_multiply(0.6)),
            );
            row.painter().line_segment(
                [
                    pos2(row_rect.left() + 40.0, row_rect.top()),
                    pos2(row_rect.left() + 40.0, row_rect.bottom()),
                ],
                Stroke::new(1.0, palette.border.gamma_multiply(0.3)),
            );
            row.painter().line_segment(
                [
                    pos2(row_rect.left() + 40.0 + name_width, row_rect.top()),
                    pos2(row_rect.left() + 40.0 + name_width, row_rect.bottom()),
                ],
                Stroke::new(1.0, palette.border.gamma_multiply(0.3)),
            );

            row.allocate_ui_with_layout(
                Vec2::new(40.0, ROW_HEIGHT),
                Layout::centered_and_justified(egui::Direction::LeftToRight),
                |cell| {
                    let response =
                        cell.add_enabled(playlist_mutable, egui::Checkbox::new(&mut enabled, ""));
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::CheckBox,
                            playlist_mutable,
                            enabled,
                            format!("启用 {}", entry.file_name),
                        )
                    });
                    if response.changed() {
                        events.push(state.apply(Command::Playback(
                            PlaybackCommand::SetPlaylistEntryEnabled { index, enabled },
                        )));
                    }
                },
            );

            row.allocate_ui_with_layout(
                Vec2::new(name_width, ROW_HEIGHT),
                Layout::top_down(Align::Min),
                |cell| {
                    cell.add_space(5.0);
                    cell.horizontal(|line| {
                        line.add_space(10.0);
                        let filename_color = if playing {
                            palette.success
                        } else {
                            palette.text_primary
                        };
                        let name_response = line.add_sized(
                            Vec2::new((name_width - 48.0).max(80.0), 20.0),
                            egui::Label::new(
                                egui::RichText::new(&entry.file_name)
                                    .font(crate::theme::sans_font(13.0, 500))
                                    .color(filename_color),
                            )
                            .truncate()
                            .sense(Sense::click_and_drag()),
                        );
                        row_click = name_response.clicked();
                        row_drag_started = name_response.drag_started();
                        let _ = name_response.on_hover_text(&entry.file_path);

                        mapping_clicked = toolbar_icon_button(
                            line,
                            Lucide::Network,
                            "配置来源通道到逻辑通道的映射",
                            playlist_mutable,
                            false,
                            palette.text_muted,
                        )
                        .clicked();
                    });
                    cell.add_space(1.0);
                    let duration = entry
                        .duration
                        .map_or_else(|| "--".to_string(), format_duration);
                    let frame_count = entry
                        .total_frames
                        .map_or_else(|| "--".to_string(), format_frame_count);
                    let start_time = entry.start_time.as_deref().unwrap_or("时间未知");
                    cell.label(
                        egui::RichText::new(format!(
                            "{duration} · {frame_count} 帧 · {start_time}"
                        ))
                        .font(crate::theme::sans_font(11.0, 400))
                        .color(palette.text_muted),
                    );
                },
            );

            row.allocate_ui_with_layout(
                Vec2::new(timeline_width, ROW_HEIGHT),
                Layout::top_down(Align::Min),
                |cell| {
                    cell.horizontal(|line| {
                        line.add_space(8.0);
                        line.allocate_ui_with_layout(
                            Vec2::new((timeline_width - 16.0).max(0.0), ROW_HEIGHT),
                            Layout::top_down(Align::Min),
                            |timeline| {
                                timeline.add_space(11.0);
                                if let Some(duration) = entry
                                    .duration
                                    .filter(|duration| duration.is_finite() && *duration > 0.0)
                                {
                                    let start = entry.play_start_offset;
                                    let end = entry.play_end_offset.unwrap_or(duration);
                                    let played_until = if entry.current {
                                        playback.current_time.map(|current_time| {
                                            current_time - entry.global_start_offset
                                                + entry.play_start_offset
                                        })
                                    } else {
                                        None
                                    };
                                    if let Some((start, end)) = timeline
                                        .add_enabled_ui(playlist_mutable, |timeline| {
                                            file_range_timeline(
                                                timeline,
                                                index,
                                                duration,
                                                entry.timestamp_origin,
                                                entry.start_time.as_deref(),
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
                            },
                        );
                    });
                },
            );
        },
    );

    if row_click {
        select_playlist_entry(
            panel_state,
            index,
            ui.input(|input| input.modifiers),
            total_entries,
        );
    }
    if row_drag_started && playlist_mutable {
        panel_state.dragging_entry = Some(index);
    }
    if mapping_clicked {
        panel_state.mapping_entry = Some(index);
        panel_state.mapping_draft = entry.channel_mappings.clone();
    }
    row.response.rect
}

fn select_playlist_entry(
    panel_state: &mut PlaybackPanelState,
    index: usize,
    modifiers: egui::Modifiers,
    total_entries: usize,
) {
    if modifiers.command || modifiers.ctrl {
        if !panel_state.selected_entries.insert(index) {
            panel_state.selected_entries.remove(&index);
        }
        panel_state.selection_anchor = Some(index);
    } else if modifiers.shift
        && let Some(anchor) = panel_state.selection_anchor
    {
        let start = anchor.min(index);
        let end = anchor.max(index).min(total_entries.saturating_sub(1));
        panel_state.selected_entries = (start..=end).collect();
    } else {
        panel_state.selection_anchor = Some(index);
        panel_state.selected_entries = BTreeSet::from([index]);
    }
}

fn format_duration(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return "--".into();
    }
    let total_seconds = seconds.floor() as u64;
    format!("{}:{:02}", total_seconds / 60, total_seconds % 60)
}

fn playlist_total_duration(entries: &[PlaylistEntrySnapshot]) -> Option<f64> {
    let enabled = entries
        .iter()
        .filter(|entry| entry.enabled)
        .collect::<Vec<_>>();
    if enabled.is_empty() {
        return None;
    }
    enabled
        .iter()
        .map(|entry| entry.duration)
        .collect::<Option<Vec<_>>>()
        .map(|durations| {
            enabled
                .iter()
                .zip(durations)
                .map(|(entry, duration)| {
                    (entry.play_end_offset.unwrap_or(duration) - entry.play_start_offset).max(0.0)
                })
                .sum()
        })
}

fn format_frame_count(count: u64) -> String {
    if count >= 1_000_000 {
        format!("{:.2}M", count as f64 / 1_000_000.0)
    } else if count >= 1_000 {
        format!("{:.1}K", count as f64 / 1_000.0)
    } else {
        count.to_string()
    }
}

fn format_time(seconds: f64) -> String {
    let total_millis = (seconds.max(0.0) * 1000.0).round() as u64;
    let hours = total_millis / 3_600_000;
    let minutes = (total_millis % 3_600_000) / 60_000;
    let seconds = (total_millis % 60_000) / 1000;
    let millis = total_millis % 1000;
    format!("{hours:02}:{minutes:02}:{seconds:02}.{millis:03}")
}

fn format_timeline_time(
    offset_seconds: f64,
    timestamp_origin: f64,
    start_time: Option<&str>,
) -> String {
    format_frame_time(
        offset_seconds,
        None,
        timestamp_origin,
        FrameTimeFormat::Absolute,
        start_time,
    )
}

fn render_footer(
    ui: &mut Ui,
    panel_state: &mut PlaybackPanelState,
    playback: &PlaybackSnapshot,
    duration: Option<f64>,
    playlist_entries: &[PlaylistEntrySnapshot],
    events: &mut Vec<Event>,
    state: &mut AppState,
) {
    let palette = crate::theme::palette(ui.ctx());
    let width = ui.available_width();
    ui.allocate_ui_with_layout(
        Vec2::new(width, PLAYBACK_FOOTER_HEIGHT),
        Layout::top_down(Align::Min),
        |footer| {
            footer
                .painter()
                .rect_filled(footer.max_rect(), 0.0, palette.bg_secondary);
            footer.add_space(6.0);
            footer.horizontal(|line| {
                line.add_space(10.0);
                let timeline_width = (line.available_width() - 20.0).max(0.0);
                let total_duration = duration.filter(|value| value.is_finite() && *value > 0.0);
                let current = playback.current_time.unwrap_or(0.0);
                if let Some(timestamp) = render_global_timeline(
                    line,
                    timeline_width,
                    total_duration,
                    current,
                    panel_state,
                ) {
                    events
                        .push(state.apply(Command::Playback(PlaybackCommand::Seek { timestamp })));
                }
                line.add_space(10.0);
            });
            footer.add_space(4.0);
            footer.horizontal(|line| {
                line.add_space(10.0);
                line.label(
                    egui::RichText::new(format_time(
                        panel_state
                            .seek_preview
                            .unwrap_or_else(|| playback.current_time.unwrap_or(0.0)),
                    ))
                    .font(crate::theme::mono_font(11.0, 400))
                    .color(palette.text_primary),
                );
                line.with_layout(Layout::right_to_left(Align::Center), |summary| {
                    let enabled_count = playlist_entries
                        .iter()
                        .filter(|entry| entry.enabled)
                        .count();
                    let duration_label = duration.map_or_else(|| "--".to_string(), format_duration);
                    summary.label(
                        egui::RichText::new(format!(
                            "{enabled_count}/{} 个文件 · {duration_label}",
                            playlist_entries.len()
                        ))
                        .font(crate::theme::sans_font(11.0, 400))
                        .color(palette.text_muted),
                    );
                });
                line.add_space(10.0);
            });
            footer.add_space(6.0);
        },
    );
}

fn render_global_timeline(
    ui: &mut Ui,
    width: f32,
    duration: Option<f64>,
    current_time: f64,
    panel_state: &mut PlaybackPanelState,
) -> Option<f64> {
    let palette = crate::theme::palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 14.0), Sense::click_and_drag());
    let duration = duration.unwrap_or(0.0);
    let current_time = current_time.clamp(0.0, duration);
    let pointer = response.interact_pointer_pos();
    let mut seek_time = panel_state.seek_preview.unwrap_or(current_time);
    if duration > 0.0
        && (response.dragged() || response.drag_stopped() || response.clicked())
        && let Some(pointer) = pointer
    {
        let ratio = ((pointer.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        seek_time = f64::from(ratio) * duration;
    }
    let changed = (seek_time - current_time).abs() > f64::EPSILON;

    let center = rect.center();
    let track = Rect::from_center_size(center, Vec2::new(rect.width(), 3.0));
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(
            Rect::from_center_size(center, Vec2::new(rect.width(), 5.0)),
            3.0,
            palette.bg_tertiary,
        );
    }
    if duration > 0.0 {
        let progress = (seek_time / duration).clamp(0.0, 1.0) as f32;
        painter.rect_filled(
            Rect::from_min_max(
                track.min,
                pos2(track.left() + track.width() * progress, track.bottom()),
            ),
            2.0,
            palette.accent,
        );
        if response.hovered() || response.dragged() {
            painter.circle_filled(
                pos2(track.left() + track.width() * progress, center.y),
                5.0,
                palette.accent,
            );
        }
        let _ = response.clone().on_hover_text(format_time(seek_time));
    }

    seek_submission_time(
        panel_state,
        changed,
        response.dragged(),
        response.drag_stopped(),
        response.clicked(),
        seek_time,
    )
}

fn settings_option(
    ui: &mut Ui,
    width: f32,
    selected: bool,
    label: &str,
    description: &str,
) -> bool {
    let palette = crate::theme::palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 48.0), Sense::click());
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, label));
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, 4.0, palette.bg_tertiary);
        painter.rect_filled(
            Rect::from_min_max(rect.min, pos2(rect.left() + 2.0, rect.bottom())),
            0.0,
            palette.accent,
        );
    } else if response.hovered() {
        painter.rect_filled(rect, 4.0, palette.bg_tertiary);
    }
    let center = pos2(rect.left() + 18.0, rect.top() + 17.0);
    painter.circle_stroke(
        center,
        7.0,
        Stroke::new(
            1.0,
            if selected {
                palette.accent
            } else {
                palette.text_muted
            },
        ),
    );
    if selected {
        painter.circle_filled(center, 3.5, palette.accent);
    }
    painter.text(
        pos2(rect.left() + 36.0, rect.top() + 7.0),
        Align2::LEFT_TOP,
        label,
        crate::theme::sans_font(13.0, 400),
        palette.text_primary,
    );
    painter.text(
        pos2(rect.left() + 36.0, rect.top() + 26.0),
        Align2::LEFT_TOP,
        description,
        crate::theme::sans_font(11.0, 400),
        palette.text_muted,
    );
    response.clicked()
}

fn render_settings_modal(
    ctx: &Context,
    state: &mut AppState,
    panel_state: &mut PlaybackPanelState,
    events: &mut Vec<Event>,
) {
    let palette = crate::theme::palette(ctx);
    if !panel_state.settings_open {
        return;
    }
    let Some((mut mode, mut scope)) = panel_state.settings_draft else {
        panel_state.settings_open = false;
        return;
    };
    let mut apply = false;
    let mut cancel = false;
    let mut close = false;
    let available = (ctx.content_rect().size() - Vec2::splat(24.0)).max(Vec2::ZERO);
    let size = Vec2::new(680.0, 500.0).min(available);
    let response = egui::Modal::new(egui::Id::unique(egui::IdSalt::new(
        "playback-settings-modal",
    )))
    .backdrop_color(palette.overlay_bg)
    .frame(
        egui::Frame::new()
            .fill(palette.bg_secondary)
            .stroke(Stroke::new(1.0, palette.border))
            .corner_radius(egui::CornerRadius::same(8))
            .inner_margin(egui::Margin::same(0)),
    )
    .show(ctx, |ui| {
        ui.set_min_size(size);
        ui.set_max_size(size);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ui.horizontal(|header| {
            header.add_space(14.0);
            header.label(egui::RichText::new("回放设置").font(crate::theme::sans_font(13.0, 600)));
            header.add_space((header.available_width() - 50.0).max(0.0));
            if toolbar_icon_button(
                header,
                Lucide::X,
                "关闭",
                true,
                false,
                palette.text_secondary,
            )
            .clicked()
            {
                close = true;
            }
            header.add_space(8.0);
        });
        ui.separator();

        let content_height = (ui.available_height() - 52.0).max(0.0);
        ui.horizontal(|body| {
            body.allocate_ui_with_layout(
                Vec2::new(168.0, content_height),
                Layout::top_down(Align::Min),
                |nav| {
                    nav.painter()
                        .rect_filled(nav.max_rect(), 0.0, palette.bg_primary);
                    nav.add_space(16.0);
                    for (category, label) in [
                        (PlaybackSettingsCategory::PlaybackMode, "播放模式"),
                        (PlaybackSettingsCategory::LoopScope, "循环范围"),
                    ] {
                        let selected = panel_state.settings_category == category;
                        if nav
                            .add_sized(
                                Vec2::new(148.0, 30.0),
                                egui::Button::new(label).selected(selected),
                            )
                            .clicked()
                        {
                            panel_state.settings_category = category;
                        }
                    }
                },
            );
            body.separator();
            body.add_space(26.0);
            body.allocate_ui_with_layout(
                Vec2::new(body.available_width().max(0.0), content_height),
                Layout::top_down(Align::Min),
                |content| {
                    content.add_space(22.0);
                    let title = match panel_state.settings_category {
                        PlaybackSettingsCategory::PlaybackMode => "播放模式",
                        PlaybackSettingsCategory::LoopScope => "循环范围",
                    };
                    content
                        .label(egui::RichText::new(title).font(crate::theme::sans_font(15.0, 600)));
                    content.add_space(18.0);
                    let option_width = content.available_width();
                    match panel_state.settings_category {
                        PlaybackSettingsCategory::PlaybackMode => {
                            if settings_option(
                                content,
                                option_width,
                                mode == PlaybackMode::Continuous,
                                "连续播放",
                                "当前文件结束后继续播放下一个启用文件",
                            ) {
                                mode = PlaybackMode::Continuous;
                            }
                            content.add_space(2.0);
                            if settings_option(
                                content,
                                option_width,
                                mode == PlaybackMode::Single,
                                "单文件播放",
                                "当前文件结束后停止",
                            ) {
                                mode = PlaybackMode::Single;
                            }
                        }
                        PlaybackSettingsCategory::LoopScope => {
                            if settings_option(
                                content,
                                option_width,
                                scope == LoopScope::All,
                                "全部循环",
                                "播放列表结束后从头开始",
                            ) {
                                scope = LoopScope::All;
                            }
                            content.add_space(2.0);
                            if settings_option(
                                content,
                                option_width,
                                scope == LoopScope::Single,
                                "单文件循环",
                                "当前文件结束后从头重播",
                            ) {
                                scope = LoopScope::Single;
                            }
                            content.add_space(12.0);
                            content.label(
                                egui::RichText::new("开启工具栏循环播放后，此范围优先于播放模式。")
                                    .font(crate::theme::sans_font(11.0, 400))
                                    .color(palette.text_muted),
                            );
                        }
                    }
                },
            );
        });
        ui.separator();
        ui.horizontal(|footer| {
            footer.add_space(16.0);
            if footer.button("恢复默认").clicked() {
                mode = PlaybackMode::Continuous;
                scope = LoopScope::All;
            }
            footer.with_layout(Layout::right_to_left(Align::Center), |actions| {
                if actions.button("确定").clicked() {
                    apply = true;
                }
                if actions.button("取消").clicked() {
                    cancel = true;
                }
                actions.add_space(8.0);
            });
        });
    });

    if apply {
        events.push(state.apply(Command::Playback(PlaybackCommand::SetPlaybackMode(mode))));
        events.push(state.apply(Command::Playback(PlaybackCommand::SetLoopScope(scope))));
    }
    panel_state.settings_draft =
        (!apply && !cancel && !close && !response.should_close()).then_some((mode, scope));
    if apply || cancel || close || response.should_close() {
        panel_state.settings_open = false;
        panel_state.settings_draft = None;
    }
}

fn render_mapping_modal(
    ctx: &Context,
    state: &mut AppState,
    panel_state: &mut PlaybackPanelState,
    playlist_entries: &[PlaylistEntrySnapshot],
    playlist_mutable: bool,
    events: &mut Vec<Event>,
) {
    let palette = crate::theme::palette(ctx);
    let Some(index) = panel_state.mapping_entry else {
        return;
    };
    let Some(entry) = playlist_entries.get(index) else {
        panel_state.mapping_entry = None;
        panel_state.mapping_draft.clear();
        return;
    };
    let mut draft = panel_state.mapping_draft.clone();
    let mut apply = false;
    let mut cancel = false;
    let response = egui::Modal::new(egui::Id::unique(egui::IdSalt::new(
        "playback-channel-mapping-modal",
    )))
    .backdrop_color(palette.overlay_bg)
    .frame(
        egui::Frame::new()
            .fill(palette.bg_secondary)
            .stroke(Stroke::new(1.0, palette.border))
            .corner_radius(egui::CornerRadius::same(8))
            .inner_margin(egui::Margin::same(0)),
    )
    .show(ctx, |ui| {
        let height = (160.0 + f32::from(entry.bus_count) * 38.0).min(520.0);
        let size = Vec2::new(520.0, height)
            .min((ctx.content_rect().size() - Vec2::splat(24.0)).max(Vec2::ZERO));
        ui.set_min_size(size);
        ui.set_max_size(size);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ui.horizontal(|header| {
            header.add_space(14.0);
            header.label(
                egui::RichText::new(format!("通道映射: {}", entry.file_name))
                    .font(crate::theme::sans_font(13.0, 600)),
            );
        });
        ui.separator();
        ui.add_space(16.0);
        if entry.bus_count == 0 {
            ui.label("该文件没有可映射的 CAN 通道");
        }
        for source_bus in 0..entry.bus_count {
            ui.horizontal(|row| {
                row.add_space(16.0);
                row.label(format!("来源 CAN {}", source_bus + 1));
                let mut target_bus = draft
                    .iter()
                    .find(|mapping| mapping.source_bus_id == source_bus)
                    .map_or(source_bus, |mapping| mapping.logical_bus_id);
                egui::ComboBox::from_id_salt(("playback-channel-mapping-modal", source_bus))
                    .selected_text(format!("逻辑 CAN {}", target_bus + 1))
                    .show_ui(row, |menu| {
                        for target in 0..16 {
                            menu.selectable_value(
                                &mut target_bus,
                                target,
                                format!("逻辑 CAN {}", target + 1),
                            );
                        }
                    });
                draft.retain(|mapping| mapping.source_bus_id != source_bus);
                if target_bus != source_bus {
                    draft.push(SourceChannelMapping {
                        source_bus_id: source_bus,
                        logical_bus_id: target_bus,
                    });
                }
            });
        }
        ui.add_space(16.0);
        ui.separator();
        ui.horizontal(|footer| {
            footer.add_space(16.0);
            footer.with_layout(Layout::right_to_left(Align::Center), |actions| {
                if actions.button("确定").clicked() {
                    apply = true;
                }
                if actions.button("取消").clicked() {
                    cancel = true;
                }
                actions.add_space(8.0);
            });
        });
    });
    if apply && playlist_mutable {
        events.push(
            state.apply(Command::Playback(PlaybackCommand::SetFileChannelMapping {
                file_path: entry.file_path.clone(),
                mappings: draft.clone(),
            })),
        );
    }
    if apply || cancel || response.should_close() {
        panel_state.mapping_entry = None;
        panel_state.mapping_draft.clear();
    } else {
        panel_state.mapping_draft = draft;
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
            timestamp_origin: 0.0,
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
    fn playback_panel_renders_legacy_toolbar_table_and_footer() {
        let mut state = AppState::default();
        let playlist = [PlaylistEntrySnapshot {
            file_name: "engine.asc".into(),
            file_path: "/logs/engine.asc".into(),
            enabled: true,
            current: false,
            start_time: Some("2025-01-02T03:04:05".into()),
            timestamp_origin: 10.0,
            duration: Some(61.0),
            total_frames: Some(1200),
            bus_count: 1,
            global_start_offset: 0.0,
            play_start_offset: 0.0,
            play_end_offset: None,
            channel_mappings: Vec::new(),
        }];
        let mut panel_state = PlaybackPanelState::default();
        let harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            render(
                ui,
                &mut state,
                &mut panel_state,
                &PlaybackSnapshot::default(),
                PlaybackMode::Continuous,
                LoopScope::All,
                &playlist,
            );
        });

        for label in [
            "上一帧",
            "播放",
            "下一帧",
            "停止",
            "播放速度",
            "循环播放: 关",
            "添加文件",
            "添加文件夹",
            "移除选中文件",
            "清空列表",
            "回放设置",
            "文件名",
            "时间轴",
            "engine.asc",
            "2025-01-02 03:04:15.000",
            "2025-01-02 03:05:16.000",
            "1/1 个文件 · 1:01",
        ] {
            harness.get_by_label(label);
        }

        let filename = harness.get_by_label("engine.asc").rect();
        let timeline_header = harness.get_by_label("时间轴").rect();
        assert!(timeline_header.left() > filename.left());
    }

    #[test]
    fn empty_playlist_matches_legacy_empty_state_without_table_header() {
        let mut state = AppState::default();
        let mut panel_state = PlaybackPanelState::default();
        let mut panel_bottom = 0.0;
        let harness = Harness::builder()
            .with_size([1000.0, 800.0])
            .allow_missing_glyphs()
            .build_ui(|ui| {
                panel_bottom = ui.max_rect().bottom();
                render(
                    ui,
                    &mut state,
                    &mut panel_state,
                    &PlaybackSnapshot::default(),
                    PlaybackMode::Continuous,
                    LoopScope::All,
                    &[],
                );
            });

        for label in [
            "暂无回放文件",
            "点击工具栏",
            "添加 CAN 日志文件",
            "支持 ASC / CSV 格式",
        ] {
            harness.get_by_label(label);
        }
        assert_eq!(harness.query_all_by_label("文件名").count(), 0);
        assert_eq!(harness.query_all_by_label("时间轴").count(), 0);

        let summary = harness.get_by_label("0/0 个文件 · --").rect();
        drop(harness);
        let footer_gap = panel_bottom - summary.bottom();
        assert!(
            footer_gap.abs() < 10.0,
            "empty-playlist footer should be anchored at the panel bottom: panel_bottom={panel_bottom}, summary={summary:?}"
        );
    }

    #[test]
    fn playback_settings_apply_selected_mode_and_loop_scope() {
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

        harness.get_by_label("回放设置").click();
        harness.run();
        harness.get_by_label("单文件播放").click();
        harness.run();
        harness.get_by_label("循环范围").click();
        harness.run();
        harness.get_by_label("单文件循环").click();
        harness.run();
        harness.get_by_label("确定").click();
        harness.run();
        drop(harness);

        assert_eq!(
            events,
            vec![
                Event::PlaybackCommandRequested(PlaybackCommand::SetPlaybackMode(
                    PlaybackMode::Single,
                )),
                Event::PlaybackCommandRequested(PlaybackCommand::SetLoopScope(LoopScope::Single,)),
            ]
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
                timestamp_origin: 0.0,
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

        harness.get_by_label("test-0.asc").click();
        harness.run();
        harness
            .get_by_label("test-1.asc")
            .click_modifiers(egui::Modifiers {
                command: true,
                ..Default::default()
            });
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
        harness.get_by_label("移除选中文件").click();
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
                timestamp_origin: 0.0,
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
        let start = harness.get_by_label("test-0.asc").rect().center();
        let end = harness.get_by_label("test-2.asc").rect().center();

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
