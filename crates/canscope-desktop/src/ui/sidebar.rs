use crate::data::synthetic::SyntheticRuntime;
use canscope_app_core::AppState;
use canscope_app_core::Command;
use egui::Ui;

pub fn render(root: &mut Ui, state: &mut AppState, synthetic: &SyntheticRuntime) {
    if !state.ui.sidebar_visible {
        return;
    }

    egui::Panel::left("sidebar")
        .exact_size(state.ui.sidebar_width)
        .show(root, |ui| {
            ui.horizontal(|ui| {
                ui.heading("信号");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(synthetic.signals.len().to_string());
                    if ui.small_button("收起").clicked() {
                        state.apply(Command::ToggleSidebar);
                    }
                });
            });
            ui.separator();
            egui::ScrollArea::vertical().show(ui, |ui| {
                for signal in &synthetic.signals {
                    let visible = state
                        .chart
                        .as_ref()
                        .is_some_and(|chart| chart.visible.contains(&signal.key));
                    let mut checked = visible;
                    if ui.checkbox(&mut checked, &signal.name).changed() {
                        state.apply(Command::ToggleSignalVisible(signal.key.clone()));
                    }
                }
            });

            let handle_rect = egui::Rect::from_min_size(
                ui.max_rect().right_top() - egui::vec2(5.0, 0.0),
                egui::vec2(10.0, ui.max_rect().height()),
            );
            let handle = ui.allocate_rect(handle_rect, egui::Sense::drag());
            if handle.dragged() {
                state.apply(Command::SetSidebarWidth(
                    state.ui.sidebar_width + handle.drag_delta().x,
                ));
            }
        });
}
