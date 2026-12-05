use std::path::PathBuf;

use canscope_app_core::RecentProjectEntry;
use egui::{Align, Area, Id, Layout, Order, RichText, Sense, Ui, Vec2};
use egui_lucide::Lucide;

use crate::theme;
use crate::ui::components;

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

pub fn render(
    ctx: &egui::Context,
    state: &mut BackstageState,
    project_loaded: bool,
    recent_projects: &[RecentProjectEntry],
) -> Vec<BackstageAction> {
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
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.set_min_size(screen.size());
            ui.set_max_size(screen.size());
            egui::Frame::new().fill(theme::BG_PRIMARY).show(ui, |ui| {
                ui.set_min_size(screen.size());
                ui.set_max_size(screen.size());
                ui.vertical(|ui| {
                    ui.set_min_width(screen.width());
                    ui.set_max_width(screen.width());
                    ui.allocate_ui_with_layout(
                        Vec2::new(screen.width(), 48.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            if ui
                                .add(
                                    egui::Button::image_and_text(
                                        components::icon(Lucide::ArrowLeft, 16.0).image(),
                                        "返回",
                                    )
                                    .frame_when_inactive(false),
                                )
                                .clicked()
                            {
                                state.open = false;
                                actions.push(BackstageAction::Close);
                            }
                            ui.add_space(12.0);
                            ui.label(
                                RichText::new("CanScope")
                                    .font(theme::sans_font(14.0, 600))
                                    .color(theme::TEXT_PRIMARY),
                            );
                        },
                    );
                    ui.painter().hline(
                        ui.max_rect().x_range(),
                        ui.cursor().min.y,
                        egui::Stroke::new(1.0, theme::BORDER),
                    );
                    ui.horizontal(|ui| {
                        ui.allocate_ui_with_layout(
                            Vec2::new(200.0, screen.height() - 49.0),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.set_min_width(200.0);
                                ui.set_max_width(200.0);
                                for section in BackstageSection::ALL {
                                    let enabled = project_loaded
                                        || !matches!(
                                            section,
                                            BackstageSection::Save
                                                | BackstageSection::SaveAs
                                                | BackstageSection::CloseProject
                                        );
                                    let selected = state.active_section == section;
                                    let response = ui.add_enabled(
                                        enabled,
                                        egui::Button::new(section.label())
                                            .min_size(Vec2::new(184.0, 36.0))
                                            .corner_radius(egui::CornerRadius::same(4))
                                            .fill(if selected {
                                                theme::BG_TERTIARY
                                            } else {
                                                theme::BG_SECONDARY
                                            }),
                                    );
                                    if response.clicked() {
                                        state.active_section = section;
                                    }
                                    if section == BackstageSection::CloseProject {
                                        ui.add_space(8.0);
                                    }
                                }
                            },
                        );
                        let (divider, _) = ui.allocate_exact_size(
                            Vec2::new(1.0, screen.height() - 49.0),
                            Sense::hover(),
                        );
                        ui.painter().vline(
                            divider.center().x,
                            divider.y_range(),
                            egui::Stroke::new(1.0, theme::BORDER),
                        );
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.add_space(32.0);
                                ui.horizontal(|ui| {
                                    ui.add_space(48.0);
                                    ui.set_min_width((screen.width() - 248.0).max(0.0));
                                    ui.set_max_width((screen.width() - 248.0).max(0.0));
                                    render_content(
                                        ui,
                                        state.active_section,
                                        project_loaded,
                                        recent_projects,
                                        &mut actions,
                                    );
                                });
                            });
                    });
                });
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
    match section {
        BackstageSection::New => {
            heading(
                ui,
                "新建工程",
                "选择初始工作区布局。模板仅配置面板，不会添加数据文件。",
            );
            ui.horizontal(|ui| {
                template_card(
                    ui,
                    Lucide::ChartNoAxesCombined,
                    "CAN 分析",
                    "打开报文监控与资源管理器，适合从 CAN 日志开始分析。",
                    NewProjectTemplate::CanAnalysis,
                    actions,
                );
                template_card(
                    ui,
                    Lucide::Database,
                    "DBC 信号分析",
                    "打开曲线面板，通过添加信号选择 DBC 信号进行分析。",
                    NewProjectTemplate::DbcSignalAnalysis,
                    actions,
                );
                template_card(
                    ui,
                    Lucide::FolderOpen,
                    "空白工作区",
                    "仅打开资源管理器，按自己的习惯安排工作区。",
                    NewProjectTemplate::BlankWorkspace,
                    actions,
                );
            });
        }
        BackstageSection::Open => {
            heading(ui, "打开工程", "选择已有工程文件，或从最近列表中打开。");
            if ui.button("浏览本地文件…").clicked() {
                actions.push(BackstageAction::OpenProject);
            }
            ui.add_space(20.0);
            if !recent_projects.is_empty() {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("最近工程")
                            .font(theme::sans_font(13.0, 600))
                            .color(theme::TEXT_PRIMARY),
                    );
                    if ui.small_button("清空列表").clicked() {
                        actions.push(BackstageAction::ClearRecent);
                    }
                });
                for project in recent_projects {
                    let response = ui
                        .add_sized(
                            Vec2::new((ui.available_width() - 12.0).max(240.0), 52.0),
                            egui::Button::new(
                                RichText::new(format!(
                                    "{}\n{} · {}",
                                    project.name, project.path, project.opened_at
                                ))
                                .color(theme::TEXT_PRIMARY),
                            )
                            .fill(theme::BG_SECONDARY)
                            .corner_radius(egui::CornerRadius::same(4)),
                        )
                        .on_hover_text(&project.path);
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
                && ui
                    .button(if save_as { "另存为…" } else { "保存" })
                    .clicked()
            {
                actions.push(section.action());
            }
            if !project_loaded {
                ui.label("当前未打开工程");
            }
        }
        BackstageSection::CloseProject => {
            heading(ui, "关闭工程", "关闭当前工程并返回欢迎界面。");
            if project_loaded && ui.button("关闭工程").clicked() {
                actions.push(BackstageAction::CloseProject);
            }
            if !project_loaded {
                ui.label("当前未打开工程");
            }
        }
    }
}

fn heading(ui: &mut Ui, title: &str, description: &str) {
    ui.label(
        RichText::new(title)
            .font(theme::sans_font(22.0, 600))
            .color(theme::TEXT_PRIMARY),
    );
    ui.add_space(8.0);
    ui.label(
        RichText::new(description)
            .font(theme::sans_font(13.0, 400))
            .color(theme::TEXT_SECONDARY),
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
    let response = ui.add_sized(
        Vec2::new(220.0, 152.0),
        egui::Button::image_and_text(
            components::icon_with_color(icon, 18.0, theme::ACCENT).image(),
            RichText::new(format!("{title}\n\n{description}"))
                .font(theme::sans_font(13.0, 400))
                .color(theme::TEXT_SECONDARY),
        )
        .fill(theme::BG_SECONDARY)
        .stroke(egui::Stroke::new(1.0, theme::BORDER))
        .corner_radius(egui::CornerRadius::same(4)),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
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

        harness.get_by_label("CAN 分析").click();
        harness.run();

        assert!(actions.borrow().contains(&BackstageAction::NewProject(
            NewProjectTemplate::CanAnalysis
        )));
    }
}
