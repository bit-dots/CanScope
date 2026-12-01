//! egui 中文 IME / 文本编辑测试。
//!
//! 运行：
//!   cargo run -p spike-egui --release --bin ime
//!
//! 请用中文输入法在单行/多行输入框中输入，观察：
//! - 候选窗是否跟随光标（而不是停在窗口左上角/屏幕边缘）
//! - 组合输入时 preedit 是否正确显示、无丢字/重复
//! - 选择/复制/粘贴/撤销（Cmd+Z）/全选（Cmd+A）是否正常
//! - 预填的中文是否正常渲染（验证 CJK 字体）

struct App {
    single: String,
    multi: String,
    log: Vec<String>,
}

fn cjk_font_bytes() -> Option<Vec<u8>> {
    let path = std::env::var("SPIKE_CJK_FONT")
        .unwrap_or_else(|_| "/System/Library/Fonts/Supplemental/Arial Unicode.ttf".to_owned());
    std::fs::read(path).ok()
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut fonts = egui::FontDefinitions::default();
        if let Some(bytes) = cjk_font_bytes() {
            fonts
                .font_data
                .insert("cjk".to_owned(), egui::FontData::from_owned(bytes).into());
            for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                fonts
                    .families
                    .entry(family)
                    .or_default()
                    .push("cjk".to_owned());
            }
        }
        cc.egui_ctx.set_fonts(fonts);
        cc.egui_ctx.set_visuals(egui::Visuals::dark());

        Self {
            single: "中文渲染测试：车辆速度、电池电压、电机温度".to_owned(),
            multi:
                "第一行：中文多行编辑测试\n第二行：选择、复制、粘贴、撤销\n第三行：用输入法继续输入"
                    .to_owned(),
            log: Vec::new(),
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Frame::new()
            .fill(egui::Color32::from_rgb(28, 30, 34))
            .inner_margin(egui::Margin::same(16))
            .show(ui, |ui| {
                ui.heading("egui 中文输入 / 文本编辑测试");
                ui.add_space(6.0);
                ui.label(
                    "测试项：候选窗是否跟随光标；组合输入是否丢字/重复；选择/复制/粘贴/撤销/全选。",
                );
                ui.add_space(12.0);

                ui.label("1) 单行输入（请切换中文输入法后输入）");
                ui.add_sized([520.0, 26.0], egui::TextEdit::singleline(&mut self.single));
                ui.add_space(12.0);

                ui.label("2) 多行输入（回车换行、跨行选择）");
                ui.add_sized([640.0, 140.0], egui::TextEdit::multiline(&mut self.multi));
                ui.add_space(12.0);

                ui.horizontal(|ui| {
                    if ui.button("清空事件日志").clicked() {
                        self.log.clear();
                    }
                    ui.label(format!(
                        "输入事件日志（最近 12 条，共 {} 条）",
                        self.log.len()
                    ));
                });

                let events = ui.ctx().input(|input| input.events.clone());
                for event in events {
                    self.log.push(format!("{event:?}"));
                }
                if self.log.len() > 500 {
                    let drain = self.log.len() - 500;
                    self.log.drain(0..drain);
                }

                egui::ScrollArea::vertical()
                    .max_height(160.0)
                    .show(ui, |ui| {
                        for line in self.log.iter().rev().take(12) {
                            ui.monospace(line);
                        }
                    });
            });
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([900.0, 700.0]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "spike-egui-ime",
        options,
        Box::new(|cc| Ok(Box::new(App::new(cc)) as Box<dyn eframe::App>)),
    )
}
