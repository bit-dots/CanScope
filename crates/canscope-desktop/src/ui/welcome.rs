use canscope_app_core::RecentProjectEntry;
use egui::{RichText, Ui};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WelcomeAction {
    NewProject,
    OpenProject,
    OpenSettings,
    OpenRecent(PathBuf),
    RemoveRecent(PathBuf),
    RestoreLastProjectOnStartupChanged(bool),
}

pub fn render(
    root: &mut Ui,
    recent_projects: &[RecentProjectEntry],
    restore_last_project_on_startup: &mut bool,
    restoring_last_project: bool,
) -> Vec<WelcomeAction> {
    let mut actions = Vec::new();
    root.vertical_centered(|ui| {
        ui.add_space(48.0);
        ui.heading(RichText::new("CanScope").size(34.0).strong());
        ui.label("CAN 总线数据分析与回放");
        ui.add_space(20.0);
        if restoring_last_project {
            ui.spinner();
            ui.label("正在恢复上次工程…");
        }
        ui.add_enabled_ui(!restoring_last_project, |ui| {
            ui.horizontal(|ui| {
                if ui.button("新建工程").clicked() {
                    actions.push(WelcomeAction::NewProject);
                }
                if ui.button("打开工程").clicked() {
                    actions.push(WelcomeAction::OpenProject);
                }
                if ui.button("设置").clicked() {
                    actions.push(WelcomeAction::OpenSettings);
                }
            });
            if ui
                .checkbox(restore_last_project_on_startup, "启动时恢复上次工程")
                .changed()
            {
                actions.push(WelcomeAction::RestoreLastProjectOnStartupChanged(
                    *restore_last_project_on_startup,
                ));
            }
            ui.add_space(24.0);
            ui.heading("最近工程");
            if recent_projects.is_empty() {
                ui.label("暂无最近工程");
            } else {
                egui::ScrollArea::vertical()
                    .max_height(280.0)
                    .show(ui, |ui| {
                        for entry in recent_projects {
                            ui.horizontal(|ui| {
                                if ui.button(RichText::new(&entry.name).strong()).clicked() {
                                    actions.push(WelcomeAction::OpenRecent(PathBuf::from(
                                        &entry.path,
                                    )));
                                }
                                ui.label(&entry.path);
                                ui.label(recent_date(&entry.opened_at));
                                if ui.small_button("移除").clicked() {
                                    actions.push(WelcomeAction::RemoveRecent(PathBuf::from(
                                        &entry.path,
                                    )));
                                }
                            });
                        }
                    });
            }
        });
    });
    actions
}

fn recent_date(opened_at: &str) -> &str {
    opened_at
        .split_once('T')
        .map_or(opened_at, |(date, _)| date)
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
                .extend(render(ui, &projects, &mut restore, false));
        });

        harness.get_by_label("新建工程").click();
        harness.run();
        drop(harness);
        assert!(actions.borrow().contains(&WelcomeAction::NewProject));

        actions.borrow_mut().clear();
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            actions
                .borrow_mut()
                .extend(render(ui, &projects, &mut restore, false));
        });
        harness.get_by_label("打开工程").click();
        harness.run();
        drop(harness);
        assert!(actions.borrow().contains(&WelcomeAction::OpenProject));

        actions.borrow_mut().clear();
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            actions
                .borrow_mut()
                .extend(render(ui, &projects, &mut restore, false));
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
                .extend(render(ui, &projects, &mut restore, false));
        });

        harness.get_by_label("移除").click();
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
                .extend(render(ui, &projects, &mut restore, false));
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
}
