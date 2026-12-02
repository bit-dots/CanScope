use canscope_app_core::AppState;
use canscope_app_core::Command;
use egui::Ui;

pub fn render(root: &mut Ui, state: &mut AppState) {
    if !state.ui.sidebar_visible {
        return;
    }

    egui::Panel::left("sidebar")
        .exact_size(state.ui.sidebar_width)
        .show(root, |ui| {
            ui.horizontal(|ui| {
                ui.heading("信号");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label("0");
                    if ui.small_button("收起").clicked() {
                        state.apply(Command::ToggleSidebar);
                    }
                });
            });
            ui.separator();
            ui.centered_and_justified(|ui| {
                ui.label("合成信号将在 N2c 接入");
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
