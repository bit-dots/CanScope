//! iced 中文 IME / 文本编辑测试。
//!
//! 运行：
//!   cargo run -p spike-iced --release --bin ime
//!
//! 请用中文输入法在单行/多行输入框中输入，观察：
//! - 候选窗是否跟随光标
//! - 组合输入时 preedit 是否正确显示、无丢字/重复
//! - 选择/复制/粘贴/撤销（Cmd+Z）/全选（Cmd+A）是否正常
//! - 预填的中文是否正常渲染（验证 CJK 字体）

use iced::widget::{column, container, text, text_editor, text_input};
use iced::{Element, Length, Task};

struct App {
    single: String,
    multi: text_editor::Content,
}

#[derive(Debug, Clone)]
enum Message {
    Single(String),
    Edit(text_editor::Action),
}

fn cjk_font_bytes() -> Option<Vec<u8>> {
    let path = std::env::var("SPIKE_CJK_FONT")
        .unwrap_or_else(|_| "/System/Library/Fonts/Supplemental/Arial Unicode.ttf".to_owned());
    std::fs::read(path).ok()
}

fn boot() -> App {
    App {
        single: "中文渲染测试：车辆速度、电池电压、电机温度".to_owned(),
        multi: text_editor::Content::with_text(
            "第一行：中文多行编辑测试\n第二行：选择、复制、粘贴、撤销\n第三行：用输入法继续输入",
        ),
    }
}

fn update(app: &mut App, message: Message) -> Task<Message> {
    match message {
        Message::Single(value) => {
            app.single = value;
            Task::none()
        }
        Message::Edit(action) => {
            app.multi.perform(action);
            Task::none()
        }
    }
}

fn view(app: &App) -> Element<'_, Message> {
    let content = column![
        text("iced 中文输入 / 文本编辑测试").size(20),
        text("测试项：候选窗是否跟随光标；组合输入是否丢字/重复；选择/复制/粘贴/撤销/全选。"),
        text("1) 单行输入（请切换中文输入法后输入）"),
        text_input("在这里输入…", &app.single)
            .on_input(Message::Single)
            .width(Length::Fixed(520.0)),
        text("2) 多行输入（回车换行、跨行选择）"),
        text_editor(&app.multi)
            .on_action(Message::Edit)
            .height(Length::Fixed(160.0)),
        text("完成后关闭窗口即可"),
    ]
    .spacing(10);

    container(content)
        .padding(16)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn main() -> iced::Result {
    let builder = iced::application(boot, update, view)
        .window(iced::window::Settings {
            size: iced::Size::new(900.0, 700.0),
            ..Default::default()
        })
        .theme(iced::Theme::Dark);

    let builder = match cjk_font_bytes() {
        Some(bytes) => builder
            .font(bytes)
            .default_font(iced::Font::with_name("Arial Unicode MS")),
        None => builder,
    };

    builder.run()
}
