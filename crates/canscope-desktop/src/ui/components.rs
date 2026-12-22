use canscope_app_core::LoadState;
use egui::{CornerRadius, Response, Ui, WidgetText};
use egui_lucide::{Lucide, LucideIcon};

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
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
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
    button_impl(ui, None, text, variant, None)
}

#[allow(dead_code)]
pub fn button_with_icon(
    ui: &mut Ui,
    icon_id: Lucide,
    text: impl Into<WidgetText>,
    variant: ButtonVariant,
) -> Response {
    button_impl(
        ui,
        Some(icon(ui, icon_id, 18.0).image()),
        text,
        variant,
        None,
    )
}

pub fn button_with_icon_sized(
    ui: &mut Ui,
    icon_id: Lucide,
    text: &str,
    variant: ButtonVariant,
    size: egui::Vec2,
) -> Response {
    let palette = crate::theme::palette(ui.ctx());
    let icon_color = if variant == ButtonVariant::WelcomePrimary {
        palette.accent_foreground
    } else {
        palette.text_primary
    };
    button_impl(
        ui,
        Some(icon_with_color(icon_id, 18.0, icon_color).image()),
        text,
        variant,
        Some(size),
    )
}

fn button_impl(
    ui: &mut Ui,
    image: Option<egui::Image<'static>>,
    text: impl Into<WidgetText>,
    variant: ButtonVariant,
    size: Option<egui::Vec2>,
) -> Response {
    let palette = crate::theme::palette(ui.ctx());
    let text = text.into();
    let text = if matches!(
        variant,
        ButtonVariant::Accent | ButtonVariant::WelcomePrimary
    ) {
        text.color(palette.accent_foreground)
    } else {
        text
    };
    let hovered = size.is_some_and(|size| {
        let rect = ui.available_rect_before_wrap();
        let button_rect = egui::Rect::from_min_size(rect.min, size);
        ui.ctx().input(|input| {
            input
                .pointer
                .hover_pos()
                .is_some_and(|pointer_pos| button_rect.contains(pointer_pos))
        })
    });
    let mut button = match image {
        Some(image) => egui::Button::image_and_text(image, text),
        None => egui::Button::new(text),
    }
    .corner_radius(CornerRadius::same(4))
    .min_size(egui::vec2(0.0, 28.0));

    button = match variant {
        ButtonVariant::Muted => button
            .fill(palette.bg_tertiary)
            .stroke(egui::Stroke::NONE)
            .sense(egui::Sense::click()),
        ButtonVariant::Default | ButtonVariant::Accent => button.stroke(egui::Stroke::NONE),
        ButtonVariant::Toggle => button
            .fill(palette.accent)
            .stroke(egui::Stroke::new(1.0, palette.accent_hover))
            .sense(egui::Sense::click()),
        ButtonVariant::Icon => button
            .fill(palette.bg_secondary)
            .stroke(egui::Stroke::NONE)
            .min_size(egui::vec2(28.0, 28.0)),
        ButtonVariant::Danger => button.fill(palette.error).stroke(egui::Stroke::NONE),
        ButtonVariant::WelcomePrimary => button
            .fill(if hovered {
                palette.accent_hover
            } else {
                palette.accent
            })
            .stroke(egui::Stroke::NONE)
            .min_size(egui::vec2(0.0, 46.0))
            .corner_radius(CornerRadius::same(6)),
        ButtonVariant::WelcomeSecondary => button
            .fill(if hovered {
                palette.bg_tertiary
            } else {
                palette.bg_secondary
            })
            .stroke(egui::Stroke::new(1.0, palette.border))
            .min_size(egui::vec2(0.0, 46.0))
            .corner_radius(CornerRadius::same(6)),
    };

    let response = ui
        .scope(|ui| {
            if matches!(variant, ButtonVariant::Default | ButtonVariant::Accent) {
                let widgets = &mut ui.visuals_mut().widgets;
                let (inactive_fill, hovered_fill, active_fill) = match variant {
                    ButtonVariant::Default => (
                        palette.bg_tertiary,
                        palette.bg_secondary,
                        palette.bg_primary,
                    ),
                    _ => (
                        palette.accent,
                        palette.accent_hover,
                        palette.accent.gamma_multiply(0.88),
                    ),
                };
                widgets.inactive.bg_fill = inactive_fill;
                widgets.inactive.weak_bg_fill = inactive_fill;
                widgets.hovered.bg_fill = hovered_fill;
                widgets.hovered.weak_bg_fill = hovered_fill;
                widgets.active.bg_fill = active_fill;
                widgets.active.weak_bg_fill = active_fill;
                widgets.hovered.fg_stroke.color = palette.text_primary;
                widgets.active.fg_stroke.color = palette.text_primary;
            }
            if let Some(size) = size {
                ui.add_sized(size, button)
            } else {
                ui.add(button)
            }
        })
        .inner;
    if response.has_focus() {
        let radius = if matches!(
            variant,
            ButtonVariant::WelcomePrimary | ButtonVariant::WelcomeSecondary
        ) {
            6
        } else {
            4
        };
        ui.painter().rect_stroke(
            response.rect.expand(2.0),
            CornerRadius::same(radius),
            egui::Stroke::new(2.0, palette.focus_ring),
            egui::StrokeKind::Inside,
        );
    }
    response
}

