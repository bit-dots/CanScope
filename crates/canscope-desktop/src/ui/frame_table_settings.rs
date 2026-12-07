use canscope_app_core::{FrameColumn, FrameSettings, FrameTimeFormat};
use egui::{Align, Align2, Context, Layout, Pos2, Sense, Vec2};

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
        let palette = crate::theme::palette(ctx);
        if !self.open {
            return;
        }

        let Some(draft) = self.draft.as_mut() else {
            self.open = false;
            return;
        };
        let mut apply = false;
        let mut cancel = false;
        let mut close_button = false;
        let available = (ctx.content_rect().size() - Vec2::splat(24.0)).max(Vec2::ZERO);
        let size = Vec2::new(820.0, 640.0).min(available);
        let modal_response = egui::Modal::new(egui::Id::unique(egui::IdSalt::new(
            "frame-table-settings-modal",
        )))
        .backdrop_color(palette.overlay_bg)
        .frame(
            egui::Frame::new()
                .fill(palette.bg_secondary)
                .stroke(egui::Stroke::new(1.0, palette.border))
                .corner_radius(egui::CornerRadius::same(8))
                .inner_margin(egui::Margin::same(0)),
        )
        .show(ctx, |ui| {
            ui.set_min_size(size);
            ui.set_max_size(size);
            ui.spacing_mut().item_spacing = Vec2::ZERO;

            ui.horizontal(|ui| {
                ui.add_space(14.0);
                ui.heading("报文监控设置");
                ui.add_space(ui.available_width() - 50.0);
                if crate::ui::components::icon_button_ghost_with_color(
                    ui,
                    egui_lucide::Lucide::X,
                    15.0,
                    palette.text_secondary,
                    "关闭",
                    palette.bg_tertiary,
                    egui::Stroke::new(1.0, palette.border),
                )
                .clicked()
                {
                    close_button = true;
                }
                ui.add_space(8.0);
            });
            ui.separator();

            let body_height = (ui.available_height() - 52.0).max(0.0);
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(168.0, body_height),
                    Layout::top_down(Align::Min),
                    |nav| {
                        nav.set_min_width(168.0);
                        nav.set_max_width(168.0);
                        nav.set_min_height(body_height);
                        nav.set_max_height(body_height);
                        nav.painter()
                            .rect_filled(nav.max_rect(), 0.0, palette.bg_primary);
                        nav.spacing_mut().item_spacing.y = 3.0;
                        nav.add_space(16.0);
                        for (item, label) in [
                            (Category::Columns, "显示列"),
                            (Category::Time, "时间显示"),
                            (Category::CanId, "CAN ID 显示"),
                            (Category::Behavior, "行为"),
                        ] {
                            let mut clicked = false;
                            nav.horizontal(|row| {
                                row.add_space(10.0);
                                clicked = row
                                    .add_sized(
                                        Vec2::new(148.0, 30.0),
                                        egui::Button::new(label).selected(self.category == item),
                                    )
                                    .clicked();
                            });
                            if clicked {
                                self.category = item;
                            }
                        }
                    },
                );
                ui.separator();
                ui.add_space(26.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(ui.available_width().max(0.0), body_height),
                    Layout::top_down(Align::Min),
                    |content| {
                        content.add_space(22.0);
                        render_category(
                            content,
                            draft,
                            self.category,
                            has_dbc,
                            content.available_width(),
                        );
                    },
                );
            });

            ui.separator();
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                if ui.button("恢复默认").clicked() {
                    let column_widths = draft.column_widths.clone();
                    *draft = FrameSettings::default();
                    draft.column_widths = column_widths;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("确定").clicked() {
                        apply = true;
                    }
                    if ui.button("取消").clicked() {
                        cancel = true;
                    }
                    ui.add_space(8.0);
                });
            });
        });

        if apply {
            if !has_dbc {
                draft
                    .visible_columns
                    .retain(|column| *column != FrameColumn::Name);
            }
            *settings = draft.clone();
        }
        if apply || cancel || close_button || modal_response.should_close() {
            self.open = false;
            self.draft = None;
        }
    }
}

