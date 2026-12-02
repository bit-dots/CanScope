#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectInfo {
    pub name: String,
}

impl Default for ProjectInfo {
    fn default() -> Self {
        Self {
            name: "未命名工程".to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiState {
    pub sidebar_visible: bool,
    pub sidebar_width: f32,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            sidebar_visible: true,
            sidebar_width: 240.0,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppState {
    pub project: ProjectInfo,
    pub ui: UiState,
    pub revision: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_app_state_is_consistent() {
        let state = AppState::default();
        assert_eq!(state.project.name, "未命名工程");
        assert!(state.ui.sidebar_visible);
        assert_eq!(state.ui.sidebar_width, 240.0);
        assert_eq!(state.revision, 0);
    }
}
