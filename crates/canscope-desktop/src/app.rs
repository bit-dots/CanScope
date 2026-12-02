use canscope_app_core::{AppState, ChartWindowState, PanelKind, UI_LAYOUT_VERSION, UiLayout};
use eframe::{App, CreationContext, Frame};

use crate::{config, fonts, theme, ui};

pub struct CanScopeApp {
    state: AppState,
}

impl CanScopeApp {
    pub fn new(cc: &CreationContext<'_>) -> Self {
        theme::apply_theme(&cc.egui_ctx);
        cc.egui_ctx.set_fonts(fonts::load_font_definitions());
        let mut state = AppState::default();
        if let Some(layout) = config::load_layout() {
            state.ui = layout.sidebar;
            state.panels = layout.panels;
            state.next_panel_id = state
                .panels
                .iter()
                .map(|panel| panel.id.0)
                .max()
                .unwrap_or(0);
            state.chart = state
                .panels
                .iter()
                .find(|panel| panel.kind == PanelKind::Chart)
                .map(|_| ChartWindowState::default());
        }
        Self { state }
    }
}

impl App for CanScopeApp {
    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut Frame) {
        ui::ribbon::render(root, &mut self.state);
        ui::statusbar::render(root);
        ui::sidebar::render(root, &mut self.state);
        ui::workspace::render(root, &mut self.state);
    }

    fn save(&mut self, _storage: &mut dyn eframe::Storage) {
        let layout = UiLayout {
            version: UI_LAYOUT_VERSION,
            panels: self.state.panels.clone(),
            sidebar: self.state.ui.clone(),
        };
        if !config::save_layout(&layout) {
            tracing::warn!("failed to save UI layout");
        }
    }
}
