use canscope_app_core::RecentProjectEntry;
use egui::{Align, CornerRadius, Layout, Rect, RichText, Stroke, Ui, Vec2};
use egui_lucide::Lucide;
use std::path::PathBuf;

use crate::theme;
use crate::ui::components::{self, ButtonVariant};

const PAGE_PADDING: f32 = 48.0;
const COMPACT_PAGE_PADDING: f32 = 24.0;
const NARROW_PAGE_PADDING: f32 = 16.0;
const STACKED_LAYOUT_WIDTH: f32 = 760.0;
const NARROW_LAYOUT_WIDTH: f32 = 460.0;
const HEADER_HEIGHT: f32 = 68.0;
const FOOTER_HEIGHT: f32 = 48.0;
const CONTENT_MAX_WIDTH: f32 = 1040.0;
const START_ACTION_WIDTH: f32 = 340.0;
const RECENT_DIVIDER_PADDING: f32 = 24.0;
const ACTION_HEIGHT: f32 = 46.0;
const START_CONTENT_HEIGHT: f32 = 233.0;
const START_RESTORING_EXTRA_HEIGHT: f32 = 26.0;
const START_ERROR_EXTRA_HEIGHT: f32 = 56.0;
const RECENT_ROW_HEIGHT: f32 = 58.0;
const RECENT_ROW_GAP: f32 = 4.0;
const RECENT_HEADING_HEIGHT: f32 = 36.0;
const RECENT_CONTENT_GAP: f32 = 16.0;
const RECENT_REMOVE_WIDTH: f32 = 36.0;
const RECENT_EMPTY_HEIGHT: f32 = 84.0;
const BRAND_ICON_SIZE: f32 = 25.0;
const BRAND_FONT_SIZE: f32 = 15.0;
const PRODUCT_LABEL_FONT_SIZE: f32 = 12.0;
const START_TITLE_FONT_SIZE: f32 = 32.0;
const BODY_FONT_SIZE: f32 = 14.0;
const SECTION_TITLE_FONT_SIZE: f32 = 13.0;
const SECONDARY_FONT_SIZE: f32 = 12.0;
const META_FONT_SIZE: f32 = 11.0;
const PATH_FONT_SIZE: f32 = 10.0;
const SHORTCUT_FONT_SIZE: f32 = 10.0;
const BRAND_ICON_BYTES: &[u8] = include_bytes!("../../../../assets/icons/icon.png");

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WelcomeAction {
    NewProject,
    OpenProject,
    OpenSettings,
    OpenRecent(PathBuf),
    RemoveRecent(PathBuf),
    RestoreLastProjectOnStartupChanged(bool),
    DismissError,
}

pub fn render(
    root: &mut Ui,
    recent_projects: &[RecentProjectEntry],
    restore_last_project_on_startup: &mut bool,
    restoring_last_project: bool,
    project_error: Option<&str>,
) -> Vec<WelcomeAction> {
    let palette = crate::theme::palette(root.ctx());
    let mut actions = Vec::new();
    egui_extras::install_image_loaders(root.ctx());
    let page_size = root.available_size_before_wrap();
    let horizontal_padding = if page_size.x <= NARROW_LAYOUT_WIDTH {
        NARROW_PAGE_PADDING
    } else if page_size.x <= STACKED_LAYOUT_WIDTH {
        COMPACT_PAGE_PADDING
    } else {
        PAGE_PADDING
    };

    egui::Frame::NONE
        .fill(palette.bg_primary)
        .show(root, |page| {
            page.set_min_size(page_size);
            page.spacing_mut().item_spacing = Vec2::ZERO;
            render_header(page, page_size.x, horizontal_padding, &mut actions);

            let body_height = (page_size.y - HEADER_HEIGHT - FOOTER_HEIGHT).max(0.0);
            render_launchpad(
                page,
                page_size.x,
                body_height,
                horizontal_padding,
                recent_projects,
                restore_last_project_on_startup,
                restoring_last_project,
                project_error,
                &mut actions,
            );
            render_footer(page, page_size.x, horizontal_padding);
        });
    actions
}

