use canscope_app_core::{AppSettings, FrameColumn, FrameTimeFormat, ThemePreference};
use egui::{Align, Id, Layout, Ui};
use egui_lucide::Lucide;

use crate::{
    theme::sans_font,
    ui::components::{self, ButtonVariant},
};

#[derive(Clone, Debug, PartialEq)]
pub enum SettingsAction {
    Apply(AppSettings),
    Cancel,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SettingsSection {
    Frame,
    Chart,
    #[default]
    Cache,
    Logs,
    Startup,
    Appearance,
}

pub fn render(root: &mut Ui, draft: &mut Option<AppSettings>) -> Option<SettingsAction> {
    let palette = crate::theme::palette(root.ctx());
    let settings = draft.as_mut()?;
    let mut action = None;
    let ctx = root.ctx().clone();
    let page_size = egui::vec2(
        (ctx.content_rect().width() * 0.88).min(1200.0),
        (ctx.content_rect().height() * 0.84).min(760.0),
    );
    let section_id = Id::unique("application-settings-section");
    let mut selected = ctx
        .data(|data| data.get_temp::<SettingsSection>(section_id))
        .unwrap_or_default();
    let mut close = false;
    let response = egui::Modal::new(Id::unique("application-settings-modal"))
        .backdrop_color(palette.overlay_bg)
        .frame(
            egui::Frame::new()
                .fill(palette.bg_primary)
                .stroke(egui::Stroke::new(1.0, palette.border))
                .corner_radius(egui::CornerRadius::same(8))
                .inner_margin(egui::Margin::same(0)),
        )
        .show(&ctx, |ui| {
            ui.set_min_size(page_size);
            ui.set_max_size(page_size);
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            let width = ui.available_width();
            let height = ui.available_height();

            let (header, _) = ui.allocate_exact_size(egui::vec2(width, 38.0), egui::Sense::hover());
            ui.painter().rect_filled(header, 0.0, palette.bg_secondary);
            ui.painter().line_segment(
                [header.left_bottom(), header.right_bottom()],
                egui::Stroke::new(1.0, palette.border),
            );
            ui.put(
                egui::Rect::from_min_size(
                    header.left_center() + egui::vec2(16.0, -9.0),
                    egui::vec2(18.0, 18.0),
                ),
                components::icon_with_color(
                    Lucide::SlidersHorizontal,
                    16.0,
                    palette.text_secondary,
                ),
            );
            ui.painter().text(
                header.left_center() + egui::vec2(42.0, 0.0),
                egui::Align2::LEFT_CENTER,
                "设置",
                sans_font(13.0, 600),
                palette.text_primary,
            );
            let close_rect = egui::Rect::from_center_size(
                egui::pos2(header.right() - 24.0, header.center().y),
                egui::vec2(28.0, 28.0),
            );
            let close_response = ui.interact(
                close_rect,
                Id::unique("application-settings-close"),
                egui::Sense::click(),
            );
            if close_response.hovered() {
                ui.painter().rect_filled(
                    close_rect,
                    egui::CornerRadius::same(4),
                    palette.bg_tertiary,
                );
            }
            ui.put(
                close_rect.shrink(6.0),
                components::icon_with_color(Lucide::X, 14.0, palette.text_secondary),
            );
            close_response
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "关闭设置"));
            if close_response.clicked() {
                close = true;
                action = Some(SettingsAction::Cancel);
            }

            let footer_height = 44.0;
            let body_height = (height - 38.0 - footer_height - 2.0).max(0.0);
            let row = ui.horizontal(|ui| {
                let nav_width = (width * 0.22).clamp(168.0, 220.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(nav_width, body_height),
                    Layout::top_down(Align::Min),
                    |nav| {
                        nav.set_min_size(egui::vec2(nav_width, body_height));
                        nav.set_max_size(egui::vec2(nav_width, body_height));
                        nav.painter()
                            .rect_filled(nav.max_rect(), 0.0, palette.bg_secondary);
                        nav.add_space(12.0);
                        render_settings_nav_group(
                            nav,
                            "显示",
                            "display",
                            &[
                                (SettingsSection::Frame, "帧表"),
                                (SettingsSection::Chart, "图表"),
                            ],
                            &mut selected,
                        );
                        render_settings_nav_group(
                            nav,
                            "测量",
                            "measurement",
                            &[(SettingsSection::Cache, "数据缓存")],
                            &mut selected,
                        );
                        render_settings_nav_group(
                            nav,
                            "应用",
                            "application",
                            &[
                                (SettingsSection::Logs, "日志"),
                                (SettingsSection::Startup, "启动"),
                                (SettingsSection::Appearance, "外观"),
                            ],
                            &mut selected,
                        );
                    },
                );
                let (divider_rect, _) =
                    ui.allocate_exact_size(egui::vec2(8.0, body_height), egui::Sense::hover());
                let detail_width = ui.available_width();
                ui.allocate_ui_with_layout(
                    egui::vec2(detail_width, body_height),
                    Layout::top_down(Align::Min),
                    |detail| {
                        detail.set_min_height(body_height);
                        detail.set_max_height(body_height);
                        egui::ScrollArea::vertical()
                            .id_salt("application-settings-detail")
                            .auto_shrink([false, false])
                            .show(detail, |content| {
                                egui::Frame::new()
                                    .inner_margin(egui::Margin {
                                        left: 48,
                                        right: 48,
                                        top: 32,
                                        bottom: 32,
                                    })
                                    .show(content, |content| {
                                        content.spacing_mut().item_spacing = egui::vec2(8.0, 10.0);
                                        render_settings_section(content, settings, selected);
                                    });
                            });
                    },
                );
                divider_rect.center().x
            });

            let footer_separator = ui.separator();
            ui.painter().vline(
                row.inner,
                header.bottom()..=footer_separator.rect.center().y,
                egui::Stroke::new(1.0, palette.border),
            );
            ui.allocate_ui_with_layout(
                egui::vec2(width, footer_height),
                Layout::left_to_right(Align::Center),
                |footer| {
                    footer.add_space(14.0);
                    if components::button(footer, "恢复默认", ButtonVariant::Default).clicked()
                    {
                        *settings = AppSettings::default();
                    }
                    footer.with_layout(Layout::right_to_left(Align::Center), |actions| {
                        actions.add_space(12.0);
                        if components::button(actions, "取消", ButtonVariant::Default).clicked() {
                            close = true;
                            action = Some(SettingsAction::Cancel);
                        }
                        actions.add_space(8.0);
                        let apply = components::button(actions, "应用", ButtonVariant::Accent);
                        apply.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Button, true, "应用设置")
                        });
                        if apply.clicked() {
                            action = Some(SettingsAction::Apply(settings.clone()));
                        }
                        actions.add_space(4.0);
                    });
                },
            );
        });
    ctx.data_mut(|data| data.insert_temp(section_id, selected));
    if close || response.should_close() || matches!(action, Some(SettingsAction::Cancel)) {
        *draft = None;
    }
    action
}

