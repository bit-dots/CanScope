use canscope_app_core::AppState;
use egui::Ui;

pub fn render(root: &mut Ui, state: &mut AppState) {
    crate::workspace::render(root, state);
}
