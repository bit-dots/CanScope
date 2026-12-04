use egui::{CornerRadius, Response, Ui, WidgetText};
use egui_lucide::{Lucide, LucideIcon};

use crate::theme::{
    ACCENT, ACCENT_HOVER, BG_SECONDARY, BG_TERTIARY, ERROR, FOCUS_RING, TEXT_PRIMARY,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum ButtonSize {
    Toolbar,
    Welcome,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputState {
    Normal,
    Focused,
    Error,
    Disabled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadgeKind {
    Can,
    CanFd,
    Brs,
    Rx,
    Tx,
    Error,
    Success,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum ButtonVariant {
    Muted,
    Default,
    Accent,
    Icon,
    Toggle,
    Danger,
    WelcomePrimary,
    WelcomeSecondary,
}

#[allow(dead_code)]
pub fn button(ui: &mut Ui, text: impl Into<WidgetText>, variant: ButtonVariant) -> Response {
    let mut button = egui::Button::new(text)
        .corner_radius(CornerRadius::same(4))
        .min_size(egui::vec2(0.0, 28.0));

    button = match variant {
        ButtonVariant::Muted => button
            .fill(BG_TERTIARY)
            .stroke(egui::Stroke::NONE)
            .sense(egui::Sense::click()),
        ButtonVariant::Default => button.fill(BG_TERTIARY).stroke(egui::Stroke::NONE),
        ButtonVariant::Accent => button.fill(ACCENT).stroke(egui::Stroke::NONE),
        ButtonVariant::Toggle => button
            .fill(ACCENT)
            .stroke(egui::Stroke::new(1.0, ACCENT_HOVER))
            .sense(egui::Sense::click()),
        ButtonVariant::Icon => button
            .fill(BG_SECONDARY)
            .stroke(egui::Stroke::NONE)
            .min_size(egui::vec2(28.0, 28.0)),
        ButtonVariant::Danger => button.fill(ERROR).stroke(egui::Stroke::NONE),
        ButtonVariant::WelcomePrimary => button
            .fill(ACCENT)
            .stroke(egui::Stroke::NONE)
            .min_size(egui::vec2(0.0, 46.0))
            .corner_radius(CornerRadius::same(6)),
        ButtonVariant::WelcomeSecondary => button
            .fill(BG_SECONDARY)
            .stroke(egui::Stroke::new(1.0, crate::theme::BORDER))
            .min_size(egui::vec2(0.0, 46.0))
            .corner_radius(CornerRadius::same(6)),
    };

    let response = ui.add(button);
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(2.0),
            CornerRadius::same(4),
            egui::Stroke::new(2.0, FOCUS_RING),
            egui::StrokeKind::Inside,
        );
    }
    response
}

pub fn icon(icon: Lucide, size: f32) -> LucideIcon {
    icon.size(size).color(TEXT_PRIMARY).stroke_width(2.0)
}

#[allow(dead_code)]
pub fn icon_with_color(icon: Lucide, size: f32, color: egui::Color32) -> LucideIcon {
    icon.size(size).color(color).stroke_width(2.0)
}

pub fn icon_button(ui: &mut Ui, icon: Lucide, size: f32, tooltip: &str, enabled: bool) -> Response {
    let icon = if enabled {
        icon_with_color(icon, size, TEXT_PRIMARY)
    } else {
        icon_with_color(icon, size, crate::theme::TEXT_MUTED)
    };
    let image_button = egui::Button::image(icon.image())
        .corner_radius(CornerRadius::same(4))
        .min_size(egui::vec2(if size >= 20.0 { 32.0 } else { 28.0 }, 28.0));
    ui.add_enabled(enabled, image_button)
        .on_disabled_hover_text(tooltip)
        .on_hover_text(tooltip)
}

pub fn text_input(ui: &mut Ui, value: &mut String, hint: &str, state: InputState) -> Response {
    let edit = egui::TextEdit::singleline(value)
        .hint_text(hint)
        .desired_width(f32::INFINITY);
    if state == InputState::Disabled {
        return ui.add_enabled(false, edit);
    }
    let response = ui.add(edit);
    let border = match state {
        InputState::Error => ERROR,
        InputState::Focused if response.has_focus() => ACCENT,
        _ => crate::theme::BORDER,
    };
    ui.painter().rect_stroke(
        response.rect,
        CornerRadius::same(3),
        egui::Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(2.0),
            CornerRadius::same(3),
            egui::Stroke::new(2.0, FOCUS_RING),
            egui::StrokeKind::Outside,
        );
    }
    response
}

pub fn search_input(ui: &mut Ui, value: &mut String, hint: &str, state: InputState) -> Response {
    ui.horizontal(|ui| {
        ui.add(icon(Lucide::Search, 16.0));
        text_input(ui, value, hint, state)
    })
    .response
}

pub fn checkbox(ui: &mut Ui, checked: &mut bool, text: &str, enabled: bool) -> Response {
    ui.add_enabled(enabled, egui::Checkbox::new(checked, text))
}

pub fn radio(ui: &mut Ui, selected: &mut bool, text: &str, enabled: bool) -> Response {
    let response = ui.add_enabled(enabled, egui::RadioButton::new(*selected, text));
    if response.clicked() {
        *selected = true;
    }
    response
}

pub fn switch(ui: &mut Ui, enabled: &mut bool, text: &str) -> Response {
    ui.checkbox(enabled, text)
}

pub fn combo_box(
    ui: &mut Ui,
    id: egui::Id,
    label: &str,
    selected: &mut String,
    options: &[&str],
) -> Response {
    ui.horizontal(|ui| {
        ui.label(label);
        egui::ComboBox::from_id_salt(id)
            .selected_text(format!("{label}: {selected}"))
            .show_ui(ui, |ui| {
                for option in options {
                    ui.selectable_value(selected, (*option).to_string(), *option);
                }
            })
            .response
    })
    .response
}

pub fn segmented_tabs(ui: &mut Ui, tabs: &[&str], active: &mut usize) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (index, label) in tabs.iter().enumerate() {
            let selected = *active == index;
            let response = ui.selectable_label(selected, *label);
            if response.clicked() {
                *active = index;
            }
        }
    });
}