fn render_category(
    ui: &mut egui::Ui,
    settings: &mut FrameSettings,
    category: Category,
    has_dbc: bool,
    width: f32,
) {
    let palette = crate::theme::palette(ui.ctx());
    let title = match category {
        Category::Columns => "显示列",
        Category::Time => "时间显示",
        Category::CanId => "CAN ID 显示",
        Category::Behavior => "行为",
    };
    ui.label(
        egui::RichText::new(title)
            .size(15.0)
            .strong()
            .color(palette.text_primary),
    );
    ui.add_space(18.0);

    match category {
        Category::Columns => {
            let column_width = ((width - 12.0) / 2.0).max(0.0);
            for row in COLUMNS.chunks(2) {
                ui.horizontal(|ui| {
                    for column in row {
                        let mut visible = settings.visible_columns.contains(column);
                        let enabled = has_dbc || *column != FrameColumn::Name;
                        if ui
                            .add_enabled_ui(enabled, |ui| {
                                ui.add_sized(
                                    Vec2::new(column_width, 28.0),
                                    egui::Checkbox::new(&mut visible, column_label(*column)),
                                )
                            })
                            .inner
                            .changed()
                        {
                            if visible {
                                settings.visible_columns.push(*column);
                                settings
                                    .visible_columns
                                    .sort_by_key(|column| column_index(*column));
                            } else {
                                settings
                                    .visible_columns
                                    .retain(|candidate| candidate != column);
                            }
                        }
                        if row.last() != Some(column) {
                            ui.add_space(12.0);
                        }
                    }
                });
                ui.add_space(4.0);
            }
        }
        Category::Time => {
            for format in [
                FrameTimeFormat::Absolute,
                FrameTimeFormat::RelativeToStart,
                FrameTimeFormat::RelativeToPrev,
            ] {
                if ui
                    .add_sized(
                        Vec2::new(width, 32.0),
                        egui::RadioButton::new(
                            settings.time_format == format,
                            time_format_label(format),
                        ),
                    )
                    .clicked()
                {
                    settings.time_format = format;
                }
            }
        }
        Category::CanId => {
            for (format, label) in [("no-prefix", "无前缀 (7E8)"), ("0x", "0x 前缀 (0x7E8)")] {
                if ui
                    .add_sized(
                        Vec2::new(width, 32.0),
                        egui::RadioButton::new(settings.can_id_format == format, label),
                    )
                    .clicked()
                {
                    settings.can_id_format = format.to_string();
                }
            }
        }
        Category::Behavior => {
            render_toggle_row(
                ui,
                width,
                &mut settings.auto_scroll,
                "自动滚动",
                "新帧到达时自动滚动到底部",
            );
            ui.add_space(6.0);
            render_toggle_row(
                ui,
                width,
                &mut settings.highlight_changes,
                "变化字节高亮",
                "相邻帧变化字节短暂闪烁提示",
            );
            ui.add_space(6.0);
            ui.allocate_ui_with_layout(
                Vec2::new(width, 32.0),
                Layout::left_to_right(Align::Center),
                |row| {
                    row.label("监控刷新频率（次/秒）");
                    row.with_layout(Layout::right_to_left(Align::Center), |field| {
                        field.add_sized(
                            Vec2::new(120.0, 28.0),
                            egui::DragValue::new(&mut settings.monitor_refresh_rate).range(1..=30),
                        );
                    });
                },
            );
        }
    }
}

fn render_toggle_row(
    ui: &mut egui::Ui,
    width: f32,
    value: &mut bool,
    title: &str,
    description: &str,
) {
    let palette = crate::theme::palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 44.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *value, title));
    if response.clicked() {
        *value = !*value;
    }

    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(rect, 5.0, palette.bg_tertiary);
    }
    painter.text(
        Pos2::new(rect.left() + 6.0, rect.top() + 6.0),
        Align2::LEFT_TOP,
        title,
        crate::theme::sans_font(13.0, 400),
        palette.text_primary,
    );
    painter.text(
        Pos2::new(rect.left() + 6.0, rect.top() + 24.0),
        Align2::LEFT_TOP,
        description,
        crate::theme::sans_font(11.0, 400),
        palette.text_secondary,
    );

    let switch = egui::Rect::from_min_size(
        Pos2::new(rect.right() - 42.0, rect.center().y - 10.0),
        Vec2::new(36.0, 20.0),
    );
    painter.rect_filled(
        switch,
        10.0,
        if *value {
            palette.accent
        } else {
            palette.border
        },
    );
    painter.circle_filled(
        Pos2::new(
            if *value {
                switch.right() - 10.0
            } else {
                switch.left() + 10.0
            },
            switch.center().y,
        ),
        8.0,
        palette.text_primary,
    );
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
        FrameTimeFormat::Absolute => "绝对时间 (时:分:秒.毫秒)",
        FrameTimeFormat::RelativeToStart => "相对于测量起始时间 (秒)",
        FrameTimeFormat::RelativeToPrev => "相对于上一帧的时间 (秒)",
    }
}