pub(crate) const SETTINGS_MODAL_FOOTER_HEIGHT: f32 = 52.0;
pub(crate) const SETTINGS_MODAL_NAV_WIDTH: f32 = 176.0;
const SETTINGS_WINDOW_DEFAULT_SIZE: egui::Vec2 = egui::vec2(900.0, 640.0);
const SETTINGS_WINDOW_MIN_SIZE: egui::Vec2 = egui::vec2(720.0, 520.0);

pub(crate) struct SettingsModalFooterResponse {
    pub reset_clicked: bool,
    pub cancel_clicked: bool,
    pub confirm_clicked: bool,
}

struct ModalWindowHeaderResponse {
    close_clicked: bool,
    rect: egui::Rect,
}

pub(crate) fn modal_window_frame(ctx: &egui::Context) -> egui::Frame {
    let palette = crate::theme::palette(ctx);
    egui::Frame::new()
        .fill(palette.bg_secondary)
        .stroke(egui::Stroke::new(1.0, palette.border))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::same(0))
}

fn modal_window_header(ui: &mut Ui, id: egui::Id, title: &str) -> ModalWindowHeaderResponse {
    let palette = crate::theme::palette(ui.ctx());
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 36.0), egui::Sense::hover());
    ui.painter().rect_filled(
        rect,
        egui::CornerRadius {
            nw: 5,
            ne: 5,
            sw: 0,
            se: 0,
        },
        palette.bg_secondary,
    );
    ui.painter().text(
        rect.left_center() + egui::vec2(12.0, 0.0),
        egui::Align2::LEFT_CENTER,
        title,
        crate::theme::sans_font(12.0, 600),
        palette.text_primary,
    );
    let drag_rect =
        egui::Rect::from_min_max(rect.min, egui::pos2(rect.right() - 44.0, rect.bottom()));
    ui.interact(drag_rect, id.with("drag"), egui::Sense::drag());

    let close_rect = egui::Rect::from_center_size(
        egui::pos2(rect.right() - 24.0, rect.center().y),
        egui::vec2(24.0, 24.0),
    );
    let close_response = ui.interact(close_rect, id.with("close"), egui::Sense::click());
    if close_response.hovered() {
        ui.painter()
            .rect_filled(close_rect, CornerRadius::same(4), palette.bg_tertiary);
    }
    ui.put(
        close_rect.shrink(5.0),
        icon_with_color(Lucide::X, 14.0, palette.text_secondary),
    );
    close_response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "关闭"));

    ui.painter().hline(
        rect.x_range(),
        rect.bottom(),
        egui::Stroke::new(1.0, palette.border),
    );

    ModalWindowHeaderResponse {
        close_clicked: close_response.clicked(),
        rect,
    }
}

pub(crate) fn settings_modal_window(
    ctx: &egui::Context,
    id: egui::Id,
    title: &str,
    add_contents: impl FnOnce(&mut Ui, f32),
) -> bool {
    let palette = crate::theme::palette(ctx);
    let available_size =
        (ctx.content_rect().size() - egui::Vec2::splat(16.0)).max(egui::Vec2::ZERO);
    let default_size = SETTINGS_WINDOW_DEFAULT_SIZE.min(available_size);
    let min_size = SETTINGS_WINDOW_MIN_SIZE.min(default_size);
    let initial_pos = ctx.content_rect().center() - default_size * 0.5;
    let window_id = id.with("window");
    let drag_id = id.with("header").with("drag");
    let current_pos = ctx
        .memory(|memory| memory.area_rect(window_id).map(|rect| rect.min))
        .unwrap_or(initial_pos);
    let current_pos = if ctx
        .read_response(drag_id)
        .is_some_and(|response| response.dragged())
    {
        current_pos + ctx.input(|input| input.pointer.delta())
    } else {
        current_pos
    };
    let mut open = true;
    let mut close_clicked = false;

    let response = egui::Modal::new(id.with("modal"))
        .backdrop_color(palette.overlay_bg)
        .show(ctx, |_modal_ui| {
            egui::Window::new(title)
                .id(window_id)
                .open(&mut open)
                .order(egui::Order::Foreground)
                .title_bar(false)
                .collapsible(false)
                .movable(false)
                .resizable(true)
                .constrain(true)
                .default_pos(initial_pos)
                .current_pos(current_pos)
                .default_size(default_size)
                .min_size(min_size)
                .max_size(available_size)
                .frame(modal_window_frame(ctx))
                .show(ctx, |ui| {
                    ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                    let header = modal_window_header(ui, id.with("header"), title);
                    close_clicked = header.close_clicked;
                    add_contents(ui, header.rect.bottom());
                });
        });
    !open || close_clicked || response.should_close()
}