fn render_settings_nav_group(
    ui: &mut Ui,
    label: &str,
    id_salt: &str,
    sections: &[(SettingsSection, &str)],
    selected: &mut SettingsSection,
) {
    let palette = crate::theme::palette(ui.ctx());
    let id = Id::unique("application-settings-nav").with(id_salt);
    let expanded = ui
        .ctx()
        .data(|data| data.get_temp::<bool>(id))
        .unwrap_or(true);
    let row_rect = ui.available_rect_before_wrap();
    let row_rect = egui::Rect::from_min_size(row_rect.min, egui::vec2(row_rect.width(), 30.0));
    let response = ui.interact(row_rect, id.with("header"), egui::Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(row_rect, egui::CornerRadius::same(4), palette.bg_tertiary);
    }
    ui.put(
        egui::Rect::from_center_size(
            egui::pos2(row_rect.left() + 16.0, row_rect.center().y),
            egui::vec2(12.0, 12.0),
        ),
        components::icon_with_color(
            if expanded {
                Lucide::ChevronDown
            } else {
                Lucide::ChevronRight
            },
            12.0,
            palette.text_secondary,
        ),
    );
    ui.painter().text(
        egui::pos2(row_rect.left() + 30.0, row_rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        sans_font(11.0, 600),
        palette.text_secondary,
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    ui.advance_cursor_after_rect(row_rect);
    let expanded = if response.clicked() {
        ui.ctx().data_mut(|data| data.insert_temp(id, !expanded));
        !expanded
    } else {
        expanded
    };
    if !expanded {
        return;
    }

    for (section, item_label) in sections {
        let is_selected = *selected == *section;
        let item_rect = ui.available_rect_before_wrap();
        let item_rect = egui::Rect::from_min_size(
            item_rect.min,
            egui::vec2((item_rect.width() - 20.0).max(0.0), 28.0),
        );
        let response = ui.interact(item_rect, id.with(*item_label), egui::Sense::click());
        if is_selected {
            ui.painter()
                .rect_filled(item_rect, egui::CornerRadius::same(4), palette.bg_tertiary);
        } else if response.hovered() {
            ui.painter().rect_filled(
                item_rect,
                egui::CornerRadius::same(4),
                palette.bg_tertiary.gamma_multiply(0.55),
            );
        }
        ui.painter().text(
            egui::pos2(item_rect.left() + 30.0, item_rect.center().y),
            egui::Align2::LEFT_CENTER,
            *item_label,
            sans_font(11.0, if is_selected { 600 } else { 400 }),
            if is_selected {
                palette.text_primary
            } else {
                palette.text_secondary
            },
        );
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, *item_label));
        if response.clicked() {
            *selected = *section;
        }
        ui.advance_cursor_after_rect(item_rect);
        ui.add_space(1.0);
    }
    ui.add_space(6.0);
}

