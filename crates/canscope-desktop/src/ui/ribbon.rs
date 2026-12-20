use canscope_app_core::{
    AppState, Command, Event, LoadState, PanelKind, PlaybackCommand, PlaybackStatus, WorkMode,
};
use egui::{Align, Align2, CornerRadius, Layout, Rect, RichText, Sense, Stroke, Ui, Vec2};
use egui_lucide::Lucide;

use crate::theme;
use crate::ui::components;
use crate::ui::resource::ResourcePanelState;

const RIBBON_HEIGHT: f32 = 121.0;
const TAB_HEIGHT: f32 = 34.0;
const CONTENT_HEIGHT: f32 = RIBBON_HEIGHT - TAB_HEIGHT;
const GROUP_BUTTON_SIZE: Vec2 = Vec2::new(56.0, 52.0);
const ABOUT_ICON_BYTES: &[u8] = include_bytes!("../../../../assets/icons/icon.png");
const PROJECT_URL: &str = "https://github.com/bit-dots/CanScope";
const ISSUES_URL: &str = "https://github.com/bit-dots/CanScope/issues";
const RELEASE_NOTES_URL: &str = concat!(
    "https://github.com/bit-dots/CanScope/releases/tag/v",
    env!("CARGO_PKG_VERSION")
);
const LICENSE_URL: &str = "https://github.com/bit-dots/CanScope/blob/main/LICENSE";
const THIRD_PARTY_NOTICES_URL: &str =
    "https://github.com/bit-dots/CanScope/blob/main/THIRD_PARTY_NOTICES.md";
const ABOUT_VERSION_LABEL: &str = concat!("版本 ", env!("CARGO_PKG_VERSION"));

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum RibbonTab {
    File,
    Project,
    #[default]
    Analysis,
    Calibration,
    Diagnosis,
    Simulation,
    Acquisition,
    View,
    Tools,
    Help,
}

impl RibbonTab {
    const ALL: [Self; 10] = [
        Self::File,
        Self::Project,
        Self::Analysis,
        Self::Calibration,
        Self::Diagnosis,
        Self::Simulation,
        Self::Acquisition,
        Self::View,
        Self::Tools,
        Self::Help,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::File => "文件",
            Self::Project => "项目",
            Self::Analysis => "分析",
            Self::Calibration => "标定",
            Self::Diagnosis => "诊断",
            Self::Simulation => "仿真",
            Self::Acquisition => "采集",
            Self::View => "视图",
            Self::Tools => "工具",
            Self::Help => "帮助",
        }
    }
}

#[derive(Default)]
pub struct RibbonState {
    active_tab: RibbonTab,
    pub backstage: super::backstage::BackstageState,
    about_open: bool,
}

pub fn render_with_state(
    root: &mut Ui,
    state: &mut AppState,
    ribbon_state: &mut RibbonState,
    resource_panel_state: &mut ResourcePanelState,
    project_loaded: bool,
) -> Vec<Event> {
    let palette = crate::theme::palette(root.ctx());
    let mut events = Vec::new();
    egui::Panel::top("ribbon")
        .exact_size(RIBBON_HEIGHT)
        .frame(
            egui::Frame::new()
                .fill(palette.bg_secondary)
                .inner_margin(egui::Margin::symmetric(0, 2)),
        )
        .show(root, |ui| {
            let width = ui.available_width();
            ui.painter()
                .rect_filled(ui.max_rect(), 0.0, palette.bg_secondary);

            let content_tab = if project_loaded || ribbon_state.active_tab == RibbonTab::Help {
                ribbon_state.active_tab
            } else {
                RibbonTab::File
            };
            ui.allocate_ui_with_layout(
                Vec2::new(width, TAB_HEIGHT),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.add_space(8.0);
                    for tab in RibbonTab::ALL {
                        if !project_loaded && !matches!(tab, RibbonTab::File | RibbonTab::Help) {
                            continue;
                        }
                        render_tab(ui, tab, ribbon_state, project_loaded);
                    }
                },
            );
            let divider_y = ui.cursor().min.y;
            ui.painter().hline(
                ui.max_rect().x_range(),
                divider_y,
                Stroke::new(1.0, palette.border),
            );

            ui.allocate_ui_with_layout(
                Vec2::new(width, CONTENT_HEIGHT),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.painter()
                        .rect_filled(ui.max_rect(), 0.0, palette.bg_tertiary);
                    egui::ScrollArea::horizontal()
                        .id_salt("ribbon-content")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.set_min_height(CONTENT_HEIGHT - 2.0);
                            ui.add_space(8.0);
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                render_tab_content(
                                    ui,
                                    state,
                                    content_tab,
                                    project_loaded,
                                    resource_panel_state,
                                    &mut events,
                                    &mut ribbon_state.about_open,
                                );
                            });
                        });
                },
            );

            ui.painter().hline(
                ui.max_rect().x_range(),
                ui.max_rect().bottom(),
                Stroke::new(1.0, palette.border),
            );
        });
    render_about_dialog(root.ctx(), &mut ribbon_state.about_open);
    events
}