pub(crate) fn settings_modal_nav_item(
    ui: &mut Ui,
    id: egui::Id,
    label: &str,
    selected: bool,
) -> Response {
    let palette = crate::theme::palette(ui.ctx());
    let available = ui.available_rect_before_wrap();
    let item_rect = egui::Rect::from_min_size(
        available.min + egui::vec2(10.0, 0.0),
        egui::vec2((available.width() - 20.0).max(0.0), 34.0),
    );
    let response = ui.interact(item_rect, id, egui::Sense::click());
    if selected {
        ui.painter()
            .rect_filled(item_rect, CornerRadius::same(4), palette.bg_tertiary);
        ui.painter().rect_filled(
            egui::Rect::from_center_size(
                egui::pos2(item_rect.left() + 2.0, item_rect.center().y),
                egui::vec2(2.0, 18.0),
            ),
            CornerRadius::same(1),
            palette.accent,
        );
    } else if response.hovered() {
        ui.painter()
            .rect_filled(item_rect, CornerRadius::same(4), palette.bg_secondary);
    }
    ui.painter().text(
        egui::pos2(item_rect.left() + 14.0, item_rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        crate::theme::sans_font(12.0, if selected { 600 } else { 400 }),
        if selected {
            palette.text_primary
        } else {
            palette.text_secondary
        },
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    ui.advance_cursor_after_rect(egui::Rect::from_min_size(
        available.min,
        egui::vec2(available.width(), 34.0),
    ));
    ui.add_space(4.0);
    response
}

pub(crate) fn settings_modal_footer(
    ui: &mut Ui,
    confirm_label: &str,
    divider_x: f32,
    divider_top: f32,
) -> SettingsModalFooterResponse {
    settings_modal_footer_with_accessible_label(
        ui,
        confirm_label,
        None,
        true,
        true,
        divider_x,
        divider_top,
    )
}

fn settings_modal_action_button(ui: &mut Ui, label: &str, primary: bool) -> Response {
    let palette = crate::theme::palette(ui.ctx());
    let (
        inactive_fill,
        hovered_fill,
        active_fill,
        inactive_stroke,
        hovered_stroke,
        active_stroke,
        text,
    ) = if primary {
        (
            palette.accent,
            palette.accent_hover,
            palette.accent.gamma_multiply(0.88),
            egui::Stroke::new(1.0, palette.accent),
            egui::Stroke::new(1.0, palette.accent_hover),
            egui::Stroke::new(1.0, palette.accent),
            palette.accent_foreground,
        )
    } else {
        (
            palette.bg_secondary,
            palette.bg_tertiary,
            palette.bg_primary,
            egui::Stroke::new(1.0, palette.border),
            egui::Stroke::new(1.0, palette.border),
            egui::Stroke::new(1.0, palette.accent),
            palette.text_primary,
        )
    };

    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        widgets.inactive.bg_fill = inactive_fill;
        widgets.inactive.weak_bg_fill = inactive_fill;
        widgets.inactive.bg_stroke = inactive_stroke;
        widgets.hovered.bg_fill = hovered_fill;
        widgets.hovered.weak_bg_fill = hovered_fill;
        widgets.hovered.bg_stroke = hovered_stroke;
        widgets.active.bg_fill = active_fill;
        widgets.active.weak_bg_fill = active_fill;
        widgets.active.bg_stroke = active_stroke;
        ui.add(
            egui::Button::new(
                egui::RichText::new(label)
                    .font(crate::theme::sans_font(11.0, 500))
                    .color(text),
            )
            .min_size(egui::vec2(0.0, 26.0))
            .corner_radius(CornerRadius::same(4)),
        )
    })
    .inner
}

