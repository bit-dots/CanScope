use egui::{CornerRadius, Rect, Sense, Stroke, Ui, Vec2};
use egui_lucide::Lucide;
use std::collections::{HashSet, VecDeque};

use canscope_app_core::{Event, PlaybackStatus};

use crate::logging::RuntimeLogFilter;
use crate::ui::components;

const SYSTEM_MEMORY_WARNING_BYTES: u64 = 1024 * 1024 * 1024;

#[derive(Default)]
pub struct State {
    logs_open: bool,
    notifications_open: bool,
    active_alerts: HashSet<&'static str>,
    notifications: VecDeque<Notification>,
}

struct Notification {
    kind: &'static str,
    message: String,
    read: bool,
}

pub fn render(
    root: &mut Ui,
    state: &mut State,
    playback_state: PlaybackStatus,
    source_loaded: bool,
    cache_usage_bytes: u64,
    cache_limit_bytes: u64,
    available_memory_bytes: Option<u64>,
    logs: &RuntimeLogFilter,
) -> Vec<Event> {
    let palette = crate::theme::palette(root.ctx());
    let mut events = Vec::new();
    let cache_ratio = if cache_limit_bytes == 0 {
        0.0
    } else {
        cache_usage_bytes as f64 / cache_limit_bytes as f64
    };
    let low_system_memory =
        available_memory_bytes.is_some_and(|available| available < SYSTEM_MEMORY_WARNING_BYTES);
    let mut active_alerts = Vec::new();
    if cache_ratio >= 0.95 {
        active_alerts.push((
            "cache-critical",
            format!(
                "缓存占用已达上限附近：{} / {}",
                format_memory(cache_usage_bytes),
                format_memory(cache_limit_bytes)
            ),
        ));
    } else if cache_ratio >= 0.8 {
        active_alerts.push((
            "cache-warning",
            format!(
                "缓存占用较高：{} / {}",
                format_memory(cache_usage_bytes),
                format_memory(cache_limit_bytes)
            ),
        ));
    }
    if let Some(available) = available_memory_bytes
        && low_system_memory
    {
        active_alerts.push((
            "low-system-memory",
            format!(
                "系统可用内存较低：{}（低于 1 GB）",
                format_memory(available)
            ),
        ));
    }
    let active_alert_keys = active_alerts
        .iter()
        .map(|(key, _)| *key)
        .collect::<HashSet<_>>();
    for (key, message) in &active_alerts {
        if !state.active_alerts.contains(key) {
            state.notifications.push_back(Notification {
                kind: key,
                message: message.clone(),
                read: false,
            });
        }
    }
    state.active_alerts = active_alert_keys;
    while state.notifications.len() > 100 {
        state.notifications.pop_front();
    }
    let unread_count = state.notifications.iter().filter(|item| !item.read).count();
    let notification_label = if unread_count == 0 {
        "打开通知".to_owned()
    } else {
        format!("打开通知，{unread_count} 条未读")
    };

    egui::Panel::bottom("statusbar")
        .exact_size(24.0)
        .show(root, |ui| {
            ui.painter()
                .rect_filled(ui.max_rect(), 0.0, palette.bg_secondary);
            ui.horizontal(|ui| {
                if icon_button(
                    ui,
                    Lucide::Settings,
                    "打开设置",
                    palette.text_secondary,
                    false,
                ) {
                    events.push(Event::SettingsRequested);
                }
                ui.separator();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(
                        ui,
                        Lucide::Bell,
                        &notification_label,
                        palette.text_secondary,
                        unread_count > 0,
                    ) {
                        state.notifications_open = !state.notifications_open;
                        state.logs_open = false;
                        if state.notifications_open {
                            for notification in &mut state.notifications {
                                notification.read = true;
                            }
                        }
                    }
                    if icon_button(
                        ui,
                        Lucide::FileText,
                        "打开日志",
                        palette.text_secondary,
                        false,
                    ) {
                        state.logs_open = !state.logs_open;
                        state.notifications_open = false;
                    }
                    if source_loaded {
                        let (label, color) = match playback_state {
                            PlaybackStatus::Stopped => ("已停止", palette.text_secondary),
                            PlaybackStatus::Playing => ("播放中", palette.success),
                            PlaybackStatus::Paused => ("已暂停", palette.warning),
                        };
                        ui.colored_label(color, label);
                        ui.separator();
                    }

                    let cache_color = if cache_ratio >= 0.95 {
                        palette.error
                    } else if cache_ratio >= 0.8 {
                        palette.warning
                    } else {
                        palette.text_secondary
                    };
                    ui.colored_label(
                        cache_color,
                        format!(
                            "缓存 {} / {}",
                            format_memory(cache_usage_bytes),
                            format_memory(cache_limit_bytes)
                        ),
                    )
                    .on_hover_text(format!(
                        "报文监控与曲线缓存估算占用 {}，上限 {}",
                        format_memory(cache_usage_bytes),
                        format_memory(cache_limit_bytes)
                    ));

                    if cache_ratio >= 0.95 {
                        ui.separator();
                        ui.colored_label(palette.error, "缓存接近上限");
                    } else if cache_ratio >= 0.8 {
                        ui.separator();
                        ui.colored_label(palette.warning, "缓存占用较高");
                    }

                    if low_system_memory {
                        ui.separator();
                        ui.colored_label(palette.warning, "系统可用内存偏低")
                            .on_hover_text(format!(
                                "系统可用内存 {}，低于 1 GB",
                                format_memory(available_memory_bytes.unwrap_or_default())
                            ));
                    }
                });
            });
        });

    if state.logs_open {
        egui::Window::new("运行日志")
            .id(egui::Id::unique("runtime-log-window"))
            .default_size(Vec2::new(620.0, 320.0))
            .open(&mut state.logs_open)
            .show(root.ctx(), |ui| {
                ui.horizontal(|ui| {
                    ui.label(format!("{} 条", logs.entries().len()));
                    if ui.button("清空").clicked() {
                        logs.clear();
                    }
                });
                ui.separator();
                let entries = logs.entries();
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        if entries.is_empty() {
                            ui.label("暂无日志");
                        } else {
                            for entry in entries {
                                ui.label(entry);
                            }
                        }
                    });
            });
    }

    if state.notifications_open {
        egui::Window::new("通知")
            .id(egui::Id::unique("notification-window"))
            .default_size(Vec2::new(360.0, 220.0))
            .open(&mut state.notifications_open)
            .show(root.ctx(), |ui| {
                let unread_count = state.notifications.iter().filter(|item| !item.read).count();
                ui.horizontal(|ui| {
                    ui.label(format!("{unread_count} 条未读"));
                    if ui.button("清空").clicked() {
                        state.notifications.clear();
                    }
                });
                ui.separator();
                if state.notifications.is_empty() {
                    ui.label("暂无通知");
                } else {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for notification in state.notifications.iter().rev() {
                            let color = if notification.kind == "cache-critical" {
                                palette.error
                            } else if notification.read {
                                palette.text_secondary
                            } else {
                                palette.warning
                            };
                            ui.colored_label(color, &notification.message);
                        }
                    });
                }
            });
    }

    events
}