fn render_tab(ui: &mut Ui, tab: RibbonTab, ribbon_state: &mut RibbonState, project_loaded: bool) {
    let palette = crate::theme::palette(ui.ctx());
    let label = tab.label();
    let width = match tab {
        RibbonTab::Calibration | RibbonTab::Acquisition => 58.0,
        _ => 50.0,
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, TAB_HEIGHT), Sense::click());
    let selected = ribbon_state.active_tab == tab
        || (tab == RibbonTab::File && (ribbon_state.backstage.open || !project_loaded));
    if selected || response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), palette.bg_tertiary);
    }

    let color = if tab == RibbonTab::File {
        if response.hovered() {
            palette.accent_hover
        } else {
            palette.accent
        }
    } else if selected || response.hovered() {
        palette.text_primary
    } else {
        palette.text_secondary
    };
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        theme::sans_font(
            13.0,
            if selected || tab == RibbonTab::File {
                600
            } else {
                500
            },
        ),
        color,
    );

    if selected && tab != RibbonTab::File {
        ui.painter().rect_filled(
            Rect::from_min_max(
                egui::pos2(rect.left() + 8.0, rect.bottom() - 2.0),
                egui::pos2(rect.right() - 8.0, rect.bottom()),
            ),
            CornerRadius::same(1),
            palette.accent,
        );
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.shrink(2.0),
            CornerRadius::same(4),
            Stroke::new(2.0, palette.focus_ring),
            egui::StrokeKind::Inside,
        );
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if response.clicked() {
        if tab == RibbonTab::File {
            ribbon_state.backstage.open = true;
        } else {
            ribbon_state.active_tab = tab;
            ribbon_state.backstage.open = false;
        }
    }
    response.on_hover_text(if tab == RibbonTab::File && !project_loaded {
        "工程文件"
    } else {
        label
    });
}