fn render_header(
    ui: &mut Ui,
    width: f32,
    horizontal_padding: f32,
    actions: &mut Vec<WelcomeAction>,
) {
    let palette = crate::theme::palette(ui.ctx());
    let (header_rect, _) =
        ui.allocate_exact_size(Vec2::new(width, HEADER_HEIGHT), egui::Sense::hover());
    let mut header = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(header_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    header.spacing_mut().item_spacing.x = 10.0;
    header.add_space(horizontal_padding);
    header.add(
        egui::Image::from_bytes("bytes://canscope-brand-icon.png", BRAND_ICON_BYTES)
            .fit_to_exact_size(Vec2::splat(BRAND_ICON_SIZE)),
    );
    header.label(
        RichText::new("CanScope")
            .font(theme::sans_font(BRAND_FONT_SIZE, 600))
            .color(palette.text_primary),
    );
    header.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.add_space(horizontal_padding);
        if components::icon_button_ghost_with_color(
            ui,
            Lucide::Settings,
            17.0,
            palette.text_secondary,
            "全局设置",
            palette.bg_secondary,
            Stroke::new(1.0, palette.border),
        )
        .clicked()
        {
            actions.push(WelcomeAction::OpenSettings);
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn render_launchpad(
    ui: &mut Ui,
    width: f32,
    height: f32,
    horizontal_padding: f32,
    recent_projects: &[RecentProjectEntry],
    restore_last_project_on_startup: &mut bool,
    restoring_last_project: bool,
    project_error: Option<&str>,
    actions: &mut Vec<WelcomeAction>,
) {
    let (body_rect, _) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::hover());
    let mut body = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(body_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let body_width = (width - horizontal_padding * 2.0).clamp(0.0, CONTENT_MAX_WIDTH);
    body.add_space(((width - body_width) * 0.5).max(0.0));
    let (content_rect, _) =
        body.allocate_exact_size(Vec2::new(body_width, height), egui::Sense::hover());
    let mut content = body.new_child(
        egui::UiBuilder::new()
            .max_rect(content_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );

    if width <= STACKED_LAYOUT_WIDTH {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(&mut content, |ui| {
                ui.set_min_width(body_width);
                render_start(
                    ui,
                    body_width,
                    restore_last_project_on_startup,
                    restoring_last_project,
                    project_error,
                    actions,
                    true,
                );
                ui.add_space(36.0);
                render_recent_column(ui, body_width, height, recent_projects, actions, false);
            });
        return;
    }

    let column_width = body_width * 0.5;
    let (start_column, _) =
        content.allocate_exact_size(Vec2::new(column_width, height), egui::Sense::hover());
    let start_width = column_width.min(START_ACTION_WIDTH);
    let start_rect = Rect::from_center_size(
        egui::pos2(start_column.center().x, start_column.center().y),
        Vec2::new(start_width, height),
    );
    let mut start = content.new_child(
        egui::UiBuilder::new()
            .max_rect(start_rect)
            .layout(Layout::top_down(Align::Min).with_main_align(Align::Center)),
    );
    let mut start_height = START_CONTENT_HEIGHT;
    if restoring_last_project {
        start_height += START_RESTORING_EXTRA_HEIGHT;
    }
    if project_error.is_some() {
        start_height += START_ERROR_EXTRA_HEIGHT;
    }
    start.add_space(((height - start_height) * 0.5).max(0.0));
    render_start(
        &mut start,
        start_width,
        restore_last_project_on_startup,
        restoring_last_project,
        project_error,
        actions,
        false,
    );

    let (recent_column, _) =
        content.allocate_exact_size(Vec2::new(column_width, height), egui::Sense::hover());
    let mut recent = content.new_child(
        egui::UiBuilder::new()
            .max_rect(recent_column)
            .layout(Layout::top_down(Align::Min).with_main_align(Align::Center)),
    );
    render_recent_column(
        &mut recent,
        column_width,
        height,
        recent_projects,
        actions,
        true,
    );

    let restore_rect = Rect::from_min_size(
        egui::pos2(
            content_rect.center().x - column_width * 0.5,
            content_rect.bottom() - 40.0,
        ),
        Vec2::new(column_width, 32.0),
    );
    let mut restore_ui = content.new_child(
        egui::UiBuilder::new()
            .max_rect(restore_rect)
            .layout(Layout::top_down(Align::Center).with_main_align(Align::Center)),
    );
    render_restore_setting(
        &mut restore_ui,
        restore_last_project_on_startup,
        restoring_last_project,
        actions,
    );
}

fn render_start(
    ui: &mut Ui,
    width: f32,
    restore_last_project_on_startup: &mut bool,
    restoring_last_project: bool,
    project_error: Option<&str>,
    actions: &mut Vec<WelcomeAction>,
    show_restore_setting: bool,
) {
    let palette = crate::theme::palette(ui.ctx());
    let action_width = width.min(START_ACTION_WIDTH);
    ui.label(
        RichText::new("CAN 总线回放与分析")
            .font(theme::sans_font(PRODUCT_LABEL_FONT_SIZE, 400))
            .color(palette.text_secondary),
    );
    ui.add_space(18.0);
    ui.label(
        RichText::new("启动")
            .font(theme::sans_font(START_TITLE_FONT_SIZE, 600))
            .color(palette.text_primary),
    );
    ui.add_space(14.0);
    ui.add(
        egui::Label::new(
            RichText::new("创建一个新工程，或打开已有工程继续分析 CAN 数据。")
                .font(theme::sans_font(BODY_FONT_SIZE, 400))
                .color(palette.text_secondary),
        )
        .wrap(),
    );
    ui.add_space(30.0);

    if restoring_last_project {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(
                RichText::new("正在恢复上次工程…")
                    .font(theme::sans_font(SECONDARY_FONT_SIZE, 400))
                    .color(palette.text_secondary),
            );
        });
        ui.add_space(12.0);
    }

    if let Some(error) = project_error {
        render_error(ui, action_width, error, actions);
        ui.add_space(20.0);
    }

    ui.add_enabled_ui(!restoring_last_project, |ui| {
        let button_size = Vec2::new(action_width, ACTION_HEIGHT);
        if components::button_with_icon_sized(
            ui,
            Lucide::Plus,
            "新建工程",
            ButtonVariant::WelcomePrimary,
            button_size,
        )
        .clicked()
        {
            actions.push(WelcomeAction::NewProject);
        }
        ui.add_space(10.0);
        if components::button_with_icon_sized(
            ui,
            Lucide::FolderOpen,
            "打开工程",
            ButtonVariant::WelcomeSecondary,
            button_size,
        )
        .clicked()
        {
            actions.push(WelcomeAction::OpenProject);
        }
    });
    if show_restore_setting {
        ui.add_space(18.0);
        render_restore_setting(
            ui,
            restore_last_project_on_startup,
            restoring_last_project,
            actions,
        );
    }
}

fn render_restore_setting(
    ui: &mut Ui,
    restore_last_project_on_startup: &mut bool,
    restoring_last_project: bool,
    actions: &mut Vec<WelcomeAction>,
) {
    ui.add_enabled_ui(!restoring_last_project, |ui| {
        if components::checkbox(
            ui,
            restore_last_project_on_startup,
            "启动时恢复上次工程",
            true,
        )
        .changed()
        {
            actions.push(WelcomeAction::RestoreLastProjectOnStartupChanged(
                *restore_last_project_on_startup,
            ));
        }
    });
}

fn render_error(ui: &mut Ui, width: f32, error: &str, actions: &mut Vec<WelcomeAction>) {
    let palette = crate::theme::palette(ui.ctx());
    egui::Frame::new()
        .fill(palette.error.gamma_multiply(0.10))
        .stroke(Stroke::new(1.0, palette.error.gamma_multiply(0.35)))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_min_width((width - 24.0).max(0.0));
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new((width - 56.0).max(0.0), ui.available_height()),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.label(
                            RichText::new(error)
                                .font(theme::sans_font(SECONDARY_FONT_SIZE, 400))
                                .color(palette.error),
                        );
                    },
                );
                if components::icon_button_with_color(
                    ui,
                    Lucide::X,
                    14.0,
                    palette.error,
                    "关闭错误信息",
                )
                .clicked()
                {
                    actions.push(WelcomeAction::DismissError);
                }
            });
        });
}

