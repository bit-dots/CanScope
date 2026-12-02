use canscope_app_core::AppState;
use eframe::{App, CreationContext, Frame};

use crate::{fonts, theme, ui};

pub struct CanScopeApp {
    state: AppState,
}

impl CanScopeApp {
    pub fn new(cc: &CreationContext<'_>) -> Self {
        theme::apply_theme(&cc.egui_ctx);
        cc.egui_ctx.set_fonts(fonts::load_font_definitions());
        Self {
            state: AppState::default(),
        }
    }
}

impl App for CanScopeApp {
    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut Frame) {
        ui::ribbon::render(root);
        ui::statusbar::render(root);
        ui::sidebar::render(root, &mut self.state);
        ui::workspace::render(root);
    }
}