pub(crate) fn settings_modal_footer_with_accessible_label(
    ui: &mut Ui,
    confirm_label: &str,
    confirm_accessible_label: Option<&str>,
    reset_enabled: bool,
    confirm_enabled: bool,
    divider_x: f32,
    divider_top: f32,
) -> SettingsModalFooterResponse {
    let palette = crate::theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), SETTINGS_MODAL_FOOTER_HEIGHT),
        egui::Sense::hover(),
    );
    ui.painter().hline(
        rect.x_range(),
        rect.top(),
        egui::Stroke::new(1.0, palette.border),
    );
    ui.painter().vline(
        divider_x,
        divider_top..=rect.top(),
        egui::Stroke::new(1.0, palette.border),
    );

    let mut footer = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    footer.add_space(16.0);
    let reset_clicked = footer
        .add_enabled_ui(reset_enabled, |ui| {
            settings_modal_action_button(ui, "恢复默认", false)
        })
        .inner
        .clicked();
    let mut cancel_clicked = false;
    let mut confirm_clicked = false;
    footer.with_layout(
        egui::Layout::right_to_left(egui::Align::Center),
        |actions| {
            actions.add_space(12.0);
            let confirm = actions
                .add_enabled_ui(confirm_enabled, |ui| {
                    settings_modal_action_button(ui, confirm_label, true)
                })
                .inner;
            if let Some(label) = confirm_accessible_label {
                confirm.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, confirm_enabled, label)
                });
            }
            confirm_clicked = confirm.clicked();
            actions.add_space(8.0);
            cancel_clicked = settings_modal_action_button(actions, "取消", false).clicked();
            actions.add_space(8.0);
        },
    );

    SettingsModalFooterResponse {
        reset_clicked,
        cancel_clicked,
        confirm_clicked,
    }
}

pub fn icon(ui: &Ui, icon: Lucide, size: f32) -> LucideIcon {
    icon.size(size)
        .color(crate::theme::palette(ui.ctx()).text_primary)
        .stroke_width(2.0)
}

#[allow(dead_code)]
pub fn icon_with_color(icon: Lucide, size: f32, color: egui::Color32) -> LucideIcon {
    icon.size(size).color(color).stroke_width(2.0)
}

pub fn icon_button(ui: &mut Ui, icon: Lucide, size: f32, tooltip: &str, enabled: bool) -> Response {
    let palette = crate::theme::palette(ui.ctx());
    let icon = if enabled {
        icon_with_color(icon, size, palette.text_primary)
    } else {
        icon_with_color(icon, size, palette.text_muted)
    };
    icon_button_image(ui, icon, size, tooltip, enabled)
}

pub(crate) fn statusbar_icon_button(
    ui: &mut Ui,
    icon: Lucide,
    label: &str,
    color: egui::Color32,
    badge: bool,
) -> Response {
    let palette = crate::theme::palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(24.0), egui::Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(3), palette.bg_tertiary);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius::same(3),
            egui::Stroke::new(2.0, palette.focus_ring),
            egui::StrokeKind::Inside,
        );
    }
    ui.put(
        egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(14.0)),
        icon_with_color(icon, 14.0, color),
    );
    if badge {
        ui.painter().circle_filled(
            rect.right_bottom() - egui::Vec2::splat(4.0),
            2.5,
            palette.warning,
        );
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    response.on_hover_text(label)
}

pub fn icon_button_with_color(
    ui: &mut Ui,
    icon: Lucide,
    size: f32,
    color: egui::Color32,
    tooltip: &str,
) -> Response {
    icon_button_image(ui, icon_with_color(icon, size, color), size, tooltip, true)
}

pub fn icon_button_ghost_with_color(
    ui: &mut Ui,
    icon: Lucide,
    size: f32,
    color: egui::Color32,
    tooltip: &str,
    hover_fill: egui::Color32,
    hover_stroke: egui::Stroke,
) -> Response {
    let palette = crate::theme::palette(ui.ctx());
    ui.scope(|ui| {
        let visuals = &mut ui.visuals_mut().widgets;
        visuals.inactive.bg_fill = egui::Color32::TRANSPARENT;
        visuals.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
        visuals.inactive.bg_stroke = egui::Stroke::NONE;
        visuals.hovered.bg_fill = hover_fill;
        visuals.hovered.weak_bg_fill = hover_fill;
        visuals.hovered.bg_stroke = hover_stroke;
        visuals.active.bg_fill = hover_fill;
        visuals.active.weak_bg_fill = hover_fill;
        visuals.active.bg_stroke = hover_stroke;

        let response =
            icon_button_image(ui, icon_with_color(icon, size, color), size, tooltip, true);
        if response.has_focus() {
            ui.painter().rect_stroke(
                response.rect.expand(2.0),
                CornerRadius::same(4),
                egui::Stroke::new(2.0, palette.focus_ring),
                egui::StrokeKind::Inside,
            );
        }
        response
    })
    .inner
}

fn icon_button_image(
    ui: &mut Ui,
    icon: LucideIcon,
    size: f32,
    tooltip: &str,
    enabled: bool,
) -> Response {
    let image_button = egui::Button::image(icon.image())
        .corner_radius(CornerRadius::same(4))
        .min_size(egui::vec2(if size >= 20.0 { 32.0 } else { 28.0 }, 28.0));
    let response = ui.add_enabled(enabled, image_button);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tooltip));
    response
        .on_disabled_hover_text(tooltip)
        .on_hover_text(tooltip)
}

