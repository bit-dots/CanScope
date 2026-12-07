use std::path::PathBuf;

use canscope_app_core::RecentProjectEntry;
use egui::{
    Align, Align2, Area, Id, Layout, Order, Pos2, Rect, RichText, Sense, Ui, UiBuilder, Vec2,
};
use egui_lucide::Lucide;

use crate::theme;
use crate::ui::components;

const TEMPLATE_CARD_WIDTH: f32 = 220.0;
const TEMPLATE_CARD_GAP: f32 = 12.0;

#[derive(Default)]
pub struct BackstageState {
    pub open: bool,
    active_section: BackstageSection,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NewProjectTemplate {
    #[default]
    CanAnalysis,
    DbcSignalAnalysis,
    BlankWorkspace,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum BackstageSection {
    #[default]
    New,
    Open,
    Save,
    SaveAs,
    CloseProject,
}

#[derive(Debug, PartialEq, Eq)]
pub enum BackstageAction {
    Close,
    NewProject(NewProjectTemplate),
    OpenProject,
    OpenRecent(PathBuf),
    RemoveRecent(PathBuf),
    ClearRecent,
    SaveProject,
    SaveProjectAs,
    CloseProject,
}

impl BackstageSection {
    const ALL: [Self; 5] = [
        Self::New,
        Self::Open,
        Self::Save,
        Self::SaveAs,
        Self::CloseProject,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::New => "新建",
            Self::Open => "打开",
            Self::Save => "保存",
            Self::SaveAs => "另存为",
            Self::CloseProject => "关闭工程",
        }
    }

    fn action(self) -> BackstageAction {
        match self {
            Self::New => BackstageAction::NewProject(NewProjectTemplate::default()),
            Self::Open => BackstageAction::OpenProject,
            Self::Save => BackstageAction::SaveProject,
            Self::SaveAs => BackstageAction::SaveProjectAs,
            Self::CloseProject => BackstageAction::CloseProject,
        }
    }
}

fn nav_item(ui: &mut Ui, section: BackstageSection, selected: bool) -> bool {
    let palette = crate::theme::palette(ui.ctx());
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::click());
    let fill = if selected {
        palette.accent
    } else if response.hovered() {
        palette.bg_tertiary
    } else {
        egui::Color32::TRANSPARENT
    };
    if fill != egui::Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, 0.0, fill);
    }

    let color = if selected {
        palette.accent_foreground
    } else if section == BackstageSection::CloseProject {
        palette.error
    } else {
        palette.text_primary
    };
    ui.painter().text(
        rect.left_center() + egui::vec2(24.0, 0.0),
        Align2::LEFT_CENTER,
        section.label(),
        theme::sans_font(14.0, if selected { 500 } else { 400 }),
        color,
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, section.label()));
    response.clicked()
}

