//! A first NSH surface rendered in Qt Quick.

use nsh_core::{element::Root, prelude::*};
use nsh_engine::EngineConfig;
use nsh_platform_qtquick::{AppOptions, run_app};

#[component]
fn Counter() -> impl IntoElement {
    let count = signal(0_i32);
    view()
        .flex_1()
        .bg(rgb(0xf3f6fa))
        .p(px(24.0))
        .gap(px(16.0))
        .child(
            text("NSH Counter")
                .text_size(px(26.0))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(0x16263b)),
        )
        .child(
            view()
                .p(px(20.0))
                .gap(px(8.0))
                .rounded(px(14.0))
                .bg(rgb(0xffffff))
                .child(text("Current value").text_color(rgb(0x53657a)))
                .child(
                    text(move || count.get().to_string())
                        .text_size(px(48.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(0x16263b)),
                ),
        )
        .child(
            view()
                .flex_row()
                .gap(px(12.0))
                .child(counter_button("−1", 0x485b71, move || {
                    count.update(|n| *n -= 1)
                }))
                .child(counter_button("+1", 0x175d73, move || {
                    count.update(|n| *n += 1)
                })),
        )
        .child(
            text("Resize the window to see the text wrap and the card follow the new width.")
                .text_color(rgb(0x53657a)),
        )
}

fn counter_button(label: &str, color: u32, change: impl Fn() + 'static) -> impl IntoElement {
    view()
        .flex_1()
        .items_center()
        .p(px(12.0))
        .rounded(px(10.0))
        .bg(rgb(color))
        .on_press(move |_: &()| change())
        .child(
            text(label.to_owned())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(0xffffff)),
        )
}

fn main() -> std::io::Result<()> {
    let mut options = AppOptions::default();
    options.title = "NSH Counter — Qt Quick".into();
    options.size = (460, 340);
    run_app(options, EngineConfig::new(Root::of::<Counter>()))
}