pub fn text_input(ui: &mut Ui, value: &mut String, hint: &str, state: InputState) -> Response {
    let palette = crate::theme::palette(ui.ctx());
    let edit = egui::TextEdit::singleline(value)
        .hint_text(hint)
        .desired_width(f32::INFINITY);
    if state == InputState::Disabled {
        return ui.add_enabled(false, edit);
    }
    let response = ui.add(edit);
    let border = match state {
        InputState::Error => palette.error,
        InputState::Focused => palette.accent,
        _ => palette.border,
    };
    ui.painter().rect_stroke(
        response.rect,
        CornerRadius::same(3),
        egui::Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    if state == InputState::Focused || response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(2.0),
            CornerRadius::same(3),
            egui::Stroke::new(2.0, palette.focus_ring),
            egui::StrokeKind::Outside,
        );
    }
    response
}

pub fn search_input(ui: &mut Ui, value: &mut String, hint: &str, state: InputState) -> Response {
    ui.horizontal(|ui| {
        ui.add(icon(ui, Lucide::Search, 16.0));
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
    let palette = crate::theme::palette(ui.ctx());
    ui.horizontal(|ui| {
        let (track_rect, response) =
            ui.allocate_exact_size(egui::vec2(32.0, 18.0), egui::Sense::click());
        let track_color = if *enabled {
            palette.accent
        } else {
            palette.bg_tertiary
        };
        ui.painter()
            .rect_filled(track_rect, CornerRadius::same(9), track_color);
        let knob_x = if *enabled {
            track_rect.right() - 9.0
        } else {
            track_rect.left() + 9.0
        };
        ui.painter().circle_filled(
            egui::pos2(knob_x, track_rect.center().y),
            7.0,
            palette.text_primary,
        );
        let label_response = ui.add(egui::Label::new(text).sense(egui::Sense::click()));
        if response.clicked() || label_response.clicked() {
            *enabled = !*enabled;
        }
        response.union(label_response)
    })
    .inner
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
            .selected_text(selected.as_str())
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
    let palette = crate::theme::palette(ui.ctx());
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (index, label) in tabs.iter().enumerate() {
            let selected = *active == index;
            let galley = ui.painter().layout_no_wrap(
                (*label).to_owned(),
                crate::theme::sans_font(13.0, 500),
                palette.text_primary,
            );
            let size = egui::vec2(galley.size().x + 16.0, 32.0);
            let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
            if selected {
                ui.painter().rect_filled(
                    rect,
                    CornerRadius {
                        nw: 4,
                        ne: 4,
                        sw: 0,
                        se: 0,
                    },
                    palette.bg_tertiary,
                );
                ui.painter().hline(
                    rect.left()..=rect.right(),
                    rect.bottom() - 1.0,
                    egui::Stroke::new(2.0, palette.accent),
                );
            }
            let response = ui.put(
                rect,
                egui::Label::new(
                    egui::RichText::new(*label)
                        .font(crate::theme::sans_font(13.0, 500))
                        .color(if selected {
                            palette.text_primary
                        } else {
                            palette.text_secondary
                        }),
                )
                .halign(egui::Align::Center)
                .sense(egui::Sense::click()),
            );
            if response.clicked() {
                *active = index;
            }
        }
    });
}

pub fn toolbar(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    let palette = crate::theme::palette(ui.ctx());
    egui::Frame::NONE
        .fill(palette.bg_secondary)
        .stroke(egui::Stroke::new(1.0, palette.border))
        .show(ui, |ui| {
            ui.set_min_height(crate::theme::TOOLBAR_HEIGHT);
            ui.horizontal_centered(add_contents);
        });
}

pub fn filter_bar(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    let palette = crate::theme::palette(ui.ctx());
    egui::Frame::NONE
        .fill(palette.bg_secondary)
        .stroke(egui::Stroke::new(1.0, palette.border))
        .show(ui, |ui| {
            ui.set_min_height(crate::theme::FILTER_BAR_HEIGHT);
            ui.horizontal_centered(add_contents);
        });
}

pub fn status_bar(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    let palette = crate::theme::palette(ui.ctx());
    egui::Frame::NONE
        .fill(palette.bg_secondary)
        .stroke(egui::Stroke::new(1.0, palette.border))
        .show(ui, |ui| {
            ui.set_min_height(crate::theme::STATUS_BAR_HEIGHT);
            ui.horizontal_centered(add_contents);
        });
}