pub fn render(
    ctx: &egui::Context,
    state: &mut BackstageState,
    project_loaded: bool,
    recent_projects: &[RecentProjectEntry],
) -> Vec<BackstageAction> {
    let palette = crate::theme::palette(ctx);
    let mut actions = Vec::new();
    if !state.open {
        return actions;
    }

    if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
        state.open = false;
        return actions;
    }

    let screen = ctx.input(|input| input.content_rect());
    Area::new(Id::unique("backstage"))
        .order(Order::Foreground)
        .interactable(true)
        .fixed_pos(screen.min)
        .show(ctx, |area_ui| {
            area_ui.set_min_size(screen.size());
            area_ui.set_max_size(screen.size());
            egui::Frame::new()
                .fill(palette.bg_primary)
                .show(area_ui, |ui| {
                    ui.set_min_size(screen.size());
                    ui.set_max_size(screen.size());
                    let header_rect =
                        Rect::from_min_size(screen.min, Vec2::new(screen.width(), 48.0));
                    ui.painter()
                        .rect_filled(header_rect, 0.0, palette.bg_secondary);
                    ui.scope_builder(
                        UiBuilder::new()
                            .max_rect(header_rect.shrink2(Vec2::new(16.0, 0.0)))
                            .layout(Layout::left_to_right(Align::Center)),
                        |header| {
                            if header
                                .add(
                                    egui::Button::image_and_text(
                                        components::icon(header, Lucide::ArrowLeft, 16.0).image(),
                                        "返回",
                                    )
                                    .frame_when_inactive(false),
                                )
                                .clicked()
                            {
                                state.open = false;
                                actions.push(BackstageAction::Close);
                            }
                            header.add_space(16.0);
                            header.label(
                                RichText::new("CanScope")
                                    .font(theme::sans_font(14.0, 600))
                                    .color(palette.text_secondary),
                            );
                        },
                    );
                    ui.painter().line_segment(
                        [header_rect.left_bottom(), header_rect.right_bottom()],
                        egui::Stroke::new(1.0, palette.border),
                    );

                    let body_rect = Rect::from_min_max(
                        Pos2::new(screen.left(), header_rect.bottom()),
                        screen.right_bottom(),
                    );
                    let nav_rect =
                        Rect::from_min_size(body_rect.min, Vec2::new(200.0, body_rect.height()));
                    ui.painter()
                        .rect_filled(nav_rect, 0.0, palette.bg_secondary);
                    ui.scope_builder(UiBuilder::new().max_rect(nav_rect), |nav| {
                        nav.spacing_mut().item_spacing.y = 0.0;
                        nav.add_space(12.0);
                        for section in BackstageSection::ALL {
                            if nav_item(nav, section, state.active_section == section) {
                                state.active_section = section;
                            }
                        }
                    });
                    ui.painter().line_segment(
                        [nav_rect.right_top(), nav_rect.right_bottom()],
                        egui::Stroke::new(1.0, palette.border),
                    );

                    let content_rect = Rect::from_min_max(
                        Pos2::new(nav_rect.right() + 48.0, body_rect.top() + 32.0),
                        Pos2::new(screen.right() - 48.0, screen.bottom()),
                    );
                    if content_rect.is_positive() {
                        ui.scope_builder(UiBuilder::new().max_rect(content_rect), |content| {
                            egui::ScrollArea::vertical()
                                .auto_shrink([false, false])
                                .show(content, |content| {
                                    content.set_max_width(900.0);
                                    render_content(
                                        content,
                                        state.active_section,
                                        project_loaded,
                                        recent_projects,
                                        &mut actions,
                                    );
                                });
                        });
                    }
                });
        });
    actions
}