fn render_recent_column(
    ui: &mut Ui,
    width: f32,
    height: f32,
    recent_projects: &[RecentProjectEntry],
    actions: &mut Vec<WelcomeAction>,
    show_divider: bool,
) {
    let palette = crate::theme::palette(ui.ctx());
    if show_divider {
        let rect = ui.available_rect_before_wrap();
        let inset = (height * 0.12).min(48.0);
        ui.painter().vline(
            rect.left(),
            (rect.top() + inset)..=(rect.bottom() - inset),
            Stroke::new(1.0, palette.border),
        );
    }
    let left_padding = if show_divider {
        RECENT_DIVIDER_PADDING.min(width * 0.3)
    } else {
        0.0
    };
    ui.horizontal(|ui| {
        ui.add_space(left_padding);
        ui.allocate_ui_with_layout(
            Vec2::new((width - left_padding).max(0.0), height),
            Layout::top_down(Align::Min),
            |ui| render_recent_content(ui, height, recent_projects, actions),
        );
    });
}

fn render_recent_content(
    ui: &mut Ui,
    height: f32,
    recent_projects: &[RecentProjectEntry],
    actions: &mut Vec<WelcomeAction>,
) {
    let palette = crate::theme::palette(ui.ctx());
    let rows_height = if recent_projects.is_empty() {
        RECENT_EMPTY_HEIGHT
    } else {
        recent_projects.len() as f32 * RECENT_ROW_HEIGHT
            + recent_projects.len().saturating_sub(1) as f32 * RECENT_ROW_GAP
    };
    let content_height = RECENT_HEADING_HEIGHT + RECENT_CONTENT_GAP + rows_height;
    ui.add_space(((height - content_height.min(height)) * 0.5).max(0.0));

    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(
                RichText::new("最近工程")
                    .font(theme::sans_font(SECTION_TITLE_FONT_SIZE, 600))
                    .color(palette.text_secondary),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new("快速回到最近使用的工作")
                    .font(theme::sans_font(SECONDARY_FONT_SIZE, 400))
                    .color(palette.text_secondary.gamma_multiply(0.75)),
            );
        });
        if !recent_projects.is_empty() {
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                egui::Frame::new()
                    .fill(palette.bg_secondary)
                    .stroke(Stroke::new(1.0, palette.border))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(egui::Margin::symmetric(6, 3))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(recent_projects.len().to_string())
                                .font(theme::mono_font(META_FONT_SIZE, 400))
                                .color(palette.text_secondary),
                        );
                    });
            });
        }
    });
    ui.add_space(16.0);

    if recent_projects.is_empty() {
        render_recent_empty(ui);
        return;
    }

    ui.spacing_mut().item_spacing.y = RECENT_ROW_GAP;
    egui::ScrollArea::vertical()
        .max_height(ui.available_height())
        .show(ui, |ui| {
            for entry in recent_projects {
                render_recent_item(ui, entry, actions);
            }
        });
}