pub fn badge(ui: &mut Ui, kind: BadgeKind, text: &str) -> Response {
    let palette = crate::theme::palette(ui.ctx());
    let (fill, foreground) = match kind {
        BadgeKind::Can | BadgeKind::CanFd | BadgeKind::Brs => {
            (palette.bg_tertiary, palette.text_primary)
        }
        BadgeKind::Rx => (palette.success, palette.accent_foreground),
        BadgeKind::Tx => (palette.accent, palette.accent_foreground),
        BadgeKind::Error => (palette.error, palette.accent_foreground),
        BadgeKind::Success => (palette.success, palette.accent_foreground),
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
    let palette = crate::theme::palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 32.0), egui::Sense::click());
    ui.painter().rect_filled(rect, 0.0, palette.bg_secondary);
    ui.painter().hline(
        rect.left()..=rect.right(),
        rect.bottom(),
        egui::Stroke::new(2.0, palette.border),
    );
    ui.painter().text(
        rect.left_center() + egui::vec2(12.0, 0.0),
        egui::Align2::LEFT_CENTER,
        text,
        crate::theme::sans_font(13.0, 600),
        palette.text_primary,
    );
    response
}

pub fn table_row(
    ui: &mut Ui,
    height: f32,
    selected: bool,
    add_contents: impl FnOnce(&mut Ui),
) -> Response {
    let palette = crate::theme::palette(ui.ctx());
    let rect = ui.available_rect_before_wrap();
    let row_rect = egui::Rect::from_min_size(rect.left_top(), egui::vec2(rect.width(), height));
    let (allocated_rect, _) = ui.allocate_exact_size(row_rect.size(), egui::Sense::hover());
    let pointer_over = ui.ctx().input(|input| {
        input
            .pointer
            .hover_pos()
            .is_some_and(|pointer_pos| allocated_rect.contains(pointer_pos))
    });
    let fill = if selected {
        palette.accent.gamma_multiply(0.10)
    } else if pointer_over {
        palette.bg_tertiary
    } else {
        palette.bg_primary
    };
    ui.painter().rect_filled(allocated_rect, 0.0, fill);
    let mut row_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(allocated_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    add_contents(&mut row_ui);
    ui.interact(allocated_rect, ui.next_auto_id(), egui::Sense::click())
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
    add_actions: impl FnOnce(&mut Ui, &mut bool),
) {
    let palette = crate::theme::palette(ctx);
    if !*open {
        return;
    }

    let response = egui::Modal::new(id)
        .backdrop_color(palette.overlay_bg)
        .frame(
            egui::Frame::new()
                .fill(palette.bg_secondary)
                .stroke(egui::Stroke::new(1.0, palette.border))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::same(0)),
        )
        .show(ctx, |ui| {
            ui.set_min_size(egui::vec2(width, height));
            ui.set_max_size(egui::vec2(width, height));
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(16, 10))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.heading(title);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if icon_button(ui, Lucide::X, 16.0, "关闭", true).clicked() {
                                *open = false;
                            }
                        });
                    });
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .max_height((height - 112.0).max(0.0))
                        .show(ui, add_contents);
                    ui.separator();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        add_actions(ui, open)
                    });
                });
        });
    if response.should_close() {
        *open = false;
    }
}

pub fn render_trace_loading_overlay(ctx: &egui::Context, visible: bool, load: &LoadState) {
    let palette = crate::theme::palette(ctx);
    let frame = egui::Frame::new()
        .fill(if visible {
            palette.bg_secondary
        } else {
            egui::Color32::TRANSPARENT
        })
        .stroke(if visible {
            egui::Stroke::new(1.0, palette.border)
        } else {
            egui::Stroke::NONE
        })
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(28, 24));

    egui::Modal::new(egui::Id::unique(egui::IdSalt::new(
        "trace-file-loading-modal",
    )))
    .backdrop_color(if visible {
        palette.overlay_bg
    } else {
        egui::Color32::TRANSPARENT
    })
    .frame(frame)
    .show(ctx, |ui| {
        if !visible {
            return;
        }
        let size = egui::vec2(360.0, 136.0);
        ui.set_min_size(size);
        ui.set_max_size(size);
        ui.vertical_centered(|ui| {
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new("正在加载…")
                    .font(crate::theme::cjk_font(14.0, 500))
                    .color(palette.text_primary),
            );
            if let LoadState::Indexing {
                current_file,
                current_index,
                total_files,
                ..
            } = load
            {
                ui.add_space(8.0);
                let file_label = if *total_files > 1 {
                    format!("第 {current_index}/{total_files} 个文件：{current_file}")
                } else {
                    format!("当前文件：{current_file}")
                };
                ui.label(
                    egui::RichText::new(file_label)
                        .font(crate::theme::cjk_font(11.0, 400))
                        .color(palette.text_secondary),
                );
            }
            ui.add_space(14.0);
            indeterminate_progress_bar(ui, 304.0);
            ui.add_space(8.0);
        });
    });
}