fn render_content(
    ui: &mut Ui,
    section: BackstageSection,
    project_loaded: bool,
    recent_projects: &[RecentProjectEntry],
    actions: &mut Vec<BackstageAction>,
) {
    let palette = crate::theme::palette(ui.ctx());
    match section {
        BackstageSection::New => {
            heading(
                ui,
                "新建工程",
                "选择初始工作区布局。模板仅配置面板，不会添加数据文件。",
            );
            let templates = [
                (
                    Lucide::ChartNoAxesCombined,
                    "CAN 分析",
                    "打开报文监控与资源管理器，适合从 CAN 日志开始分析。",
                    NewProjectTemplate::CanAnalysis,
                ),
                (
                    Lucide::Database,
                    "DBC 信号分析",
                    "打开曲线面板，通过添加信号选择 DBC 信号进行分析。",
                    NewProjectTemplate::DbcSignalAnalysis,
                ),
                (
                    Lucide::FolderOpen,
                    "空白工作区",
                    "仅打开资源管理器，按自己的习惯安排工作区。",
                    NewProjectTemplate::BlankWorkspace,
                ),
            ];
            let columns = (((ui.available_width() + TEMPLATE_CARD_GAP)
                / (TEMPLATE_CARD_WIDTH + TEMPLATE_CARD_GAP))
                .floor() as usize)
                .clamp(1, templates.len());
            for row in templates.chunks(columns) {
                let item_spacing = ui.spacing().item_spacing.x;
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.horizontal(|ui| {
                    for (index, &(icon, title, description, template)) in row.iter().enumerate() {
                        if index > 0 {
                            ui.add_space(TEMPLATE_CARD_GAP);
                        }
                        template_card(ui, icon, title, description, template, actions);
                    }
                });
                ui.spacing_mut().item_spacing.x = item_spacing;
                ui.add_space(12.0);
            }
        }
        BackstageSection::Open => {
            heading(ui, "打开工程", "选择已有工程文件，或从最近列表中打开。");
            if action_button(ui, "浏览本地文件…", false)
                .on_hover_text("选择一个工程文件")
                .clicked()
            {
                actions.push(BackstageAction::OpenProject);
            }
            ui.add_space(20.0);
            if !recent_projects.is_empty() {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("最近工程")
                            .font(theme::sans_font(13.0, 600))
                            .color(palette.text_primary),
                    );
                    if ui.small_button("清空列表").clicked() {
                        actions.push(BackstageAction::ClearRecent);
                    }
                });
                for project in recent_projects {
                    let (rect, _) = ui
                        .allocate_exact_size(Vec2::new(ui.available_width(), 60.0), Sense::hover());
                    ui.painter().rect_filled(
                        rect,
                        4.0,
                        if ui.rect_contains_pointer(rect) {
                            palette.bg_tertiary
                        } else {
                            palette.bg_secondary
                        },
                    );
                    ui.painter().rect_stroke(
                        rect,
                        4.0,
                        egui::Stroke::new(1.0, palette.border),
                        egui::StrokeKind::Inside,
                    );
                    ui.scope_builder(
                        UiBuilder::new()
                            .max_rect(rect.shrink2(Vec2::new(12.0, 8.0)))
                            .layout(Layout::top_down(Align::Min)),
                        |row| {
                            row.horizontal(|row| {
                                row.label(
                                    RichText::new(&project.name)
                                        .font(theme::sans_font(13.0, 500))
                                        .color(palette.text_primary),
                                );
                                row.with_layout(Layout::right_to_left(Align::Center), |row| {
                                    row.label(
                                        RichText::new(&project.opened_at)
                                            .font(theme::sans_font(11.0, 400))
                                            .color(palette.text_secondary),
                                    );
                                });
                            });
                            row.label(
                                RichText::new(&project.path)
                                    .font(theme::mono_font(11.0, 400))
                                    .color(palette.text_secondary),
                            );
                        },
                    );
                    ui.advance_cursor_after_rect(rect);
                    let response = ui.interact(
                        rect,
                        ui.scope_id()
                            .with(("recent-project", project.path.as_str())),
                        Sense::click(),
                    );
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            true,
                            format!("打开 {}", project.name),
                        )
                    });
                    let response = response.on_hover_text(&project.path);
                    if response.clicked() {
                        actions.push(BackstageAction::OpenRecent(PathBuf::from(&project.path)));
                    }
                    response.context_menu(|ui| {
                        if ui.button("从列表中移除").clicked() {
                            actions
                                .push(BackstageAction::RemoveRecent(PathBuf::from(&project.path)));
                            ui.close();
                        }
                        if ui.button("清空列表").clicked() {
                            actions.push(BackstageAction::ClearRecent);
                            ui.close();
                        }
                    });
                }
            }
        }
        BackstageSection::Save | BackstageSection::SaveAs => {
            let save_as = section == BackstageSection::SaveAs;
            heading(
                ui,
                if save_as { "另存为" } else { "保存工程" },
                if save_as {
                    "将当前工程保存为新文件。"
                } else {
                    "将当前工程保存到文件。快捷键：Ctrl+S"
                },
            );
            if project_loaded
                && action_button(ui, if save_as { "另存为…" } else { "保存" }, false).clicked()
            {
                actions.push(section.action());
            }
            if !project_loaded {
                ui.label("当前未打开工程");
            }
        }
        BackstageSection::CloseProject => {
            heading(ui, "关闭工程", "关闭当前工程并返回欢迎界面。");
            if project_loaded && action_button(ui, "关闭工程", true).clicked() {
                actions.push(BackstageAction::CloseProject);
            }
            if !project_loaded {
                ui.label("当前未打开工程");
            }
        }
    }
}

fn action_button(ui: &mut Ui, label: &str, danger: bool) -> egui::Response {
    let palette = crate::theme::palette(ui.ctx());
    let fill = if danger {
        palette.error
    } else {
        palette.accent
    };
    ui.add(
        egui::Button::new(
            RichText::new(label)
                .font(theme::sans_font(13.0, 500))
                .color(palette.accent_foreground),
        )
        .fill(fill)
        .corner_radius(egui::CornerRadius::same(4)),
    )
}

fn heading(ui: &mut Ui, title: &str, description: &str) {
    let palette = crate::theme::palette(ui.ctx());
    ui.label(
        RichText::new(title)
            .font(theme::sans_font(22.0, 600))
            .color(palette.text_primary),
    );
    ui.add_space(8.0);
    ui.label(
        RichText::new(description)
            .font(theme::sans_font(13.0, 400))
            .color(palette.text_secondary),
    );
    ui.add_space(24.0);
}

