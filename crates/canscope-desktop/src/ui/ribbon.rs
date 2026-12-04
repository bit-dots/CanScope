use canscope_app_core::{AppState, Command, Event, PanelKind};
use egui::{RichText, Ui};

pub fn render(root: &mut Ui, state: &mut AppState) -> Vec<Event> {
    let mut events = Vec::new();
    egui::Panel::top("ribbon")
        .exact_size(64.0)
        .show(root, |ui| {
            ui.horizontal_centered(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new("文件").size(11.0).strong());
                    ui.horizontal(|ui| {
                        if ui
                            .add(egui::Button::new("新建工程").min_size([76.0, 30.0].into()))
                            .clicked()
                        {
                            events.push(Event::NewProjectRequested);
                        }
                        if ui
                            .add(egui::Button::new("打开工程").min_size([76.0, 30.0].into()))
                            .clicked()
                        {
                            events.push(Event::OpenProjectRequested);
                        }
                        if ui
                            .add(egui::Button::new("保存").min_size([56.0, 30.0].into()))
                            .clicked()
                        {
                            events.push(Event::SaveProjectRequested);
                        }
                        if ui
                            .add(egui::Button::new("另存为").min_size([64.0, 30.0].into()))
                            .clicked()
                        {
                            events.push(Event::SaveProjectAsRequested);
                        }
                    });
                });
                ui.separator();
                ui.vertical(|ui| {
                    ui.label(RichText::new("连接 / 测量").size(11.0).strong());
                    ui.horizontal(|ui| {
                        ui.add_enabled(
                            false,
                            egui::Button::new("在线").min_size([48.0, 30.0].into()),
                        );
                        ui.add_enabled(
                            false,
                            egui::Button::new("启动").min_size([48.0, 30.0].into()),
                        );
                        ui.add_enabled(
                            false,
                            egui::Button::new("停止").min_size([48.0, 30.0].into()),
                        );
                    });
                });
                ui.separator();
                ui.vertical(|ui| {
                    ui.label(RichText::new("报文").size(11.0).strong());
                    let response = ui.add(egui::Button::new("曲线").min_size([72.0, 30.0].into()));
                    if response.clicked() {
                        events.push(state.apply(Command::OpenPanel(PanelKind::Chart)));
                    }
                    let response = ui.add(egui::Button::new("报文").min_size([72.0, 30.0].into()));
                    if response.clicked() {
                        events.push(state.apply(Command::OpenPanel(PanelKind::FrameMonitor)));
                    }
                });
                ui.separator();
                ui.vertical(|ui| {
                    ui.label(RichText::new("记录与回放").size(11.0).strong());
                    let response = ui.add(egui::Button::new("回放").min_size([72.0, 30.0].into()));
                    if response.clicked() {
                        events.push(state.apply(Command::OpenPanel(PanelKind::Playback)));
                    }
                });
                ui.separator();
                ui.vertical(|ui| {
                    ui.label(RichText::new("工程").size(11.0).strong());
                    let response = ui.add(egui::Button::new("资源").min_size([72.0, 30.0].into()));
                    if response.clicked() {
                        events.push(state.apply(Command::OpenPanel(PanelKind::Resource)));
                    }
                });
                ui.separator();
                ui.vertical(|ui| {
                    ui.label(RichText::new("分析").size(11.0).strong());
                    ui.add_enabled(
                        false,
                        egui::Button::new("分析").min_size([72.0, 30.0].into()),
                    );
                });
                ui.separator();
                ui.vertical(|ui| {
                    ui.label(RichText::new("工具").size(11.0).strong());
                    if ui
                        .add(egui::Button::new("设置").min_size([72.0, 30.0].into()))
                        .clicked()
                    {
                        events.push(Event::SettingsRequested);
                    }
                });
                ui.separator();
                let sidebar_response =
                    ui.add(egui::Button::new("侧栏").min_size([72.0, 30.0].into()));
                if sidebar_response.clicked() {
                    state.apply(canscope_app_core::Command::ToggleSidebar);
                }
            });
        });
    events
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn clicking_chart_opens_a_chart_panel() {
        let mut state = AppState::default();
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            render(ui, &mut state);
        });

        harness.get_by_label("曲线").click();
        harness.run();
        drop(harness);

        assert_eq!(state.panels.len(), 1);
        assert_eq!(state.panels[0].kind, PanelKind::Chart);
        assert!(state.chart.is_some());
    }

    #[test]
    fn clicking_resource_opens_the_resource_panel() {
        let mut state = AppState::default();
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            render(ui, &mut state);
        });

        harness.get_by_label("资源").click();
        harness.run();
        drop(harness);

        assert_eq!(state.panels.len(), 1);
        assert_eq!(state.panels[0].kind, PanelKind::Resource);
    }

    #[test]
    fn project_save_buttons_emit_save_events() {
        let mut state = AppState::default();
        let events = std::cell::RefCell::new(Vec::new());
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            events.borrow_mut().extend(render(ui, &mut state));
        });

        harness.get_by_label("保存").click();
        harness.run();
        drop(harness);
        assert!(events.borrow().contains(&Event::SaveProjectRequested));

        events.borrow_mut().clear();
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            events.borrow_mut().extend(render(ui, &mut state));
        });
        harness.get_by_label("另存为").click();
        harness.run();
        drop(harness);
        assert!(events.borrow().contains(&Event::SaveProjectAsRequested));
    }

    #[test]
    fn open_project_button_emits_open_event() {
        let mut state = AppState::default();
        let events = std::cell::RefCell::new(Vec::new());
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            events.borrow_mut().extend(render(ui, &mut state));
        });

        harness.get_by_label("打开工程").click();
        harness.run();

        assert!(events.borrow().contains(&Event::OpenProjectRequested));
    }

    #[test]
    fn new_project_button_emits_new_event() {
        let mut state = AppState::default();
        let events = std::cell::RefCell::new(Vec::new());
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            events.borrow_mut().extend(render(ui, &mut state));
        });

        harness.get_by_label("新建工程").click();
        harness.run();

        assert!(events.borrow().contains(&Event::NewProjectRequested));
    }
}