fn render_tab_content(
    ui: &mut Ui,
    state: &mut AppState,
    tab: RibbonTab,
    project_loaded: bool,
    resource_panel_state: &mut ResourcePanelState,
    events: &mut Vec<Event>,
    about_open: &mut bool,
) {
    let palette = crate::theme::palette(ui.ctx());
    match tab {
        RibbonTab::File => {
            group(ui, "工程", |ui| {
                if ribbon_button(ui, Lucide::FilePlus, "新建工程", true, "新建工程").clicked()
                {
                    events.push(Event::NewProjectRequested);
                }
                if ribbon_button(ui, Lucide::FolderOpen, "打开工程", true, "打开工程").clicked()
                {
                    events.push(Event::OpenProjectRequested);
                }
            });
            group(ui, "工程文件", |ui| {
                if ribbon_button(ui, Lucide::Save, "保存", project_loaded, "保存工程").clicked()
                {
                    events.push(Event::SaveProjectRequested);
                }
                if ribbon_button(ui, Lucide::SaveAll, "另存为", project_loaded, "另存为").clicked()
                {
                    events.push(Event::SaveProjectAsRequested);
                }
            });
        }
        RibbonTab::Project => {
            let can_edit_config = state.session.playback.state == PlaybackStatus::Stopped;
            group(ui, "项目资源", |ui| {
                if ribbon_button(ui, Lucide::FolderTree, "资源管理", true, "打开资源管理").clicked()
                {
                    events.push(state.apply(Command::OpenPanel(PanelKind::Resource)));
                }
                if ribbon_button(ui, Lucide::Network, "通道", can_edit_config, "打开通道配置")
                    .clicked()
                {
                    resource_panel_state.open_channel_config();
                }
                if ribbon_button(
                    ui,
                    Lucide::Database,
                    "数据库",
                    can_edit_config,
                    "打开 DBC 资源",
                )
                .clicked()
                {
                    resource_panel_state.open_database_manager();
                }
            });
        }
        RibbonTab::Analysis => {
            let source_loaded = matches!(
                state.session.load,
                LoadState::Ready | LoadState::Indexing { .. }
            ) || state.session.source_meta.enabled_files > 0;
            let is_playing = state.session.playback.state == PlaybackStatus::Playing;
            let is_stopped = state.session.playback.state == PlaybackStatus::Stopped;
            group(ui, "连接 / 测量", |ui| {
                let offline = state.work_mode == WorkMode::Offline;
                ribbon_button_with_active(
                    ui,
                    Lucide::WifiOff,
                    "离线分析",
                    true,
                    offline,
                    "当前工作模式：离线分析（使用本地 ASC 文件）",
                );
                ribbon_button_with_active(
                    ui,
                    Lucide::Radio,
                    "在线采集",
                    false,
                    false,
                    "在线采集功能开发中",
                );
                if ribbon_button(
                    ui,
                    Lucide::Play,
                    "启动",
                    source_loaded && !is_playing,
                    "开始回放",
                )
                .clicked()
                {
                    events.push(state.apply(Command::Playback(PlaybackCommand::Play)));
                }
                if ribbon_button(ui, Lucide::Square, "停止", !is_stopped, "停止回放").clicked()
                {
                    events.push(state.apply(Command::Playback(PlaybackCommand::Stop)));
                }
            });
            group(ui, "报文", |ui| {
                ribbon_button(ui, Lucide::Send, "报文发送", false, "报文发送暂未接入");
                if ribbon_button(ui, Lucide::TableProperties, "报文", true, "报文监控").clicked()
                {
                    events.push(state.apply(Command::OpenPanel(PanelKind::FrameMonitor)));
                }
                if ribbon_button(ui, Lucide::ChartNoAxesCombined, "曲线", true, "打开曲线")
                    .clicked()
                {
                    events.push(state.apply(Command::OpenPanel(PanelKind::Chart)));
                }
            });
            group(ui, "记录与回放", |ui| {
                ribbon_button(ui, Lucide::CircleDot, "记录器", false, "记录器暂未接入");
                ribbon_button(ui, Lucide::Circle, "开始记录", false, "记录功能暂未接入");
                ribbon_button(ui, Lucide::Square, "停止记录", false, "记录功能暂未接入");
                if ribbon_button(ui, Lucide::FilePlay, "数据回放", true, "打开数据回放").clicked()
                {
                    events.push(state.apply(Command::OpenPanel(PanelKind::Playback)));
                }
            });
        }
        RibbonTab::View => {
            group(ui, "工作区", |ui| {
                let (icon, label, tooltip) = if state.ui.sidebar_visible {
                    (Lucide::PanelLeftClose, "隐藏侧栏", "隐藏信号侧栏")
                } else {
                    (Lucide::PanelLeftOpen, "显示侧栏", "显示信号侧栏")
                };
                if ribbon_button(ui, icon, label, true, tooltip).clicked() {
                    events.push(state.apply(Command::ToggleSidebar));
                }
            });
        }
        RibbonTab::Help => {
            group(ui, "信息", |ui| {
                if ribbon_button(
                    ui,
                    Lucide::Info,
                    "关于",
                    true,
                    "查看 CanScope 的版本、项目与许可证信息",
                )
                .clicked()
                {
                    *about_open = true;
                }
            });
        }
        RibbonTab::Calibration
        | RibbonTab::Diagnosis
        | RibbonTab::Simulation
        | RibbonTab::Acquisition
        | RibbonTab::Tools => {
            let text = format!("{}功能开发中", tab.label());
            ui.with_layout(
                Layout::top_down_justified(Align::Center).with_main_align(egui::Align::Center),
                |ui| {
                    ui.set_min_size(Vec2::new(ui.available_width(), CONTENT_HEIGHT - TAB_HEIGHT));
                    ui.label(
                        RichText::new(text)
                            .font(theme::sans_font(13.0, 400))
                            .color(palette.text_secondary),
                    );
                },
            );
        }
    }
}

