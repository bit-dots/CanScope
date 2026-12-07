use std::path::{Path, PathBuf};

use egui::{Context, Id, RichText};
use egui_lucide::Lucide;

use crate::ui::{
    backstage::NewProjectTemplate,
    components::{self, ButtonVariant},
};

pub struct State {
    pub open: bool,
    pub name: String,
    pub parent_folder: String,
    pub create_subfolder: bool,
    pub error: Option<String>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            open: false,
            name: String::new(),
            parent_folder: String::new(),
            create_subfolder: true,
            error: None,
        }
    }
}

impl State {
    pub fn begin(&mut self, parent_folder: String) {
        self.open = true;
        self.name.clear();
        self.parent_folder = parent_folder;
        self.create_subfolder = true;
        self.error = None;
    }

    fn can_create(&self) -> bool {
        is_valid_project_name(&self.name) && !self.parent_folder.trim().is_empty()
    }

    fn preview_path(&self) -> String {
        let name = self.name.trim();
        let name = if name.is_empty() { "未命名" } else { name };
        build_project_path(
            name,
            Path::new(self.parent_folder.trim()),
            self.create_subfolder,
        )
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| format!("{name}.canscope"))
    }
}

pub enum Action {
    Browse,
    Create(PathBuf),
    Cancel,
}

pub fn render(
    ctx: &Context,
    state: &mut State,
    template: Option<NewProjectTemplate>,
) -> Option<Action> {
    if !state.open {
        return None;
    }

    let palette = crate::theme::palette(ctx);
    let dialog_width = (ctx.content_rect().width() * 0.9).min(520.0);
    let mut action = None;
    let response = egui::Modal::new(Id::unique(egui::IdSalt::new("new-project-modal")))
        .backdrop_color(palette.overlay_bg)
        .frame(
            egui::Frame::new()
                .fill(palette.bg_secondary)
                .stroke(egui::Stroke::new(1.0, palette.border))
                .corner_radius(egui::CornerRadius::same(6))
                .inner_margin(egui::Margin::same(0)),
        )
        .show(ctx, |ui| {
            ui.set_min_width(dialog_width);
            ui.set_max_width(dialog_width);
            egui::Frame::new()
                .inner_margin(egui::Margin::same(20))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("新建工程")
                                .font(crate::theme::sans_font(17.0, 600))
                                .color(palette.text_primary),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if components::icon_button(ui, Lucide::X, 18.0, "关闭新建工程", true)
                                .clicked()
                            {
                                action = Some(Action::Cancel);
                            }
                        });
                    });
                    ui.add_space(8.0);
                    ui.colored_label(palette.text_secondary, "工作区模板");
                    ui.label(template_name(template));
                    ui.add_space(14.0);

                    ui.label(RichText::new("工程名称 *").color(palette.text_primary));
                    ui.add(
                        egui::TextEdit::singleline(&mut state.name)
                            .desired_width(ui.available_width())
                            .hint_text("例如：CAN 总线分析"),
                    );
                    if !state.name.is_empty() && !is_valid_project_name(&state.name) {
                        ui.colored_label(
                            palette.error,
                            "工程名称不能包含路径分隔符，也不能是“.”或“..”。",
                        );
                    }
                    ui.add_space(12.0);

                    ui.label(RichText::new("父文件夹").color(palette.text_primary));
                    ui.horizontal(|ui| {
                        let browse_width = 72.0;
                        let path_width = (ui.available_width() - browse_width - 8.0).max(80.0);
                        ui.add_sized(
                            [path_width, 28.0],
                            egui::TextEdit::singleline(&mut state.parent_folder)
                                .hint_text("选择或输入文件夹路径"),
                        );
                        if ui
                            .add_sized([browse_width, 28.0], egui::Button::new("浏览"))
                            .clicked()
                        {
                            action = Some(Action::Browse);
                        }
                    });
                    ui.add_space(8.0);
                    ui.checkbox(&mut state.create_subfolder, "创建子文件夹");
                    ui.add_space(12.0);

                    egui::Frame::new()
                        .fill(palette.bg_primary)
                        .stroke(egui::Stroke::new(1.0, palette.border))
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.colored_label(
                                palette.text_secondary,
                                if state.create_subfolder {
                                    "将创建以下目录和工程文件："
                                } else {
                                    "工程文件将保存为："
                                },
                            );
                            ui.add(
                                egui::Label::new(
                                    RichText::new(state.preview_path())
                                        .monospace()
                                        .color(palette.accent),
                                )
                                .wrap(),
                            );
                        });
                    if let Some(error) = &state.error {
                        ui.add_space(8.0);
                        ui.colored_label(palette.error, error);
                    }
                    ui.add_space(16.0);

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let create_response = ui
                            .add_enabled_ui(state.can_create(), |ui| {
                                components::button(ui, "创建工程", ButtonVariant::Accent)
                            })
                            .inner;
                        if create_response.clicked()
                            && let Some(path) = build_project_path(
                                &state.name,
                                Path::new(state.parent_folder.trim()),
                                state.create_subfolder,
                            )
                        {
                            action = Some(Action::Create(path));
                        }
                        if components::button(ui, "取消", ButtonVariant::Muted).clicked() {
                            action = Some(Action::Cancel);
                        }
                    });
                });
        });

    if response.should_close() && action.is_none() {
        action = Some(Action::Cancel);
    }
    action
}