fn render_settings_section(ui: &mut Ui, settings: &mut AppSettings, section: SettingsSection) {
    match section {
        SettingsSection::Frame => render_frame_settings(ui, settings),
        SettingsSection::Chart => render_chart_settings(ui, settings),
        SettingsSection::Cache => render_cache_settings(ui, settings),
        SettingsSection::Logs => render_log_settings(ui, settings),
        SettingsSection::Startup => render_startup_settings(ui, settings),
        SettingsSection::Appearance => render_appearance_settings(ui, settings),
    }
}

fn settings_heading(ui: &mut Ui, title: &str) {
    let palette = crate::theme::palette(ui.ctx());
    ui.label(
        egui::RichText::new(title)
            .font(sans_font(22.0, 600))
            .color(palette.text_primary),
    );
    ui.add_space(10.0);
}

fn settings_subheading(ui: &mut Ui, title: &str) {
    let palette = crate::theme::palette(ui.ctx());
    ui.add_space(12.0);
    ui.label(
        egui::RichText::new(title)
            .font(sans_font(12.0, 600))
            .color(palette.text_primary),
    );
    ui.separator();
}

fn render_frame_settings(ui: &mut Ui, settings: &mut AppSettings) {
    settings_heading(ui, "帧表");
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
                ui.selectable_value(&mut settings.frame.can_id_format, "0x".into(), "0x 前缀");
                ui.selectable_value(
                    &mut settings.frame.can_id_format,
                    "no-prefix".into(),
                    "无前缀",
                );
            });
    });
    settings_subheading(ui, "滚动与刷新");
    ui.checkbox(&mut settings.frame.auto_scroll, "自动跟随");
    ui.add(
        egui::Slider::new(&mut settings.frame.monitor_refresh_rate, 1..=30).text("刷新频率 (Hz)"),
    );
    ui.checkbox(&mut settings.frame.highlight_changes, "变化高亮");
    settings_subheading(ui, "可见列与列宽");
    for column in frame_columns() {
        ui.horizontal(|ui| {
            let mut visible = settings.frame.visible_columns.contains(&column.column);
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
            ui.add_space(12.0);
            ui.add(
                egui::DragValue::new(
                    &mut settings.frame.column_widths[frame_column_index(column.column)],
                )
                .range(32.0..=600.0)
                .suffix(" px"),
            );
        });
    }
}