fn render_recent_empty(ui: &mut Ui) {
    let palette = crate::theme::palette(ui.ctx());
    let width = ui.available_width();
    ui.allocate_ui_with_layout(
        Vec2::new(width, RECENT_EMPTY_HEIGHT),
        Layout::left_to_right(Align::Center),
        |ui| {
            egui::Frame::new()
                .fill(palette.bg_secondary.gamma_multiply(0.55))
                .stroke(Stroke::new(1.0, palette.border))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::symmetric(14, 0))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal_centered(|ui| {
                        ui.add(components::icon_with_color(
                            Lucide::Clock3,
                            20.0,
                            palette.text_secondary.gamma_multiply(0.75),
                        ));
                        ui.add_space(12.0);
                        ui.label(
                            RichText::new("最近打开的工程会显示在这里")
                                .font(theme::sans_font(SECONDARY_FONT_SIZE, 400))
                                .color(palette.text_secondary),
                        );
                    });
                });
        },
    );
}

fn render_recent_item(ui: &mut Ui, entry: &RecentProjectEntry, actions: &mut Vec<WelcomeAction>) {
    let palette = crate::theme::palette(ui.ctx());
    let width = ui.available_width();
    let (row_rect, _) =
        ui.allocate_exact_size(Vec2::new(width, RECENT_ROW_HEIGHT), egui::Sense::hover());
    let pointer_over = ui.ctx().input(|input| {
        input
            .pointer
            .hover_pos()
            .is_some_and(|pointer_pos| row_rect.contains(pointer_pos))
    });
    if pointer_over {
        ui.painter()
            .rect_filled(row_rect, CornerRadius::same(6), palette.bg_tertiary);
    }

    let main_rect = Rect::from_min_size(
        row_rect.min,
        Vec2::new((width - RECENT_REMOVE_WIDTH).max(0.0), RECENT_ROW_HEIGHT),
    );
    let mut main = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(main_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    main.add_space(10.0);
    let (icon_slot, _) = main.allocate_exact_size(Vec2::splat(34.0), egui::Sense::hover());
    main.painter().rect_filled(
        icon_slot,
        CornerRadius::same(6),
        palette.accent.gamma_multiply(0.12),
    );
    main.painter().rect_stroke(
        icon_slot,
        CornerRadius::same(6),
        Stroke::new(1.0, palette.accent.gamma_multiply(0.18)),
        egui::StrokeKind::Inside,
    );
    main.put(
        Rect::from_center_size(icon_slot.center(), Vec2::splat(17.0)),
        components::icon_with_color(Lucide::FolderOpen, 17.0, palette.accent_hover),
    );
    main.add_space(12.0);

    let arrow_width = 26.0;
    let info_width = (main.available_width() - arrow_width).max(0.0);
    main.allocate_ui_with_layout(
        Vec2::new(info_width, RECENT_ROW_HEIGHT),
        Layout::top_down(Align::Min).with_main_align(Align::Center),
        |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(&entry.name)
                        .font(theme::sans_font(BODY_FONT_SIZE, 500))
                        .color(palette.text_primary),
                )
                .truncate(),
            );
            ui.add_space(5.0);
            ui.horizontal(|ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(recent_timestamp(&entry.opened_at))
                            .font(theme::sans_font(META_FONT_SIZE, 400))
                            .color(palette.text_secondary),
                    )
                    .truncate(),
                );
                ui.add_space(10.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(shortened_path(&entry.path))
                            .font(theme::mono_font(PATH_FONT_SIZE, 400))
                            .color(palette.text_secondary.gamma_multiply(0.7)),
                    )
                    .truncate(),
                );
            });
        },
    );
    main.put(
        Rect::from_center_size(
            egui::pos2(main_rect.right() - arrow_width * 0.5, main_rect.center().y),
            Vec2::splat(arrow_width),
        ),
        components::icon_with_color(
            Lucide::ArrowUpRight,
            16.0,
            palette
                .text_secondary
                .gamma_multiply(if pointer_over { 0.8 } else { 0.0 }),
        ),
    );
    let response = ui.interact(
        main_rect,
        ui.make_persistent_id(("welcome-recent", entry.path.as_str())),
        egui::Sense::click(),
    );
    if response.clicked() {
        actions.push(WelcomeAction::OpenRecent(PathBuf::from(&entry.path)));
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            main_rect.expand(2.0),
            CornerRadius::same(6),
            Stroke::new(2.0, palette.focus_ring),
            egui::StrokeKind::Inside,
        );
    }

    let remove_rect = Rect::from_min_size(
        egui::pos2(row_rect.right() - RECENT_REMOVE_WIDTH, row_rect.top()),
        Vec2::new(RECENT_REMOVE_WIDTH, RECENT_ROW_HEIGHT),
    );
    let mut remove_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(remove_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let remove_color = palette
        .text_secondary
        .gamma_multiply(if pointer_over { 0.7 } else { 0.0 });
    if components::icon_button_ghost_with_color(
        &mut remove_ui,
        Lucide::X,
        15.0,
        remove_color,
        &format!("从最近工程中移除 {}", entry.name),
        palette.error.gamma_multiply(0.12),
        Stroke::NONE,
    )
    .clicked()
    {
        actions.push(WelcomeAction::RemoveRecent(PathBuf::from(&entry.path)));
    }
}

