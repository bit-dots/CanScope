use canscope_app_core::{AppSettings, FrameColumn, FrameTimeFormat};
use egui::Ui;

#[derive(Clone, Debug, PartialEq)]
pub enum SettingsAction {
    Apply(AppSettings),
    Cancel,
}

pub fn render(root: &mut Ui, draft: &mut Option<AppSettings>) -> Option<SettingsAction> {
    let settings = draft.as_mut()?;
    let mut open = true;
    let mut action = None;
    egui::Window::new("设置")
        .id(egui::Id::unique("application-settings"))
        .open(&mut open)
        .default_size([620.0, 620.0])
        .resizable(true)
        .show(root.ctx(), |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.collapsing("帧表显示", |ui| {
                    ui.horizontal(|ui| {
                        ui.label("时间格式");
                        egui::ComboBox::from_id_salt("settings-frame-time-format")
                            .selected_text(frame_time_label(settings.frame.time_format))
                            .show_ui(ui, |ui| {
                                for format in [
                                    FrameTimeFormat::RelativeToStart,
                                    FrameTimeFormat::RelativeToPrev,
                                    FrameTimeFormat::Absolute,
                                ] {
                                    ui.selectable_value(
                                        &mut settings.frame.time_format,
                                        format,
                                        frame_time_label(format),
                                    );
                                }
                            });
                    });
                    ui.horizontal(|ui| {
                        ui.label("CAN ID");
                        egui::ComboBox::from_id_salt("settings-can-id-format")
                            .selected_text(if settings.frame.can_id_format == "0x" {
                                "0x 前缀"
                            } else {
                                "无前缀"
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut settings.frame.can_id_format,
                                    "0x".into(),
                                    "0x 前缀",
                                );
                                ui.selectable_value(
                                    &mut settings.frame.can_id_format,
                                    "no-prefix".into(),
                                    "无前缀",
                                );
                            });
                    });
                    ui.checkbox(&mut settings.frame.auto_scroll, "自动跟随");
                    ui.add(
                        egui::Slider::new(&mut settings.frame.monitor_refresh_rate, 1..=30)
                            .text("刷新频率 (Hz)"),
                    );
                    ui.checkbox(&mut settings.frame.highlight_changes, "变化高亮");
                    ui.label("可见列与列宽");
                    for column in frame_columns() {
                        ui.horizontal(|ui| {
                            let mut visible =
                                settings.frame.visible_columns.contains(&column.column);
                            if ui.checkbox(&mut visible, column.label).changed() {
                                if visible {
                                    settings.frame.visible_columns.push(column.column);
                                    settings
                                        .frame
                                        .visible_columns
                                        .sort_by_key(|column| frame_column_index(*column));
                                } else if settings.frame.visible_columns.len() > 1 {
                                    settings
                                        .frame
                                        .visible_columns
                                        .retain(|candidate| *candidate != column.column);
                                }
                            }
                            let width = &mut settings.frame.column_widths
                                [frame_column_index(column.column)];
                            ui.add(
                                egui::DragValue::new(width)
                                    .range(32.0..=600.0)
                                    .suffix(" px"),
                            );
                        });
                    }
                });
                ui.collapsing("图表默认值（新工程）", |ui| {
                    ui.label(
                        "时间格式与布局会应用于新工程；其余显示选项目前仅保存，尚未接入绘制。",
                    );
                    ui.horizontal(|ui| {
                        ui.label("时间格式");
                        egui::ComboBox::from_id_salt("settings-chart-time-format")
                            .selected_text(chart_time_label(&settings.chart.time_format))
                            .show_ui(ui, |ui| {
                                for (value, label) in [
                                    ("relative-seconds", "相对秒"),
                                    ("relative-days", "相对时分秒"),
                                    ("absolute", "绝对时间"),
                                ] {
                                    ui.selectable_value(
                                        &mut settings.chart.time_format,
                                        value.into(),
                                        label,
                                    );
                                }
                            });
                    });
                    ui.horizontal(|ui| {
                        ui.label("布局");
                        egui::ComboBox::from_id_salt("settings-chart-view-mode")
                            .selected_text(if settings.chart.view_mode == "stacked" {
                                "分轨"
                            } else {
                                "叠加"
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut settings.chart.view_mode,
                                    "overlay".into(),
                                    "叠加",
                                );
                                ui.selectable_value(
                                    &mut settings.chart.view_mode,
                                    "stacked".into(),
                                    "分轨",
                                );
                            });
                    });
                    ui.checkbox(&mut settings.chart.grid_enabled, "显示网格");
                    ui.checkbox(&mut settings.chart.sample_markers, "显示采样点");
                    ui.checkbox(&mut settings.chart.snap_to_samples, "吸附到采样点");
                    ui.checkbox(&mut settings.chart.y_auto_fit, "Y 轴自动适配");
                    ui.add(
                        egui::Slider::new(&mut settings.chart.y_axis_viewport_width, 40.0..=160.0)
                            .text("Y 轴宽度"),
                    );
                });
                ui.collapsing("缓存与测量", |ui| {
                    let mut custom_limit = settings.cache.memory_limit_mb.is_some();
                    if ui.checkbox(&mut custom_limit, "自定义内存上限").changed() {
                        settings.cache.memory_limit_mb = custom_limit.then_some(512);
                    }
                    if let Some(limit) = &mut settings.cache.memory_limit_mb {
                        ui.add(egui::DragValue::new(limit).range(16..=65_536).suffix(" MB"));
                    } else {
                        ui.label("自动（按系统可用内存预算）");
                    }
                    ui.horizontal(|ui| {
                        ui.label("达到上限时");
                        egui::ComboBox::from_id_salt("settings-cache-full-policy")
                            .selected_text(cache_policy_label(&settings.cache.full_policy))
                            .show_ui(ui, |ui| {
                                for (value, label) in [
                                    ("evict-oldest", "淘汰最旧数据"),
                                    ("clear-all", "清空缓存"),
                                    ("stop-measurement", "暂停回放并保留缓存"),
                                ] {
                                    ui.selectable_value(
                                        &mut settings.cache.full_policy,
                                        value.into(),
                                        label,
                                    );
                                }
                            });
                    });
                });
                ui.collapsing("运行日志", |ui| {
                    ui.label("以下选项目前仅保存配置，尚未接入运行时日志管线。");
                    ui.add(
                        egui::DragValue::new(&mut settings.log.max_rows)
                            .range(100..=1_000_000)
                            .suffix(" 行"),
                    );
                    ui.horizontal(|ui| {
                        ui.label("时间格式");
                        egui::ComboBox::from_id_salt("settings-log-time-format")
                            .selected_text(if settings.log.time_format == "absolute" {
                                "绝对时间"
                            } else {
                                "相对时间"
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut settings.log.time_format,
                                    "relative".into(),
                                    "相对时间",
                                );
                                ui.selectable_value(
                                    &mut settings.log.time_format,
                                    "absolute".into(),
                                    "绝对时间",
                                );
                            });
                    });
                    ui.horizontal(|ui| {
                        for (level, label) in [
                            ("error", "错误"),
                            ("warn", "警告"),
                            ("info", "信息"),
                            ("debug", "调试"),
                            ("trace", "跟踪"),
                        ] {
                            let mut enabled = settings.log.levels.iter().any(|item| item == level);
                            if ui.checkbox(&mut enabled, label).changed() {
                                if enabled {
                                    settings.log.levels.push(level.into());
                                } else {
                                    settings.log.levels.retain(|item| item != level);
                                }
                            }
                        }
                    });
                    ui.checkbox(&mut settings.log.write_file, "写入日志文件（暂未接入）");
                    let mut path = settings.log.file_path.clone().unwrap_or_default();
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut path)
                                .hint_text("日志文件路径")
                                .desired_width(420.0),
                        )
                        .changed()
                    {
                        settings.log.file_path = (!path.trim().is_empty()).then_some(path);
                    }
                });
                ui.checkbox(
                    &mut settings.restore_last_project_on_startup,
                    "启动时恢复上次工程",
                );
            });
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("应用").clicked() {
                    action = Some(SettingsAction::Apply(settings.clone()));
                }
                if ui.button("取消").clicked() {
                    action = Some(SettingsAction::Cancel);
                }
            });
        });
    if !open || matches!(action, Some(SettingsAction::Cancel)) {
        *draft = None;
    }
    action
}