fn render_about_dialog(ctx: &egui::Context, open: &mut bool) {
    if !*open {
        return;
    }

    let palette = crate::theme::palette(ctx);
    let width = (ctx.content_rect().width() * 0.9).min(480.0);
    let response = egui::Modal::new(egui::Id::unique(egui::IdSalt::new("about-canscope-modal")))
        .backdrop_color(palette.overlay_bg)
        .frame(
            egui::Frame::new()
                .fill(palette.bg_secondary)
                .stroke(Stroke::new(1.0, palette.border))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::same(24)),
        )
        .show(ctx, |ui| {
            ui.set_min_width(width);
            ui.set_max_width(width);
            ui.horizontal(|ui| {
                ui.add(
                    egui::Image::from_bytes("bytes://canscope-about-icon.png", ABOUT_ICON_BYTES)
                        .fit_to_exact_size(Vec2::splat(64.0)),
                );
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("CanScope")
                            .font(theme::sans_font(24.0, 600))
                            .color(palette.text_primary),
                    );
                    ui.label(
                        RichText::new(ABOUT_VERSION_LABEL)
                            .font(theme::mono_font(12.0, 400))
                            .color(palette.text_secondary),
                    );
                    ui.label("离线 CAN 日志解析、回放与 DBC 信号分析工具");
                });
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    if components::icon_button(ui, Lucide::X, 16.0, "关闭关于窗口", true).clicked()
                    {
                        *open = false;
                    }
                });
            });

            ui.add_space(16.0);
            ui.separator();
            ui.label(
                RichText::new("项目")
                    .font(theme::sans_font(12.0, 600))
                    .color(palette.text_secondary),
            );
            ui.horizontal_wrapped(|ui| {
                ui.hyperlink_to("GitHub 项目主页", PROJECT_URL);
                ui.hyperlink_to("版本说明", RELEASE_NOTES_URL);
                ui.hyperlink_to("问题反馈", ISSUES_URL);
            });
            ui.add_space(8.0);
            ui.label(
                RichText::new("许可证")
                    .font(theme::sans_font(12.0, 600))
                    .color(palette.text_secondary),
            );
            ui.horizontal_wrapped(|ui| {
                ui.hyperlink_to("GPL-3.0-only", LICENSE_URL);
                ui.hyperlink_to("第三方声明", THIRD_PARTY_NOTICES_URL);
            });
        });
    if response.should_close() {
        *open = false;
    }
}

fn group(ui: &mut Ui, label: &str, add_buttons: impl FnOnce(&mut Ui)) {
    let palette = crate::theme::palette(ui.ctx());
    ui.vertical(|ui| {
        let buttons = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            add_buttons(ui);
        });
        ui.add_space(2.0);
        ui.allocate_ui_with_layout(
            Vec2::new(buttons.response.rect.width(), 14.0),
            Layout::top_down(Align::Center),
            |ui| {
                ui.label(
                    RichText::new(label)
                        .font(theme::sans_font(11.0, 600))
                        .color(palette.text_secondary),
                );
            },
        );
    });
    ui.add_space(4.0);
    let (separator_rect, _) =
        ui.allocate_exact_size(Vec2::new(1.0, GROUP_BUTTON_SIZE.y), Sense::hover());
    ui.painter().vline(
        separator_rect.center().x,
        separator_rect.y_range(),
        Stroke::new(1.0, palette.border),
    );
    ui.add_space(4.0);
}

fn ribbon_button(
    ui: &mut Ui,
    icon: Lucide,
    label: &str,
    enabled: bool,
    tooltip: &str,
) -> egui::Response {
    ribbon_button_with_active(ui, icon, label, enabled, false, tooltip)
}