fn recent_timestamp(opened_at: &str) -> String {
    let Some((date, time)) = opened_at.split_once('T') else {
        return opened_at.to_owned();
    };
    let minute = time.get(..5).unwrap_or(time);
    format!("{date} {minute}")
}

fn shortened_path(path: &str) -> String {
    let characters: Vec<_> = path.chars().collect();
    if characters.len() <= 60 {
        return path.to_owned();
    }
    format!(
        "...{}",
        characters[characters.len() - 57..]
            .iter()
            .collect::<String>()
    )
}

fn render_footer(ui: &mut Ui, width: f32, horizontal_padding: f32) {
    let palette = crate::theme::palette(ui.ctx());
    let (footer_rect, _) =
        ui.allocate_exact_size(Vec2::new(width, FOOTER_HEIGHT), egui::Sense::hover());
    ui.painter().hline(
        footer_rect.left()..=footer_rect.right(),
        footer_rect.top(),
        Stroke::new(1.0, palette.border.gamma_multiply(0.65)),
    );
    let mut footer = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(footer_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    footer.add_space(horizontal_padding);
    footer.spacing_mut().item_spacing.x = 18.0;
    footer.label(
        RichText::new("快捷键")
            .font(theme::sans_font(META_FONT_SIZE, 400))
            .color(palette.text_secondary),
    );
    render_shortcut(&mut footer, "新建工程", "N");
    render_shortcut(&mut footer, "打开工程", "O");
}

fn render_shortcut(ui: &mut Ui, label: &str, key: &str) {
    let palette = crate::theme::palette(ui.ctx());
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(
            RichText::new(label)
                .font(theme::sans_font(META_FONT_SIZE, 400))
                .color(palette.text_secondary),
        );
        egui::Frame::new()
            .fill(palette.bg_tertiary)
            .stroke(Stroke::new(1.0, palette.border))
            .corner_radius(CornerRadius::same(3))
            .inner_margin(egui::Margin::symmetric(6, 2))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(format!("{}+{key}", modifier_key()))
                        .font(theme::mono_font(SHORTCUT_FONT_SIZE, 400))
                        .color(palette.text_secondary),
                );
            });
    });
}