fn frame_time_label(format: FrameTimeFormat) -> &'static str {
    match format {
        FrameTimeFormat::RelativeToStart => "相对起点",
        FrameTimeFormat::RelativeToPrev => "相对上一帧",
        FrameTimeFormat::Absolute => "绝对时间",
    }
}

fn chart_time_label(format: &str) -> &'static str {
    match format {
        "absolute" => "绝对时间",
        "relative-days" => "相对时分秒",
        _ => "相对秒",
    }
}

fn cache_policy_label(policy: &str) -> &'static str {
    match policy {
        "clear-all" => "清空缓存",
        "stop-measurement" => "暂停回放并保留缓存",
        _ => "淘汰最旧数据",
    }
}

struct FrameColumnInfo {
    column: FrameColumn,
    label: &'static str,
}

fn frame_columns() -> [FrameColumnInfo; 9] {
    [
        FrameColumnInfo {
            column: FrameColumn::Time,
            label: "时间",
        },
        FrameColumnInfo {
            column: FrameColumn::Channel,
            label: "通道",
        },
        FrameColumnInfo {
            column: FrameColumn::CanId,
            label: "CAN ID",
        },
        FrameColumnInfo {
            column: FrameColumn::Name,
            label: "报文名",
        },
        FrameColumnInfo {
            column: FrameColumn::Type,
            label: "类型",
        },
        FrameColumnInfo {
            column: FrameColumn::Direction,
            label: "方向",
        },
        FrameColumnInfo {
            column: FrameColumn::Dlc,
            label: "DLC",
        },
        FrameColumnInfo {
            column: FrameColumn::Data,
            label: "数据",
        },
        FrameColumnInfo {
            column: FrameColumn::Signals,
            label: "信号",
        },
    ]
}