pub fn toolbar(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    egui::Frame::NONE
        .fill(BG_SECONDARY)
        .stroke(egui::Stroke::new(1.0, crate::theme::BORDER))
        .show(ui, |ui| {
            ui.set_min_height(crate::theme::TOOLBAR_HEIGHT);
            ui.horizontal_centered(add_contents);
        });
}

pub fn filter_bar(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    egui::Frame::NONE
        .fill(BG_SECONDARY)
        .stroke(egui::Stroke::new(1.0, crate::theme::BORDER))
        .show(ui, |ui| {
            ui.set_min_height(crate::theme::FILTER_BAR_HEIGHT);
            ui.horizontal_centered(add_contents);
        });
}

pub fn status_bar(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    egui::Frame::NONE
        .fill(BG_SECONDARY)
        .stroke(egui::Stroke::new(1.0, crate::theme::BORDER))
        .show(ui, |ui| {
            ui.set_min_height(crate::theme::STATUS_BAR_HEIGHT);
            ui.horizontal_centered(add_contents);
        });
}

pub fn badge(ui: &mut Ui, kind: BadgeKind, text: &str) -> Response {
    let (fill, foreground) = match kind {
        BadgeKind::Can | BadgeKind::CanFd | BadgeKind::Brs => {
            (crate::theme::BG_TERTIARY, crate::theme::TEXT_PRIMARY)
        }
        BadgeKind::Rx => (crate::theme::SUCCESS, crate::theme::ACCENT_FOREGROUND),
        BadgeKind::Tx => (crate::theme::ACCENT, crate::theme::ACCENT_FOREGROUND),
        BadgeKind::Error => (crate::theme::ERROR, crate::theme::ACCENT_FOREGROUND),
        BadgeKind::Success => (crate::theme::SUCCESS, crate::theme::ACCENT_FOREGROUND),
    };
    egui::Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(3))
        .inner_margin(egui::Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(
                egui::RichText::new(text)
                    .size(10.0)
                    .color(foreground)
                    .monospace(),
            );
        })
        .response
}