fn render_chart_settings(ui: &mut Ui, settings: &mut AppSettings) {
    let palette = crate::theme::palette(ui.ctx());
    settings_heading(ui, "图表");
    ui.label(
        egui::RichText::new("这些默认值会应用于新工程，也可在图表工具栏中单独调整。")
            .font(sans_font(11.0, 400))
            .color(palette.text_secondary),
    );
    settings_subheading(ui, "显示");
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
                    ui.selectable_value(&mut settings.chart.time_format, value.into(), label);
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
                ui.selectable_value(&mut settings.chart.view_mode, "overlay".into(), "叠加");
                ui.selectable_value(&mut settings.chart.view_mode, "stacked".into(), "分轨");
            });
    });
    settings_subheading(ui, "曲线与坐标轴");
    ui.checkbox(&mut settings.chart.grid_enabled, "显示网格");
    ui.checkbox(&mut settings.chart.sample_markers, "显示采样点");
    ui.checkbox(&mut settings.chart.snap_to_samples, "吸附到采样点");
    ui.checkbox(&mut settings.chart.y_auto_fit, "Y 轴自动适配");
    ui.add(
        egui::Slider::new(&mut settings.chart.y_axis_viewport_width, 40.0..=160.0).text("Y 轴宽度"),
    );
}

fn render_cache_settings(ui: &mut Ui, settings: &mut AppSettings) {
    let palette = crate::theme::palette(ui.ctx());
    settings_heading(ui, "数据缓存");
    settings_subheading(ui, "内存使用");
    let mut custom_limit = settings.cache.memory_limit_mb.is_some();
    if ui.checkbox(&mut custom_limit, "自定义内存上限").changed() {
        settings.cache.memory_limit_mb = custom_limit.then_some(512);
    }
    if let Some(limit) = &mut settings.cache.memory_limit_mb {
        ui.add(egui::DragValue::new(limit).range(16..=65_536).suffix(" MB"));
    } else {
        ui.label(
            egui::RichText::new("自动（按系统可用内存预算）")
                .font(sans_font(11.0, 400))
                .color(palette.text_secondary),
        );
    }
    settings_subheading(ui, "达到上限时");
    egui::ComboBox::from_id_salt("settings-cache-full-policy")
        .selected_text(cache_policy_label(&settings.cache.full_policy))
        .show_ui(ui, |ui| {
            for (value, label) in [
                ("evict-oldest", "淘汰最旧数据"),
                ("clear-all", "清空缓存"),
                ("stop-measurement", "停止回放并保留缓存"),
            ] {
                ui.selectable_value(&mut settings.cache.full_policy, value.into(), label);
            }
        });
    ui.label(
        egui::RichText::new(
            "无法容纳当前批次时，将停止回放并丢弃该批次；已缓存数据会保留，直到再次播放时清空。",
        )
        .font(sans_font(11.0, 400))
        .color(palette.text_secondary),
    );
}

fn render_log_settings(ui: &mut Ui, settings: &mut AppSettings) {
    let palette = crate::theme::palette(ui.ctx());
    settings_heading(ui, "日志");
    ui.label(
        egui::RichText::new("应用后，等级选择会即时过滤全局 tracing 输出；文件输出尚未接入。")
            .font(sans_font(11.0, 400))
            .color(palette.text_secondary),
    );
    settings_subheading(ui, "日志显示");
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
                ui.selectable_value(&mut settings.log.time_format, "relative".into(), "相对时间");
                ui.selectable_value(&mut settings.log.time_format, "absolute".into(), "绝对时间");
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
    settings_subheading(ui, "日志文件");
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
}

fn render_startup_settings(ui: &mut Ui, settings: &mut AppSettings) {
    settings_heading(ui, "启动");
    ui.checkbox(
        &mut settings.restore_last_project_on_startup,
        "启动时恢复上次工程",
    );
}