pub(crate) fn indeterminate_progress_bar(ui: &mut Ui, width: f32) {
    let height = 4.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let palette = crate::theme::palette(ui.ctx());
    let painter = ui.painter();
    painter.rect_filled(rect, height / 2.0, palette.bg_tertiary);

    let segment_width = width * 0.28;
    let cycle_width = width + segment_width;
    let cycle_duration = 1.15;
    let phase = (ui.ctx().input(|input| input.time) / cycle_duration).fract() as f32;
    for offset in [0.0, 0.5] {
        let segment_phase = (phase + offset).fract();
        let x = rect.left() - segment_width + cycle_width * segment_phase;
        let segment =
            egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(segment_width, height))
                .intersect(rect);
        if segment.is_positive() {
            painter.rect_filled(segment, height / 2.0, palette.accent);
        }
    }
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(33));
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
    let palette = crate::theme::palette(ctx);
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
                .fill(palette.bg_tertiary)
                .stroke(egui::Stroke::new(1.0, palette.border))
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
                                ui.add(icon_with_color(icon, 16.0, palette.text_secondary));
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

#[derive(Clone)]
struct ToastState {
    message: String,
    started_at: f64,
}

#[allow(dead_code)]
pub fn toast(ctx: &egui::Context, id: egui::Id, kind: ToastKind, message: &str) {
    let palette = crate::theme::palette(ctx);
    const DISPLAY_SECONDS: f64 = 3.0;
    let state_id = id.with("toast-state");
    let now = ctx.input(|input| input.time);
    let state = match ctx.data(|data| data.get_temp::<ToastState>(state_id)) {
        Some(state) if state.message == message => state,
        _ => {
            let state = ToastState {
                message: message.to_owned(),
                started_at: now,
            };
            ctx.data_mut(|data| data.insert_temp(state_id, state.clone()));
            state
        }
    };
    let elapsed = now - state.started_at;
    if elapsed >= DISPLAY_SECONDS {
        return;
    }
    ctx.request_repaint_after(std::time::Duration::from_secs_f64(
        DISPLAY_SECONDS - elapsed,
    ));

    let color = match kind {
        ToastKind::Info => palette.accent,
        ToastKind::Success => palette.success,
        ToastKind::Warning => palette.warning,
        ToastKind::Error => palette.error,
    };
    egui::Area::new(id)
        .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-12.0, -12.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::popup(ctx.global_style().as_ref())
                .fill(palette.bg_secondary)
                .stroke(egui::Stroke::new(1.0, palette.border))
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
    let palette = crate::theme::palette(ui.ctx());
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
        if ui.add(icon(ui, Lucide::X, 16.0)).clicked() {}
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
        ui.colored_label(palette.success, "Success");
        ui.colored_label(palette.warning, "Warning");
        ui.colored_label(palette.error, "Error");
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
    fn settings_window_has_shared_default_size_and_can_move_and_resize() {
        let id = egui::Id::unique("settings-window-geometry-test");
        let window_id = id.with("window");
        let mut harness = Harness::builder()
            .with_size([1200.0, 900.0])
            .allow_missing_glyphs()
            .build_ui(|ui| {
                settings_modal_window(ui.ctx(), id, "设置测试", |ui, _| {
                    ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
                });
            });
        harness.run();

        let initial_rect = harness
            .ctx
            .memory(|memory| memory.area_rect(window_id))
            .unwrap();
        assert_eq!(initial_rect.size(), SETTINGS_WINDOW_DEFAULT_SIZE);

        let drag_start = egui::pos2(initial_rect.center().x, initial_rect.top() + 10.0);
        let drag_end = drag_start + egui::vec2(60.0, 40.0);
        harness.drag_at(drag_start);
        harness.run();
        harness.hover_at(drag_end);
        harness.run();
        harness.drop_at(drag_end);
        harness.run();

        let moved_rect = harness
            .ctx
            .memory(|memory| memory.area_rect(window_id))
            .unwrap();
        assert_ne!(moved_rect.min, initial_rect.min);

        let resize_start = moved_rect.right_bottom() - egui::Vec2::splat(1.0);
        let resize_end = resize_start + egui::vec2(60.0, 40.0);
        harness.drag_at(resize_start);
        harness.run();
        harness.hover_at(resize_end);
        harness.run();
        harness.drop_at(resize_end);
        harness.run();

        let resized_rect = harness
            .ctx
            .memory(|memory| memory.area_rect(window_id))
            .unwrap();
        assert_ne!(resized_rect.size(), moved_rect.size());
    }

    #[test]
    fn accent_button_uses_accent_fill_when_idle() {
        let button_rect = std::cell::Cell::new(None);
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            button_rect.set(Some(button(ui, "Confirm", ButtonVariant::Accent).rect));
        });
        harness.run();

        let rect = button_rect.get().unwrap();
        let accent = crate::theme::palette(&harness.ctx).accent;
        assert!(harness.output().shapes.iter().any(|clipped| {
            matches!(
                &clipped.shape,
                egui::Shape::Rect(shape) if shape.rect == rect && shape.fill == accent
            )
        }));
    }

    #[test]
    fn trace_loading_modal_blocks_input_before_becoming_visible() {
        let clicked = std::cell::Cell::new(false);
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                render_trace_loading_overlay(&ui.ctx().clone(), false, &LoadState::Idle);
                if ui.button("Background action").clicked() {
                    clicked.set(true);
                }
            });

        harness.get_by_label("Background action").click();
        harness.run();

        assert!(!clicked.get());
    }

    #[test]
    fn trace_loading_overlay_renders_loading_message() {
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                render_trace_loading_overlay(
                    &ui.ctx().clone(),
                    true,
                    &LoadState::Indexing {
                        indexed_frames: 12,
                        current_file: "test.asc".into(),
                        current_index: 2,
                        total_files: 3,
                    },
                );
            });

        let _ = harness.get_by_label("正在加载…");
        harness.run();
    }

    #[test]
    fn icon_helper_defaults_to_lucide_stroke_and_size() {
        let _harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            let icon = super::icon(ui, Lucide::X, 16.0);
            assert_eq!(icon.icon_id(), Lucide::X);
            assert!(icon.svg().contains("stroke-width=\"2\""));
        });
    }

    #[test]
    fn ghost_icon_button_has_no_background_when_idle() {
        let button_rect = std::cell::Cell::new(None);
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                button_rect.set(Some(
                    icon_button_ghost_with_color(
                        ui,
                        Lucide::X,
                        15.0,
                        egui::Color32::TRANSPARENT,
                        "移除",
                        crate::theme::palette(ui.ctx()).error.gamma_multiply(0.12),
                        egui::Stroke::NONE,
                    )
                    .rect,
                ));
            });
        harness.remove_cursor();
        harness.run();
        let button_rect = button_rect.get().expect("icon button should render");

        assert!(harness.output().shapes.iter().any(|clipped| {
            matches!(
                &clipped.shape,
                egui::epaint::Shape::Rect(rect)
                    if rect.rect == button_rect
                        && rect.corner_radius == CornerRadius::same(4)
                        && rect.fill == egui::Color32::TRANSPARENT
            )
        }));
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
    fn combo_box_does_not_repeat_its_label_in_the_selected_value() {
        let mut selected = "CAN".to_string();
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                combo_box(
                    ui,
                    egui::Id::unique("combo-label-test"),
                    "类型",
                    &mut selected,
                    &["CAN", "CAN FD"],
                );
            });

        harness.run();
        let shapes = format!("{:?}", harness.output().shapes);
        assert!(shapes.contains("类型"));
        assert!(shapes.contains("CAN"));
        assert!(!shapes.contains("类型: CAN"));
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

    #[test]
    fn table_row_returns_click_response() {
        let mut clicked = false;
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            let response = table_row(ui, 28.0, false, |ui| {
                ui.label("可点击行");
            });
            if response.clicked() {
                clicked = true;
            }
        });

        harness.run();
        harness.get_by_label("可点击行").click();
        harness.run();
        drop(harness);
        assert!(clicked);
    }

    #[test]
    fn dialog_closes_on_escape() {
        let mut open = true;
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            dialog(
                ui.ctx(),
                egui::Id::unique("dialog-escape-test"),
                "测试对话框",
                &mut open,
                320.0,
                220.0,
                |ui| {
                    ui.label("内容");
                },
                |ui, open| {
                    if ui.button("取消").clicked() {
                        *open = false;
                    }
                },
            );
        });

        harness.run();
        harness.key_press(egui::Key::Escape);
        harness.run();
        drop(harness);
        assert!(!open);
    }

    #[test]
    fn dialog_closes_when_backdrop_is_clicked() {
        let mut open = true;
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            dialog(
                ui.ctx(),
                egui::Id::unique("dialog-backdrop-test"),
                "测试对话框",
                &mut open,
                320.0,
                220.0,
                |ui| {
                    ui.label("内容");
                },
                |ui, open| {
                    if ui.button("取消").clicked() {
                        *open = false;
                    }
                },
            );
        });

        harness.run();
        let backdrop = egui::pos2(10.0, 10.0);
        harness.hover_at(backdrop);
        harness.run();
        harness.event(egui::Event::PointerButton {
            pos: backdrop,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        harness.event(egui::Event::PointerButton {
            pos: backdrop,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        drop(harness);
        assert!(!open);
    }

    #[test]
    fn toast_hides_after_its_display_duration() {
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            toast(
                ui.ctx(),
                egui::Id::unique("toast-timeout-test"),
                ToastKind::Info,
                "自动关闭通知",
            );
        });

        harness.run();
        assert!(format!("{:?}", harness.output().shapes).contains("自动关闭通知"));
        harness.run_steps(200);
        assert!(!format!("{:?}", harness.output().shapes).contains("自动关闭通知"));
    }
}