pub fn table_header(ui: &mut Ui, text: &str, width: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 32.0), egui::Sense::click());
    ui.painter().rect_filled(rect, 0.0, BG_SECONDARY);
    ui.painter().hline(
        rect.left()..=rect.right(),
        rect.bottom(),
        egui::Stroke::new(2.0, crate::theme::BORDER),
    );
    ui.painter().text(
        rect.left_center() + egui::vec2(12.0, 0.0),
        egui::Align2::LEFT_CENTER,
        text,
        crate::theme::sans_font(13.0, 600),
        crate::theme::TEXT_PRIMARY,
    );
    response
}

pub fn table_row(ui: &mut Ui, height: f32, selected: bool, add_contents: impl FnOnce(&mut Ui)) {
    let rect = ui.available_rect_before_wrap();
    let row_rect = egui::Rect::from_min_size(rect.left_top(), egui::vec2(rect.width(), height));
    let fill = if selected {
        crate::theme::ACCENT.gamma_multiply(0.10)
    } else {
        crate::theme::BG_PRIMARY
    };
    ui.painter().rect_filled(row_rect, 0.0, fill);
    ui.allocate_exact_size(egui::vec2(row_rect.width(), height), egui::Sense::click());
    ui.horizontal_top(add_contents);
}

#[allow(dead_code)]
pub fn dialog(
    ctx: &egui::Context,
    id: egui::Id,
    title: &str,
    open: &mut bool,
    width: f32,
    height: f32,
    add_contents: impl FnOnce(&mut Ui),
) {
    egui::Window::new(title)
        .id(id)
        .open(open)
        .collapsible(false)
        .resizable(true)
        .fixed_size(egui::vec2(width, height))
        .frame(
            egui::Frame::window(ctx.global_style().as_ref())
                .fill(BG_SECONDARY)
                .stroke(egui::Stroke::new(1.0, crate::theme::BORDER))
                .corner_radius(CornerRadius::same(6)),
        )
        .show(ctx, |ui| {
            ui.set_min_width(width);
            egui::ScrollArea::vertical()
                .max_height(height - 64.0)
                .show(ui, add_contents);
        });
}

#[derive(Clone)]
#[allow(dead_code)]
pub struct ContextMenuItem {
    pub label: String,
    pub icon: Option<Lucide>,
    pub enabled: bool,
    pub separator: bool,
}

#[allow(dead_code)]
pub fn context_menu(
    ctx: &egui::Context,
    id: egui::Id,
    pos: egui::Pos2,
    open: &mut bool,
    items: &[ContextMenuItem],
) -> Option<usize> {
    if !*open {
        return None;
    }
    if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
        *open = false;
        return None;
    }
    let mut clicked = None;
    let area = egui::Area::new(id)
        .fixed_pos(pos)
        .order(egui::Order::Foreground)
        .constrain(true)
        .show(ctx, |ui| {
            egui::Frame::popup(ctx.global_style().as_ref())
                .fill(BG_TERTIARY)
                .stroke(egui::Stroke::new(1.0, crate::theme::BORDER))
                .inner_margin(egui::Margin::same(4))
                .corner_radius(CornerRadius::same(6))
                .show(ui, |ui| {
                    ui.set_min_width(180.0);
                    for (index, item) in items.iter().enumerate() {
                        if item.separator {
                            ui.separator();
                            continue;
                        }
                        ui.horizontal(|ui| {
                            if let Some(icon) = item.icon {
                                ui.add(icon_with_color(icon, 16.0, crate::theme::TEXT_SECONDARY));
                            }
                            let response = ui.add_enabled(
                                item.enabled,
                                egui::Button::new(&item.label)
                                    .frame(false)
                                    .min_size(egui::vec2(172.0, 24.0)),
                            );
                            if response.clicked() {
                                clicked = Some(index);
                                *open = false;
                            }
                        });
                    }
                });
        });
    let pointer_pos = ctx.input(|input| input.pointer.latest_pos());
    if ctx.input(|input| input.pointer.primary_pressed())
        && let Some(pointer_pos) = pointer_pos
        && !area.response.rect.contains(pointer_pos)
    {
        *open = false;
    }
    clicked
}