fn icon_button(ui: &mut Ui, icon: Lucide, label: &str, color: egui::Color32, badge: bool) -> bool {
    let palette = crate::theme::palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(3), palette.bg_tertiary);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius::same(3),
            Stroke::new(2.0, palette.focus_ring),
            egui::StrokeKind::Inside,
        );
    }
    ui.put(
        Rect::from_center_size(rect.center(), Vec2::splat(14.0)),
        components::icon_with_color(icon, 14.0, color),
    );
    if badge {
        ui.painter()
            .circle_filled(rect.right_bottom() - Vec2::splat(4.0), 2.5, palette.warning);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    response.on_hover_text(label).clicked()
}

fn format_memory(bytes: u64) -> String {
    const GB: u64 = 1024 * 1024 * 1024;
    const MB: u64 = 1024 * 1024;
    if bytes >= GB {
        format!("{:.1} GB", bytes as f64 / GB as f64)
    } else {
        format!("{} MB", bytes.div_ceil(MB))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn settings_button_requests_settings() {
        let logs = RuntimeLogFilter::default();
        let state = std::cell::RefCell::new(State::default());
        let events = std::cell::RefCell::new(Vec::new());
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            events.borrow_mut().extend(render(
                ui,
                &mut state.borrow_mut(),
                PlaybackStatus::Stopped,
                false,
                0,
                512 * 1024 * 1024,
                Some(4 * 1024 * 1024 * 1024),
                &logs,
            ));
        });

        harness.get_by_label("打开设置").click();
        harness.run();

        assert!(events.borrow().contains(&Event::SettingsRequested));
    }

    #[test]
    fn notification_button_opens_alert_center() {
        let logs = RuntimeLogFilter::default();
        let state = std::cell::RefCell::new(State::default());
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            render(
                ui,
                &mut state.borrow_mut(),
                PlaybackStatus::Paused,
                true,
                450 * 1024 * 1024,
                512 * 1024 * 1024,
                Some(512 * 1024 * 1024),
                &logs,
            );
        });

        harness.get_by_label("打开通知，2 条未读").click();
        harness.run();

        assert!(state.borrow().notifications_open);
        assert_eq!(state.borrow().notifications.len(), 2);
        assert!(
            state
                .borrow()
                .notifications
                .iter()
                .all(|notification| notification.read)
        );
        assert!(harness.query_by_label("缓存占用较高").is_some());
        assert!(harness.query_by_label("系统可用内存偏低").is_some());
    }
}