fn template_card(
    ui: &mut Ui,
    icon: Lucide,
    title: &str,
    description: &str,
    template: NewProjectTemplate,
    actions: &mut Vec<BackstageAction>,
) {
    let palette = crate::theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(Vec2::new(TEMPLATE_CARD_WIDTH, 168.0), Sense::hover());
    ui.painter().rect_filled(
        rect,
        6.0,
        if ui.rect_contains_pointer(rect) {
            palette.bg_tertiary
        } else {
            palette.bg_secondary
        },
    );
    ui.painter().rect_stroke(
        rect,
        6.0,
        egui::Stroke::new(
            1.0,
            if ui.rect_contains_pointer(rect) {
                palette.accent
            } else {
                palette.border
            },
        ),
        egui::StrokeKind::Inside,
    );
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(16.0, 14.0)))
            .layout(Layout::top_down(Align::Min)),
        |card| {
            card.add(components::icon_with_color(icon, 22.0, palette.accent));
            card.add_space(12.0);
            card.label(
                RichText::new(title)
                    .font(theme::sans_font(14.0, 600))
                    .color(palette.text_primary),
            );
            card.add_space(6.0);
            card.label(
                RichText::new(description)
                    .font(theme::sans_font(12.0, 400))
                    .color(palette.text_secondary),
            );
        },
    );
    ui.advance_cursor_after_rect(rect);
    let response = ui.interact(
        rect,
        ui.scope_id().with(("template-card", title)),
        Sense::click(),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{title} 模板"))
    });
    if response.clicked() {
        actions.push(BackstageAction::NewProject(template));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn open_section_requests_project_file_picker() {
        let state = std::cell::RefCell::new(BackstageState {
            open: true,
            ..BackstageState::default()
        });
        let actions = std::cell::RefCell::new(Vec::new());
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            actions
                .borrow_mut()
                .extend(render(ui.ctx(), &mut state.borrow_mut(), false, &[]));
        });

        harness.get_by_label("打开").click();
        harness.run();
        harness.get_by_label("浏览本地文件…").click();
        harness.run();

        assert!(actions.borrow().contains(&BackstageAction::OpenProject));
    }

    #[test]
    fn selecting_a_template_requests_a_new_project() {
        let state = std::cell::RefCell::new(BackstageState {
            open: true,
            ..BackstageState::default()
        });
        let actions = std::cell::RefCell::new(Vec::new());
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            actions
                .borrow_mut()
                .extend(render(ui.ctx(), &mut state.borrow_mut(), false, &[]));
        });

        harness.get_by_label("CAN 分析 模板").click();
        harness.run();

        assert!(actions.borrow().contains(&BackstageAction::NewProject(
            NewProjectTemplate::CanAnalysis
        )));
    }

    #[test]
    fn save_section_remains_reachable_without_a_loaded_project() {
        let state = std::cell::RefCell::new(BackstageState {
            open: true,
            ..BackstageState::default()
        });
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            render(ui.ctx(), &mut state.borrow_mut(), false, &[]);
        });

        harness.get_by_label("保存").click();
        harness.run();

        let _ = harness.get_by_label("当前未打开工程");
    }

    #[test]
    fn template_cards_have_a_visible_gap_and_share_a_row() {
        let state = std::cell::RefCell::new(BackstageState {
            open: true,
            ..BackstageState::default()
        });
        let harness = Harness::builder()
            .with_size(Vec2::new(1150.0, 760.0))
            .allow_missing_glyphs()
            .build_ui(|ui| {
                render(ui.ctx(), &mut state.borrow_mut(), false, &[]);
            });

        let first = harness.get_by_label("CAN 分析 模板").rect();
        let second = harness.get_by_label("DBC 信号分析 模板").rect();
        let third = harness.get_by_label("空白工作区 模板").rect();

        assert!(
            second.left() - first.right() >= TEMPLATE_CARD_GAP,
            "first: {first:?}, second: {second:?}"
        );
        assert!(
            third.left() - second.right() >= TEMPLATE_CARD_GAP,
            "second: {second:?}, third: {third:?}"
        );
        assert_eq!(first.top(), second.top());
        assert_eq!(second.top(), third.top());
    }
}
