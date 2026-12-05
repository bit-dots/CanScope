use canscope_app_core::{FrameColumn, FrameSettings, FrameTimeFormat};
use egui::{Align, Context, Layout, Vec2};

const COLUMNS: [FrameColumn; 8] = [
    FrameColumn::Time,
    FrameColumn::Channel,
    FrameColumn::CanId,
    FrameColumn::Name,
    FrameColumn::Type,
    FrameColumn::Direction,
    FrameColumn::Dlc,
    FrameColumn::Data,
];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Category {
    #[default]
    Columns,
    Time,
    CanId,
    Behavior,
}

#[derive(Default)]
pub struct FrameTableSettingsWindow {
    open: bool,
    draft: Option<FrameSettings>,
    category: Category,
}

impl FrameTableSettingsWindow {
    pub fn open(&mut self, settings: &FrameSettings) {
        self.open = true;
        self.draft = Some(settings.clone());
        self.category = Category::Columns;
    }

    #[cfg(test)]
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn render(&mut self, ctx: &Context, settings: &mut FrameSettings, has_dbc: bool) {
        if !self.open {
            return;
        }

        let Self {
            open,
            draft: draft_option,
            category,
        } = self;
        let Some(draft) = draft_option.as_mut() else {
            *open = false;
            return;
        };
        let mut apply = false;
        let mut cancel = false;

        egui::Window::new("报文监控设置")
            .id(egui::Id::unique(egui::IdSalt::new(
                "frame-table-settings-window",
            )))
            .open(open)
            .default_size([720.0, 540.0])
            .min_width(560.0)
            .min_height(360.0)
            .resizable(true)
            .collapsible(false)
            .show(ctx, |ui| {
                let body_height = (ui.available_height() - 44.0).max(300.0);
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(128.0, body_height),
                        Layout::top_down(Align::Min),
                        |nav| {
                            for (item, label) in [
                                (Category::Columns, "显示列"),
                                (Category::Time, "时间显示"),
                                (Category::CanId, "CAN ID 显示"),
                                (Category::Behavior, "行为"),
                            ] {
                                if nav.selectable_label(*category == item, label).clicked() {
                                    *category = item;
                                }
                            }
                        },
                    );
                    ui.separator();
                    ui.allocate_ui_with_layout(
                        Vec2::new((ui.available_width() - 140.0).max(0.0), body_height),
                        Layout::top_down(Align::Min),
                        |content| render_category(content, draft, *category, has_dbc),
                    );
                });

                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("恢复默认").clicked() {
                        let column_widths = draft.column_widths.clone();
                        *draft = FrameSettings::default();
                        draft.column_widths = column_widths;
                    }
                    ui.add_space((ui.available_width() - 190.0).max(0.0));
                    if ui.button("取消").clicked() {
                        cancel = true;
                    }
                    if ui.button("确定").clicked() {
                        apply = true;
                    }
                });
            });

        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            cancel = true;
        }
        if apply {
            if !has_dbc {
                draft
                    .visible_columns
                    .retain(|column| *column != FrameColumn::Name);
            }
            *settings = draft.clone();
        }
        if apply || cancel || !*open {
            *open = false;
            *draft_option = None;
        }
    }
}

fn render_category(
    ui: &mut egui::Ui,
    settings: &mut FrameSettings,
    category: Category,
    has_dbc: bool,
) {
    match category {
        Category::Columns => {
            ui.heading("显示列");
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                for column in COLUMNS {
                    let mut visible = settings.visible_columns.contains(&column);
                    let enabled = has_dbc || column != FrameColumn::Name;
                    if ui
                        .add_enabled(
                            enabled,
                            egui::Checkbox::new(&mut visible, column_label(column)),
                        )
                        .changed()
                    {
                        if visible {
                            settings.visible_columns.push(column);
                            settings
                                .visible_columns
                                .sort_by_key(|column| column_index(*column));
                        } else {
                            settings
                                .visible_columns
                                .retain(|candidate| *candidate != column);
                        }
                    }
                }
            });
        }
        Category::Time => {
            ui.heading("时间显示");
            ui.separator();
            for format in [
                FrameTimeFormat::Absolute,
                FrameTimeFormat::RelativeToStart,
                FrameTimeFormat::RelativeToPrev,
            ] {
                ui.radio_value(&mut settings.time_format, format, time_format_label(format));
            }
        }
        Category::CanId => {
            ui.heading("CAN ID 显示");
            ui.separator();
            ui.radio_value(
                &mut settings.can_id_format,
                "no-prefix".to_string(),
                "无前缀 (7E8)",
            );
            ui.radio_value(
                &mut settings.can_id_format,
                "0x".to_string(),
                "0x 前缀 (0x7E8)",
            );
        }
        Category::Behavior => {
            ui.heading("行为");
            ui.separator();
            ui.checkbox(&mut settings.auto_scroll, "自动滚动");
            ui.checkbox(&mut settings.highlight_changes, "变化字节高亮");
            ui.horizontal(|ui| {
                ui.label("监控刷新频率（次/秒）");
                ui.add(egui::DragValue::new(&mut settings.monitor_refresh_rate).range(1..=30));
            });
        }
    }
}

fn column_label(column: FrameColumn) -> &'static str {
    match column {
        FrameColumn::Time => "时间",
        FrameColumn::Channel => "通道",
        FrameColumn::CanId => "ID",
        FrameColumn::Name => "名称",
        FrameColumn::Type => "类型",
        FrameColumn::Direction => "方向",
        FrameColumn::Dlc => "长度",
        FrameColumn::Data => "数据",
        FrameColumn::Signals => "信号",
    }
}

fn column_index(column: FrameColumn) -> usize {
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

fn time_format_label(format: FrameTimeFormat) -> &'static str {
    match format {
        FrameTimeFormat::Absolute => "绝对时间（时:分:秒.毫秒）",
        FrameTimeFormat::RelativeToStart => "相对于测量起始时间（秒）",
        FrameTimeFormat::RelativeToPrev => "相对于上一帧的时间（秒）",
    }
}