fn frame_column_index(column: FrameColumn) -> usize {
    match column {
        FrameColumn::Time => 0,
        FrameColumn::Channel => 1,
        FrameColumn::CanId => 2,
        FrameColumn::Name => 3,
        FrameColumn::Type => 4,
        FrameColumn::Direction => 5,
        FrameColumn::Dlc => 6,
        FrameColumn::Data => 7,
        FrameColumn::Signals => 8,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn apply_returns_edited_settings_and_cancel_discards_draft() {
        let mut draft = Some(AppSettings::default());
        let applied = std::cell::RefCell::new(None);
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                if let Some(SettingsAction::Apply(settings)) = render(ui, &mut draft) {
                    applied.replace(Some(settings));
                }
            });

        harness.get_by_label("帧表显示").click();
        harness.run();
        harness.get_by_label("自动跟随").click();
        harness.run();
        harness.get_by_label("应用").click();
        harness.run();
        drop(harness);
        assert_eq!(
            applied
                .borrow()
                .as_ref()
                .map(|settings| settings.frame.auto_scroll),
            Some(false)
        );

        draft = Some(AppSettings::default());
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                let _ = render(ui, &mut draft);
            });
        harness.get_by_label("帧表显示").click();
        harness.run();
        harness.get_by_label("自动跟随").click();
        harness.run();
        harness.get_by_label("取消").click();
        harness.run();
        drop(harness);

        assert!(draft.is_none());
    }
}