#[cfg(target_os = "macos")]
fn modifier_key() -> &'static str {
    "⌘"
}

#[cfg(not(target_os = "macos"))]
fn modifier_key() -> &'static str {
    "Ctrl"
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    fn recent_project() -> RecentProjectEntry {
        RecentProjectEntry {
            name: "Engine".into(),
            path: "/tmp/engine.canscope".into(),
            opened_at: "2026-12-04T10:00:00Z".into(),
        }
    }

    #[test]
    fn welcome_buttons_open_new_and_existing_projects() {
        let projects = vec![recent_project()];
        let mut restore = false;
        let actions = std::cell::RefCell::new(Vec::new());
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            actions
                .borrow_mut()
                .extend(render(ui, &projects, &mut restore, false, None));
        });

        harness
            .get_by_role_and_label(egui::Role::Button, "新建工程")
            .click();
        harness.run();
        drop(harness);
        assert!(actions.borrow().contains(&WelcomeAction::NewProject));

        actions.borrow_mut().clear();
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_size([1280.0, 800.0])
            .build_ui(|ui| {
                actions
                    .borrow_mut()
                    .extend(render(ui, &projects, &mut restore, false, None));
            });
        harness
            .get_by_role_and_label(egui::Role::Button, "打开工程")
            .click();
        harness.run();
        drop(harness);
        assert!(actions.borrow().contains(&WelcomeAction::OpenProject));

        actions.borrow_mut().clear();
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            actions
                .borrow_mut()
                .extend(render(ui, &projects, &mut restore, false, None));
        });
        harness.get_by_label("Engine").click();
        harness.run();
        drop(harness);
        assert!(
            actions
                .borrow()
                .contains(&WelcomeAction::OpenRecent(PathBuf::from(
                    "/tmp/engine.canscope"
                )))
        );
    }

    #[test]
    fn welcome_can_remove_recent_projects_and_change_restore_setting() {
        let projects = vec![recent_project()];
        let mut restore = false;
        let actions = std::cell::RefCell::new(Vec::new());
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            actions
                .borrow_mut()
                .extend(render(ui, &projects, &mut restore, false, None));
        });

        harness
            .get_by_role_and_label(egui::Role::Button, "从最近工程中移除 Engine")
            .click();
        harness.run();
        drop(harness);
        assert!(
            actions
                .borrow()
                .contains(&WelcomeAction::RemoveRecent(PathBuf::from(
                    "/tmp/engine.canscope"
                )))
        );

        actions.borrow_mut().clear();
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            actions
                .borrow_mut()
                .extend(render(ui, &projects, &mut restore, false, None));
        });
        harness.get_by_label("启动时恢复上次工程").click();
        harness.run();
        drop(harness);
        assert!(restore);
        assert!(
            actions
                .borrow()
                .contains(&WelcomeAction::RestoreLastProjectOnStartupChanged(true))
        );
    }

    #[test]
    fn welcome_empty_and_recent_states_match_paint_snapshots() {
        let snapshots = [
            ("u2_welcome_empty.txt", Vec::new()),
            ("u2_welcome_recent.txt", vec![recent_project()]),
        ];

        for (name, projects) in snapshots {
            let mut restore = false;
            let mut harness = Harness::builder()
                .allow_missing_glyphs()
                .with_size([1280.0, 800.0])
                .build_ui(|ui| {
                    render(ui, &projects, &mut restore, false, None);
                });
            harness.run();
            let shapes = &harness.output().shapes;
            assert!(text_position(shapes, &format!("{}+N", modifier_key())).is_some());
            assert!(text_position(shapes, &format!("{}+O", modifier_key())).is_some());
            let snapshot = welcome_paint_snapshot(shapes);
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/snapshots")
                .join(name);
            if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
                std::fs::write(path, snapshot).expect("write welcome snapshot");
            } else {
                let expected =
                    std::fs::read_to_string(path).expect("missing U2 welcome snapshot baseline");
                assert_eq!(snapshot, expected, "welcome snapshot changed: {name}");
            }
        }
    }

    #[test]
    fn welcome_settings_button_respects_right_page_padding() {
        let expected_right = std::cell::Cell::new(0.0);
        let mut restore = false;
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_size([1280.0, 800.0])
            .build_ui(|ui| {
                expected_right.set(ui.max_rect().right() - PAGE_PADDING);
                render(ui, &[], &mut restore, false, None);
            });
        harness.run();

        let settings_right = harness.get_by_label("全局设置").rect().right();
        assert!(
            (settings_right - expected_right.get()).abs() <= 1.0,
            "settings button should be inset from the page edge, got right={settings_right}, expected={}",
            expected_right.get()
        );
    }

    #[test]
    fn welcome_start_and_recent_columns_share_a_vertical_center() {
        let projects = vec![recent_project()];
        let mut restore = false;
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_size([1280.0, 800.0])
            .build_ui(|ui| {
                render(ui, &projects, &mut restore, false, None);
            });
        harness.run();

        let start_top = text_y(&harness.output().shapes, "CAN 总线回放与分析")
            .expect("product label should render");
        let recent_top =
            text_y(&harness.output().shapes, "最近工程").expect("recent heading should render");
        let start_center = start_top + START_CONTENT_HEIGHT * 0.5;
        let recent_height = RECENT_HEADING_HEIGHT + RECENT_CONTENT_GAP + RECENT_ROW_HEIGHT;
        let recent_center = recent_top + recent_height * 0.5;

        assert!(
            (start_center - recent_center).abs() <= 1.0,
            "column centers differ: start={start_center}, recent={recent_center}"
        );
    }

    #[test]
    fn welcome_divider_is_centered_in_the_window() {
        let mut restore = false;
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_size([1280.0, 800.0])
            .build_ui(|ui| {
                render(ui, &[], &mut restore, false, None);
            });
        harness.run();

        let divider_x = harness
            .output()
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::epaint::Shape::LineSegment { points, .. }
                    if (points[0].x - points[1].x).abs() < 0.1
                        && (points[0].y - points[1].y).abs() > 400.0 =>
                {
                    Some(points[0].x)
                }
                _ => None,
            })
            .expect("welcome divider should be drawn");

        assert!(
            (divider_x - 640.0).abs() <= 1.0,
            "divider should be centered, got x={divider_x}"
        );
    }

    #[test]
    fn welcome_restore_setting_sits_below_the_center_divider() {
        let mut restore = false;
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_size([1280.0, 800.0])
            .build_ui(|ui| {
                render(ui, &[], &mut restore, false, None);
            });
        harness.run();

        let position = text_position(&harness.output().shapes, "启动时恢复上次工程")
            .expect("restore setting should render");
        assert!(
            (position.x - 640.0).abs() < 80.0,
            "restore setting should be centered below the divider, got x={}",
            position.x
        );
        assert!(
            position.y > 690.0,
            "restore setting should sit below the divider, got y={}",
            position.y
        );
    }

    #[test]
    fn welcome_error_bar_can_be_dismissed() {
        let projects = Vec::new();
        let mut restore = false;
        let actions = std::cell::RefCell::new(Vec::new());
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            actions.borrow_mut().extend(render(
                ui,
                &projects,
                &mut restore,
                false,
                Some("无法打开工程"),
            ));
        });

        harness
            .get_by_role_and_label(egui::Role::Button, "关闭错误信息")
            .click();
        harness.run();
        drop(harness);
        assert!(actions.borrow().contains(&WelcomeAction::DismissError));
    }

    #[test]
    fn welcome_renders_at_compact_width_and_dpi() {
        let projects = vec![recent_project()];
        let mut restore = false;
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_size([700.0, 600.0])
            .with_pixels_per_point(1.5)
            .build_ui(|ui| {
                render(ui, &projects, &mut restore, false, None);
            });

        harness.run();
        assert!(format!("{:?}", harness.output().shapes).contains("启动"));
    }

    fn welcome_paint_snapshot(shapes: &[egui::epaint::ClippedShape]) -> String {
        fn append_shape(shape: &egui::epaint::Shape, output: &mut String) {
            use egui::epaint::Shape;

            // Footer shortcut labels differ by OS.
            if shape.visual_bounding_rect().top() >= 740.0 {
                return;
            }

            match shape {
                Shape::Noop => {}
                Shape::Vec(shapes) => {
                    for shape in shapes {
                        append_shape(shape, output);
                    }
                }
                Shape::Text(text) => {
                    let colors = text
                        .galley
                        .job
                        .sections
                        .iter()
                        .map(|section| {
                            let color = if section.format.color == egui::Color32::PLACEHOLDER {
                                text.fallback_color
                            } else {
                                section.format.color
                            };
                            format!("{color:?}")
                        })
                        .collect::<Vec<_>>()
                        .join(",");
                    output.push_str(&format!(
                        "text {:?} at {:?}, size {:?}, colors [{}]\n",
                        text.galley.text(),
                        text.pos,
                        text.galley.size(),
                        colors
                    ));
                }
                // Invisible hit targets vary with the platform and do not affect the painted UI.
                Shape::Rect(rect)
                    if rect.fill == egui::Color32::TRANSPARENT
                        && rect.stroke.color == egui::Color32::TRANSPARENT => {}
                Shape::Rect(rect) => output.push_str(&format!(
                    "rect {:?}, fill {:?}, texture {:?}, stroke {:?}, radius {:?}\n",
                    rect.rect,
                    rect.fill,
                    rect.fill_texture_id(),
                    rect.stroke.color,
                    rect.corner_radius
                )),
                Shape::Mesh(mesh) => output.push_str(&format!(
                    "mesh {:?}, vertices {}\n",
                    mesh.calc_bounds(),
                    mesh.vertices.len()
                )),
                Shape::LineSegment { points, stroke } => output.push_str(&format!(
                    "line {:?}, stroke {:?}/{}\n",
                    points, stroke.color, stroke.width
                )),
                shape => output.push_str(&format!(
                    "shape {:?}, bounds {:?}\n",
                    std::mem::discriminant(shape),
                    shape.visual_bounding_rect()
                )),
            }
        }

        let mut snapshot = String::new();
        for clipped in shapes {
            append_shape(&clipped.shape, &mut snapshot);
        }
        snapshot
    }

    fn text_y(shapes: &[egui::epaint::ClippedShape], target: &str) -> Option<f32> {
        text_position(shapes, target).map(|position| position.y)
    }

    fn text_position(shapes: &[egui::epaint::ClippedShape], target: &str) -> Option<egui::Pos2> {
        fn find(shape: &egui::epaint::Shape, target: &str) -> Option<egui::Pos2> {
            match shape {
                egui::epaint::Shape::Text(text) if text.galley.text() == target => Some(text.pos),
                egui::epaint::Shape::Vec(shapes) => {
                    shapes.iter().find_map(|shape| find(shape, target))
                }
                _ => None,
            }
        }

        shapes
            .iter()
            .find_map(|clipped| find(&clipped.shape, target))
    }
}
