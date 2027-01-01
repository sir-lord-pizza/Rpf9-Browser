#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use gpui::{App, AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions, point, px, size};
use gpui_component::{Root, TitleBar};
use rpfapp::{desk, desk::Desk, menu, ui};

// many threads that ask the normal one of Windows for memory wait for each other
#[global_allocator]
static MEMORY: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() {
    gpui_platform::application().with_assets(ui::Assets).run(|cx: &mut App| {
        gpui_component::init(cx);
        ui::use_theme(cx);
        desk::bind_keys(cx);
        if cfg!(target_os = "macos") {
            menu::show(cx);
        }
        // the round buttons of macOS, in the middle of our bar that is higher than a normal one
        let titlebar = TitlebarOptions { traffic_light_position: Some(point(px(14.), px((desk::BAR - 14.) / 2.))), ..TitleBar::title_bar_options() };
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1600.), px(950.)), cx))), window_min_size: Some(size(px(960.), px(640.))), titlebar: Some(titlebar), ..Default::default() };
        let opened = cx.open_window(options, |window, cx| {
            window.set_window_title("RPF9 Browser");
            let desk = cx.new(|cx| Desk::new(window, cx));
            cx.new(|cx| Root::new(desk, window, cx))
        });
        cx.spawn(async move |cx| {
            if let Err(why) = opened.await {
                eprintln!("The window could not be opened: {why:#}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}