fn render_appearance_settings(ui: &mut Ui, settings: &mut AppSettings) {
    let palette = crate::theme::palette(ui.ctx());
    settings_heading(ui, "外观");
    settings_subheading(ui, "主题模式");
    ui.radio_value(
        &mut settings.theme_preference,
        ThemePreference::Dark,
        "深色",
    );
    ui.radio_value(
        &mut settings.theme_preference,
        ThemePreference::Light,
        "浅色",
    );
    ui.radio_value(
        &mut settings.theme_preference,
        ThemePreference::System,
        "跟随系统",
    );
    ui.label(
        egui::RichText::new("应用后立即生效；跟随系统时，会随系统外观变化自动切换。")
            .font(sans_font(11.0, 400))
            .color(palette.text_secondary),
    );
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
        "stop-measurement" => "停止回放并保留缓存",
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

        harness
            .get_by_role_and_label(egui::Role::Button, "帧表")
            .click();
        harness.run();
        harness.get_by_label("自动跟随").click();
        harness.run();
        harness.get_by_label("应用设置").click();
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
        harness
            .get_by_role_and_label(egui::Role::Button, "帧表")
            .click();
        harness.run();
        harness.get_by_label("自动跟随").click();
        harness.run();
        harness.get_by_label("取消").click();
        harness.run();
        drop(harness);

        assert!(draft.is_none());
    }

    #[test]
    fn settings_navigation_and_restore_defaults_cover_all_categories() {
        let mut settings = AppSettings::default();
        settings.frame.auto_scroll = false;
        settings.chart.grid_enabled = false;
        settings.cache.memory_limit_mb = Some(1024);
        settings.log.max_rows = 250;
        settings.restore_last_project_on_startup = true;
        let mut draft = Some(settings);
        let applied = std::cell::RefCell::new(None);
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                if let Some(SettingsAction::Apply(settings)) = render(ui, &mut draft) {
                    applied.replace(Some(settings));
                }
            });

        harness
            .get_by_role_and_label(egui::Role::Button, "图表")
            .click();
        harness.run();
        harness.get_by_label("Y 轴自动适配");
        harness.get_by_label("帧表");
        harness.get_by_label("数据缓存");
        harness.get_by_label("日志");
        harness.get_by_role_and_label(egui::Role::Button, "外观");
        harness
            .get_by_role_and_label(egui::Role::Button, "恢复默认")
            .click();
        harness.run();
        harness.get_by_label("Y 轴自动适配");
        harness.get_by_label("应用设置").click();
        harness.run();
        drop(harness);

        assert_eq!(applied.borrow().as_ref(), Some(&AppSettings::default()));
    }

    #[test]
    fn appearance_settings_apply_system_theme_preference() {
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

        harness
            .get_by_role_and_label(egui::Role::Button, "外观")
            .click();
        harness.run();
        harness.get_by_label("跟随系统").click();
        harness.run();
        harness.get_by_label("应用设置").click();
        harness.run();
        drop(harness);

        assert_eq!(
            applied
                .borrow()
                .as_ref()
                .map(|settings| settings.theme_preference),
            Some(ThemePreference::System)
        );
    }

    #[test]
    fn settings_sidebar_divider_matches_header_and_footer_bounds() {
        let mut draft = Some(AppSettings::default());
        let expected = std::cell::Cell::new(None);
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .with_size([1280.0, 800.0])
            .build_ui(|ui| {
                let content = ui.ctx().content_rect();
                let page_size = egui::vec2(
                    (content.width() * 0.88).min(1200.0),
                    (content.height() * 0.84).min(760.0),
                );
                let left = content.center().x - page_size.x * 0.5;
                let nav_width = (page_size.x * 0.22).clamp(168.0, 220.0);
                expected.set(Some((left + nav_width + 4.0, page_size.x)));
                let _ = render(ui, &mut draft);
            });

        harness.run();
        let (expected_x, page_width) = expected.get().unwrap();
        let shapes = &harness.output().shapes;
        let horizontal_page_edges = shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::epaint::Shape::LineSegment { points, .. }
                    if (points[0].y - points[1].y).abs() < 0.1
                        && (points[0].x - points[1].x).abs() > page_width * 0.9 =>
                {
                    Some(points[0].y)
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        let expected_top = horizontal_page_edges
            .iter()
            .copied()
            .reduce(f32::min)
            .unwrap();
        let expected_bottom = horizontal_page_edges
            .iter()
            .copied()
            .reduce(f32::max)
            .unwrap();
        let line_segments = shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::epaint::Shape::LineSegment { points, .. } => Some(*points),
                _ => None,
            })
            .collect::<Vec<_>>();
        let divider_is_exact = line_segments.iter().any(|points| {
            (points[0].x - expected_x).abs() < 0.5
                && (points[1].x - expected_x).abs() < 0.5
                && (points[0].y.min(points[1].y) - expected_top).abs() < 0.1
                && (points[0].y.max(points[1].y) - expected_bottom).abs() < 0.1
        });

        assert!(
            divider_is_exact,
            "expected divider x={expected_x}, y={expected_top}..{expected_bottom}; lines={line_segments:?}"
        );
    }
}