fn ribbon_button_with_active(
    ui: &mut Ui,
    icon: Lucide,
    label: &str,
    enabled: bool,
    active: bool,
    tooltip: &str,
) -> egui::Response {
    let palette = crate::theme::palette(ui.ctx());
    ui.add_enabled_ui(enabled, |ui| {
        let text_color = if active {
            palette.text_primary
        } else if enabled {
            palette.text_secondary
        } else {
            palette.text_muted
        };
        let visuals = &mut ui.visuals_mut().widgets;
        visuals.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
        visuals.inactive.bg_stroke = Stroke::NONE;
        visuals.hovered.weak_bg_fill = palette.bg_secondary;
        visuals.hovered.bg_stroke = Stroke::new(1.0, palette.border);
        visuals.active.weak_bg_fill = palette.bg_primary;
        visuals.active.bg_stroke = Stroke::new(1.0, palette.border);
        let response = ui.add_sized(
            GROUP_BUTTON_SIZE,
            egui::Button::new("")
                .corner_radius(CornerRadius::same(4))
                .frame_when_inactive(false),
        );
        ui.put(
            Rect::from_center_size(
                response.rect.center_top() + Vec2::new(0.0, 15.0),
                Vec2::splat(20.0),
            ),
            components::icon_with_color(icon, 16.0, text_color),
        );
        ui.painter().text(
            response.rect.center_bottom() - Vec2::new(0.0, 8.0),
            Align2::CENTER_BOTTOM,
            label,
            theme::sans_font(11.0, 400),
            text_color,
        );
        if active {
            ui.painter().rect_filled(
                Rect::from_min_max(
                    egui::pos2(response.rect.left() + 8.0, response.rect.bottom() - 2.0),
                    egui::pos2(response.rect.right() - 8.0, response.rect.bottom()),
                ),
                CornerRadius::same(1),
                palette.accent,
            );
        }
        if response.has_focus() {
            ui.painter().rect_stroke(
                response.rect.expand(2.0),
                CornerRadius::same(4),
                Stroke::new(2.0, palette.focus_ring),
                egui::StrokeKind::Inside,
            );
        }
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
        response.on_hover_text(tooltip)
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    fn painted_rect_fill_at(
        output: &egui::FullOutput,
        position: egui::Pos2,
    ) -> Option<egui::Color32> {
        output
            .shapes
            .iter()
            .filter(|clipped| clipped.clip_rect.contains(position))
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Rect(rect)
                    if rect.rect.contains(position) && rect.fill != egui::Color32::TRANSPARENT =>
                {
                    Some(rect.fill)
                }
                _ => None,
            })
            .last()
    }

    #[test]
    fn ribbon_background_covers_both_edges_in_light_and_dark_themes() {
        for preference in [
            canscope_app_core::ThemePreference::Light,
            canscope_app_core::ThemePreference::Dark,
        ] {
            let context = egui::Context::default();
            crate::theme::apply_theme(&context, preference);
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(800.0, 600.0),
                )),
                ..Default::default()
            };
            let mut output = context.run_ui(input, |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        let mut state = AppState::default();
                        let mut ribbon = RibbonState::default();
                        let mut resource_panel = ResourcePanelState::default();
                        render_with_state(ui, &mut state, &mut ribbon, &mut resource_panel, true);
                    });
            });
            output.textures_delta.clear();
            let palette = crate::theme::palette(&context);

            for x in [0.5, 799.5] {
                assert_eq!(
                    painted_rect_fill_at(&output, egui::pos2(x, 10.0)),
                    Some(palette.bg_secondary)
                );
                assert_eq!(
                    painted_rect_fill_at(&output, egui::pos2(x, 70.0)),
                    Some(palette.bg_tertiary)
                );
            }
        }
    }

    #[test]
    fn group_caption_is_centered_under_its_buttons() {
        let mut state = AppState::default();
        let mut ribbon = RibbonState::default();
        let mut resource_panel = ResourcePanelState::default();
        let harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            render_with_state(ui, &mut state, &mut ribbon, &mut resource_panel, true);
        });

        let first = harness.get_by_label("离线分析").rect();
        let last = harness.get_by_label("停止").rect();
        let caption = harness.get_by_label("连接 / 测量").rect();
        let button_group_center = (first.left() + last.right()) / 2.0;

        assert!(
            (caption.center().x - button_group_center).abs() <= 1.0,
            "Ribbon group caption should be horizontally centered below its buttons"
        );
    }

    #[test]
    fn ribbon_buttons_have_compact_spacing() {
        let mut state = AppState::default();
        let mut ribbon = RibbonState::default();
        let mut resource_panel = ResourcePanelState::default();
        let harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            render_with_state(ui, &mut state, &mut ribbon, &mut resource_panel, true);
        });

        let first = harness.get_by_label("离线分析").rect();
        let second = harness.get_by_label("在线采集").rect();

        assert_eq!(first.width(), 56.0);
        assert!(
            (second.left() - first.right() - 2.0).abs() <= 1.0,
            "Adjacent ribbon buttons should have a 2px gap"
        );
    }

    #[test]
    fn analysis_tab_shows_work_modes_and_online_remains_disabled() {
        let mut state = AppState::default();
        let mut ribbon = RibbonState::default();
        let mut resource_panel = ResourcePanelState::default();
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            render_with_state(ui, &mut state, &mut ribbon, &mut resource_panel, true);
        });

        harness.get_by_label("离线分析");
        harness.get_by_label("在线采集").click();
        harness.run();
        drop(harness);

        assert_eq!(state.work_mode, WorkMode::Offline);
    }

    #[test]
    fn clicking_chart_opens_a_chart_panel() {
        let mut state = AppState::default();
        let mut ribbon = RibbonState::default();
        let mut resource_panel = ResourcePanelState::default();
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            render_with_state(ui, &mut state, &mut ribbon, &mut resource_panel, true);
        });

        let curve_rect = harness.get_by_label("曲线").rect();
        let content_center = TAB_HEIGHT + CONTENT_HEIGHT / 2.0;
        assert!(
            curve_rect.bottom() <= RIBBON_HEIGHT,
            "Ribbon button extends past the bottom of its panel"
        );
        assert!(
            (curve_rect.center().y - content_center).abs() <= 5.0,
            "Ribbon button is not vertically centered in the content area"
        );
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
        let mut ribbon = RibbonState::default();
        let mut resource_panel = ResourcePanelState::default();
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            render_with_state(ui, &mut state, &mut ribbon, &mut resource_panel, true);
        });

        harness.get_by_label("项目").click();
        harness.run();
        harness.get_by_label("资源管理").click();
        harness.run();
        drop(harness);

        assert_eq!(state.panels.len(), 1);
        assert_eq!(state.panels[0].kind, PanelKind::Resource);
    }

    #[test]
    fn file_tab_opens_backstage() {
        let mut state = AppState::default();
        let mut ribbon = RibbonState::default();
        let mut resource_panel = ResourcePanelState::default();
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            render_with_state(ui, &mut state, &mut ribbon, &mut resource_panel, true);
        });

        harness.get_by_label("文件").click();
        harness.run();
        drop(harness);
        assert!(ribbon.backstage.open);
    }

    #[test]
    fn workspace_tabs_remain_selectable_and_unimplemented_tabs_are_explicit() {
        let mut state = AppState::default();
        let mut ribbon = RibbonState::default();
        let mut resource_panel = ResourcePanelState::default();
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            render_with_state(ui, &mut state, &mut ribbon, &mut resource_panel, true);
        });

        harness.get_by_label("标定").click();
        harness.run();
        assert!(harness.query_by_label("标定功能开发中").is_some());
    }

    #[test]
    fn no_project_ribbon_keeps_help_and_about_available() {
        let mut state = AppState::default();
        let mut ribbon = RibbonState::default();
        let mut resource_panel = ResourcePanelState::default();
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            render_with_state(ui, &mut state, &mut ribbon, &mut resource_panel, false);
        });

        assert!(harness.query_by_label("文件").is_some());
        assert!(harness.query_by_label("帮助").is_some());
        assert!(harness.query_by_label("分析").is_none());

        harness.get_by_label("帮助").click();
        harness.run();
        harness.get_by_label("关于").click();
        harness.run();

        assert!(harness.query_by_label("CanScope").is_some());
        assert!(harness.query_by_label(ABOUT_VERSION_LABEL).is_some());
        assert!(harness.query_by_label("版本说明").is_some());
        assert!(harness.query_by_label("GPL-3.0-only").is_some());
        assert!(harness.query_by_label("第三方声明").is_some());
        assert_eq!(
            RELEASE_NOTES_URL,
            format!("{PROJECT_URL}/releases/tag/v{}", env!("CARGO_PKG_VERSION"))
        );

        let title_rect = harness.get_by_label("CanScope").rect();
        let close_button = harness.get_by_role_and_label(egui::Role::Button, "关闭关于窗口");
        assert!(close_button.rect().left() > title_rect.right());
        close_button.click();
        harness.run();
        assert!(harness.query_by_label("CanScope").is_none());
    }
}