#[allow(dead_code)]
pub fn toast(ctx: &egui::Context, id: egui::Id, kind: BadgeKind, message: &str) {
    let color = match kind {
        BadgeKind::Error => ERROR,
        BadgeKind::Success => crate::theme::SUCCESS,
        BadgeKind::Can | BadgeKind::CanFd | BadgeKind::Brs | BadgeKind::Rx | BadgeKind::Tx => {
            crate::theme::ACCENT
        }
    };
    let screen = ctx.content_rect();
    egui::Area::new(id)
        .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-12.0, -12.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            let _ = screen;
            egui::Frame::popup(ctx.global_style().as_ref())
                .fill(BG_SECONDARY)
                .stroke(egui::Stroke::new(1.0, crate::theme::BORDER))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.painter().circle_filled(
                            ui.available_rect_before_wrap().left_center(),
                            4.0,
                            color,
                        );
                        ui.add_space(12.0);
                        ui.label(message);
                    });
                });
        });
}

pub fn render_gallery(ui: &mut Ui) {
    ui.heading("UI 组件 Gallery");
    ui.add_space(8.0);

    ui.horizontal(|ui| {
        button(ui, "Muted", ButtonVariant::Muted);
        button(ui, "Default", ButtonVariant::Default);
        button(ui, "Accent", ButtonVariant::Accent);
        button(ui, "Toggle", ButtonVariant::Toggle);
        button(ui, "Icon", ButtonVariant::Icon);
        button(ui, "Danger", ButtonVariant::Danger);
        button(ui, "Welcome Primary", ButtonVariant::WelcomePrimary);
        button(ui, "Welcome Secondary", ButtonVariant::WelcomeSecondary);
        if ui.add(icon(Lucide::X, 16.0)).clicked() {}
    });

    ui.add_space(12.0);
    ui.label("IconButton");
    ui.horizontal(|ui| {
        icon_button(ui, Lucide::Search, 16.0, "搜索", true);
        icon_button(ui, Lucide::Trash, 16.0, "清空", false);
    });

    let mut text = "示例文本".to_string();
    let mut search = String::new();
    let mut checked = true;
    let mut switched = false;
    let mut radio_selected = true;
    let mut selected_tab = 0;
    let mut selected = "CAN".to_string();

    ui.add_space(12.0);
    ui.label("输入与选择");
    text_input(ui, &mut text, "默认输入", InputState::Normal);
    text_input(ui, &mut text, "聚焦输入", InputState::Focused);
    text_input(ui, &mut text, "错误输入", InputState::Error);
    search_input(ui, &mut search, "搜索报文", InputState::Normal);
    checkbox(ui, &mut checked, "复选框", true);
    radio(ui, &mut radio_selected, "单选项", true);
    switch(ui, &mut switched, "开关");
    combo_box(
        ui,
        egui::Id::unique("component-gallery-combo"),
        "类型",
        &mut selected,
        &["CAN", "CAN FD", "BRS"],
    );
    segmented_tabs(ui, &["项目", "网络"], &mut selected_tab);

    ui.add_space(12.0);
    toolbar(ui, |ui| {
        ui.label("Toolbar");
        icon_button(ui, Lucide::ListFilter, 16.0, "过滤", true);
    });
    filter_bar(ui, |ui| {
        ui.label("FilterBar");
    });
    status_bar(ui, |ui| {
        ui.label("StatusBar");
    });

    ui.add_space(12.0);
    ui.label("徽标与表格");
    ui.horizontal(|ui| {
        badge(ui, BadgeKind::Can, "CAN");
        badge(ui, BadgeKind::CanFd, "CAN FD");
        badge(ui, BadgeKind::Brs, "BRS");
        badge(ui, BadgeKind::Rx, "RX");
        badge(ui, BadgeKind::Tx, "TX");
        badge(ui, BadgeKind::Error, "ERROR");
        badge(ui, BadgeKind::Success, "OK");
    });
    ui.horizontal(|ui| {
        table_header(ui, "时间", 120.0);
        table_header(ui, "ID", 72.0);
    });
    table_row(ui, crate::theme::TABLE_ROW_HEIGHT, false, |ui| {
        ui.label("12:00:00");
        ui.label("0x7E8");
    });

    ui.add_space(12.0);
    ui.label("状态色");
    ui.horizontal(|ui| {
        ui.colored_label(crate::theme::SUCCESS, "Success");
        ui.colored_label(crate::theme::WARNING, "Warning");
        ui.colored_label(crate::theme::ERROR, "Error");
    });

    ui.add_space(12.0);
    ui.label("文本与数据字体");
    ui.label(egui::RichText::new("IBM Plex Sans / 中文正文").text_style(egui::TextStyle::Body));
    ui.label(egui::RichText::new("7E8  12  FF").text_style(egui::TextStyle::Monospace));
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn button_variants_render_and_click() {
        let mut clicked = false;
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            if button(ui, "Accent", ButtonVariant::Accent).clicked() {
                clicked = true;
            }
            button(ui, "Muted", ButtonVariant::Muted);
            button(ui, "Danger", ButtonVariant::Danger);
        });

        harness.get_by_label("Accent").click();
        harness.run();
        drop(harness);
        assert!(clicked);
    }

    #[test]
    fn icon_helper_defaults_to_lucide_stroke_and_size() {
        let icon = icon(Lucide::X, 16.0);
        assert_eq!(icon.icon_id(), Lucide::X);
        assert!(icon.svg().contains("stroke-width=\"2\""));
    }

    #[test]
    fn component_gallery_renders_all_core_groups() {
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(render_gallery);

        harness.run();
        let snapshot = format!("{:#?}", harness.output().shapes);
        let snapshot_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/snapshots/u1_component_gallery.txt");
        if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
            if let Some(parent) = snapshot_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::write(&snapshot_path, &snapshot).expect("write component gallery snapshot");
        } else {
            let baseline = std::fs::read_to_string(&snapshot_path)
                .expect("missing u1_component_gallery.txt; run UPDATE_SNAPSHOTS=1");
            assert_eq!(snapshot, baseline, "component gallery snapshot changed");
        }
    }

    #[test]
    fn input_checkbox_switch_and_tabs_update_state() {
        let mut text = String::new();
        let mut checked = false;
        let mut switched = false;
        let mut active = 0;
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            text_input(ui, &mut text, "输入", InputState::Normal);
            checkbox(ui, &mut checked, "复选框", true);
            switch(ui, &mut switched, "开关");
            segmented_tabs(ui, &["项目", "网络"], &mut active);
        });

        harness.run();
        harness.get_by_label("复选框").click();
        harness.get_by_label("开关").click();
        harness.get_by_label("网络").click();
        harness.run();
        drop(harness);

        assert!(checked);
        assert!(switched);
        assert_eq!(active, 1);
    }

    #[test]
    fn context_menu_stays_hidden_when_closed() {
        let mut open = false;
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            let items = vec![ContextMenuItem {
                label: "打开".into(),
                icon: Some(Lucide::FolderOpen),
                enabled: true,
                separator: false,
            }];
            assert!(
                context_menu(
                    ui.ctx(),
                    egui::Id::unique("closed-context-menu"),
                    egui::pos2(20.0, 20.0),
                    &mut open,
                    &items,
                )
                .is_none()
            );
        });

        harness.run();
    }
}