pub fn is_valid_project_name(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name
            .chars()
            .any(|character| matches!(character, '/' | '\\'))
}

pub fn build_project_path(
    name: &str,
    parent_folder: &Path,
    create_subfolder: bool,
) -> Option<PathBuf> {
    let name = name.trim();
    if !is_valid_project_name(name) || parent_folder.as_os_str().is_empty() {
        return None;
    }
    let mut path = parent_folder.to_path_buf();
    if create_subfolder {
        path.push(name);
    }
    path.push(format!("{name}.canscope"));
    Some(path)
}

fn template_name(template: Option<NewProjectTemplate>) -> &'static str {
    match template {
        Some(NewProjectTemplate::CanAnalysis) => "CAN 分析",
        Some(NewProjectTemplate::DbcSignalAnalysis) => "DBC 信号分析",
        Some(NewProjectTemplate::BlankWorkspace) => "空白工作区",
        None => "默认工作区",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};
    use std::cell::RefCell;

    #[test]
    fn project_path_respects_subfolder_option() {
        let parent = Path::new("/projects");
        assert_eq!(
            build_project_path("CAN 分析", parent, true),
            Some(PathBuf::from("/projects/CAN 分析/CAN 分析.canscope"))
        );
        assert_eq!(
            build_project_path("CAN 分析", parent, false),
            Some(PathBuf::from("/projects/CAN 分析.canscope"))
        );
    }

    #[test]
    fn project_name_must_be_a_single_path_component() {
        assert!(is_valid_project_name("CAN 分析"));
        assert!(!is_valid_project_name(""));
        assert!(!is_valid_project_name(".."));
        assert!(!is_valid_project_name("nested/project"));
        assert!(!is_valid_project_name(r"nested\project"));
        assert_eq!(build_project_path("project", Path::new(""), true), None);
    }

    #[test]
    fn dialog_shows_subfolder_option_and_submits_previewed_path() {
        let state = RefCell::new(State {
            open: true,
            name: "CAN 分析".to_owned(),
            parent_folder: "/projects".to_owned(),
            ..State::default()
        });
        let actions = RefCell::new(Vec::new());
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            if let Some(action) = render(
                &ui.ctx(),
                &mut state.borrow_mut(),
                Some(NewProjectTemplate::CanAnalysis),
            ) {
                actions.borrow_mut().push(action);
            }
        });

        assert!(harness.query_by_label("创建子文件夹").is_some());
        assert!(
            harness
                .query_by_label("/projects/CAN 分析/CAN 分析.canscope")
                .is_some()
        );
        harness.get_by_label("创建工程").click();
        harness.run();

        assert!(matches!(
            actions.borrow().last(),
            Some(Action::Create(path))
                if path == &PathBuf::from("/projects/CAN 分析/CAN 分析.canscope")
        ));
    }
}
